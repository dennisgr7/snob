//! `highlights`: the reels an account kept on its profile, its tray or what
//! one of its highlights holds (`actions::highlights`). **Reading a
//! highlight does not mark it as seen**, a private account the viewer does
//! not follow is told apart from one with nothing kept, and on an empty
//! tray a highlight's number is set aside. **Refused in a cooldown before
//! the account is opened** (`WhenHeld::Refuse`).

use serde::Serialize;

use crate::actions::highlights::{self, Listed};
use crate::actions::whose::Whose;
use crate::api::{Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Highlights;

/// Whose highlights, and which one is looked into.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// A highlight by its number in the tray, from 1; `None` is the tray.
    pub highlight: Option<usize>,
    /// A small picture of each highlight's cover, or of each item, beside
    /// the listing.
    pub pictures: bool,
}

impl UseCase for Highlights {
    const SPEC: Spec = Spec {
        name: "highlights",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app reads an account's tray with its page (ProfilePage) and a highlight's \
                 items from the tray that page holds: StoryViewer",
            ),
        },
    };
    type Request = Request;
    type Out = Listed;

    fn run(mut cx: Cx, request: Request) -> Run<Listed> {
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, request.target.as_deref()).await?;
            let listed = highlights::read(
                &app,
                &whose.typed,
                app.viewer().pk,
                whose.known,
                request.highlight,
                || app.cancel().is_canceled(),
            )
            .await?
            .ok_or_else(Failure::interrupted)?;
            if !request.pictures {
                return Ok(listed);
            }
            Ok(highlights::pictured(&app, listed).await?)
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{By, Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::session::app::OpenConfig;
    use crate::store::paths::{AccountPaths, AppPaths};
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;
    use snob_core::outcome::Outcome;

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
            "snob-ig-test-highlights-{name}-{}",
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
    async fn without_a_session_highlights_refuses_with_no_session() {
        let sandbox = sandbox("no-session", false).await;
        let refused = sandbox
            .engine
            .run::<Highlights>(
                Call::quiet(Who::Active),
                Request {
                    target: None,
                    highlight: None,
                    pictures: false,
                },
            )
            .await
            .expect_err("no session");
        assert_eq!(refused.kind(), Outcome::NoSession);
    }

    #[tokio::test]
    async fn in_a_cooldown_highlights_refuses_before_opening_the_account() {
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
        for (by, highlight) in [(By::Person, None), (By::Agent, Some(1))] {
            let call = Call {
                by,
                ..Call::quiet(Who::Active)
            };
            let refused = sandbox
                .engine
                .run::<Highlights>(
                    call,
                    Request {
                        target: Some("someone".into()),
                        highlight,
                        pictures: false,
                    },
                )
                .await
                .expect_err("refused in cooldown before spend.lock");
            assert_eq!(refused.kind(), Outcome::RateLimited);
            assert!(refused.doc.cooldown_until.is_some());
        }
    }
}
