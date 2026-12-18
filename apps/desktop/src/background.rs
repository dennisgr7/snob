//! The app with its window closed: what closing it does, the timer that
//! runs the automations' schedules, what an end of the session saves, and
//! the notification of a client asking to be allowed, all of which live as
//! long as the app and not as long as a window.
//!
//! **A client asking is heard by the time of a file alone**
//! ([`follow_clients_asking`]): what is kept of OAuth is read, and that
//! read recorded, only when that time changed.
//!
//! **Closing the window leaves the app running next to the clock** while
//! its icon is there to be found (`system::tray`) and the person did not
//! turn that off; otherwise closing is leaving, as before, but on macOS,
//! where an app stays in the Dock. Where the system can show a window again
//! as it was (`System::hide`, Windows), the window is hidden there and never
//! closed, so it comes back on the screen it was left on.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use gpui_kit::{AnyWindowHandle, WeakEntity};
use snob_core::doc::mcp::{McpGrantAsked, McpGrants};

use crate::backend::Backend;
use crate::system::{Notice, Notification, System};
use crate::ui::shell::Shell;

/// How often what is due is run: as often as the system timers `snob watch
/// unit` writes ask.
pub const SCHEDULES_ASKED_EVERY: Duration = Duration::from_secs(15 * 60);

/// How often the clock is looked at. **A timer of 15 minutes is not
/// enough**: its clock stops while the computer sleeps, so a wake would
/// wait out what was left of it; the time of day does not stop, and a
/// minute's look at it notices a wake within a minute (Modern Standby on
/// Windows and App Nap on macOS hold the app's timers while asleep alike).
pub const LOOKED_EVERY: Duration = Duration::from_secs(60);

/// How long after the start the first ask waits: past the rush of a
/// sign-in, so a start with the system catches up on what came due while
/// the computer was off or asleep without slowing it.
pub const FIRST_ASK_AFTER: Duration = Duration::from_secs(60);

/// When what is due was last asked for, by the time of day.
#[derive(Debug, Default)]
pub struct Asks {
    last: Option<SystemTime>,
}

impl Asks {
    /// Whether to ask now: never yet, a quarter of an hour of the time of
    /// day gone by since (a sleep in between included, so a wake asks at
    /// once), or a clock set back. Several runs missed in a sleep are one
    /// ask: the run itself catches up each schedule once.
    pub fn due(&mut self, now: SystemTime) -> bool {
        let due = match self.last {
            None => true,
            Some(last) => match now.duration_since(last) {
                Ok(gone) => gone >= SCHEDULES_ASKED_EVERY,
                Err(_) => true,
            },
        };
        if due {
            self.last = Some(now);
        }
        due
    }
}

/// What closing the last window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// The app leaves.
    Quit,
    /// It stays, next to the clock.
    InTray,
    /// It stays in the Dock, as a macOS app does.
    InDock,
}

/// What closing the last window does, from whether the icon is up and seen
/// (`seen`), whether the person keeps the app running (`keeps`), and
/// whether this is macOS.
pub fn when_closed(seen: bool, keeps: bool, macos: bool) -> Closed {
    match (seen && keeps, macos) {
        (true, _) => Closed::InTray,
        (false, true) => Closed::InDock,
        (false, false) => Closed::Quit,
    }
}

/// How long the end of a session is held for what it saves at most: inside
/// what each system waits for an app (`system::holds::PATIENCE`, 4.5 s).
pub const SAVED_WITHIN: Duration = Duration::from_millis(3_500);

/// Follows each end of the session the system says, window open or not:
/// holds it while where the window is, what the browsers kept of each
/// session and what is recorded are saved, `SAVED_WITHIN` at most, and lets
/// it go. **Nothing is closed**: an end of a session can be called off (a
/// sign-out canceled, a shutdown an app refused), and the app goes on as
/// it was; it closes the engine only when it quits.
pub fn follow_sessions_ending(
    system: Rc<dyn System>,
    backend: Arc<dyn Backend>,
    cx: &mut gpui_kit::App,
) {
    let mut heard = system.sessions_ending();
    cx.spawn(async move |cx| {
        while heard.recv().await.is_some() {
            let (hold, saving) = cx.update(|cx| {
                tracing::info!("the session is ending");
                let hold = system.hold_shutdown("Saving snob state");
                let placement = crate::ui::window::placement_now(cx);
                (hold, backend.save_before_shutdown(placement))
            });
            let deadline = cx.background_executor().timer(SAVED_WITHIN);
            first_of(saving, deadline).await;
            drop(hold);
        }
    })
    .detach();
}

/// How often the app looks whether a client asks to be allowed: the time
/// of one file, nothing read, so that a person who just pressed Allow in
/// their client's page hears of it within seconds.
pub const CLIENTS_LOOKED_EVERY: Duration = Duration::from_secs(3);

/// The window last opened, and its shell while it is open: where a client
/// asking is listed, and what a click on its notification shows. **The shell
/// is not held**, so a window closed takes with it what it played and drew.
pub type Shown = Rc<RefCell<Option<(AnyWindowHandle, WeakEntity<Shell>)>>>;

/// The shell of the window, while that window is open.
fn open_shell(shown: &Shown, cx: &gpui_kit::App) -> Option<gpui_kit::Entity<Shell>> {
    let (window, shell) = shown.borrow().clone()?;
    cx.windows().contains(&window).then(|| shell.upgrade())?
}

/// Whether the app rests: its window does, or it has none and is beside the
/// clock.
pub fn rests(shown: &Shown, cx: &gpui_kit::App) -> bool {
    open_shell(shown, cx).is_none_or(|shell| shell.read(cx).is_resting())
}

/// Whether the person has the automations in front of them now.
pub fn looks_at_automations(shown: &Shown, cx: &mut gpui_kit::App) -> bool {
    let Some(shell) = open_shell(shown, cx) else {
        return false;
    };
    let Some((window, _)) = shown.borrow().clone() else {
        return false;
    };
    window
        .update(cx, |_, window, cx| {
            window.is_window_active()
                && *shell.read(cx).shown() == crate::state::flow::Screen::Automations
        })
        .unwrap_or(false)
}

/// What the app last heard of the clients asking.
#[derive(Debug, Default)]
pub struct ClientsAsking {
    /// When what is kept of OAuth last changed, as last looked at.
    looked: Option<Option<SystemTime>>,
    /// The requests a notification was shown for.
    told: HashSet<String>,
}

impl ClientsAsking {
    /// Whether what is kept changed since the last look: the first look
    /// always reads it.
    pub fn changed(&mut self, now: Option<SystemTime>) -> bool {
        let changed = self.looked != Some(now);
        self.looked = Some(now);
        changed
    }

    /// The requests asking that nothing was shown for yet, and not allowed
    /// already; those gone are forgotten.
    pub fn new_ones(&mut self, grants: &McpGrants) -> Vec<McpGrantAsked> {
        self.told
            .retain(|id| grants.asking.iter().any(|asked| asked.id == *id));
        grants
            .asking
            .iter()
            .filter(|asked| !asked.approved && self.told.insert(asked.id.clone()))
            .cloned()
            .collect()
    }
}

/// Follows the clients asking to be allowed over OAuth, window open or
/// not: each new one is a notification, unless the settings are in front,
/// where the list shows it at once. **A click on it only shows it**
/// (`Shell::show_clients_asking`): allowing takes the code its page shows.
pub fn follow_clients_asking(
    system: Rc<dyn System>,
    backend: Arc<dyn Backend>,
    shown: Shown,
    cx: &mut gpui_kit::App,
) {
    cx.spawn(async move |cx| {
        let mut asking = ClientsAsking::default();
        loop {
            if asking.changed(backend.mcp_grants_changed())
                && let Ok(Some(grants)) = backend.mcp_grants().await
            {
                cx.update(|cx| {
                    let new = asking.new_ones(&grants);
                    let open = shown.borrow().clone();
                    let mut looking = false;
                    if let Some((window, shell)) = open
                        && let Some(shell) = shell.upgrade()
                    {
                        let active = cx.active_window() == Some(window);
                        shell.update(cx, |shell, cx| {
                            looking = active && shell.shows_clients();
                            shell.grants_changed(grants.clone(), cx);
                        });
                    }
                    if looking {
                        return;
                    }
                    let look = crate::ui::look::Look::now(cx).clone();
                    for asked in new {
                        tracing::info!(agent = asked.agent.as_str(), "a client asks to be allowed");
                        let agent = [("agent", asked.agent.as_str())];
                        system.notify(
                            Notification::words(
                                Notice::ClientAsking,
                                look.tr_with("notify-client-asking-title", &agent),
                                look.tr("notify-client-asking-body"),
                            ),
                            cx,
                        );
                    }
                });
            }
            cx.background_executor().timer(CLIENTS_LOOKED_EVERY).await;
        }
    })
    .detach();
}

/// Waits for whichever of `one` and `other` finishes first.
async fn first_of(one: impl Future, other: impl Future) {
    let mut one = std::pin::pin!(one);
    let mut other = std::pin::pin!(other);
    std::future::poll_fn(|cx| {
        if one.as_mut().poll(cx).is_ready() || other.as_mut().poll(cx).is_ready() {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_stays_next_to_the_clock_only_where_it_can_be_found_again() {
        assert_eq!(when_closed(true, true, false), Closed::InTray);
        assert_eq!(when_closed(true, true, true), Closed::InTray);
        assert_eq!(
            when_closed(false, true, false),
            Closed::Quit,
            "no icon seen"
        );
        assert_eq!(when_closed(true, false, false), Closed::Quit, "turned off");
        assert_eq!(when_closed(false, false, true), Closed::InDock);
    }

    #[test]
    fn the_schedules_are_asked_every_quarter_of_an_hour_and_at_once_after_a_sleep() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_790_000_000);
        let at = |secs: u64| start + Duration::from_secs(secs);
        let mut asks = Asks::default();
        assert!(asks.due(start), "the first look asks");
        assert!(!asks.due(at(60)));
        assert!(!asks.due(at(14 * 60)));
        assert!(asks.due(at(15 * 60)));
        // Asleep for two hours between two looks: one ask on waking.
        assert!(asks.due(at(15 * 60 + 2 * 60 * 60)));
        assert!(!asks.due(at(16 * 60 + 2 * 60 * 60)));
        // A clock set back asks again rather than wait for it.
        assert!(asks.due(at(60)));
        assert!(LOOKED_EVERY < SCHEDULES_ASKED_EVERY);
    }

    fn asked(id: &str, approved: bool) -> McpGrantAsked {
        McpGrantAsked {
            id: id.into(),
            agent: snob_core::doc::mcp::AgentKind::Grok,
            client_id: "https://grok.com/oauth/client".into(),
            sends_to: "grok.com".into(),
            loopback: false,
            asked_at: snob_core::EpochMs::new(0),
            expires_at: snob_core::EpochMs::new(600_000),
            approved,
        }
    }

    #[test]
    fn what_is_kept_is_read_only_when_its_time_changes() {
        let at = |secs| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
        let mut asking = ClientsAsking::default();
        assert!(asking.changed(None), "the first look reads, file or not");
        assert!(!asking.changed(None));
        assert!(asking.changed(at(1)));
        assert!(!asking.changed(at(1)));
        assert!(asking.changed(at(2)));
        assert!(asking.changed(None), "removed");
    }

    #[test]
    fn each_request_is_told_once_and_none_allowed_already() {
        let mut asking = ClientsAsking::default();
        let mut grants = McpGrants {
            grants: Vec::new(),
            asking: vec![asked("a", false), asked("b", true)],
        };
        let told: Vec<String> = asking.new_ones(&grants).into_iter().map(|a| a.id).collect();
        assert_eq!(told, ["a"]);
        assert!(asking.new_ones(&grants).is_empty(), "told already");
        grants.asking.push(asked("c", false));
        let told: Vec<String> = asking.new_ones(&grants).into_iter().map(|a| a.id).collect();
        assert_eq!(told, ["c"]);
        grants.asking.clear();
        assert!(asking.new_ones(&grants).is_empty());
        assert!(asking.told.is_empty(), "those gone are forgotten");
    }
}
