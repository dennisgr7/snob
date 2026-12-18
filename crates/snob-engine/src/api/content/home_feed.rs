//! `home_feed`: the home feed's pages, the posts of the accounts the viewer
//! follows and Instagram's suggestions among them, ads left out
//! (`actions::home`): the first, or the one after a cursor a page before
//! handed out, and those after it. Asks no consent: it is the viewer's own
//! home page.
//! **Refused in a cooldown before the account is opened**
//! (`WhenHeld::Refuse`).

use serde::Serialize;
use snob_core::doc::home::HomeFeed as Pages;

use crate::actions::home;
use crate::api::{Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct HomeFeed;

/// Where the feed is read from, and how far.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {
    /// The cursor a page before handed out (`next`): the read starts at the
    /// page after it. `None` starts at the first.
    pub after: Option<String>,
    /// How many pages, from 1 to [`home::MOST_FEED_PAGES`]; `None` is one.
    pub pages: Option<u32>,
    /// Leave Instagram's suggestions out, counted (`suggested_left_out`):
    /// only the posts of the accounts followed.
    pub no_suggested: bool,
}

impl UseCase for HomeFeed {
    const SPEC: Spec = Spec {
        name: "home_feed",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = Pages;

    fn run(mut cx: Cx, request: Request) -> Run<Pages> {
        Box::pin(async move {
            let app = cx.account()?;
            let mut feed =
                home::feed(&app, request.after.as_deref(), request.pages.unwrap_or(1)).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            if request.no_suggested {
                home::without_suggestions(&mut feed);
            }
            Ok(feed)
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::outcome::Outcome;
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{By, Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::session::app::OpenConfig;
    use crate::store::paths::{AccountPaths, AppPaths};
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;

    const ME: Pk = Pk::new(42);

    struct Sandbox {
        _tmp: tempfile::TempDir,
        engine: Engine,
        me: AccountPaths,
        secrets: SecretStore,
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = self.secrets.session_of(&self.me).delete();
        }
    }

    async fn sandbox(name: &str, signed_in: bool) -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-home-feed-{name}-{}",
            std::process::id()
        ));
        let me = paths.account(ME);
        if signed_in {
            let session =
                Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste)
                    .unwrap();
            me.admit_session(session.created_at).unwrap();
            secrets.session_of(&me).save(&session).unwrap();
            Registry::update(&paths, |registry| {
                registry.upsert(ME, "me", Epoch::new(1));
                registry.active = Some(ME);
            })
            .unwrap();
        }
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            limits: OpenConfig {
                max_wait: None,
                spend_alone: true,
            },
            ..EngineConfig::new(paths, secrets.clone())
        })
        .await
        .unwrap()
        .engine;
        Sandbox {
            _tmp: tmp,
            engine,
            me,
            secrets,
        }
    }

    #[tokio::test]
    async fn without_a_session_it_refuses_with_no_session() {
        let sandbox = sandbox("no-session", false).await;
        let refused = sandbox
            .engine
            .run::<HomeFeed>(Call::quiet(Who::Active), Request::default())
            .await
            .expect_err("no session");
        assert_eq!(refused.kind(), Outcome::NoSession);
    }

    #[tokio::test]
    async fn in_a_cooldown_it_refuses_before_opening_the_account() {
        let sandbox = sandbox("cooldown", true).await;
        crate::session::budget::start_cooldown_for_test(
            &sandbox.me,
            "throttled",
            std::time::Duration::from_secs(7_200),
        )
        .unwrap();
        let _held = crate::store::fs_security::try_lock_file(&sandbox.me.spend_lock())
            .unwrap()
            .expect("nothing else holds it");
        for by in [By::Person, By::Agent] {
            let call = Call {
                by,
                ..Call::quiet(Who::Active)
            };
            let refused = sandbox
                .engine
                .run::<HomeFeed>(call, Request::default())
                .await
                .expect_err("refused in cooldown before spend.lock");
            assert_eq!(refused.kind(), Outcome::RateLimited);
            assert!(refused.doc.cooldown_until.is_some());
        }
    }
}
