//! `watch diff`: what changed of an account since the monitor last reported
//! it, read out of storage. Nothing is sent and no mark moves, so asking
//! twice gets one answer.

use serde::Serialize;

use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::automation::automations::{self, Unreported};

pub struct WatchDiff;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {
    /// The account, as typed; `None` is the viewer's own.
    pub target: Option<String>,
}

impl UseCase for WatchDiff {
    const SPEC: Spec = Spec {
        name: "watch_diff",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(
                "an agent reads who came and went between two captures through snob_changes, \
                 which moves no mark either",
            ),
            app: Offer::No(
                "the app shows what moved between two scans on its Home rows, and what an \
                 automation found on its page",
            ),
        },
    };
    type Request = Request;
    type Out = Unreported;

    fn run(mut cx: Cx, request: Request) -> Run<Unreported> {
        let app = cx.reader();
        Box::pin(async move {
            let app = app?;
            Ok(automations::unreported(&app, request.target.as_deref())?)
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::outcome::Outcome;

    use super::*;
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    /// With nobody signed in there is nothing stored to compare, and the
    /// refusal is the one every command gives.
    #[tokio::test]
    async fn nobody_signed_in_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-watch-diff-{}", std::process::id()));
        let engine: Engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;

        let refused = engine
            .run::<WatchDiff>(Call::quiet(Who::Active), Request::default())
            .await
            .expect_err("nobody is signed in");
        assert_eq!(refused.doc.code, Outcome::NoSession);
    }
}
