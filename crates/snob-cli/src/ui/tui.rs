use std::borrow::Cow;
use std::io::{Stderr, Write, stderr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use console::measure_text_width;
use crossterm::cursor::{Hide, Show};
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, EnableBracketedPaste, EnableFocusChange,
};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Frame;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Cell, Clear, HighlightSpacing, Padding, Row, Scrollbar,
    ScrollbarOrientation, ScrollbarState, Table,
};
use ratatui::{Terminal, TerminalOptions, Viewport};
use snob_engine::session::app::Viewer;

use crate::ui::graphics;
use crate::ui::theme::Role;

const BEGIN_UPDATE: &[u8] = b"\x1b[?2026h";
const END_UPDATE: &[u8] = b"\x1b[?2026l";
const HIDE_CURSOR: &[u8] = b"\x1b[?25l";
const SHOW_CURSOR: &[u8] = b"\x1b[?25h";

const UNCHANGED_FRAME: &[u8] = b"\x1b[39m\x1b[49m\x1b[59m\x1b[0m\x1b[?25l";

const UNCHANGED_FRAME_NO_COLOR: &[u8] = b"\x1b[m\x1b[m\x1b[m\x1b[0m\x1b[?25l";

fn says_nothing(frame: &[u8]) -> bool {
    frame == UNCHANGED_FRAME || frame == UNCHANGED_FRAME_NO_COLOR
}

pub struct Screen<W: Write = Stderr> {
    out: W,
    pending: Vec<u8>,
    cursor_hidden: Arc<AtomicBool>,
    painter: graphics::Painter,
}

impl<W: Write> Screen<W> {
    fn new(out: W) -> Self {
        Self {
            out,
            pending: Vec::new(),
            cursor_hidden: Arc::new(AtomicBool::new(false)),
            painter: graphics::Painter::new(),
        }
    }
}

const FRAME_END: &[u8] = b"\x1b[0m";

fn is_a_frame(bytes: &[u8]) -> bool {
    bytes
        .windows(FRAME_END.len())
        .any(|window| window == FRAME_END)
}

impl<W: Write> Write for Screen<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.pending.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let unchanged = self.cursor_hidden.load(Ordering::Relaxed) && says_nothing(&self.pending);
        let mut pictures = Vec::new();
        if is_a_frame(&self.pending) {
            self.painter.after_frame(!unchanged, &mut pictures);
        } else {
            self.painter.after_anything_else(&mut pictures);
        }
        if unchanged && pictures.is_empty() {
            self.pending.clear();
            return Ok(());
        }
        if self.pending.ends_with(HIDE_CURSOR) {
            self.cursor_hidden.store(true, Ordering::Relaxed);
        } else if self.pending.ends_with(SHOW_CURSOR) {
            self.cursor_hidden.store(false, Ordering::Relaxed);
        }
        let mut update = Vec::with_capacity(
            BEGIN_UPDATE.len() + self.pending.len() + pictures.len() + END_UPDATE.len(),
        );
        update.extend_from_slice(BEGIN_UPDATE);
        update.append(&mut self.pending);
        update.append(&mut pictures);
        update.extend_from_slice(END_UPDATE);
        self.out.write_all(&update)?;
        self.out.flush()
    }
}

pub struct Tui {
    pub terminal: Terminal<CrosstermBackend<Screen>>,
    cursor_hidden: Arc<AtomicBool>,
    fullscreen: bool,
    active: bool,
}

impl Tui {
    pub fn fullscreen() -> std::io::Result<Self> {
        Self::enter(true, Viewport::Fullscreen)
    }

    pub fn inline(height: u16) -> std::io::Result<Self> {
        Self::enter(false, Viewport::Inline(height))
    }

    fn enter(fullscreen: bool, viewport: Viewport) -> std::io::Result<Self> {
        enable_raw_mode()?;
        let modes = if fullscreen {
            crossterm::execute!(
                stderr(),
                EnterAlternateScreen,
                EnableBracketedPaste,
                EnableFocusChange,
                Hide
            )
        } else {
            crossterm::execute!(stderr(), EnableBracketedPaste, EnableFocusChange, Hide)
        };
        let screen = Screen::new(stderr());
        let cursor_hidden = screen.cursor_hidden.clone();
        let terminal = modes.and_then(|()| {
            Terminal::with_options(CrosstermBackend::new(screen), TerminalOptions { viewport })
        });
        match terminal {
            Ok(terminal) => Ok(Self {
                terminal,
                cursor_hidden,
                fullscreen,
                active: true,
            }),
            Err(e) => {
                crate::ui::restore_terminal();
                Err(e)
            }
        }
    }

    pub fn suspend(&mut self) -> std::io::Result<()> {
        if !self.active {
            return Ok(());
        }
        let modes = if self.fullscreen {
            crossterm::execute!(
                stderr(),
                DisableFocusChange,
                DisableBracketedPaste,
                LeaveAlternateScreen,
                Show
            )
        } else {
            crossterm::execute!(stderr(), DisableFocusChange, DisableBracketedPaste, Show)
        };
        let raw = disable_raw_mode();
        snob_engine::browser::owner::attended(true);
        crate::ui::browser::input::focus_unknown();
        modes.and(raw)?;
        self.active = false;
        Ok(())
    }

    pub fn resume(&mut self) -> std::io::Result<()> {
        if self.active {
            return Ok(());
        }
        enable_raw_mode()?;
        let modes = if self.fullscreen {
            crossterm::execute!(
                stderr(),
                EnterAlternateScreen,
                EnableBracketedPaste,
                EnableFocusChange,
                Hide
            )
        } else {
            crossterm::execute!(stderr(), EnableBracketedPaste, EnableFocusChange, Hide)
        };
        if let Err(e) = modes {
            crate::ui::restore_terminal();
            return Err(e);
        }
        self.active = true;
        self.cursor_hidden.store(false, Ordering::Relaxed);
        self.terminal.clear()
    }
}

impl Drop for Tui {
    fn drop(&mut self) {
        let _ = self.suspend();
    }
}

pub fn claim_fullscreen(hint: &str) -> anyhow::Result<Tui> {
    use snob_core::outcome::Outcome;
    use snob_engine::foundations::exit::ExitError;

    if crate::ui::no_input() {
        return Err(crate::ui::people::no_view_asked_for(hint));
    }
    if !console::Term::stderr().is_term() {
        return Err(
            ExitError::new(Outcome::Error, "--interactive needs a terminal to draw on")
                .with_hint(hint)
                .into(),
        );
    }
    Ok(Tui::fullscreen().map_err(|e| {
        ExitError::new(
            Outcome::Error,
            format!("the terminal would not go into raw mode: {e}"),
        )
        .with_hint(hint)
    })?)
}

pub const DIM: Style = Style::new().add_modifier(Modifier::DIM);
pub const BOLD: Style = Style::new().add_modifier(Modifier::BOLD);

pub fn paint(colors: bool, style: Style) -> Style {
    if colors { style } else { Style::new() }
}

pub fn styled_line<'a>(text: impl Into<Cow<'a, str>>, style: Style, colors: bool) -> Line<'a> {
    if colors {
        Line::from(Span::styled(text, style))
    } else {
        Line::raw(text)
    }
}

pub fn colors_enabled() -> bool {
    console::Term::stderr().features().colors_supported()
}

pub fn print_receipts(lines: &[String]) {
    let term = console::Term::stderr();
    for line in lines {
        let _ = term.write_line(line);
    }
}

pub fn view_block(title: String, colors: bool, padding: Padding) -> Block<'static> {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .padding(padding);
    if colors {
        block.border_style(DIM).title_top(title_line(&title))
    } else {
        block.title_top(Line::from(format!(" {title} ")))
    }
}

fn title_line(title: &str) -> Line<'static> {
    let cut = [" · ", " — "]
        .iter()
        .filter_map(|separator| title.find(separator))
        .min()
        .unwrap_or(title.len());
    let (about, rest) = title.split_at(cut);
    Line::from(vec![
        Span::styled(format!(" {about}"), accent_bold()),
        Span::styled(format!("{rest} "), BOLD),
    ])
}

pub fn accent_bold() -> Style {
    Role::Accent.style().add_modifier(Modifier::BOLD)
}

pub fn list_padding(area: Rect) -> Padding {
    if area.height < 10 {
        Padding::ZERO
    } else {
        Padding::new(1, 1, 1, 0)
    }
}

pub fn card_padding() -> Padding {
    Padding::proportional(1)
}

pub fn position_line(selected: usize, total: usize, colors: bool) -> Line<'static> {
    styled_line(format!(" {}/{total} ", selected + 1), DIM, colors).right_aligned()
}

pub fn viewer_line(viewer: &Viewer, colors: bool) -> Line<'static> {
    styled_line(format!(" as {} ", viewer.label()), DIM, colors).right_aligned()
}

pub fn top_right<'a>(block: Block<'a>, position: Option<Line<'a>>, viewer: Line<'a>) -> Block<'a> {
    match position {
        Some(position) => block.title_top(position),
        None => block,
    }
    .title_top(viewer)
}

pub fn hint_line(text: String, colors: bool) -> Line<'static> {
    styled_line(format!(" {text} "), DIM, colors)
}

pub fn note_line(text: String, colors: bool) -> Line<'static> {
    styled_line(format!(" {text} "), Role::Warn.style(), colors)
}

pub fn done_line(text: String, colors: bool) -> Line<'static> {
    styled_line(format!(" {text} "), Role::Ok.style(), colors)
}

pub fn problem_line(text: String, colors: bool) -> Line<'static> {
    styled_line(format!(" {text} "), Role::Error.style(), colors)
}

pub fn outcome_line(text: String, colors: bool) -> Line<'static> {
    if text.starts_with("Could not") {
        problem_line(text, colors)
    } else if text.starts_with("Saved ") || text.starts_with("Opened ") {
        done_line(text, colors)
    } else {
        note_line(text, colors)
    }
}

pub fn footer(note: &str, hint: &str, colors: bool) -> Line<'static> {
    if note.is_empty() {
        hint_line(hint.to_string(), colors)
    } else {
        outcome_line(note.to_string(), colors)
    }
}

pub fn opened_note(result: anyhow::Result<PathBuf>) -> String {
    match result {
        Ok(path) => format!("Opened {}", path.display()),
        Err(e) => format!("Could not open it: {e}"),
    }
}

pub fn saved_note(result: anyhow::Result<PathBuf>, receipts: &mut Vec<String>) -> String {
    match result {
        Ok(path) => {
            let line = format!("Saved {}", path.display());
            receipts.push(line.clone());
            line
        }
        Err(e) => format!("Could not save it: {e}"),
    }
}

pub fn kept_note(
    result: anyhow::Result<(PathBuf, Option<String>)>,
    receipts: &mut Vec<String>,
) -> String {
    let (result, said) = match result {
        Ok((path, said)) => (Ok(path), said),
        Err(e) => (Err(e), None),
    };
    let note = saved_note(result, receipts);
    match said {
        Some(said) => {
            receipts.push(said.clone());
            format!("{note}; {said}")
        }
        None => note,
    }
}

pub fn page_of(username: &str) -> String {
    format!(
        "https://www.instagram.com/{}/",
        snob_core::model::in_a_path(username)
    )
}

pub fn web_note(url: &str, receipts: &mut Vec<String>) -> String {
    match opener::open(url) {
        Ok(()) => {
            let line = format!("Opened {url}");
            receipts.push(line.clone());
            line
        }
        Err(e) => format!("Could not open it: {e}"),
    }
}

pub fn scrollbar(frame: &mut Frame<'_>, outer: Rect, total: usize, selected: usize, viewport: u16) {
    let mut state = ScrollbarState::new(total)
        .position(selected)
        .viewport_content_length(viewport as usize);
    frame.render_stateful_widget(
        Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None),
        outer.inner(Margin {
            horizontal: 0,
            vertical: 1,
        }),
        &mut state,
    );
}

pub fn selection() -> Style {
    Style::new().add_modifier(Modifier::REVERSED)
}

pub fn header_row(labels: &[&str], colors: bool) -> Row<'static> {
    Row::new(
        labels
            .iter()
            .map(|l| Cell::from((*l).to_string()))
            .collect::<Vec<_>>(),
    )
    .style(paint(colors, DIM.add_modifier(Modifier::UNDERLINED)))
}

pub fn list_table<'a, R, C>(rows: R, widths: C) -> Table<'a>
where
    R: IntoIterator,
    R::Item: Into<Row<'a>>,
    C: IntoIterator,
    C::Item: Into<Constraint>,
{
    Table::new(rows, widths)
        .column_spacing(2)
        .row_highlight_style(selection())
        .highlight_symbol("> ")
        .highlight_spacing(HighlightSpacing::Always)
}

pub fn modal_area(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    let [_, band, _] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(height),
        Constraint::Fill(2),
    ])
    .areas(area);
    band.centered_horizontally(Constraint::Length(width))
}

pub fn veil(frame: &mut Frame<'_>, colors: bool) {
    graphics::hide();
    if colors {
        let area = frame.area();
        frame.buffer_mut().set_style(area, DIM);
    }
}

pub fn open_modal(frame: &mut Frame<'_>, area: Rect, block: Block<'_>) -> Rect {
    let inner = block.inner(area);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    inner
}

pub fn wrapped(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        let mut used = 0usize;
        for word in paragraph.split_whitespace() {
            let wide = measure_text_width(word);
            if used > 0 && used + 1 + wide <= width {
                line.push(' ');
                line.push_str(word);
                used += 1 + wide;
                continue;
            }
            if used > 0 {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            if wide <= width {
                line.push_str(word);
                used = wide;
                continue;
            }
            for letter in word.chars() {
                let cells = measure_text_width(letter.encode_utf8(&mut [0; 4]));
                if used > 0 && used + cells > width {
                    lines.push(std::mem::take(&mut line));
                    used = 0;
                }
                line.push(letter);
                used += cells;
            }
        }
        lines.push(line);
    }
    lines
}

pub fn scrolled_offset(
    offset: usize,
    selected: usize,
    total: usize,
    viewport: usize,
    padding: usize,
) -> usize {
    if viewport == 0 || total == 0 {
        return 0;
    }
    let pad = padding.min(viewport.saturating_sub(1) / 2);
    let max = total.saturating_sub(viewport);
    let top = selected.saturating_sub(pad);
    let bottom = (selected + pad).min(total - 1);
    offset
        .min(max)
        .min(top)
        .max(bottom.saturating_sub(viewport.saturating_sub(1)))
        .min(max)
}

#[cfg(test)]
pub(crate) fn row_text(terminal: &Terminal<ratatui::backend::TestBackend>, y: u16) -> String {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.width)
        .map(|x| buffer[(x, y)].symbol())
        .collect()
}

#[cfg(test)]
pub(crate) fn me() -> Viewer {
    Viewer {
        pk: 7.into(),
        username: Some("me".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Writes(Vec<Vec<u8>>);

    impl Write for Writes {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.push(bytes.to_vec());
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn frame(screen: &mut Screen<Writes>, pieces: &[&[u8]]) {
        for piece in pieces {
            screen.write_all(piece).unwrap();
        }
        screen.flush().unwrap();
    }

    #[test]
    fn a_frame_is_one_synchronized_update_in_one_write() {
        let mut screen = Screen::new(Writes::default());
        frame(&mut screen, &[b"\x1b[1;1H", b"a", b"b", HIDE_CURSOR]);
        assert_eq!(
            screen.out.0,
            [b"\x1b[?2026h\x1b[1;1Hab\x1b[?25l\x1b[?2026l".to_vec()]
        );
    }

    #[test]
    fn an_unchanged_frame_writes_nothing() {
        for unchanged in [UNCHANGED_FRAME, UNCHANGED_FRAME_NO_COLOR] {
            let mut screen = Screen::new(Writes::default());
            frame(&mut screen, &[b"x", unchanged]);
            assert_eq!(screen.out.0.len(), 1, "the first frame is written");
            for _ in 0..3 {
                frame(&mut screen, &[unchanged]);
                screen.flush().unwrap();
            }
            assert_eq!(screen.out.0.len(), 1, "nothing after it");
        }
    }

    #[test]
    fn a_cursor_left_showing_is_hidden_by_the_next_frame() {
        let mut screen = Screen::new(Writes::default());
        frame(&mut screen, &[UNCHANGED_FRAME]);
        assert_eq!(screen.out.0.len(), 1, "nothing says it is hidden yet");

        frame(&mut screen, &[b"x", SHOW_CURSOR]);
        frame(&mut screen, &[b"\x1b[2;4H"]);
        frame(&mut screen, &[UNCHANGED_FRAME]);
        assert_eq!(screen.out.0.len(), 4, "the frame after a shown cursor");
        frame(&mut screen, &[UNCHANGED_FRAME]);
        assert_eq!(screen.out.0.len(), 4, "and then it is unchanged");

        screen.cursor_hidden.store(false, Ordering::Relaxed);
        frame(&mut screen, &[UNCHANGED_FRAME]);
        assert_eq!(screen.out.0.len(), 5, "the frame after a suspension");
    }

    static COLOR_SWITCH: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn with_colors_and_without(mut check: impl FnMut(bool)) {
        use crossterm::style::Colored;

        let _alone = COLOR_SWITCH
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let found = Colored::ansi_color_disabled_memoized();
        for off in [false, true] {
            Colored::set_ansi_color_disabled(off);
            check(off);
        }
        Colored::set_ansi_color_disabled(found);
    }

    #[test]
    fn the_unchanged_frame_is_what_crossterm_writes_for_it() {
        use crossterm::Command;
        use crossterm::style::{Attribute, Color, SetAttribute, SetUnderlineColor};
        use crossterm::style::{SetBackgroundColor, SetForegroundColor};

        with_colors_and_without(|off| {
            let mut written = String::new();
            SetForegroundColor(Color::Reset)
                .write_ansi(&mut written)
                .unwrap();
            SetBackgroundColor(Color::Reset)
                .write_ansi(&mut written)
                .unwrap();
            SetUnderlineColor(Color::Reset)
                .write_ansi(&mut written)
                .unwrap();
            SetAttribute(Attribute::Reset)
                .write_ansi(&mut written)
                .unwrap();
            Hide.write_ansi(&mut written).unwrap();
            let unchanged = if off {
                UNCHANGED_FRAME_NO_COLOR
            } else {
                UNCHANGED_FRAME
            };
            assert_eq!(written.as_bytes(), unchanged, "colors off: {off}");
        });

        let mut hide = String::new();
        Hide.write_ansi(&mut hide).unwrap();
        assert_eq!(hide.as_bytes(), HIDE_CURSOR);
        let mut show = String::new();
        Show.write_ansi(&mut show).unwrap();
        assert_eq!(show.as_bytes(), SHOW_CURSOR);
    }

    #[test]
    fn the_renderer_writes_nothing_for_a_frame_it_already_drew() {
        with_colors_and_without(the_same_frame_again_is_no_write);
    }

    fn the_same_frame_again_is_no_write(off: bool) {
        #[derive(Clone, Default)]
        struct Kept(Arc<std::sync::Mutex<Vec<String>>>);

        impl Write for Kept {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                let text = String::from_utf8_lossy(bytes).into_owned();
                self.0.lock().unwrap().push(text);
                Ok(bytes.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let out = Kept::default();
        let writes = || out.0.lock().unwrap().len();
        let made = Terminal::with_options(
            CrosstermBackend::new(Screen::new(out.clone())),
            TerminalOptions {
                viewport: Viewport::Fixed(Rect::new(0, 0, 20, 3)),
            },
        );
        let Ok(mut terminal) = made else { return };
        let mut draw = || {
            terminal
                .draw(|frame| frame.render_widget("hello", frame.area()))
                .is_ok()
        };
        if !draw() || writes() == 0 {
            return;
        }
        assert_eq!(writes(), 1, "the first frame, in one write");
        assert!(draw() && draw(), "the same frame twice more");
        let all = out.0.lock().unwrap().clone();
        assert_eq!(
            all.len(),
            1,
            "and no write for either, colors off {off}: {all:?}"
        );
    }

    #[test]
    fn the_browser_gets_the_public_page() {
        assert_eq!(page_of("someone"), "https://www.instagram.com/someone/");
        assert_eq!(page_of("a b"), "https://www.instagram.com/a%20b/");
        for name in ["someone", "a b", "søren", "x\x1b]8;;http://evil.test"] {
            let user = snob_core::model::User {
                pk: 1.into(),
                username: name.to_string(),
                full_name: None,
                is_private: None,
                is_verified: None,
                pfp_url: None,
                pfp_anonymous: None,
                you_follow: None,
                you_requested: None,
            };
            assert_eq!(page_of(name), user.profile_url(), "{name:?}");
        }
    }

    #[test]
    fn the_offset_keeps_the_margin_and_never_overshoots() {
        let (total, viewport, pad) = (50usize, 10usize, 2usize);
        let mut offset = 0usize;
        for selected in 0..total {
            offset = scrolled_offset(offset, selected, total, viewport, pad);
            assert!(offset <= total - viewport, "offset {offset} past the end");
            assert!(
                selected >= offset && selected < offset + viewport,
                "selection {selected} fell out of [{offset}, {})",
                offset + viewport
            );
            if selected >= pad && selected < total - pad {
                assert!(
                    selected >= offset + pad && selected <= offset + viewport - 1 - pad,
                    "margin lost at {selected} with offset {offset}"
                );
            }
        }
    }

    #[test]
    fn paint_keeps_a_style_only_where_the_views_may_style() {
        let accent = accent_bold();
        assert_eq!(paint(true, accent), accent);
        assert_eq!(paint(false, accent), Style::new());
        assert_eq!(paint(false, DIM), Style::new());
        for role in [Role::Accent, Role::Ok, Role::Warn, Role::Error, Role::Info] {
            assert_eq!(paint(false, role.style()), Style::new(), "{role:?}");
        }
    }

    #[test]
    fn a_receipt_a_failure_and_a_note_are_three_colors() {
        let color = |text: &str| outcome_line(text.to_string(), true).spans[0].style;
        assert_eq!(color("Saved ./someone-1.jpg"), Role::Ok.style());
        assert_eq!(color("Opened ./someone-1.jpg"), Role::Ok.style());
        assert_eq!(color("Could not save it: disk full"), Role::Error.style());
        assert_eq!(color("Nothing walked"), Role::Warn.style());
        assert_eq!(color("Saved"), Role::Warn.style(), "a word, not a receipt");
        assert!(
            outcome_line("Saved ./x.jpg".to_string(), false)
                .spans
                .iter()
                .all(|span| span.style == Style::new())
        );
    }

    #[test]
    fn a_title_says_what_it_is_about_in_the_accent() {
        let line = title_line("Stories · @someone · 3 up");
        assert_eq!(line.to_string(), " Stories · @someone · 3 up ");
        assert_eq!(line.spans[0].content, " Stories");
        assert_eq!(line.spans[0].style, accent_bold());
        assert_eq!(line.spans[1].style, BOLD);

        let line = title_line("followers of @someone — 120 accounts");
        assert_eq!(line.spans[0].content, " followers of @someone");

        let line = title_line("People");
        assert_eq!(line.to_string(), " People ");
        assert_eq!(line.spans[0].style, accent_bold());
    }

    #[test]
    fn the_notes_say_what_happened_and_only_a_save_leaves_a_receipt() {
        let path = || Ok(PathBuf::from("./someone-1.jpg"));
        let failed = || Err(anyhow::anyhow!("the viewer would not start"));
        assert_eq!(opened_note(path()), "Opened ./someone-1.jpg");
        assert_eq!(
            opened_note(failed()),
            "Could not open it: the viewer would not start"
        );

        let mut receipts = Vec::new();
        assert_eq!(saved_note(path(), &mut receipts), "Saved ./someone-1.jpg");
        assert_eq!(receipts, ["Saved ./someone-1.jpg"]);
        assert_eq!(
            saved_note(failed(), &mut receipts),
            "Could not save it: the viewer would not start"
        );
        assert_eq!(receipts.len(), 1, "a failure leaves no receipt");

        let layered = Err(anyhow::anyhow!("disk full").context("could not write x"));
        assert_eq!(opened_note(layered), "Could not open it: could not write x");
    }

    #[test]
    fn a_tiny_viewport_still_follows_the_selection() {
        let mut offset = 0usize;
        for selected in 0..10 {
            offset = scrolled_offset(offset, selected, 10, 3, 2);
            assert!(selected >= offset && selected < offset + 3);
        }
    }

    fn top_row(block: Block<'_>, width: u16) -> String {
        let mut terminal =
            Terminal::new(ratatui::backend::TestBackend::new(width, 3)).expect("a test terminal");
        terminal
            .draw(|frame| frame.render_widget(block, frame.area()))
            .expect("a frame");
        row_text(&terminal, 0)
    }

    #[test]
    fn the_account_takes_the_corner_after_the_position() {
        let block = top_right(
            view_block("People".to_string(), false, Padding::ZERO),
            Some(position_line(2, 40, false)),
            viewer_line(&me(), false),
        );
        let row = top_row(block, 40);
        assert!(row.ends_with(" 3/40 ─ as @me ╮"), "got {row:?}");
        assert!(row.starts_with("╭ People "), "got {row:?}");
    }

    #[test]
    fn the_account_alone_takes_the_corner() {
        let nameless = Viewer {
            pk: 7.into(),
            username: None,
        };
        let block = top_right(
            view_block("People".to_string(), false, Padding::ZERO),
            None,
            viewer_line(&nameless, false),
        );
        let row = top_row(block, 40);
        assert!(row.ends_with("─ as account 7 ╮"), "got {row:?}");
    }

    #[test]
    fn a_narrow_row_keeps_the_account() {
        let block = top_right(
            Block::bordered(),
            Some(position_line(2, 40, false)),
            viewer_line(&me(), false),
        );
        let row = top_row(block, 12);
        assert!(row.ends_with(" as @me ┐"), "got {row:?}");
    }

    #[test]
    fn a_text_wraps_at_the_blanks_and_keeps_its_own_line_breaks() {
        assert_eq!(
            wrapped("one two three four", 9),
            ["one two", "three", "four"]
        );
        assert_eq!(
            wrapped("first\n\nsecond line", 20),
            ["first", "", "second line"]
        );
        assert_eq!(wrapped("  spaced   out  ", 20), ["spaced out"]); // layout-allow: the blanks are what is being collapsed
        assert!(wrapped("", 20).is_empty());
        for line in wrapped("a bio of some words and a few more of them", 7) {
            assert!(measure_text_width(&line) <= 7, "{line:?}");
        }
    }

    #[test]
    fn a_word_wider_than_the_line_is_cut_at_the_edge() {
        assert_eq!(
            wrapped("see example.com/a/long/path now", 10),
            ["see", "example.co", "m/a/long/p", "ath now"]
        );
        assert_eq!(
            wrapped("日本語のテキスト", 5),
            ["日本", "語の", "テキ", "スト"]
        );
        assert_eq!(wrapped("ab", 0), ["a", "b"]);
    }

    #[test]
    fn the_modal_lands_on_the_optical_center() {
        let area = Rect::new(0, 0, 100, 30);
        let modal = modal_area(area, 46, 7);
        assert_eq!(modal.width, 46);
        assert_eq!(modal.height, 7);
        assert_eq!(modal.x, 27, "centered: (100 - 46) / 2");
        assert!(
            modal.y + modal.height / 2 < 15,
            "the middle of the modal is above the middle of the screen, got y {}",
            modal.y
        );
    }
}
