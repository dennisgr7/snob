//! `watch automations`: each automation, its schedules, its problems and its
//! runs, from files alone. **It needs no account**, and an agent is told of
//! a file that could not be read with no path on this computer.

use serde::Serialize;

use crate::api::{By, Cx, Fronts, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::automation::automations::library::{self, ListedAutomations};

pub struct AutomationsList;

/// It takes nothing.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {}

impl UseCase for AutomationsList {
    const SPEC: Spec = Spec {
        name: "automations",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = ListedAutomations;

    /// The account in use, or nobody when several are signed in and none
    /// is active: the listing reads no account's files.
    fn who(_: &Request, given: Who) -> Who {
        match given {
            Who::Active => Who::ActiveIfChosen,
            named => named,
        }
    }

    fn run(cx: Cx, _: Request) -> Run<ListedAutomations> {
        let paths = cx.engine().paths().clone();
        let by = cx.by();
        Box::pin(async move {
            let listed = library::list(&paths, snob_core::clock::now())?;
            Ok(match by {
                By::Agent => listed.listed_for_an_agent(),
                By::Person => listed.listed(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::automation::Automation;
    use snob_core::doc::error::Reason;
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::automations::{AutomationStart, start};
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;

    /// **Several accounts signed in and none active is nobody to the
    /// listing, which needs no account**, as `watch automations` always
    /// took it; a run, which acts as one (`watch once` refuses unchosen),
    /// is refused before anything is started, and a name that is nobody's
    /// is refused as ever.
    #[tokio::test]
    async fn the_automations_are_listed_with_no_account_chosen() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        Registry::update(&paths, |registry| {
            registry.upsert(Pk::new(42), "me", Epoch::new(1));
            registry.upsert(Pk::new(43), "other", Epoch::new(1));
            registry.active = None;
        })
        .unwrap();
        crate::fixtures::save_automation_file(&paths, &Automation::new("abcd0000", "Idle"))
            .unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-automations-unchosen-{}",
            std::process::id()
        ));
        let engine: Engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;

        let listed = engine
            .run::<AutomationsList>(Call::quiet(Who::Active), Request {})
            .await
            .expect("the listing needs no account");
        assert_eq!(listed.automations.len(), 1);
        assert_eq!(listed.kept.len(), 1);
        assert_eq!(listed.kept[0].id, "abcd0000");

        let for_agent = engine
            .run::<AutomationsList>(
                Call {
                    by: By::Agent,
                    ..Call::quiet(Who::Active)
                },
                Request {},
            )
            .await
            .expect("the listing needs no account");
        assert_eq!(for_agent.automations.len(), 1);
        assert!(for_agent.kept.is_empty());

        let refused = engine
            .run::<AutomationStart>(
                Call::quiet(Who::Active),
                start::Request {
                    id: "abcd0000".into(),
                    flags: Vec::new(),
                },
            )
            .await
            .expect_err("a run acts as an account");
        assert!(
            refused.error().to_string().contains("none is active"),
            "{}",
            refused.error()
        );

        let nobody = engine
            .run::<AutomationsList>(Call::quiet(Who::Named("someone".into())), Request {})
            .await
            .expect_err("a name that is nobody's");
        assert_eq!(nobody.reason(), Some(Reason::NoSuchAccount));
    }
}
