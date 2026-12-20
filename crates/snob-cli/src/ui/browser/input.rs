use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use snob_core::outcome::Outcome;
use snob_engine::api::CancelToken;
use snob_engine::foundations::exit::ExitError;

pub const TICK: Duration = Duration::from_millis(150);

pub const UNFOCUSED_TICK: Duration = Duration::from_secs(2);

static FOCUSED: AtomicBool = AtomicBool::new(true);

pub fn focused() -> bool {
    FOCUSED.load(Ordering::Relaxed)
}

pub fn focus_unknown() {
    FOCUSED.store(true, Ordering::Relaxed);
}

pub fn tick() -> Duration {
    if focused() { TICK } else { UNFOCUSED_TICK }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    Open,
    Back,
    Download,
    Accounts,
    Web,
    Preview,
    Help,
    Redraw,
    Quit,
    Interrupt,
    None,
}

pub enum Raw {
    Key(KeyEvent),
    Paste(String),
    Resized,
    Tick,
}

pub fn read(timeout: Duration) -> std::io::Result<Raw> {
    if snob_engine::platform::system::interrupt::asked_by_the_system() {
        return Ok(Raw::Key(system_stop()));
    }
    if !event::poll(timeout)? {
        return Ok(Raw::Tick);
    }
    Ok(match event::read()? {
        Event::Resize(..) => Raw::Resized,
        Event::FocusGained => {
            FOCUSED.store(true, Ordering::Relaxed);
            snob_engine::browser::owner::attended(true);
            Raw::Resized
        }
        Event::FocusLost => {
            FOCUSED.store(false, Ordering::Relaxed);
            snob_engine::browser::owner::attended(false);
            Raw::Tick
        }
        Event::Paste(text) => Raw::Paste(text),
        Event::Key(key) if key.kind == KeyEventKind::Press => Raw::Key(key),
        _ => Raw::Tick,
    })
}

fn system_stop() -> KeyEvent {
    KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)
}

pub fn next(timeout: Duration) -> std::io::Result<Option<Action>> {
    Ok(bound(read(timeout)?))
}

pub fn bound(raw: Raw) -> Option<Action> {
    match raw {
        Raw::Tick | Raw::Resized => None,
        Raw::Paste(_) => Some(Action::None),
        Raw::Key(key) => Some(action_of(key)),
    }
}

pub fn unreadable(e: std::io::Error) -> anyhow::Error {
    ExitError::new(
        Outcome::Error,
        format!("the keyboard could not be read: {e}"),
    )
    .into()
}

pub fn action_of(key: KeyEvent) -> Action {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let plain = !ctrl && !key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Char('c') if ctrl => Action::Interrupt,
        KeyCode::Char('l') if ctrl => Action::Redraw,
        KeyCode::Up | KeyCode::Char('k') if plain => Action::Up,
        KeyCode::Down | KeyCode::Char('j') if plain => Action::Down,
        KeyCode::PageUp => Action::PageUp,
        KeyCode::PageDown => Action::PageDown,
        KeyCode::Home | KeyCode::Char('g') if plain => Action::First,
        KeyCode::End | KeyCode::Char('G') if plain => Action::Last,
        KeyCode::Enter => Action::Open,
        KeyCode::Right | KeyCode::Char('l') if plain => Action::Open,
        KeyCode::Left | KeyCode::Backspace | KeyCode::Char('h') if plain => Action::Back,
        KeyCode::Char('d') | KeyCode::Char('D') if plain => Action::Download,
        KeyCode::Char('a') if plain => Action::Accounts,
        KeyCode::Char('w') if plain => Action::Web,
        KeyCode::Char('p') if plain => Action::Preview,
        KeyCode::Char('?') if plain => Action::Help,
        KeyCode::Esc | KeyCode::Char('q') if plain => Action::Quit,
        _ => Action::None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    No,
    Quit,
    Interrupt,
}

impl Stopped {
    pub fn leave(self) -> Option<Outcome> {
        match self {
            Stopped::No => None,
            Stopped::Quit => Some(Outcome::Ok),
            Stopped::Interrupt => Some(Outcome::Interrupted),
        }
    }
}

const WATCH: Duration = Duration::from_millis(50);

pub async fn watching_cancel_keys<T>(
    cancel: &CancelToken,
    fut: impl std::future::Future<Output = T>,
) -> (T, Stopped) {
    let done = Arc::new(AtomicBool::new(false));
    let watcher = {
        let done = done.clone();
        let cancel = cancel.clone();
        tokio::task::spawn_blocking(move || {
            while !done.load(Ordering::Relaxed) {
                match read(WATCH) {
                    Ok(Raw::Key(key)) => {
                        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                        if key.code == KeyCode::Char('c') && ctrl {
                            cancel.cancel();
                            return Stopped::Interrupt;
                        }
                        if key.code == KeyCode::Char('q') && key.modifiers.is_empty() {
                            cancel.cancel();
                            return Stopped::Quit;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => return Stopped::No,
                }
            }
            Stopped::No
        })
    };

    let out = fut.await;
    done.store(true, Ordering::Relaxed);
    let stopped = watcher.await.unwrap_or(Stopped::No);
    (out, stopped)
}

pub fn page(height: usize) -> usize {
    height.saturating_sub(1).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    #[test]
    fn a_shifted_arrow_is_not_a_download() {
        assert_eq!(
            action_of(key(KeyCode::Left, KeyModifiers::SHIFT)),
            Action::Back
        );
        assert_eq!(
            action_of(key(KeyCode::Left, KeyModifiers::CONTROL)),
            Action::None
        );
    }

    #[test]
    fn left_goes_back_and_right_opens() {
        assert_eq!(
            action_of(key(KeyCode::Left, KeyModifiers::NONE)),
            Action::Back
        );
        assert_eq!(
            action_of(key(KeyCode::Backspace, KeyModifiers::NONE)),
            Action::Back
        );
        assert_eq!(
            action_of(key(KeyCode::Right, KeyModifiers::NONE)),
            Action::Open
        );
        assert_eq!(
            action_of(key(KeyCode::Esc, KeyModifiers::NONE)),
            Action::Quit
        );
    }

    #[test]
    fn h_and_l_walk_out_and_in() {
        assert_eq!(
            action_of(key(KeyCode::Char('h'), KeyModifiers::NONE)),
            Action::Back
        );
        assert_eq!(
            action_of(key(KeyCode::Char('l'), KeyModifiers::NONE)),
            Action::Open
        );
        assert_eq!(
            action_of(key(KeyCode::Char('l'), KeyModifiers::CONTROL)),
            Action::Redraw
        );
        assert_eq!(
            action_of(key(KeyCode::Char('h'), KeyModifiers::CONTROL)),
            Action::None
        );
    }

    #[test]
    fn a_question_mark_asks_for_the_keys_and_w_for_the_web() {
        assert_eq!(
            action_of(key(KeyCode::Char('?'), KeyModifiers::SHIFT)),
            Action::Help
        );
        assert_eq!(
            action_of(key(KeyCode::Char('?'), KeyModifiers::NONE)),
            Action::Help
        );
        assert_eq!(
            action_of(key(KeyCode::Char('w'), KeyModifiers::NONE)),
            Action::Web
        );
        assert_eq!(
            action_of(key(KeyCode::Char('w'), KeyModifiers::CONTROL)),
            Action::None
        );
    }

    #[test]
    fn a_modified_letter_is_not_the_letter() {
        assert_eq!(
            action_of(key(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            Action::None
        );
        assert_eq!(
            action_of(key(KeyCode::Char('q'), KeyModifiers::ALT)),
            Action::None
        );
    }

    #[test]
    fn a_view_out_of_focus_wakes_seldom() {
        assert_eq!(tick(), TICK, "focused until the terminal says otherwise");
        FOCUSED.store(false, Ordering::Relaxed);
        assert_eq!(tick(), UNFOCUSED_TICK);
        FOCUSED.store(true, Ordering::Relaxed);
        assert_eq!(tick(), TICK);
    }

    #[test]
    fn a_stop_the_system_asked_for_reads_as_ctrl_c() {
        assert_eq!(action_of(system_stop()), Action::Interrupt);
    }

    #[test]
    fn ctrl_c_interrupts_and_ctrl_l_redraws() {
        assert_eq!(
            action_of(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Action::Interrupt
        );
        assert_eq!(
            action_of(key(KeyCode::Char('l'), KeyModifiers::CONTROL)),
            Action::Redraw
        );
    }

    #[test]
    fn the_plain_keys_still_work() {
        assert_eq!(
            action_of(key(KeyCode::Down, KeyModifiers::NONE)),
            Action::Down
        );
        assert_eq!(
            action_of(key(KeyCode::Char('j'), KeyModifiers::NONE)),
            Action::Down
        );
        assert_eq!(
            action_of(key(KeyCode::Enter, KeyModifiers::NONE)),
            Action::Open
        );
        assert_eq!(
            action_of(key(KeyCode::Char('q'), KeyModifiers::NONE)),
            Action::Quit
        );
        assert_eq!(
            action_of(key(KeyCode::Char('a'), KeyModifiers::NONE)),
            Action::Accounts
        );
    }

    #[test]
    fn a_capital_letter_is_still_its_letter() {
        assert_eq!(
            action_of(key(KeyCode::Char('D'), KeyModifiers::SHIFT)),
            Action::Download
        );
        assert_eq!(
            action_of(key(KeyCode::Char('G'), KeyModifiers::SHIFT)),
            Action::Last
        );
    }

    #[test]
    fn an_unreadable_keyboard_is_an_error_exit() {
        let error = unreadable(std::io::Error::other("x"));
        let exit = error.downcast_ref::<ExitError>().expect("an ExitError");
        assert_eq!(exit.code, Outcome::Error);
        assert_eq!(error.to_string(), "the keyboard could not be read: x");
    }

    #[test]
    fn a_page_leaves_one_row_of_overlap() {
        assert_eq!(page(20), 19);
        assert_eq!(page(1), 1);
    }
}
