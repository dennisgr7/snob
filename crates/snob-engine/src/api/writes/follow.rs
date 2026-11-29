//! `follow` and `unfollow`: one account, asked first. **Checked from files
//! before anything is read** (the session, its CSRF token, a cooldown, and
//! for an agent the day's cap on its writes); an agent's act is recorded
//! under its verb once that check let it through, before the profile is
//! read. A follow the stored following list already holds is answered from
//! it, with nothing asked or sent, where nobody can be asked.

use serde::Serialize;
use snob_core::doc::writes::Followed;

use crate::actions::writes::follow::{self, Asker, Gate, Verb};
use crate::api::{
    About, Act, Ahead, AskAt, Before, By, Cx, Entry, Failure, Fronts, Offer, Question, Run, Sends,
    Spec, UseCase, Viewer, WhenHeld,
};
use crate::runtime::exit::{ExitCode, ExitError};
use crate::runtime::mcp_acts;

pub struct Follow;

/// One account to follow or unfollow.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub verb: Verb,
    /// The account, by its username, as typed.
    pub target: String,
    /// The day's cap on an agent's writes, as the server that asks for the
    /// yes was started with, so a write past it is refused before anybody
    /// is asked. `None`: the default cap (`mcp_acts::WRITES_A_DAY`).
    pub writes_a_day: Option<u32>,
}

impl UseCase for Follow {
    const SPEC: Spec = Spec {
        name: "follow",
        sends: Sends::Writes,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            app: Offer::No("the app offers no follow or unfollow: its one write is a reel's like"),
            ..Fronts::ALL
        },
    };
    type Request = Request;
    type Out = Followed;

    /// `mcp_acts` counts a write by its verb.
    fn act(request: &Request) -> Act {
        Act {
            action: request.verb.present(),
            target: Some(request.target.clone()),
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Followed>, Failure> {
        refuse_unless_a_username(&request.target)?;
        let viewer = before
            .viewer()
            .ok_or_else(crate::runtime::sentences::no_session)?;
        let cleared = cleared(before, viewer, request.writes_a_day, |gate| {
            follow::clear_ahead(gate, request.verb)
        })?;
        // Where somebody can be asked, the profile is read and they are
        // asked about it; where nobody can, the stored list spares the
        // question.
        if !before.can_ask()
            && let Some(settled) =
                follow::answered_as_stored(&cleared, request.verb, &request.target, viewer)?
        {
            return Ok(Ahead::Settled(settled));
        }
        Ok(Ahead::Ask {
            question: Question {
                text: follow::question_ahead(request.verb, &request.target),
                warning: None,
                about: About::Write,
            },
            at: AskAt::Inside,
        })
    }

    fn run(mut cx: Cx, request: Request) -> Run<Followed> {
        Box::pin(async move {
            let mut app = cx.account()?;
            let profile = follow::profile_of(&app, &request.target).await?;
            // Named by its pk as soon as it is known, so an act whose write
            // then fails is audited by the account it was about.
            cx.resolved(&app, profile.id);
            let done = follow::write(&mut app, request.verb, profile, cx.given()).await?;
            Ok(follow::followed(request.verb, &done, app.viewer()))
        })
    }
}

/// **A target that cannot be a username is refused before anything else**,
/// so nothing a front was handed reaches the question or the record of an
/// agent's act but a name Instagram could give.
fn refuse_unless_a_username(target: &str) -> Result<(), Failure> {
    if snob_core::model::possible_username(target) {
        return Ok(());
    }
    Err(anyhow::Error::from(ExitError::new(
        ExitCode::Error,
        "that cannot be an Instagram username (letters, digits, '.' and '_', at most 30), so \
         nothing was asked or sent",
    ))
    .into())
}

/// What `check` makes of the write's [`Gate`] for the account `viewer`, as
/// the call's caller asks: a person, or an agent capped at `writes_a_day`.
pub(super) fn cleared<T>(
    before: &Before<'_>,
    viewer: &Viewer,
    writes_a_day: Option<u32>,
    check: impl FnOnce(&Gate<'_>) -> anyhow::Result<T>,
) -> Result<T, Failure> {
    let engine = before.engine();
    let paths = engine.paths().account(viewer.pk);
    let secrets = engine.secrets().session_of(&paths);
    let asker = match before.by() {
        By::Person => Asker::Person,
        By::Agent => Asker::Agent {
            writes_a_day: writes_a_day.unwrap_or(mcp_acts::WRITES_A_DAY),
        },
    };
    let gate = Gate {
        secrets: &secrets,
        paths: &paths,
        asker,
        // The transport says a request leaves from the browser, and a client
        // built now would take it: a test build pointed off the site sends
        // without one unless told to go through it.
        from_a_browser: engine.sends_from_a_browser()
            && crate::runtime::ig::a_client_would_use_a_page(),
        max_wait: engine.limits().max_wait,
    };
    Ok(check(&gate)?)
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Follow>())
}

#[cfg(test)]
mod tests {
    use snob_core::doc::error::Reason;
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{AgentYes, Call, Engine, Via, Who, Yes};
    use crate::engine::{EngineConfig, Transport};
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

    /// An engine that sends nothing, signed in as `ME`, whose session has a
    /// CSRF token when `writes`.
    async fn sandbox(name: &str, writes: bool) -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-writes-{name}-{}",
            std::process::id()
        ));
        let me = paths.account(ME);
        let mut session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        if writes {
            session.csrftoken = Some("token".into());
        }
        me.admit_session(session.created_at).unwrap();
        secrets.session_of(&me).save(&session).unwrap();
        Registry::update(&paths, |registry| {
            registry.upsert(ME, "me", Epoch::new(1));
            registry.active = Some(ME);
        })
        .unwrap();
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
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

    /// The acts recorded on the account, by verb and target.
    fn acts(me: &AccountPaths) -> Vec<(String, Option<String>)> {
        let store = crate::store::db::Store::open(me).unwrap();
        crate::store::db::mcp_acts::last_day(store.conn(), snob_core::clock::now_ms())
            .unwrap()
            .into_iter()
            .map(|act| (act.action, act.target_name))
            .collect()
    }

    /// A call an agent was told yes to through a client, capped at `cap`.
    fn agents(cap: u32) -> Call {
        Call {
            by: By::Agent,
            ..Call::quiet(Who::Active).with_yes(Yes::Agent(AgentYes {
                via: Via::Chat,
                client: Some("a client".into()),
                writes_a_day: cap,
                bound_to: ME,
            }))
        }
    }

    fn of(verb: Verb, cap: u32) -> Request {
        Request {
            verb,
            target: "@someone".into(),
            writes_a_day: Some(cap),
        }
    }

    #[tokio::test]
    async fn an_unfollow_is_recorded_as_an_unfollow() {
        let sandbox = sandbox("unfollow", true).await;
        // Nothing can be sent from this engine: the act is recorded, then
        // the profile's read is refused.
        let _ = sandbox
            .engine
            .run::<Follow>(agents(10), of(Verb::Unfollow, 10))
            .await;
        assert_eq!(
            acts(&sandbox.me),
            [("unfollow".to_string(), Some("someone".to_string()))]
        );
    }

    #[tokio::test]
    async fn a_write_at_its_cap_sends_nothing_and_records_one_attempt() {
        let sandbox = sandbox("cap", true).await;
        let _ = sandbox
            .engine
            .run::<Follow>(agents(1), of(Verb::Follow, 1))
            .await;
        assert_eq!(acts(&sandbox.me).len(), 1, "the attempt counts");

        let ahead = sandbox
            .engine
            .ahead::<Follow>(&agents(1), &of(Verb::Unfollow, 1));
        let refused = ahead.err().expect("refused before anybody is asked");
        assert_eq!(refused.reason(), Some(Reason::McpWriteCap));
        let refused = sandbox
            .engine
            .run::<Follow>(agents(1), of(Verb::Unfollow, 1))
            .await
            .expect_err("past the cap");
        assert_eq!(refused.reason(), Some(Reason::McpWriteCap));
        assert!(refused.doc.retry_at.is_some());
        assert_eq!(acts(&sandbox.me).len(), 1, "a refused write is no act");

        // A person's write is never an agent's, and counts toward no cap.
        let person = sandbox
            .engine
            .ahead::<Follow>(&Call::quiet(Who::Active), &of(Verb::Unfollow, 1));
        assert!(matches!(
            person,
            Ok(Ahead::Ask {
                at: AskAt::Inside,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn a_target_that_cannot_be_a_username_is_refused_before_anything_else() {
        let sandbox = sandbox("not-a-name", true).await;
        let long = "a".repeat(31);
        for target in [
            "",
            "@",
            "..",
            "some one",
            "a/b",
            "x\nFollow @me too?",
            &long,
        ] {
            let request = Request {
                verb: Verb::Follow,
                target: target.to_string(),
                writes_a_day: Some(10),
            };
            for call in [agents(10), Call::quiet(Who::Active)] {
                let refused = sandbox
                    .engine
                    .ahead::<Follow>(&call, &request)
                    .err()
                    .expect("refused before anybody is asked");
                assert_eq!(refused.kind(), ExitCode::Error, "{target:?}");
                assert!(
                    target.is_empty() || !refused.doc.message.contains(target),
                    "the refusal does not say back what it was handed: {refused:?}"
                );
            }
            let refused = sandbox
                .engine
                .run::<Follow>(agents(10), request)
                .await
                .expect_err("refused");
            assert_eq!(refused.kind(), ExitCode::Error, "{target:?}");
        }
        assert!(acts(&sandbox.me).is_empty(), "nothing recorded");
        assert!(
            sandbox
                .engine
                .ahead::<Follow>(&agents(10), &of(Verb::Follow, 10))
                .is_ok(),
            "\"@someone\" is a name"
        );
    }

    #[tokio::test]
    async fn a_write_the_gate_refuses_records_no_act() {
        // No CSRF token, and no browser to write from.
        let tokenless = sandbox("no-token", false).await;
        let refused = tokenless
            .engine
            .run::<Follow>(agents(10), of(Verb::Follow, 10))
            .await
            .expect_err("no token");
        assert_eq!(refused.kind(), ExitCode::NoSession);
        assert!(acts(&tokenless.me).is_empty());

        // A like has no path without the browser.
        let sandbox = sandbox("like-no-browser", true).await;
        let refused = sandbox
            .engine
            .run::<super::super::Like>(
                agents(10),
                super::super::like::Request {
                    verb: crate::actions::writes::like::Verb::Like,
                    reel: "DAbCdEfGhIj".into(),
                    writes_a_day: Some(10),
                },
            )
            .await
            .expect_err("no browser");
        assert!(refused.doc.message.contains("browser"), "{refused:?}");
        assert!(acts(&sandbox.me).is_empty());

        // A cooldown.
        crate::runtime::budget::start_cooldown_for_test(
            &sandbox.me,
            "throttled",
            std::time::Duration::from_secs(7_200),
        )
        .unwrap();
        let refused = sandbox
            .engine
            .run::<Follow>(agents(10), of(Verb::Unfollow, 10))
            .await
            .expect_err("a cooldown");
        assert_eq!(refused.kind(), ExitCode::RateLimited);
        assert!(acts(&sandbox.me).is_empty());
    }
}
