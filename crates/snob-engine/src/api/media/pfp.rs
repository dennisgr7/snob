//! `pfp`: an account's profile picture at the best size the web serves
//! (`actions::profile`), saved into a directory when one is given, under
//! `<account>-<digest>` and never over a file there. **An agent is told the
//! file's name and never where it is on this computer** (`Cx::by`).
//! **Refused in a cooldown before the account is opened**
//! (`WhenHeld::Refuse`).

use std::path::PathBuf;

use serde::Serialize;

use crate::actions::media;
use crate::actions::profile::{self, Pictured};
use crate::actions::whose::Whose;
use crate::api::{By, Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Pfp;

/// Whose picture, and the directory it is saved into.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed.
    pub target: String,
    /// The directory the picture is saved into, made when it is not there;
    /// `None` saves nothing, and the front has the picture itself.
    pub into: Option<PathBuf>,
}

impl UseCase for Pfp {
    const SPEC: Spec = Spec {
        name: "pfp",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("the app saves the picture its page already shows: ProfilePage"),
        },
    };
    type Request = Request;
    type Out = Pictured;

    fn run(mut cx: Cx, request: Request) -> Run<Pictured> {
        let by = cx.by();
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, Some(&request.target)).await?;
            let picture = profile::picture_named(app.client(), &whose.typed, whose.known).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let saved = match request.into {
                None => None,
                Some(dir) => {
                    let username = picture.username.clone();
                    let bytes = picture.bytes.clone();
                    // A megabyte written while the engine's one thread has
                    // other calls to answer.
                    let mut saved = tokio::task::spawn_blocking(move || {
                        let outcome = media::save_picture(&username, &bytes, &dir);
                        if by == By::Agent {
                            outcome.map_err(|error| media::without_dir_error(error, &dir))
                        } else {
                            outcome
                        }
                    })
                    .await
                    .map_err(anyhow::Error::from)??;
                    if by == By::Agent {
                        saved.directory = None;
                    }
                    Some(saved)
                }
            };
            Ok(Pictured { picture, saved })
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Pfp>())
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
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-pfp-{name}-{}", std::process::id()));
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
    async fn without_a_session_pfp_refuses_with_no_session() {
        let sandbox = sandbox("no-session", false).await;
        let refused = sandbox
            .engine
            .run::<Pfp>(
                Call::quiet(Who::Active),
                Request {
                    target: "someone".into(),
                    into: None,
                },
            )
            .await
            .expect_err("no session");
        assert_eq!(refused.kind(), ExitCode::NoSession);
    }

    #[tokio::test]
    async fn in_a_cooldown_pfp_refuses_before_opening_the_account() {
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
        for (by, into) in [
            (By::Person, None),
            (By::Agent, Some(PathBuf::from("/tmp/pfp-agent-out"))),
        ] {
            let call = Call {
                by,
                ..Call::quiet(Who::Active)
            };
            let refused = sandbox
                .engine
                .run::<Pfp>(
                    call,
                    Request {
                        target: "someone".into(),
                        into,
                    },
                )
                .await
                .expect_err("refused in cooldown before spend.lock");
            assert_eq!(refused.kind(), ExitCode::RateLimited);
            assert!(refused.doc.cooldown_until.is_some());
        }
    }
}
