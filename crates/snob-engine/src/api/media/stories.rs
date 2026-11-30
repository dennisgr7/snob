//! `stories`: what an account has up right now, its profile and then its
//! reel (`actions::stories`). **Reading a story does not mark it as seen**,
//! and it asks no consent: a story is what its account shows whoever opens
//! the profile. **Refused in a cooldown before the account is opened**
//! (`WhenHeld::Refuse`).

use serde::Serialize;

use crate::actions::media;
use crate::actions::stories::{self, Listed};
use crate::actions::whose::Whose;
use crate::api::{Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Stories;

/// Whose stories.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// A small picture of each story beside the listing.
    pub pictures: bool,
}

impl UseCase for Stories {
    const SPEC: Spec = Spec {
        name: "stories",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("the app reads an account's stories with its page: ProfilePage"),
        },
    };
    type Request = Request;
    type Out = Listed;

    fn run(mut cx: Cx, request: Request) -> Run<Listed> {
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, request.target.as_deref()).await?;
            let stories = stories::named(app.client(), &whose.typed, whose.known).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let pictures = if request.pictures {
                let thumbs = stories
                    .items
                    .iter()
                    .enumerate()
                    .map(|(index, story)| (index + 1, story.thumb.clone()))
                    .collect();
                media::small_pictures(app.client(), thumbs).await?
            } else {
                Vec::new()
            };
            Ok(Listed { stories, pictures })
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Stories>())
}

#[cfg(test)]
mod tests {
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{By, Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::runtime::app::OpenConfig;
    use crate::runtime::exit::ExitCode;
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
            "snob-ig-test-stories-{name}-{}",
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
    async fn without_a_session_stories_refuses_with_no_session() {
        let sandbox = sandbox("no-session", false).await;
        let refused = sandbox
            .engine
            .run::<Stories>(
                Call::quiet(Who::Active),
                Request {
                    target: None,
                    pictures: false,
                },
            )
            .await
            .expect_err("no session");
        assert_eq!(refused.kind(), ExitCode::NoSession);
    }

    #[tokio::test]
    async fn in_a_cooldown_stories_refuses_before_opening_the_account() {
        let sandbox = sandbox("cooldown", true).await;
        crate::runtime::budget::start_cooldown_for_test(
            &sandbox.me,
            "throttled",
            std::time::Duration::from_secs(7_200),
        )
        .unwrap();
        let _held = crate::store::fs_security::try_lock_file(&sandbox.me.spend_lock())
            .unwrap()
            .expect("nothing else holds it");
        for (by, pictures) in [(By::Person, false), (By::Agent, true)] {
            let call = Call {
                by,
                ..Call::quiet(Who::Active)
            };
            let refused = sandbox
                .engine
                .run::<Stories>(
                    call,
                    Request {
                        target: Some("someone".into()),
                        pictures,
                    },
                )
                .await
                .expect_err("refused in cooldown before spend.lock");
            assert_eq!(refused.kind(), ExitCode::RateLimited);
            assert!(refused.doc.cooldown_until.is_some());
        }
    }
}
