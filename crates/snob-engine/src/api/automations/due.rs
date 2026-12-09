//! The app's look at the schedules: `snob watch once --when-due` started out
//! of this process, which decides what is due, so asking when nothing is costs
//! nothing. Refused with no `snob` to start (`no_helper`).

use serde::Serialize;
use snob_core::doc::automations::DueRuns;

use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::automation::automations;

pub struct AutomationsDue;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {}

/// What a run of the schedules is called where it is refused.
const DOING: &str = "a run of the schedules";

impl UseCase for AutomationsDue {
    /// **It sends nothing itself**: the run it starts reads on its own, as
    /// a timer's does.
    const SPEC: Spec = Spec {
        name: "automations_due",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::No(
                "the command line is what it starts: \"snob watch once --when-due\", which \
                 \"snob watch unit\" hands a system timer",
            ),
            mcp: Offer::No(
                "an agent starts one automation by its id (snob_automation_run); the schedules \
                 are a scheduler's",
            ),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = DueRuns;

    /// No account: each run is read as the account its automation names.
    fn who(_: &Request, _: Who) -> Who {
        Who::Nobody
    }

    fn run(cx: Cx, _: Request) -> Run<DueRuns> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            engine.helper_needed(DOING)?;
            automations::run_when_due(engine.paths())?;
            Ok(DueRuns { started: true })
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::doc::error::Reason;

    use super::*;
    use crate::api::{Call, Engine};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    /// With no `snob` to start, the schedules are refused in its words and
    /// nothing is started.
    #[tokio::test]
    async fn with_no_helper_the_schedules_are_not_run() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-automations-due-{}",
            std::process::id()
        ));
        let engine: Engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            helper: None,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;

        let refused = engine
            .run::<AutomationsDue>(Call::quiet(Who::Active), Request {})
            .await
            .expect_err("nothing can start the runs");
        assert_eq!(refused.reason(), Some(Reason::NoHelper));
        assert!(!paths.data_dir().join("logs").exists());
    }
}
