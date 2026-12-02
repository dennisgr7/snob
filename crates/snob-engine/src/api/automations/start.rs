//! `watch start`: a run of one automation, started now, out of this process.
//! **One that cannot run is refused ahead, before anybody is asked and with
//! nothing started**, on every front, and so is any run by an engine with no
//! binary to start it with (`no_helper`). Only an agent needs a yes.

use std::ffi::OsString;

use serde::Serialize;
use snob_core::doc::automations::Started;

use crate::api::{
    About, Ahead, AskAt, Before, Cx, Entry, Failure, Fronts, Question, Run, Sends, Spec, UseCase,
    WhenHeld,
};
use crate::automation::automations::library;

pub struct AutomationStart;

/// Which automation, and the front's own flags its run is started with.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {
    /// The automation's id, as the listing gives it.
    pub id: String,
    /// The front's settings the run takes after the engine's
    /// (`Helper::globals`): the command line's (`--no-keyring`, the trust),
    /// which hands the engine none. Empty on every other front.
    pub flags: Vec<OsString>,
}

/// What a run is called where it is refused.
const DOING: &str = "a run of an automation";

impl UseCase for AutomationStart {
    /// **It sends nothing itself**: the run it starts reads on its own,
    /// each account it reads held to its own cooldown, as any run on a
    /// schedule is.
    const SPEC: Spec = Spec {
        name: "automation_start",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = Started;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Started>, Failure> {
        let engine = before.engine();
        let automation = library::ready(engine.paths(), &request.id)?;
        engine.helper_needed(DOING)?;
        Ok(Ahead::Ask {
            question: Question {
                text: library::question(&automation.id),
                warning: None,
                about: About::Automation,
            },
            at: AskAt::OfAnAgent,
        })
    }

    fn run(cx: Cx, request: Request) -> Run<Started> {
        let engine = cx.engine().clone();
        let account = cx.viewer().map(|viewer| viewer.pk);
        Box::pin(async move {
            engine.helper_needed(DOING)?;
            Ok(library::start(
                engine.paths(),
                &request.id,
                account,
                &request.flags,
            )?)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<AutomationStart>())
}

#[cfg(test)]
mod tests {
    use snob_core::automation::{Account, Automation, Read, Step};
    use snob_core::doc::error::Reason;

    use super::*;
    use crate::api::{By, Call, Engine, Who};
    use crate::engine::{EngineConfig, Helper, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    /// An engine of its own directory, with a binary to start runs with
    /// or none, that starts nothing whatever it is asked.
    async fn sandbox(name: &str, helper: bool) -> (tempfile::TempDir, Engine) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-automation-start-{name}-{}",
            std::process::id()
        ));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            helper: helper.then(|| Helper {
                program: tmp.path().join("no-such-snob"),
                globals: Vec::new(),
                owner_globals: Vec::new(),
            }),
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;
        (tmp, engine)
    }

    fn by_hand(id: &str) -> Automation {
        let mut automation = Automation::new(id, "By hand");
        let trigger = automation.insert(Step::Manual {}, (0, 0));
        let fans = automation.insert(
            Step::Read {
                account: Some(Account::own(None)),
                what: Read::Fans,
                changes: None,
            },
            (300, 0),
        );
        automation.connect(trigger, fans).unwrap();
        automation
    }

    fn by(by: By) -> Call {
        Call {
            by,
            ..Call::quiet(Who::Active)
        }
    }

    fn request(id: &str) -> Request {
        Request {
            id: id.into(),
            flags: Vec::new(),
        }
    }

    /// Whoever asks, one with nothing to run, or none of that id, is
    /// refused in the words a start refuses with, before any question.
    #[tokio::test]
    async fn an_automation_that_cannot_run_is_refused_before_anybody_is_asked() {
        let (_tmp, engine) = sandbox("refused", true).await;
        crate::fixtures::save_automation_file(engine.paths(), &Automation::new("abcd0000", "Idle"))
            .unwrap();
        for id in ["abcd0000", "gone"] {
            let ahead = engine.ahead::<AutomationStart>(&by(By::Agent), &request(id));
            let refused = ahead.err().expect("refused ahead");
            let said = refused.error().to_string();
            assert!(
                said.contains("cannot run") || said.contains("there is no automation"),
                "{said}"
            );
            let ran = engine
                .run::<AutomationStart>(by(By::Person), request(id))
                .await;
            assert_eq!(ran.err().map(|f| f.error().to_string()), Some(said));
        }
    }

    /// With no binary to start, a run that could go is refused `no_helper`
    /// on every front, before anybody is asked.
    #[tokio::test]
    async fn with_no_helper_a_run_is_refused_and_nothing_is_started() {
        let (_tmp, engine) = sandbox("no-helper", false).await;
        crate::fixtures::save_automation_file(engine.paths(), &by_hand("abcd5678")).unwrap();
        let ahead = engine.ahead::<AutomationStart>(&by(By::Agent), &request("abcd5678"));
        assert_eq!(ahead.err().and_then(|f| f.reason()), Some(Reason::NoHelper));
        let ran = engine
            .run::<AutomationStart>(by(By::Person), request("abcd5678"))
            .await;
        assert_eq!(ran.err().and_then(|f| f.reason()), Some(Reason::NoHelper));
        assert!(
            crate::automation::automations::runs(
                engine.paths(),
                "abcd5678",
                5,
                snob_core::clock::now()
            )
            .unwrap()
            .is_empty()
        );
    }

    /// One that can run asks an agent, in snob's words, and nobody else.
    #[tokio::test]
    async fn only_an_agent_is_asked_before_a_run() {
        let (_tmp, engine) = sandbox("asks", true).await;
        crate::fixtures::save_automation_file(engine.paths(), &by_hand("abcd5678")).unwrap();
        let Ok(Ahead::Ask { question, at }) =
            engine.ahead::<AutomationStart>(&by(By::Agent), &request("abcd5678"))
        else {
            panic!("an agent is asked");
        };
        assert_eq!(at, AskAt::OfAnAgent);
        assert_eq!(question.about, About::Automation);
        assert_eq!(question.text, library::question("abcd5678"));
        let refused = engine
            .run::<AutomationStart>(by(By::Agent), request("abcd5678"))
            .await;
        assert_eq!(
            refused.err().and_then(|f| f.reason()),
            Some(Reason::ConsentRequired)
        );
    }
}
