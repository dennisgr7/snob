//! `follow` and `unfollow`: one account, asked first at the terminal, an
//! agent's as what agents may do says, the app's press its own yes. **Checked from files
//! before anything is read** (the session, its CSRF token, a cooldown, and
//! for an agent the day's cap on its writes); an agent's act is recorded
//! under its verb once that check let it through, before the profile is
//! read. A follow the stored following list already holds is answered from
//! it, with nothing asked or sent, where nobody can be asked.

use serde::Serialize;
use snob_core::doc::mcp::{AgentAction, Permission};
use snob_core::doc::writes::Followed;

use crate::actions::writes::facts;
use crate::actions::writes::follow::{self, Asker, Cleared, Gate, Verb};
use crate::api::{
    About, Act, Ahead, AskAt, Before, By, Cx, Failure, Fronts, Offer, Question, Run, Sends, Spec,
    UseCase, Viewer, WhenHeld,
};
use crate::foundations::exit::ExitError;
use snob_core::outcome::Outcome;

pub struct Follow;

/// One account to follow or unfollow.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub verb: Verb,
    /// The account, by its username, as typed.
    pub target: String,
    /// Pressed by a person in the app: refused at once when the write
    /// bucket would hold it (`follow::refuse_a_long_wait`), where the CLI's
    /// waits.
    #[serde(skip)]
    pub pressed: bool,
}

impl UseCase for Follow {
    const SPEC: Spec = Spec {
        name: "follow",
        sends: Sends::Writes,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            app: Offer::Yes,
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

    /// An unfollow may turn out to withdraw a request, which only the
    /// profile read in `run` tells.
    fn agents_actions(request: &Request) -> &'static [AgentAction] {
        match request.verb {
            Verb::Follow => &[AgentAction::Follow],
            Verb::Unfollow => &[AgentAction::Unfollow, AgentAction::Withdraw],
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Followed>, Failure> {
        refuse_unless_a_username(&request.target)?;
        let viewer = before
            .viewer()
            .ok_or_else(crate::foundations::sentences::no_session)?;
        let (cleared, stored, budget) = cleared(before, viewer, |gate| {
            let cleared = follow::clear_ahead(gate, request.verb)?;
            if request.pressed {
                follow::refuse_a_long_wait(gate.paths)?;
            }
            let stored = facts::account(gate.paths, &cleared.store, viewer.pk, &request.target)?;
            let budget = facts_budget(gate, &cleared)?;
            Ok((cleared, stored, budget))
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
                text: follow::question_ahead(request.verb, &request.target, Some(&stored), budget),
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
            if cx.by() == By::Agent && request.verb == Verb::Unfollow {
                let withdraws = profile.followed_by_viewer != Some(true)
                    && profile.requested_by_viewer == Some(true);
                let action = if withdraws {
                    AgentAction::Withdraw
                } else {
                    AgentAction::Unfollow
                };
                if crate::agents::mcp_server::permission(cx.engine().paths(), action)
                    == Permission::Block
                {
                    return Err(crate::api::run::blocked(action));
                }
            }
            let done = follow::write(&mut app, request.verb, profile, cx.confirmed()).await?;
            Ok(follow::followed(request.verb, &done, app.viewer()))
        })
    }
}

/// **A target that cannot be a username is refused before anything else**,
/// so nothing a front was handed reaches the question or the record of an
/// agent's act but a name Instagram could give.
pub(super) fn refuse_unless_a_username(target: &str) -> Result<(), Failure> {
    if snob_core::model::possible_username(target) {
        return Ok(());
    }
    Err(anyhow::Error::from(
        ExitError::new(
            Outcome::Error,
            "that cannot be an Instagram username (letters, digits, '.' and '_', at most 30), so \
             nothing was asked or sent",
        )
        .with_reason("not_a_username"),
    )
    .into())
}

/// What `check` makes of the write's [`Gate`] for the account `viewer`, as
/// the call's caller asks: a person, or an agent capped at the engine's
/// `writes_a_day`.
pub(super) fn cleared<T>(
    before: &Before<'_>,
    viewer: &Viewer,
    check: impl FnOnce(&Gate<'_>) -> anyhow::Result<T>,
) -> Result<T, Failure> {
    let engine = before.engine();
    let paths = engine.paths().account(viewer.pk);
    let secrets = engine.secrets().session_of(&paths);
    let asker = match before.by() {
        By::Person => Asker::Person,
        By::Agent => Asker::Agent {
            writes_a_day: engine.writes_a_day(),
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
            && crate::foundations::ig::a_client_would_use_a_page(),
        max_wait: engine.limits().max_wait,
    };
    Ok(check(&gate)?)
}

/// The writes an agent has left today, which its question says; none for a
/// person, whose writes no cap counts.
pub(super) fn facts_budget(
    gate: &Gate<'_>,
    cleared: &Cleared,
) -> anyhow::Result<Option<facts::Budget>> {
    match gate.asker {
        Asker::Person => Ok(None),
        Asker::Agent { writes_a_day } => {
            facts::budget(&cleared.store, writes_a_day, snob_core::clock::now_ms()).map(Some)
        }
    }
}

#[cfg(test)]
mod tests {
    use snob_core::doc::error::Reason;
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{AgentYes, Call, Engine, Via, Who, Yes};
    use crate::engine::{EngineConfig, Transport};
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

    /// An engine that sends nothing, signed in as `ME`, whose session has a
    /// CSRF token when `writes`.
    async fn sandbox(name: &str, writes: bool) -> Sandbox {
        sandbox_with_cap(name, writes, crate::agents::mcp_acts::WRITES_A_DAY).await
    }

    async fn sandbox_with_cap(name: &str, writes: bool, writes_a_day: u32) -> Sandbox {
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
            writes_a_day,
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

    /// A call an agent was told yes to through a client.
    fn agents() -> Call {
        Call {
            by: By::Agent,
            ..Call::quiet(Who::Active).with_yes(Yes::Agent(AgentYes {
                via: Via::Chat,
                client: Some("a client".into()),
                agent: None,
                bound_to: ME,
            }))
        }
    }

    fn of(verb: Verb) -> Request {
        Request {
            verb,
            target: "@someone".into(),
            pressed: false,
        }
    }

    #[tokio::test]
    async fn an_unfollow_is_recorded_as_an_unfollow() {
        let sandbox = sandbox("unfollow", true).await;
        // Nothing can be sent from this engine: the act is recorded, then
        // the profile's read is refused.
        let _ = sandbox
            .engine
            .run::<Follow>(agents(), of(Verb::Unfollow))
            .await;
        assert_eq!(
            acts(&sandbox.me),
            [("unfollow".to_string(), Some("someone".to_string()))]
        );
    }

    #[tokio::test]
    async fn a_write_at_its_cap_sends_nothing_and_records_one_attempt() {
        let sandbox = sandbox_with_cap("cap", true, 1).await;
        let _ = sandbox
            .engine
            .run::<Follow>(agents(), of(Verb::Follow))
            .await;
        assert_eq!(acts(&sandbox.me).len(), 1, "the attempt counts");

        let ahead = sandbox
            .engine
            .ahead::<Follow>(&agents(), &of(Verb::Unfollow));
        let refused = ahead.err().expect("refused before anybody is asked");
        assert_eq!(refused.reason(), Some(Reason::McpWriteCap));
        let refused = sandbox
            .engine
            .run::<Follow>(agents(), of(Verb::Unfollow))
            .await
            .expect_err("past the cap");
        assert_eq!(refused.reason(), Some(Reason::McpWriteCap));
        assert!(refused.doc.retry_at.is_some());
        assert_eq!(acts(&sandbox.me).len(), 1, "a refused write is no act");

        // A person's write is never an agent's, and counts toward no cap.
        let person = sandbox
            .engine
            .ahead::<Follow>(&Call::quiet(Who::Active), &of(Verb::Unfollow));
        assert!(matches!(
            person,
            Ok(Ahead::Ask {
                at: AskAt::Inside,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn a_pressed_follow_the_bucket_would_hold_is_refused_before_anything_is_read() {
        use snob_core::budget::RateBudget;
        let sandbox = sandbox("pressed", true).await;
        let pressed = |verb| Request {
            pressed: true,
            ..of(verb)
        };
        let person = Call::quiet(Who::Active);
        assert!(
            sandbox
                .engine
                .ahead::<Follow>(&person, &pressed(Verb::Follow))
                .is_ok(),
            "a bucket with room lets the press go on"
        );
        // The burst of three spent: the next write is a quarter of an hour away.
        drop(crate::store::db::Store::open(&sandbox.me).unwrap());
        let budget = crate::store::db::rate_budget::SqliteRateBudget::open(&sandbox.me).unwrap();
        for _ in 0..3 {
            budget.reserve_write().unwrap();
        }
        for verb in [Verb::Follow, Verb::Unfollow] {
            let refused = sandbox
                .engine
                .ahead::<Follow>(&person, &pressed(verb))
                .err()
                .expect("held past what a press may wait");
            assert_eq!(refused.reason(), Some(Reason::BudgetWait), "{refused:?}");
            assert!(refused.doc.retry_at.is_some());
        }
        assert!(
            sandbox
                .engine
                .ahead::<Follow>(&person, &of(Verb::Follow))
                .is_ok(),
            "the CLI's follow waits as it always has"
        );
        assert!(acts(&sandbox.me).is_empty());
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
                pressed: false,
            };
            for call in [agents(), Call::quiet(Who::Active)] {
                let refused = sandbox
                    .engine
                    .ahead::<Follow>(&call, &request)
                    .err()
                    .expect("refused before anybody is asked");
                assert_eq!(refused.kind(), Outcome::Error, "{target:?}");
                assert_eq!(refused.reason(), Some(Reason::NotAUsername), "{target:?}");
                assert!(
                    target.is_empty() || !refused.doc.message.contains(target),
                    "the refusal does not say back what it was handed: {refused:?}"
                );
            }
            let refused = sandbox
                .engine
                .run::<Follow>(agents(), request)
                .await
                .expect_err("refused");
            assert_eq!(refused.kind(), Outcome::Error, "{target:?}");
            assert_eq!(refused.reason(), Some(Reason::NotAUsername), "{target:?}");
        }
        assert!(acts(&sandbox.me).is_empty(), "nothing recorded");
        assert!(
            sandbox
                .engine
                .ahead::<Follow>(&agents(), &of(Verb::Follow))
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
            .run::<Follow>(agents(), of(Verb::Follow))
            .await
            .expect_err("no token");
        assert_eq!(refused.kind(), Outcome::NoSession);
        assert!(acts(&tokenless.me).is_empty());

        // A like has no path without the browser.
        let sandbox = sandbox("like-no-browser", true).await;
        let refused = sandbox
            .engine
            .run::<super::super::Like>(
                agents(),
                super::super::like::Request {
                    verb: crate::actions::writes::like::Verb::Like,
                    reel: "DAbCdEfGhIj".into(),
                },
            )
            .await
            .expect_err("no browser");
        assert!(refused.doc.message.contains("browser"), "{refused:?}");
        assert!(acts(&sandbox.me).is_empty());

        // A cooldown.
        crate::session::budget::start_cooldown_for_test(
            &sandbox.me,
            "throttled",
            std::time::Duration::from_secs(7_200),
        )
        .unwrap();
        let refused = sandbox
            .engine
            .run::<Follow>(agents(), of(Verb::Unfollow))
            .await
            .expect_err("a cooldown");
        assert_eq!(refused.kind(), Outcome::RateLimited);
        assert!(acts(&sandbox.me).is_empty());
    }
}
