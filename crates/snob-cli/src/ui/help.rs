use anyhow::Result;
use console::measure_text_width;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::Constraint;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Row, Table};

use crate::ui::browser::input::{self, Raw};
use crate::ui::tui::{self, Tui};

#[derive(Debug, Clone, Copy)]
pub struct Key {
    pub keys: &'static str,
    pub does: &'static str,
    pub press: KeyEvent,
}

pub const fn key(keys: &'static str, does: &'static str, press: KeyCode) -> Key {
    Key {
        keys,
        does,
        press: KeyEvent::new(press, KeyModifiers::NONE),
    }
}

pub const fn ctrl(keys: &'static str, does: &'static str, letter: char) -> Key {
    Key {
        keys,
        does,
        press: KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL),
    }
}

pub const MOVE: Key = key("↑ ↓ j k", "move", KeyCode::Down);
pub const PAGE: Key = key("pgup pgdn", "move a page", KeyCode::PageDown);
pub const ENDS: Key = key("g G home end", "the first, the last", KeyCode::Home);
pub const BACK: Key = key("esc ← h backspace", "back", KeyCode::Left);
pub const ACCOUNT: Key = key("a", "see it as another account", KeyCode::Char('a'));
pub const WEB: Key = key("w", "open the profile on the web", KeyCode::Char('w'));
pub const REDRAW: Key = ctrl("ctrl+l", "draw the screen again", 'l');
pub const QUIT: Key = key("q", "quit", KeyCode::Char('q'));
pub const STOP: Key = ctrl("ctrl+c", "stop and leave", 'c');

pub fn show(
    tui: &mut Tui,
    title: &str,
    keys: &[Key],
    mut under: impl FnMut(&mut Frame<'_>),
) -> Result<()> {
    let colors = tui::colors_enabled();
    loop {
        tui.terminal.draw(|frame| {
            under(frame);
            modal(frame, title, keys, colors);
        })?;
        if let Raw::Key(_) = input::read(input::tick()).map_err(input::unreadable)? {
            return Ok(());
        }
    }
}

pub fn modal(frame: &mut Frame<'_>, title: &str, keys: &[Key], colors: bool) {
    let dim = tui::paint(colors, tui::DIM);
    let bold = tui::paint(colors, tui::BOLD);
    let key = tui::paint(colors, tui::accent_bold());
    tui::veil(frame, colors);

    let keys_w = keys
        .iter()
        .map(|k| measure_text_width(k.keys))
        .max()
        .unwrap_or(0) as u16;
    let does_w = keys
        .iter()
        .map(|k| measure_text_width(k.does))
        .max()
        .unwrap_or(0) as u16;
    let width = (2 + 4 + keys_w + 3 + does_w).max(30);
    let height = 2 + 2 + keys.len() as u16;
    let area = tui::modal_area(frame.area(), width, height);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim)
        .padding(tui::card_padding())
        .title_top(Line::from(Span::styled(format!(" Keys · {title} "), bold)))
        .title_bottom(Line::from(Span::styled(" any key closes ", dim)).centered());
    let inner = tui::open_modal(frame, area, block);
    let rows = keys.iter().map(|k| {
        Row::new(vec![
            Cell::from(Span::styled(k.keys, key)),
            Cell::from(k.does),
        ])
    });
    frame.render_widget(
        Table::new(rows, [Constraint::Length(keys_w), Constraint::Fill(1)]).column_spacing(3),
        inner,
    );
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::ui::browser::input::{Action, action_of};

    const SOME: &[Key] = &[MOVE, PAGE, ENDS, BACK, ACCOUNT, WEB, REDRAW, QUIT, STOP];

    fn screen(terminal: &Terminal<TestBackend>) -> String {
        let height = terminal.backend().buffer().area.height;
        (0..height)
            .map(|y| tui::row_text(terminal, y) + "\n")
            .collect()
    }

    #[test]
    fn the_box_names_every_key_and_how_to_close_it() {
        let mut terminal = Terminal::new(TestBackend::new(70, 24)).unwrap();
        terminal
            .draw(|frame| modal(frame, "Stories", SOME, false))
            .unwrap();
        let screen = screen(&terminal);
        assert!(screen.contains("Keys · Stories"), "{screen}");
        assert!(screen.contains("any key closes"), "{screen}");
        for key in SOME {
            assert!(screen.contains(key.keys), "{}: {screen}", key.keys);
            assert!(screen.contains(key.does), "{}: {screen}", key.does);
        }
    }

    #[test]
    fn a_short_terminal_shows_the_first_keys() {
        let mut terminal = Terminal::new(TestBackend::new(40, 7)).unwrap();
        terminal
            .draw(|frame| modal(frame, "Stories", SOME, false))
            .unwrap();
        let screen = screen(&terminal);
        assert!(screen.contains(MOVE.does), "{screen}");
        assert!(!screen.contains(STOP.does), "{screen}");
    }

    #[test]
    fn every_shared_key_the_help_names_does_something() {
        for key in SOME {
            assert_ne!(action_of(key.press), Action::None, "{}", key.keys);
        }
    }
}
