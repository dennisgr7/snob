use anyhow::Result;
use console::measure_text_width;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Position};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, TableState};
use snob_core::filters::Filter;
use snob_core::model::User;
use snob_core::outcome::Outcome;
use snob_core::sets::ScanSet;
use snob_engine::actions::profile::{self as profile_read, MutualPolicy, Reads};
use snob_engine::foundations::exit::ExitError;
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::app::{Acting, Viewer};

use crate::report;
use crate::ui::accounts::{self, Browsed, Picked};
use crate::ui::browser::busy::Busy;
use crate::ui::browser::input::Action;
use crate::ui::browser::input::{self, Raw, action_of, page};
use crate::ui::browser::scratch::Scratch;
use crate::ui::help;
use crate::ui::profile::{self, Answer, answer, question_modal};
use crate::ui::tui::{self, Tui};

pub struct Shelf<'a> {
    pub title: String,
    pub sets: Vec<Set<'a>>,
    pub viewer: Viewer,
}

pub struct Set<'a> {
    pub label: String,
    pub people: &'a [User],
}

impl<'a> Shelf<'a> {
    pub fn tray(title: String, sets: &'a [(&str, Vec<User>)], viewer: Viewer) -> Self {
        Self {
            title,
            sets: sets
                .iter()
                .map(|(label, people)| Set {
                    label: (*label).to_string(),
                    people,
                })
                .collect(),
            viewer,
        }
    }

    pub fn flat(title: String, people: &'a [User], viewer: Viewer) -> Self {
        Self {
            title,
            sets: vec![Set {
                label: String::new(),
                people,
            }],
            viewer,
        }
    }
}

pub fn scan_sets(
    followers: &[User],
    following: &[User],
    filter: &Filter,
) -> [(&'static str, Vec<User>); 5] {
    [
        ScanSet::Unfollowers,
        ScanSet::Fans,
        ScanSet::Friends,
        ScanSet::Followers,
        ScanSet::Following,
    ]
    .map(|set| {
        (
            set.as_str(),
            snob_engine::actions::lists::cross::set(followers, following, set, None, filter),
        )
    })
}

pub struct Rewalk<'a> {
    pub secrets: &'a SecretStore,
    pub paths: &'a AppPaths,
    pub what: String,
    pub requests: u32,
}

impl Rewalk<'_> {
    fn question(&self, to: &Viewer) -> String {
        format!(
            "Walk {} as {}? (about {})",
            self.what,
            to.label(),
            report::count(self.requests, "request")
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Tray,
    Inside(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Moving,
    Filtering,
}

struct State {
    level: Level,
    mode: Mode,
    query: String,
    shown: Vec<usize>,
    prepared: Vec<Prepared>,
    selected: usize,
    tray_selected: usize,
}

pub fn check_drawable() -> Result<()> {
    if crate::ui::no_input() {
        return Err(no_view_asked_for(
            "--no-interactive prints the result instead",
        ));
    }
    if crate::ui::can_show_a_menu() {
        return Ok(());
    }
    Err(
        ExitError::new(Outcome::Error, "--interactive needs a terminal to draw on")
            .with_hint("--no-interactive prints the result instead")
            .into(),
    )
}

pub fn no_view_asked_for(hint: &str) -> anyhow::Error {
    ExitError::new(
        Outcome::Error,
        format!(
            "--interactive opens a view, and {} asks for none",
            crate::ui::NO_INPUT_SOURCES
        ),
    )
    .with_hint(hint)
    .into()
}

pub async fn browse(
    app: &mut Acting,
    shelf: &Shelf<'_>,
    rewalk: &Rewalk<'_>,
    note: String,
) -> Result<Browsed> {
    let scratch = Scratch::open(rewalk.paths)?;

    let mut tui =
        tui::claim_fullscreen("--no-interactive prints the listing; --format and -o shape it")?;

    let mut receipts: Vec<String> = Vec::new();
    let outcome = run(
        &mut tui,
        app,
        shelf,
        Some(rewalk),
        &scratch,
        &mut receipts,
        note,
    )
    .await;
    drop(tui);
    tui::print_receipts(&receipts);
    outcome.map(|(code, switch_to)| Browsed::of(code, switch_to))
}

pub(crate) async fn browse_in(
    tui: &mut Tui,
    app: &mut Acting,
    shelf: &Shelf<'_>,
    scratch: &Scratch,
    receipts: &mut Vec<String>,
) -> Result<Outcome> {
    Ok(run(tui, app, shelf, None, scratch, receipts, String::new())
        .await?
        .0)
}

async fn run(
    tui: &mut Tui,
    app: &mut Acting,
    shelf: &Shelf<'_>,
    rewalk: Option<&Rewalk<'_>>,
    scratch: &Scratch,
    receipts: &mut Vec<String>,
    mut note: String,
) -> Result<(Outcome, Option<Viewer>)> {
    let colors = tui::colors_enabled();
    let flat = shelf.sets.len() == 1;
    let mut state = State {
        level: if flat { Level::Inside(0) } else { Level::Tray },
        mode: Mode::Moving,
        query: String::new(),
        shown: Vec::new(),
        prepared: Vec::new(),
        selected: 0,
        tray_selected: 0,
    };
    if flat {
        refilter(shelf, &mut state);
    }

    let mut list = TableState::default();
    let mut page_rows = 1usize;
    let mut redraw = true;
    let mut asking: Option<Viewer> = None;

    loop {
        if redraw {
            let rows_here = rows_in(shelf, &state);
            state.selected = state.selected.min(rows_here.saturating_sub(1));
            list.select(Some(state.selected));
            tui.terminal.draw(|frame| {
                draw(
                    frame,
                    shelf,
                    &state,
                    &note,
                    rewalk.is_some(),
                    colors,
                    &mut list,
                    &mut page_rows,
                );
                if let (Some(to), Some(rewalk)) = (&asking, rewalk) {
                    question_modal(frame, &rewalk.question(to), colors);
                }
            })?;
        }

        let event = input::read(input::tick()).map_err(input::unreadable)?;
        if !matches!(event, Raw::Tick | Raw::Resized) {
            note.clear();
        }
        redraw = !matches!(event, Raw::Tick);

        if let Some(to) = asking.take() {
            match asked(to, &shelf.viewer, event) {
                Asked::Wait(to) => asking = Some(to),
                Asked::Walk(to) => return Ok((Outcome::Ok, Some(to))),
                Asked::Declined(text) => note = text,
                Asked::Leave(code) => return Ok((code, None)),
            }
            continue;
        }

        let level_before = state.level;
        let step = match state.mode {
            Mode::Moving => moving(shelf, &mut state, flat, page_rows, event),
            Mode::Filtering => filtering(shelf, &mut state, event),
        };
        if state.level != level_before {
            list = TableState::default();
        }
        match step {
            Step::Go => {}
            Step::Redraw => tui.terminal.clear()?,
            Step::Leave(code) => return Ok((code, None)),
            Step::Profile(person) => {
                let reading = format!("Reading @{}...", person.safe_username());
                let busy = Busy::begin(tui, reading, |frame| {
                    draw(
                        frame,
                        shelf,
                        &state,
                        &note,
                        rewalk.is_some(),
                        colors,
                        &mut list,
                        &mut page_rows,
                    );
                })?;
                let (read, stopped) = busy
                    .run(tui, app.cancel(), read_profile(app, &person))
                    .await;
                if let Some(code) = stopped.leave() {
                    return Ok((code, None));
                }
                match read {
                    Ok(profile) => {
                        let peeked =
                            Box::pin(profile::peek(tui, app, &profile, scratch, receipts)).await?;
                        if let Some(code) = peeked {
                            return Ok((code, None));
                        }
                        tui.terminal.clear()?;
                    }
                    Err(e) => note = could_not_read(&person, &e),
                }
            }
            Step::Accounts => {
                let Some(rewalk) = rewalk else {
                    note = "Accounts change from the profile card".to_string();
                    continue;
                };
                let under = |frame: &mut Frame<'_>| {
                    draw(
                        frame,
                        shelf,
                        &state,
                        &note,
                        true,
                        colors,
                        &mut list,
                        &mut page_rows,
                    );
                };
                let picked =
                    accounts::pick(tui, rewalk.secrets, rewalk.paths, &shelf.viewer, under).await?;
                match picked {
                    Picked::Stay => {}
                    Picked::Switch(to) => asking = Some(to),
                    Picked::Leave(code) => return Ok((code, None)),
                }
            }
            Step::Web(address) => note = tui::web_note(&address, receipts),
            Step::Help => {
                let keys = keys_of(&state, flat, rewalk.is_some());
                help::show(tui, &capitalized(&shelf.title), &keys, |frame| {
                    draw(
                        frame,
                        shelf,
                        &state,
                        &note,
                        rewalk.is_some(),
                        colors,
                        &mut list,
                        &mut page_rows,
                    );
                })?;
            }
        }
    }
}

enum Step {
    Go,
    Profile(User),
    Redraw,
    Leave(Outcome),
    Accounts,
    Web(String),
    Help,
}

#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Wait(Viewer),
    Walk(Viewer),
    Declined(String),
    Leave(Outcome),
}

fn asked(to: Viewer, from: &Viewer, event: Raw) -> Asked {
    let Raw::Key(key) = event else {
        return Asked::Wait(to);
    };
    match answer(key) {
        Answer::Yes => Asked::Walk(to),
        Answer::No => Asked::Declined(format!("Nothing walked; still as {}", from.label())),
        Answer::Interrupt => Asked::Leave(Outcome::Interrupted),
        Answer::Ignored => Asked::Wait(to),
    }
}

fn rows_in(shelf: &Shelf<'_>, state: &State) -> usize {
    match state.level {
        Level::Tray => shelf.sets.len(),
        Level::Inside(_) => state.shown.len(),
    }
}

fn refilter(shelf: &Shelf<'_>, state: &mut State) {
    let Level::Inside(index) = state.level else {
        return;
    };
    let needle = state.query.to_lowercase();
    state.shown = shelf.sets[index]
        .people
        .iter()
        .enumerate()
        .filter(|(_, person)| {
            needle.is_empty()
                || person.username.to_lowercase().contains(&needle)
                || person
                    .full_name
                    .as_deref()
                    .is_some_and(|name| name.to_lowercase().contains(&needle))
        })
        .map(|(i, _)| i)
        .collect();
    state.prepared = state
        .shown
        .iter()
        .map(|&i| prepare(&shelf.sets[index].people[i]))
        .collect();
    state.selected = 0;
}

struct Prepared {
    username: String,
    full_name: String,
    user_width: usize,
    name_width: usize,
    badges: Option<String>,
}

fn prepare(person: &User) -> Prepared {
    let username = format!("@{}", person.safe_username());
    let full_name = person.safe_full_name().unwrap_or_default();
    Prepared {
        user_width: measure_text_width(&username),
        name_width: measure_text_width(&full_name),
        badges: badges_of(person),
        username,
        full_name,
    }
}

fn moving(shelf: &Shelf<'_>, state: &mut State, flat: bool, page_rows: usize, event: Raw) -> Step {
    let key = match event {
        Raw::Tick | Raw::Resized | Raw::Paste(_) => return Step::Go,
        Raw::Key(key) => key,
    };

    let plain = !key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);

    if let Level::Inside(_) = state.level {
        if key.code == KeyCode::Char('/') && plain {
            state.mode = Mode::Filtering;
            state.query.clear();
            refilter(shelf, state);
            return Step::Go;
        }
        if key.code == KeyCode::Esc && !state.query.is_empty() {
            state.query.clear();
            refilter(shelf, state);
            return Step::Go;
        }
    }

    let action = match action_of(key) {
        Action::Quit if key.code == KeyCode::Esc && !flat && state.level != Level::Tray => {
            Action::Back
        }
        action => action,
    };
    let rows = rows_in(shelf, state);
    match action {
        Action::Up => state.selected = state.selected.saturating_sub(1),
        Action::Down => state.selected = (state.selected + 1).min(rows.saturating_sub(1)),
        Action::PageUp => state.selected = state.selected.saturating_sub(page(page_rows)),
        Action::PageDown => {
            state.selected = (state.selected + page(page_rows)).min(rows.saturating_sub(1));
        }
        Action::First => state.selected = 0,
        Action::Last => state.selected = rows.saturating_sub(1),
        Action::Open => return open(shelf, state),
        Action::Back => {
            if matches!(state.level, Level::Inside(_)) && !flat {
                state.level = Level::Tray;
                state.selected = state.tray_selected;
                state.query.clear();
                state.shown = Vec::new();
            }
        }
        Action::Redraw => return Step::Redraw,
        Action::Quit => return Step::Leave(Outcome::Ok),
        Action::Interrupt => return Step::Leave(Outcome::Interrupted),
        Action::Accounts => return Step::Accounts,
        Action::Web => {
            if let Some(person) = selected_person(shelf, state) {
                return Step::Web(person.profile_url());
            }
        }
        Action::Help => return Step::Help,
        Action::Download | Action::Preview | Action::None => {}
    }
    Step::Go
}

fn selected_person<'a>(shelf: &'a Shelf<'_>, state: &State) -> Option<&'a User> {
    let Level::Inside(index) = state.level else {
        return None;
    };
    let person = *state.shown.get(state.selected)?;
    shelf.sets.get(index)?.people.get(person)
}

fn keys_of(state: &State, flat: bool, switches: bool) -> Vec<help::Key> {
    let mut keys = vec![help::MOVE, help::PAGE, help::ENDS];
    match state.level {
        Level::Tray => keys.push(help::key("enter → l", "open the list", KeyCode::Enter)),
        Level::Inside(_) => {
            keys.push(help::key("enter → l", "read the profile", KeyCode::Enter));
            keys.push(FILTER_KEY);
            keys.push(help::WEB);
            if !flat {
                keys.push(help::BACK);
            }
        }
    }
    if switches {
        keys.push(help::ACCOUNT);
    }
    keys.extend([help::REDRAW, help::QUIT, help::STOP]);
    keys
}

const FILTER_KEY: help::Key = help::key("/", "filter by name", KeyCode::Char('/'));

fn open(shelf: &Shelf<'_>, state: &mut State) -> Step {
    match state.level {
        Level::Tray => {
            state.tray_selected = state.selected;
            state.level = Level::Inside(state.selected);
            state.query.clear();
            refilter(shelf, state);
            state.selected = 0;
            Step::Go
        }
        Level::Inside(index) => {
            let Some(&person) = state.shown.get(state.selected) else {
                return Step::Go;
            };
            Step::Profile(shelf.sets[index].people[person].clone())
        }
    }
}

pub async fn read_profile(app: &Acting, person: &User) -> Result<profile_read::Profile> {
    profile_read::read(
        app,
        &person.username,
        Reads::all(MutualPolicy::Defer),
        Some(person.pk),
    )
    .await
}

fn could_not_read(person: &User, error: &anyhow::Error) -> String {
    let why = error.to_string();
    let why = why.lines().next().unwrap_or_default();
    format!("Could not open @{}: {why}", person.safe_username())
}

fn drop_last_word(query: &mut String) {
    let kept = query.trim_end();
    let cut = kept
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(at, blank)| at + blank.len_utf8());
    query.truncate(cut);
}

fn filtering(shelf: &Shelf<'_>, state: &mut State, event: Raw) -> Step {
    match event {
        Raw::Tick | Raw::Resized => Step::Go,
        Raw::Paste(text) => {
            state.query.extend(text.chars().filter(|c| !c.is_control()));
            refilter(shelf, state);
            Step::Go
        }
        Raw::Key(key) => filtering_key(shelf, state, key),
    }
}

fn filtering_key(shelf: &Shelf<'_>, state: &mut State, key: KeyEvent) -> Step {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl && key.code == KeyCode::Char('c') {
        return Step::Leave(Outcome::Interrupted);
    }
    if ctrl && key.code == KeyCode::Char('l') {
        return Step::Redraw;
    }
    if ctrl {
        match key.code {
            KeyCode::Char('u') => state.query.clear(),
            KeyCode::Char('w') => drop_last_word(&mut state.query),
            _ => return Step::Go,
        }
        refilter(shelf, state);
        return Step::Go;
    }
    let rows = rows_in(shelf, state);
    match key.code {
        KeyCode::Esc => {
            state.mode = Mode::Moving;
            state.query.clear();
            refilter(shelf, state);
        }
        KeyCode::Enter => {
            state.mode = Mode::Moving;
            return open(shelf, state);
        }
        KeyCode::Backspace => {
            if state.query.pop().is_some() {
                refilter(shelf, state);
            } else {
                state.mode = Mode::Moving;
            }
        }
        KeyCode::Up => state.selected = state.selected.saturating_sub(1),
        KeyCode::Down => state.selected = (state.selected + 1).min(rows.saturating_sub(1)),
        KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
            state.query.push(c);
            refilter(shelf, state);
        }
        _ => {}
    }
    Step::Go
}

#[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
fn draw(
    frame: &mut Frame<'_>,
    shelf: &Shelf<'_>,
    state: &State,
    note: &str,
    switches: bool,
    colors: bool,
    list: &mut TableState,
    page_rows: &mut usize,
) {
    let area = frame.area();
    let total = rows_in(shelf, state);

    let mut block = tui::view_block(title_of(shelf, state), colors, tui::list_padding(area));
    let inner = block.inner(area);
    let viewport = (inner.height as usize).max(1);
    *page_rows = viewport;
    let fits = total <= viewport;
    block = tui::top_right(
        block,
        (!fits).then(|| tui::position_line(state.selected, total, colors)),
        tui::viewer_line(&shelf.viewer, colors),
    );
    block = block.title_bottom(footer_line(shelf, state, note, switches, colors));
    frame.render_widget(block, area);

    *list.offset_mut() = tui::scrolled_offset(list.offset(), state.selected, total, viewport, 2);
    match state.level {
        Level::Tray => {
            let label_w = shelf
                .sets
                .iter()
                .map(|set| measure_text_width(&set.label))
                .max()
                .unwrap_or(1) as u16;
            frame.render_stateful_widget(
                tui::list_table(
                    shelf.sets.iter().map(|set| {
                        Row::new(vec![
                            Cell::from(set.label.clone()),
                            Cell::from(Line::from(set.people.len().to_string()).right_aligned()),
                        ])
                        .bottom_margin(1)
                    }),
                    [Constraint::Length(label_w), Constraint::Length(9)],
                ),
                inner,
                list,
            );
        }
        Level::Inside(_) if state.shown.is_empty() => {
            let text = if state.query.is_empty() {
                "(nobody)"
            } else {
                "(nobody matches)"
            };
            frame.render_widget(
                Paragraph::new(tui::styled_line(text, tui::DIM, colors)),
                inner,
            );
        }
        Level::Inside(_) => {
            frame.render_stateful_widget(
                tui::list_table(
                    state
                        .prepared
                        .iter()
                        .enumerate()
                        .map(|(row, person)| person_row(person, row == state.selected, colors)),
                    columns(&state.prepared, inner.width),
                ),
                inner,
                list,
            );
        }
    }
    if !fits {
        tui::scrollbar(frame, area, total, state.selected, viewport as u16);
    }

    if state.mode == Mode::Filtering {
        let x = area.x
            + 1
            + measure_text_width(FILTER_PREFIX) as u16
            + measure_text_width(&state.query) as u16;
        let y = area.bottom().saturating_sub(1);
        if x < area.right().saturating_sub(1) {
            frame.set_cursor_position(Position { x, y });
        }
    }
}

fn title_of(shelf: &Shelf<'_>, state: &State) -> String {
    let heading = capitalized(&shelf.title);
    match state.level {
        Level::Tray => heading,
        Level::Inside(index) => {
            let set = &shelf.sets[index];
            let title = if shelf.sets.len() == 1 {
                heading
            } else {
                format!("{heading} · {}", set.label)
            };
            if state.query.is_empty() {
                format!("{title} · {}", report::count(set.people.len(), "account"))
            } else {
                format!(
                    "{title} · {} of {} match \"{}\"",
                    state.shown.len(),
                    set.people.len(),
                    state.query
                )
            }
        }
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

const FILTER_PREFIX: &str = " / ";

fn footer_line(
    shelf: &Shelf<'_>,
    state: &State,
    note: &str,
    switches: bool,
    colors: bool,
) -> Line<'static> {
    if !note.is_empty() {
        return tui::outcome_line(note.to_string(), colors);
    }
    if state.mode == Mode::Filtering {
        let hint = "  enter open · esc clear ";
        return Line::from(vec![
            Span::raw(FILTER_PREFIX),
            Span::raw(state.query.clone()),
            Span::styled(hint, tui::paint(colors, tui::DIM)),
        ]);
    }

    let mut hint = String::from(match state.level {
        Level::Tray => "↑↓ move · enter open",
        Level::Inside(_) if shelf.sets.len() > 1 => {
            "↑↓ move · enter open profile · / filter · ← back"
        }
        Level::Inside(_) => "↑↓ move · enter open profile · / filter",
    });
    if !state.query.is_empty() {
        hint.push_str(" · esc clear filter");
    }
    if switches {
        hint.push_str(" · a account");
    }
    hint.push_str(" · ? keys · q quit");
    tui::hint_line(hint, colors)
}

fn columns(prepared: &[Prepared], width: u16) -> Vec<Constraint> {
    let user_w = prepared
        .iter()
        .map(|p| p.user_width)
        .max()
        .unwrap_or(1)
        .clamp(12, 26) as u16;
    let name_w = prepared
        .iter()
        .map(|p| p.name_width)
        .max()
        .unwrap_or(0)
        .min(32) as u16;
    let badge_w = prepared
        .iter()
        .filter_map(|p| p.badges.as_deref())
        .map(str::len)
        .max()
        .unwrap_or(0) as u16;

    let gutter = 2 + 2;
    let mut out = vec![Constraint::Length(user_w)];
    if badge_w > 0 && width >= gutter + user_w + 2 + name_w + 2 + badge_w {
        out.push(Constraint::Length(name_w.max(1)));
        out.push(Constraint::Length(badge_w));
    } else if width >= gutter + user_w + 2 + 12 {
        out.push(Constraint::Length(width - gutter - user_w - 2));
    }
    out
}

fn person_row(person: &Prepared, selected: bool, colors: bool) -> Row<'static> {
    let mut cells = vec![
        Cell::from(person.username.clone()),
        Cell::from(person.full_name.clone()),
    ];
    if let Some(badges) = &person.badges {
        cells.push(if colors && !selected {
            Cell::from(badges.clone()).style(tui::DIM)
        } else {
            Cell::from(badges.clone())
        });
    }
    Row::new(cells)
}

fn badges_of(person: &User) -> Option<String> {
    let words: Vec<&str> = [
        (person.is_verified == Some(true)).then_some("verified"),
        (person.is_private == Some(true)).then_some("private"),
        Some(crate::output::table::standing(person)).filter(|word| !word.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!words.is_empty()).then(|| words.join(", "))
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use snob_core::Pk;

    use super::*;

    #[test]
    fn a_scan_tray_holds_the_five_lists_crossed_the_right_way_round() {
        use snob_core::filters::Attribute;
        let famous = |pk, name| User {
            is_verified: Some(true),
            ..person(pk, name, None)
        };
        let followers = vec![
            person(1, "friend", None),
            famous(2, "famous_friend"),
            person(5, "fan", None),
            famous(6, "famous_fan"),
        ];
        let following = vec![
            person(1, "friend", None),
            famous(2, "famous_friend"),
            person(3, "snob", None),
            famous(4, "famous_snob"),
        ];
        let pks = |people: &[User]| people.iter().map(|u| u.pk.get()).collect::<Vec<_>>();

        let all = scan_sets(&followers, &following, &Filter::default());
        let labels: Vec<&str> = all.iter().map(|(label, _)| *label).collect();
        assert_eq!(
            labels,
            ["unfollowers", "fans", "friends", "followers", "following"]
        );
        assert_eq!(
            pks(&all[0].1),
            [3, 4],
            "unfollowers: followed, not following back"
        );
        assert_eq!(pks(&all[1].1), [5, 6], "fans: following you, not followed");
        assert_eq!(pks(&all[2].1), [1, 2]);
        assert_eq!(pks(&all[3].1), [1, 2, 5, 6]);
        assert_eq!(pks(&all[4].1), [1, 2, 3, 4]);

        let hide_verified = Filter {
            hide: vec![Attribute::Verified],
            ..Default::default()
        };
        let cut = scan_sets(&followers, &following, &hide_verified);
        let sizes: Vec<usize> = cut.iter().map(|(_, people)| people.len()).collect();
        assert_eq!(sizes, [1, 1, 1, 2, 2]);
        assert_eq!(pks(&cut[0].1), [3]);
    }

    fn person(pk: u64, username: &str, full_name: Option<&str>) -> User {
        User {
            pk: Pk::new(pk),
            username: username.to_string(),
            full_name: full_name.map(str::to_string),
            is_private: None,
            is_verified: None,
            pfp_url: None,
            pfp_anonymous: None,
            you_follow: None,
            you_requested: None,
        }
    }

    fn shelf_of(people: &[User]) -> Shelf<'_> {
        Shelf::flat("unfollowers of @someone".to_string(), people, tui::me())
    }

    fn inside(shelf: &Shelf<'_>) -> State {
        let mut state = State {
            level: Level::Inside(0),
            mode: Mode::Moving,
            query: String::new(),
            shown: Vec::new(),
            prepared: Vec::new(),
            selected: 0,
            tray_selected: 0,
        };
        refilter(shelf, &mut state);
        state
    }

    fn rendered(shelf: &Shelf<'_>, state: &State) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(70, 10)).unwrap();
        let mut list = TableState::default();
        list.select(Some(state.selected));
        let mut page_rows = 0usize;
        terminal
            .draw(|frame| {
                draw(
                    frame,
                    shelf,
                    state,
                    "",
                    true,
                    false,
                    &mut list,
                    &mut page_rows,
                )
            })
            .unwrap();
        terminal
    }

    #[test]
    fn the_query_narrows_by_name_and_by_full_name() {
        let people = [
            person(1, "anna", Some("Anna Banana")),
            person(2, "bob", None),
            person(3, "carol", Some("Anna's Friend")),
        ];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        assert_eq!(state.shown, vec![0, 1, 2]);

        state.query = "ANNA".to_string();
        refilter(&shelf, &mut state);
        assert_eq!(state.shown, vec![0, 2], "case must not matter");

        state.query.clear();
        refilter(&shelf, &mut state);
        assert_eq!(state.shown, vec![0, 1, 2]);
    }

    #[test]
    fn narrowing_resets_the_selection() {
        let people = [person(1, "anna", None), person(2, "bob", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        state.selected = 1;

        state.query = "b".to_string();
        refilter(&shelf, &mut state);
        assert_eq!(state.selected, 0);
        assert_eq!(state.shown, vec![1]);
    }

    #[test]
    fn typing_a_q_into_the_filter_does_not_quit() {
        let people = [person(1, "quentin", None), person(2, "anna", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        state.mode = Mode::Filtering;

        let step = filtering_key(
            &shelf,
            &mut state,
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE),
        );
        assert!(matches!(step, Step::Go));
        assert_eq!(state.query, "q");
        assert_eq!(state.shown, vec![0]);
        assert_eq!(state.mode, Mode::Filtering);
    }

    #[test]
    fn typing_an_a_into_the_filter_does_not_open_the_accounts() {
        let people = [person(1, "anna", None), person(2, "bob", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        state.mode = Mode::Filtering;

        let step = filtering_key(
            &shelf,
            &mut state,
            KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE),
        );
        assert!(matches!(step, Step::Go));
        assert_eq!(state.query, "a");
        assert_eq!(state.shown, vec![0]);
        assert_eq!(state.mode, Mode::Filtering);
    }

    #[test]
    fn a_opens_the_accounts_while_moving() {
        let people = [person(1, "anna", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        let step = moving(
            &shelf,
            &mut state,
            true,
            10,
            Raw::Key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE)),
        );
        assert!(matches!(step, Step::Accounts));
    }

    fn work() -> Viewer {
        Viewer {
            pk: Pk::new(8),
            username: Some("work".to_string()),
        }
    }

    fn key(code: KeyCode) -> Raw {
        Raw::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn the_question_names_the_list_the_account_and_the_cost() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-rewalk-{}", std::process::id()));
        let rewalk = Rewalk {
            secrets: &secrets,
            paths: &paths,
            what: "unfollowers of @someone".to_string(),
            requests: 31,
        };
        assert_eq!(
            rewalk.question(&work()),
            "Walk unfollowers of @someone as @work? (about 31 requests)"
        );
    }

    #[test]
    fn the_answer_walks_as_the_account_picked_or_stays_as_the_one_it_was() {
        let me = tui::me();
        assert_eq!(
            asked(work(), &me, key(KeyCode::Char('n'))),
            Asked::Declined("Nothing walked; still as @me".to_string())
        );
        assert_eq!(
            asked(work(), &me, key(KeyCode::Esc)),
            Asked::Declined("Nothing walked; still as @me".to_string())
        );
        assert_eq!(
            asked(work(), &me, key(KeyCode::Char('y'))),
            Asked::Walk(work())
        );
        for other in [KeyCode::Char('q'), KeyCode::Char('a'), KeyCode::Enter] {
            assert_eq!(asked(work(), &me, key(other)), Asked::Wait(work()));
        }
        assert_eq!(asked(work(), &me, Raw::Tick), Asked::Wait(work()));
        assert_eq!(
            asked(
                work(),
                &me,
                Raw::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))
            ),
            Asked::Leave(Outcome::Interrupted)
        );
    }

    #[test]
    fn enter_on_a_narrowed_list_opens_the_first_match() {
        let people = [person(1, "anna", None), person(2, "bob", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        state.mode = Mode::Filtering;
        state.query = "b".to_string();
        refilter(&shelf, &mut state);

        let step = filtering_key(
            &shelf,
            &mut state,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        assert!(
            matches!(&step, Step::Profile(person) if person.username == "bob"),
            "one Enter, not two"
        );
        assert_eq!(state.mode, Mode::Moving);
        assert_eq!(state.shown, vec![1], "Enter keeps what was narrowed");
        assert_eq!(state.query, "b");

        state.mode = Mode::Filtering;
        state.query = "zzz".to_string();
        refilter(&shelf, &mut state);
        let step = filtering_key(
            &shelf,
            &mut state,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
        assert!(matches!(step, Step::Go));
        assert_eq!(state.mode, Mode::Moving);
        state.query = "b".to_string();
        refilter(&shelf, &mut state);

        state.mode = Mode::Filtering;
        filtering_key(
            &shelf,
            &mut state,
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        );
        assert_eq!(state.mode, Mode::Moving);
        assert_eq!(state.shown, vec![0, 1], "Esc gives the whole list back");
    }

    #[test]
    fn control_u_empties_the_query_and_control_w_drops_a_word() {
        let people = [
            person(1, "anna", Some("Anna Maria Lopez")),
            person(2, "bob", None),
        ];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        state.mode = Mode::Filtering;
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);

        state.query = "anna maria ".to_string();
        refilter(&shelf, &mut state);
        filtering_key(&shelf, &mut state, ctrl('w'));
        assert_eq!(state.query, "anna ", "the word and the blank after it");
        filtering_key(&shelf, &mut state, ctrl('w'));
        assert_eq!(state.query, "");
        assert_eq!(state.shown, vec![0, 1], "the list follows the query");
        filtering_key(&shelf, &mut state, ctrl('w'));
        assert_eq!(state.query, "", "nothing left to take");

        state.query = "bob".to_string();
        refilter(&shelf, &mut state);
        assert_eq!(state.shown, vec![1]);
        filtering_key(&shelf, &mut state, ctrl('u'));
        assert_eq!(state.query, "");
        assert_eq!(state.shown, vec![0, 1]);
        assert_eq!(state.mode, Mode::Filtering);

        filtering_key(&shelf, &mut state, ctrl('a'));
        assert_eq!(state.query, "", "a letter with Ctrl is not typed");
    }

    #[test]
    fn w_opens_the_page_of_the_account_under_the_selection() {
        let people = [person(1, "anna", None), person(2, "a b", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        state.selected = 1;
        let step = moving(&shelf, &mut state, true, 10, key(KeyCode::Char('w')));
        assert!(
            matches!(&step, Step::Web(address) if address == "https://www.instagram.com/a%20b/")
        );

        state.level = Level::Tray;
        let step = moving(&shelf, &mut state, false, 10, key(KeyCode::Char('w')));
        assert!(matches!(step, Step::Go));
    }

    #[test]
    fn every_key_the_help_names_does_something() {
        let people = [person(1, "anna", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        let step = moving(&shelf, &mut state, true, 10, key(KeyCode::Char('?')));
        assert!(matches!(step, Step::Help));

        for (flat, switches) in [(true, true), (false, false)] {
            for level in [Level::Tray, Level::Inside(0)] {
                state.level = level;
                for named in keys_of(&state, flat, switches) {
                    let bound = action_of(named.press) != Action::None;
                    let filters = named.press.code == KeyCode::Char('/');
                    assert!(bound || filters, "{}", named.keys);
                }
            }
        }
        state.level = Level::Inside(0);
        let names = |flat, switches| -> Vec<&str> {
            keys_of(&state, flat, switches)
                .iter()
                .map(|k| k.keys)
                .collect()
        };
        assert!(!names(true, true).contains(&help::BACK.keys));
        assert!(names(false, true).contains(&help::BACK.keys));
        assert!(!names(true, false).contains(&help::ACCOUNT.keys));

        moving(&shelf, &mut state, true, 10, key(KeyCode::Char('/')));
        assert_eq!(state.mode, Mode::Filtering);
    }

    #[test]
    fn a_paste_lands_in_the_query_without_its_control_characters() {
        let people = [person(1, "anna", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        state.mode = Mode::Filtering;

        filtering(&shelf, &mut state, Raw::Paste("an\r\nna".to_string()));
        assert_eq!(state.query, "anna");
    }

    #[test]
    fn ctrl_c_still_interrupts_mid_query() {
        let people = [person(1, "anna", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        state.mode = Mode::Filtering;

        let step = filtering_key(
            &shelf,
            &mut state,
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
        );
        assert!(matches!(step, Step::Leave(Outcome::Interrupted)));
    }

    #[test]
    fn the_tray_opens_and_closes_like_a_folder() {
        let a = [person(1, "anna", None)];
        let b = [person(2, "bob", None), person(3, "carol", None)];
        let shelf = Shelf {
            title: "scan of @someone".to_string(),
            sets: vec![
                Set {
                    label: "unfollowers".to_string(),
                    people: &a,
                },
                Set {
                    label: "fans".to_string(),
                    people: &b,
                },
            ],
            viewer: tui::me(),
        };
        let mut state = State {
            level: Level::Tray,
            mode: Mode::Moving,
            query: String::new(),
            shown: Vec::new(),
            prepared: Vec::new(),
            selected: 1,
            tray_selected: 0,
        };

        open(&shelf, &mut state);
        assert_eq!(state.level, Level::Inside(1));
        assert_eq!(state.shown, vec![0, 1], "the set is shown unfiltered");
        assert_eq!(state.selected, 0);

        moving(
            &shelf,
            &mut state,
            false,
            10,
            Raw::Key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)),
        );
        assert_eq!(state.level, Level::Tray);
        assert_eq!(state.selected, 1, "the tray remembers where it was");

        open(&shelf, &mut state);
        assert!(matches!(
            moving(&shelf, &mut state, false, 10, key(KeyCode::Esc)),
            Step::Go
        ));
        assert_eq!(state.level, Level::Tray);
        assert!(matches!(
            moving(&shelf, &mut state, false, 10, key(KeyCode::Esc)),
            Step::Leave(Outcome::Ok)
        ));
    }

    #[test]
    fn esc_on_a_flat_list_leaves() {
        let people = [person(1, "anna", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        assert!(matches!(
            moving(&shelf, &mut state, true, 10, key(KeyCode::Esc)),
            Step::Leave(Outcome::Ok)
        ));
    }

    #[test]
    fn the_heading_counts_and_the_query_rewrites_it() {
        let people = [person(1, "anna", None), person(2, "bob", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);

        let terminal = rendered(&shelf, &state);
        assert!(
            tui::row_text(&terminal, 0).contains("Unfollowers of @someone · 2 accounts"),
            "{}",
            tui::row_text(&terminal, 0)
        );
        assert!(
            tui::row_text(&terminal, 0).ends_with(" as @me ╮"),
            "{}",
            tui::row_text(&terminal, 0)
        );

        state.query = "b".to_string();
        refilter(&shelf, &mut state);
        let terminal = rendered(&shelf, &state);
        assert!(
            tui::row_text(&terminal, 0).contains("1 of 2 match \"b\""),
            "{}",
            tui::row_text(&terminal, 0)
        );
    }

    #[test]
    fn the_heading_counts_one_in_the_singular() {
        let people = [person(1, "anna", None)];
        let shelf = shelf_of(&people);
        let state = inside(&shelf);
        assert_eq!(
            title_of(&shelf, &state),
            "Unfollowers of @someone · 1 account"
        );

        let shelf = Shelf {
            title: "scan of @someone".to_string(),
            sets: vec![
                Set {
                    label: "fans".to_string(),
                    people: &people,
                },
                Set {
                    label: "friends".to_string(),
                    people: &[],
                },
            ],
            viewer: tui::me(),
        };
        let mut state = inside(&shelf);
        assert_eq!(
            title_of(&shelf, &state),
            "Scan of @someone · fans · 1 account"
        );
        state.level = Level::Tray;
        assert_eq!(title_of(&shelf, &state), "Scan of @someone");
    }

    #[test]
    fn the_filter_footer_carries_the_query_and_a_real_cursor() {
        let people = [person(1, "bob", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        state.mode = Mode::Filtering;
        state.query = "bo".to_string();
        refilter(&shelf, &mut state);

        let mut terminal = Terminal::new(TestBackend::new(70, 10)).unwrap();
        let mut list = TableState::default();
        list.select(Some(0));
        let mut page_rows = 0usize;
        terminal
            .draw(|frame| {
                draw(
                    frame,
                    &shelf,
                    &state,
                    "",
                    true,
                    false,
                    &mut list,
                    &mut page_rows,
                )
            })
            .unwrap();
        assert!(tui::row_text(&terminal, 9).contains("/ bo"));
        assert_eq!(
            terminal.get_cursor_position().unwrap(),
            Position { x: 6, y: 9 },
            "one past the query: border, prefix, two letters"
        );
    }

    #[test]
    fn the_badges_are_the_printed_tables_words_with_how_you_stand() {
        let mut flagged = person(1, "anna", None);
        flagged.is_verified = Some(true);
        flagged.is_private = Some(true);
        assert_eq!(badges_of(&flagged).as_deref(), Some("verified, private"));
        flagged.you_follow = Some(true);
        flagged.you_requested = Some(false);
        assert_eq!(
            badges_of(&flagged).as_deref(),
            Some("verified, private, you follow them")
        );
        let mut asked = person(2, "bob", None);
        asked.you_follow = Some(false);
        asked.you_requested = Some(true);
        assert_eq!(badges_of(&asked).as_deref(), Some("you requested"));
        assert_eq!(badges_of(&person(3, "cy", None)), None);

        let prepared = [prepare(&flagged), prepare(&asked)];
        let widths = columns(&prepared, 200);
        assert_eq!(
            widths.last(),
            Some(&Constraint::Length(
                "verified, private, you follow them".len() as u16
            ))
        );
    }

    #[test]
    fn the_columns_line_up_even_with_double_width_names() {
        let mut wide = person(1, "大大大", None);
        wide.is_private = Some(true);
        let mut narrow = person(2, "ab", None);
        narrow.is_private = Some(true);
        let people = [wide, narrow];
        let shelf = shelf_of(&people);
        let state = inside(&shelf);
        let terminal = rendered(&shelf, &state);
        let buffer = terminal.backend().buffer();
        let column_of = |y: u16| {
            (0..buffer.area.width).find(|&x| {
                let mut text = String::new();
                for dx in 0..7u16 {
                    if x + dx < buffer.area.width {
                        text.push_str(buffer[(x + dx, y)].symbol());
                    }
                }
                text.starts_with("private")
            })
        };
        let ys: Vec<u16> = (1..9).filter(|&y| column_of(y).is_some()).collect();
        assert_eq!(ys.len(), 2, "two badge rows");
        assert_eq!(
            column_of(ys[0]),
            column_of(ys[1]),
            "the badge column moved between rows"
        );
    }

    #[test]
    fn narrow_terminals_drop_whole_columns() {
        let mut flagged = person(1, "somebody", Some("Some Body"));
        flagged.is_private = Some(true);
        let prepared = vec![prepare(&flagged)];
        let wide = columns(&prepared, 80);
        assert_eq!(wide.len(), 3, "username, name, badge");
        let narrow = columns(&prepared, 30);
        assert!(narrow.len() < 3, "something was dropped whole");
        assert!(!narrow.is_empty(), "the username survives");
    }

    #[test]
    fn enter_asks_for_the_profile_under_the_cursor() {
        let people = [person(1, "anna", None), person(2, "bob", None)];
        let shelf = shelf_of(&people);
        let mut state = inside(&shelf);
        state.query = "b".to_string();
        refilter(&shelf, &mut state);
        match open(&shelf, &mut state) {
            Step::Profile(who) => assert_eq!(who.username, "bob"),
            _ => panic!("Enter on a row must ask for its profile"),
        }
        assert_eq!(state.query, "b");
        assert_eq!(state.shown, vec![1]);

        state.query = "zzz".to_string();
        refilter(&shelf, &mut state);
        assert!(matches!(open(&shelf, &mut state), Step::Go));
    }

    #[test]
    fn a_failed_read_is_one_red_line_on_the_list() {
        let who = person(1, "anna", None);
        let note = could_not_read(
            &who,
            &anyhow::anyhow!(
                "rate limited
second line"
            ),
        );
        assert_eq!(note, "Could not open @anna: rate limited");
        assert!(
            tui::outcome_line(note, false)
                .to_string()
                .contains("Could not")
        );
    }

    #[test]
    fn the_reading_box_names_the_account_and_the_way_out() {
        let people = [person(1, "anna", None)];
        let shelf = shelf_of(&people);
        let state = inside(&shelf);
        let mut terminal = Terminal::new(TestBackend::new(70, 14)).unwrap();
        let mut list = TableState::default();
        let mut page_rows = 0usize;
        terminal
            .draw(|frame| {
                draw(
                    frame,
                    &shelf,
                    &state,
                    "",
                    true,
                    false,
                    &mut list,
                    &mut page_rows,
                );
                crate::ui::browser::busy::modal(frame, "Reading @anna...", 0, false);
            })
            .unwrap();
        let screen: String = (0..14).map(|y| tui::row_text(&terminal, y)).collect();
        assert!(screen.contains("Reading @anna..."), "{screen}");
        assert!(screen.contains("q or ctrl+c cancels"), "{screen}");
    }

    #[test]
    fn the_hint_says_enter_opens_the_profile() {
        let people = [person(1, "anna", None)];
        let shelf = shelf_of(&people);
        let state = inside(&shelf);
        let line = footer_line(&shelf, &state, "", false, false).to_string();
        assert!(line.contains("enter open profile"), "{line}");
    }
}
