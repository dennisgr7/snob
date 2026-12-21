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

pub const SCHEDULES_ASKED_EVERY: Duration = Duration::from_secs(15 * 60);

pub const LOOKED_EVERY: Duration = Duration::from_secs(60);

pub const FIRST_ASK_AFTER: Duration = Duration::from_secs(60);

pub const TRIM_AFTER: Duration = Duration::from_secs(20);

#[derive(Debug, Default)]
pub struct Asks {
    last: Option<SystemTime>,
}

impl Asks {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    Quit,
    InTray,
    InDock,
}

pub const KEEPS_IN_TRAY: bool = !cfg!(target_os = "macos");

pub fn when_closed(seen: bool, keeps: bool, macos: bool) -> Closed {
    match (seen && keeps, macos) {
        (true, _) => Closed::InTray,
        (false, true) => Closed::InDock,
        (false, false) => Closed::Quit,
    }
}

pub const SAVED_WITHIN: Duration = Duration::from_millis(3_500);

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

pub const CLIENTS_LOOKED_EVERY: Duration = Duration::from_secs(3);

pub type Shown = Rc<RefCell<Option<(AnyWindowHandle, WeakEntity<Shell>)>>>;

fn open_shell(shown: &Shown, cx: &gpui_kit::App) -> Option<gpui_kit::Entity<Shell>> {
    let (window, shell) = shown.borrow().clone()?;
    cx.windows().contains(&window).then(|| shell.upgrade())?
}

pub fn rests(shown: &Shown, cx: &gpui_kit::App) -> bool {
    open_shell(shown, cx).is_none_or(|shell| shell.read(cx).is_resting())
}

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

pub fn automations_changed(shown: &Shown, cx: &mut gpui_kit::App) {
    let Some(shell) = open_shell(shown, cx) else {
        return;
    };
    let Some((window, _)) = shown.borrow().clone() else {
        return;
    };
    window
        .update(cx, |_, window, cx| {
            let page = shell.read(cx).automations.clone();
            if let Some(page) = page {
                page.update(cx, |page, cx| page.refresh_from_files(window, cx));
            }
        })
        .ok();
}

#[derive(Debug, Default)]
pub struct ClientsAsking {
    looked: Option<Option<SystemTime>>,
    told: HashSet<String>,
}

impl ClientsAsking {
    pub fn changed(&mut self, now: Option<SystemTime>) -> bool {
        let changed = self.looked != Some(now);
        self.looked = Some(now);
        changed
    }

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
        assert_eq!(TRIM_AFTER, Duration::from_secs(20));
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
        assert!(asks.due(at(15 * 60 + 2 * 60 * 60)));
        assert!(!asks.due(at(16 * 60 + 2 * 60 * 60)));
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
