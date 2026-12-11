//! `story_viewer`: what the app's viewer opens from an account's page, the
//! stories it has up or one of its highlights with those around it in the
//! tray (`actions::viewer`). **One request, and no profile is read**: the
//! page the viewer is opened from already holds the account's name, its pk
//! and its tray, where `stories` and `highlights` read the profile first.
//! **Opening a story or a highlight does not mark it as seen**, and it asks
//! no consent, as `stories` asks none. Refused in a cooldown before the
//! account is opened (`WhenHeld::Refuse`).

use serde::Serialize;
use snob_core::Pk;

use crate::actions::lists::target;
use crate::actions::viewer::{self, Open, Opened};
use crate::api::{Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct StoryViewer;

/// Whose viewer, and what it is opened on.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account's name, as its page holds it.
    pub target: String,
    /// Its pk, which the page holds.
    pub known: Pk,
    pub open: Open,
    /// A read after another of the same viewer, which takes a step first,
    /// as the pages of a list do.
    pub follows: bool,
}

impl UseCase for StoryViewer {
    const SPEC: Spec = Spec {
        name: "story_viewer",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::No(
                "a viewer is opened from a page that holds the account's pk and its tray: \
                 `snob stories` and `snob highlights` read the same reels by the account's name",
            ),
            mcp: Offer::No(
                "a viewer is opened from a page that holds the account's pk and its tray: \
                 `snob_stories` and `snob_highlights` answer the same reels by the account's name",
            ),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = Opened;

    fn run(mut cx: Cx, request: Request) -> Run<Opened> {
        Box::pin(async move {
            let username = target::clean(&request.target);
            if !snob_core::model::possible_username(username) {
                return Err(anyhow::anyhow!("that is no account's name; nothing was sent").into());
            }
            let app = cx.account()?;
            let opened =
                viewer::open(&app, username, request.known, request.open, request.follows).await?;
            match opened {
                Some(opened) if !app.cancel().is_canceled() => Ok(opened),
                _ => Err(Failure::interrupted()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{Call, Engine, Who};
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
            "snob-ig-test-story-viewer-{name}-{}",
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

    fn stories_of(target: &str) -> Request {
        Request {
            target: target.into(),
            known: Pk::new(9001),
            open: Open::Stories,
            follows: false,
        }
    }

    #[tokio::test]
    async fn without_a_session_a_viewer_refuses_with_no_session() {
        let sandbox = sandbox("no-session", false).await;
        let refused = sandbox
            .engine
            .run::<StoryViewer>(Call::quiet(Who::Active), stories_of("someone"))
            .await
            .expect_err("no session");
        assert_eq!(refused.kind(), Outcome::NoSession);
    }

    #[tokio::test]
    async fn in_a_cooldown_a_viewer_refuses_before_opening_the_account() {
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
        let highlight = Request {
            open: Open::Highlight {
                id: "highlight:1".into(),
                tray: vec!["highlight:1".into()],
            },
            ..stories_of("someone")
        };
        for request in [stories_of("someone"), highlight] {
            let refused = sandbox
                .engine
                .run::<StoryViewer>(Call::quiet(Who::Active), request)
                .await
                .expect_err("refused in cooldown before spend.lock");
            assert_eq!(refused.kind(), Outcome::RateLimited);
            assert!(refused.doc.cooldown_until.is_some());
        }
    }

    /// A name no account can have is refused before the account is opened:
    /// it would be part of the address the read is sent from.
    #[tokio::test]
    async fn a_name_no_account_has_is_refused_with_nothing_opened() {
        let sandbox = sandbox("name", true).await;
        let _held = crate::store::fs_security::try_lock_file(&sandbox.me.spend_lock())
            .unwrap()
            .expect("nothing else holds it");
        for name in ["", "..", "some/one", "a name"] {
            let refused = sandbox
                .engine
                .run::<StoryViewer>(Call::quiet(Who::Active), stories_of(name))
                .await
                .expect_err("no such name");
            assert_eq!(refused.kind(), Outcome::Error, "{name}");
            assert!(
                refused.doc.message.contains("no account's name"),
                "{:?}",
                refused.doc
            );
        }
    }
}
