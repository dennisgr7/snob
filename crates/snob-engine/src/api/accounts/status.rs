//! `status`: what is kept of an account and where it stands, sending nothing.
//! **It answers in a cooldown instead of refusing** (`WhenHeld::Answer`),
//! the cooldown being part of what it says; with no session it answers too,
//! saying so. It opens no account: everything it says is read from files
//! (`accounts::status::report`).

use serde::Serialize;

use crate::accounts::status::{self, Sections};
use crate::api::{By, Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use snob_core::doc::status::Report;

pub struct Status;

/// What to read.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub sections: Sections,
    /// The updater's state too, as the command line asks for it when no
    /// section is named and an agent always does.
    pub update: bool,
}

impl Default for Request {
    /// Every section, and the updater's state.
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
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app shows no status page: its views say what they need of the budget \
                 and the cooldown where they need it",
            ),
        },
    };
    type Request = Request;
    type Out = Report;

    /// An agent is told how to update by hand without a path on this
    /// computer (`status::for_an_agent`).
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

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Status>())
}

#[cfg(test)]
mod tests {
    use snob_core::doc::Document;
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::watch::RunOutcome;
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

    /// Nobody signed in, signed in, in a cooldown whatever was asked, and
    /// signed out here: each an answer, the account's state its outcome.
    #[tokio::test]
    async fn every_state_is_an_answer_with_its_outcome() {
        let (_tmp, engine, me, secrets) = sandbox("states").await;

        let nobody = status(&engine, Request::default()).await;
        assert_eq!(nobody.outcome(), RunOutcome::NoSession);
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
        assert_eq!(signed_in.outcome(), RunOutcome::Ok);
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
        assert_eq!(held.outcome(), RunOutcome::RateLimited);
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
        assert_eq!(signed_out.outcome(), RunOutcome::NoSession);
        assert_eq!(signed_out.to_json()["session"], serde_json::Value::Null);
        assert_eq!(signed_out.doc.viewer.map(|viewer| viewer.pk), Some(ME));
        secrets.session_of(&me).delete().unwrap();
    }
}
