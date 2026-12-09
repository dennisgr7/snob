//! `watch status`: what the monitor is set to do and what it did, from
//! `watch.toml` and every account's database, sending and writing nothing.
//! Its health's verdict is the command's exit code, which a front reads from
//! the answer (`StatusSnapshot::health`).

use serde::Serialize;

use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::automation::automations::{self, StatusSnapshot};

pub struct WatchStatus;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {}

impl UseCase for WatchStatus {
    const SPEC: Spec = Spec {
        name: "watch_status",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(
                "its document names where watch.toml is on this computer (`config_path`); an \
                 agent reads every automation, watch.toml's among them, through snob_automations",
            ),
            app: Offer::No(
                "the app shows watch.toml as the automation `watch`, its runs and when it runs \
                 next on its page (`AutomationInspect`)",
            ),
        },
    };
    type Request = Request;
    type Out = StatusSnapshot;

    /// The account in use, whose entries that name no viewer are read as it,
    /// or nobody when none is chosen: every account's database is read.
    fn who(_: &Request, given: Who) -> Who {
        match given {
            Who::Active => Who::ActiveIfChosen,
            named => named,
        }
    }

    fn run(cx: Cx, _: Request) -> Run<StatusSnapshot> {
        let paths = cx.engine().paths().clone();
        let in_use = cx.viewer().map(|viewer| viewer.pk);
        Box::pin(async move {
            Ok(automations::monitor_status(
                &paths,
                in_use,
                snob_core::clock::now(),
            )?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Call, Engine};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    /// With nothing configured and nobody signed in, the status says so and
    /// writes nothing.
    #[tokio::test]
    async fn nothing_configured_is_answered_with_no_account() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-watch-status-{}", std::process::id()));
        let engine: Engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;

        let status = engine
            .run::<WatchStatus>(Call::quiet(Who::Active), Request {})
            .await
            .expect("the status needs no account");
        assert!(status.config.is_none());
        assert!(status.next.is_none());
        assert!(status.recorded.viewers.is_empty());
        let document = snob_core::doc::Document::to_json(&status);
        assert_eq!(document["configured"], false);
    }
}
