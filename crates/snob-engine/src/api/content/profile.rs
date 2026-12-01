//! `profile`: an account as its page shows it. Its profile, its tray and,
//! for another account, the accounts the viewer follows that follow it, and
//! its stories when asked; the views' cache keeps what was read. **Refused in
//! a cooldown before the account is opened**, so no browser starts
//! (`WhenHeld::Refuse`). What it costs is `actions::profile`'s to say.

use serde::Serialize;
use snob_core::Pk;

use crate::actions::profile::{self, MutualPolicy, Read, Reads};
use crate::actions::whose::Whose;
use crate::api::{Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Profile;

/// Whose page, and what is read beside the profile.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed; `None` is the viewer's own.
    pub target: Option<String>,
    pub mutual: MutualPolicy,
    /// The reel of stories up; without it the profile alone says whether a
    /// story is up.
    pub stories: bool,
    /// `target`'s pk when the front already holds it (a page opened from a
    /// list), which spares the look-up of the name; else the one this
    /// computer knows of it, if any.
    pub known: Option<Pk>,
}

impl UseCase for Profile {
    const SPEC: Spec = Spec {
        name: "profile",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app reads a profile as its page draws it, its pictures kept as files: \
                 ProfilePage",
            ),
        },
    };
    type Request = Request;
    type Out = Read;

    fn run(mut cx: Cx, request: Request) -> Run<Read> {
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, request.target.as_deref()).await?;
            let known = match request.target {
                Some(_) => request.known.or(whose.known),
                None => whose.known,
            };
            let reads = Reads {
                mutual: request.mutual,
                stories: request.stories,
            };
            let read = profile::read(&app, &whose.typed, reads, known).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            Ok(Read {
                profile: read,
                requests: app.client().pacer().spent(),
            })
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Profile>())
}

#[cfg(test)]
mod tests {
    use snob_core::Epoch;
    use snob_core::session::{Session, SessionOrigin};

    use super::*;
    use crate::api::{By, Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::foundations::exit::ExitCode;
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

    /// An engine that sends nothing, signed in as `ME`, each read holding
    /// the account's `spend.lock`.
    async fn sandbox() -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-profile-{}", std::process::id()));
        let me = paths.account(ME);
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        me.admit_session(session.created_at).unwrap();
        secrets.session_of(&me).save(&session).unwrap();
        Registry::update(&paths, |registry| {
            registry.upsert(ME, "me", Epoch::new(1));
            registry.active = Some(ME);
        })
        .unwrap();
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

    /// A cooldown refuses the read as each front makes it (the command
    /// line's of the viewer's own page, an agent's of another's, the app's
    /// of a page it holds the pk of) **before the account is opened**: the
    /// held `spend.lock` would refuse it as busy, and no client, browser or
    /// request comes of it. The command line and MCP are held to the same
    /// against a fake Instagram in `snob-cli`'s `parity::profile`.
    #[tokio::test]
    async fn in_a_cooldown_a_profile_read_sends_nothing_on_every_front() {
        let sandbox = sandbox().await;
        crate::session::budget::start_cooldown_for_test(
            &sandbox.me,
            "throttled",
            std::time::Duration::from_secs(7_200),
        )
        .unwrap();
        let _held = crate::store::fs_security::try_lock_file(&sandbox.me.spend_lock())
            .unwrap()
            .expect("nothing else holds it");
        let agent = Call {
            by: By::Agent,
            ..Call::quiet(Who::Pk(ME))
        };
        let reads = [
            (
                "cli",
                Call::quiet(Who::Active),
                Request {
                    target: None,
                    mutual: MutualPolicy::WalkNow,
                    stories: true,
                    known: None,
                },
            ),
            (
                "mcp",
                agent,
                Request {
                    target: Some("someone".into()),
                    mutual: MutualPolicy::WalkNow,
                    stories: true,
                    known: None,
                },
            ),
            (
                "app",
                Call::quiet(Who::Pk(ME)),
                Request {
                    target: Some("someone".into()),
                    mutual: MutualPolicy::Defer,
                    stories: false,
                    known: Some(Pk::new(7)),
                },
            ),
        ];
        for (front, call, request) in reads {
            let refused = sandbox
                .engine
                .run::<Profile>(call, request)
                .await
                .expect_err("a cooldown refuses");
            assert_eq!(refused.kind(), ExitCode::RateLimited, "{front}: {refused}");
            assert!(refused.doc.cooldown_until.is_some(), "{front}");
            assert!(
                refused.doc.message.ends_with("no request can be made"),
                "{front}: {}",
                refused.doc.message
            );
        }
    }
}
