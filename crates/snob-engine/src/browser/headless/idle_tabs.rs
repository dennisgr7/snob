use std::time::{Duration, Instant};

use serde_json::json;
use snob_ig::client::page::{PageError, Tab};

use super::live::Live;
use super::{IDLE, broken, tab};
use crate::browser::cdp::Cdp;
use crate::platform::system::power::qos::Mode;

pub(super) const UNATTENDED: Duration = Duration::from_secs(2 * 60);

const LAST_WORDS: Duration = Duration::from_millis(500);

fn kept_for(mode: Mode) -> Duration {
    match mode {
        Mode::Eco => UNATTENDED,
        Mode::Normal => IDLE,
    }
}

pub(super) async fn close(live: &mut Live, mode: Mode) -> Option<Duration> {
    let mut next: Option<Duration> = None;
    for which in [Tab::Home, Tab::Reels] {
        let Some(state) = live.tab_state_mut(which) else {
            continue;
        };
        let Some(target) = state.target.clone() else {
            continue;
        };
        let mut left = kept_for(mode).saturating_sub(state.used.elapsed());
        if left.is_zero() {
            let session = state.tab.clone();
            match let_go(&live.cdp, &session, &target).await {
                Ok(()) => {
                    tracing::debug!(tab = ?which, ?mode, "closed a tab nobody was using");
                    forget(live, which);
                    continue;
                }
                Err(e) => {
                    tracing::debug!(tab = ?which, error = %e, "an idle tab would not close");
                    left = kept_for(mode);
                    if let Some(state) = live.tab_state_mut(which) {
                        state.used = Instant::now();
                        state.origin = String::new();
                    }
                }
            }
        }
        next = Some(next.map_or(left, |next| next.min(left)));
    }
    next
}

fn forget(live: &mut Live, which: Tab) {
    match which {
        Tab::Home => {
            live.home = None;
            live.home_moved = false;
        }
        Tab::Reels => live.reels = None,
        Tab::Account => {}
    }
}

async fn let_go(cdp: &Cdp, session: &str, target: &str) -> Result<(), PageError> {
    tab::navigate_tab(cdp, session, "about:blank").await?;
    tokio::time::sleep(LAST_WORDS).await;
    cdp.browser_call("Target.closeTarget", json!({ "targetId": target }))
        .await
        .map_err(broken)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_somebody_may_come_back_to_is_kept_as_long_as_its_browser() {
        assert_eq!(kept_for(Mode::Normal), IDLE);
        assert!(kept_for(Mode::Eco) < IDLE);
        assert!(
            kept_for(Mode::Eco) > snob_ig::client::HOME_FRESH,
            "a home page read again so late is loaded again anyway"
        );
    }
}
