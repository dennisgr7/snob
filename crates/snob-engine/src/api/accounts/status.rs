use serde::Serialize;

use crate::accounts::status::{self, Sections};
use crate::api::{By, Cx, Fronts, Run, Sends, Spec, UseCase, WhenHeld};
use snob_core::doc::status::Report;

pub struct Status;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub sections: Sections,
    pub update: bool,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            sections: Sections::all(),
            update: true,
        }
    }
}

impl UseCase for Status {
    const SPEC: Spec = Spec {
        name: "status",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = Report;

    fn run(cx: Cx, request: Request) -> Run<Report> {
        Box::pin(async move {
            let engine = cx.engine();
            let mut report = status::report(
                engine.secrets(),
                engine.paths(),
                cx.account_paths().as_ref(),
                cx.viewer(),
                request.sections,
                request.update,
            )?;
            if cx.by() == By::Agent {
                status::for_an_agent(&mut report);
            }
            Ok(report)
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::doc::Document;
    use snob_core::outcome::Outcome;
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::{AccountPaths, AppPaths};
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;

    const ME: Pk = Pk::new(42);

    async fn sandbox(name: &str) -> (tempfile::TempDir, Engine, AccountPaths, SecretStore) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-status-case-{name}-{}",
            std::process::id()
        ));
        let me = paths.account(ME);
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets.clone())
        })
        .await
        .unwrap()
        .engine;
        (tmp, engine, me, secrets)
    }

    async fn status(engine: &Engine, request: Request) -> Report {
        engine
            .run::<Status>(Call::quiet(Who::Active), request)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn every_state_is_an_answer_with_its_outcome() {
        let (_tmp, engine, me, secrets) = sandbox("states").await;

        let nobody = status(&engine, Request::default()).await;
        assert_eq!(nobody.outcome(), Outcome::NoSession);
        assert_eq!(nobody.doc.viewer, None);
        assert!(nobody.doc.update.is_some(), "the updater is asked for");

        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        me.admit_session(session.created_at).unwrap();
        secrets.session_of(&me).save(&session).unwrap();
        Registry::update(engine.paths(), |registry| {
            registry.upsert(ME, "me", Epoch::new(1));
            registry.active = Some(ME);
        })
        .unwrap();
        let signed_in = status(&engine, Request::default()).await;
        assert_eq!(signed_in.outcome(), Outcome::Ok);
        assert_eq!(signed_in.to_json()["session"]["pk"], ME.get());
        assert_eq!(signed_in.to_json()["viewer"]["username"], "me");

        crate::session::budget::start_cooldown_for_test(
            &me,
            "429",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let budget_only = Request {
            sections: Sections {
                budget: true,
                ..Sections::none()
            },
            update: false,
        };
        let held = status(&engine, budget_only).await;
        assert_eq!(held.outcome(), Outcome::RateLimited);
        let keys: Vec<String> = held
            .to_json()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(keys, ["budget", "viewer"]);
        assert!(held.held.is_some());

        me.sign_out().unwrap();
        let signed_out = status(&engine, Request::default()).await;
        assert_eq!(signed_out.outcome(), Outcome::NoSession);
        assert_eq!(signed_out.to_json()["session"], serde_json::Value::Null);
        assert_eq!(signed_out.doc.viewer.map(|viewer| viewer.pk), Some(ME));
        secrets.session_of(&me).delete().unwrap();
    }
}
