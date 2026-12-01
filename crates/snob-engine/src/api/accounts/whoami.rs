//! `whoami`: whose session is stored here and whether Instagram still takes it.
//! **It answers for no session, a session signed out here and in a cooldown
//! instead of refusing** (`WhenHeld::Answer`), so it never opens the account
//! through `Cx::account`: its one request is `accounts::session::check`'s.

use serde::Serialize;

use crate::accounts::session::{self, Checked, Look};
use crate::api::{Cx, Entry, Fronts, Run, Sends, Spec, UseCase, WhenHeld};
use crate::platform::system::interrupt;

pub struct Whoami;

/// Whether to ask Instagram.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {
    /// Answer from what is stored, sending nothing.
    pub offline: bool,
}

impl UseCase for Whoami {
    const SPEC: Spec = Spec {
        name: "whoami",
        sends: Sends::Reads,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = Checked;

    fn run(cx: Cx, request: Request) -> Run<Checked> {
        Box::pin(async move {
            let look = if request.offline {
                Look::Offline
            } else {
                Look::Ask
            };
            let mut front = cx.front().clone();
            // A front that names no stop is stopped by the engine's, as an
            // account opened through `Cx` is.
            front
                .cancel
                .get_or_insert_with(|| interrupt::run_stop_under(cx.engine().stop()));
            let engine = cx.engine();
            Ok(session::check(
                engine.secrets(),
                cx.account_paths().as_ref(),
                cx.viewer(),
                look,
                engine.limits(),
                &front,
            )
            .await?)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Whoami>())
}

#[cfg(test)]
mod tests {
    use snob_core::doc::Document;
    use snob_core::doc::whoami::NotChecked;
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

    /// An engine that sends nothing, `ME` in its list of accounts, signed
    /// in when `signed_in`.
    async fn sandbox(
        name: &str,
        signed_in: bool,
    ) -> (tempfile::TempDir, Engine, AccountPaths, SecretStore) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-whoami-{name}-{}",
            std::process::id()
        ));
        let me = paths.account(ME);
        if signed_in {
            let session =
                Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste)
                    .unwrap();
            me.admit_session(session.created_at).unwrap();
            secrets.session_of(&me).save(&session).unwrap();
        }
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
        (tmp, engine, me, secrets)
    }

    async fn whoami(engine: &Engine, offline: bool) -> Checked {
        engine
            .run::<Whoami>(Call::quiet(Who::Active), Request { offline })
            .await
            .unwrap()
    }

    /// Offline, in a cooldown and signed out here nothing is asked, and
    /// each is an answer, never a refusal; so is no session at all.
    #[tokio::test]
    async fn each_state_nothing_is_asked_in_is_an_answer() {
        let (_tmp, engine, me, secrets) = sandbox("states", true).await;

        let stored = whoami(&engine, true).await;
        assert_eq!(stored.doc.pk, Some(ME));
        assert_eq!(stored.doc.storage, "file");
        assert_eq!(stored.doc.not_checked, Some(NotChecked::Offline));
        assert_eq!(stored.doc.alive, None);
        assert_eq!(stored.outcome(), RunOutcome::Ok);
        assert_eq!(stored.doc.viewer.as_ref().map(|viewer| viewer.pk), Some(ME));

        crate::session::budget::start_cooldown_for_test(
            &me,
            "429",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let held = whoami(&engine, false).await;
        assert_eq!(held.doc.not_checked, Some(NotChecked::Cooldown));
        assert!(held.doc.cooldown_until.is_some());
        assert!(
            held.held
                .as_deref()
                .is_some_and(|said| said.contains("cooldown"))
        );
        assert_eq!(held.outcome(), RunOutcome::Ok);
        // Asked not to look, it never read the cooldown: offline is why.
        let offline = whoami(&engine, true).await;
        assert_eq!(offline.doc.not_checked, Some(NotChecked::Offline));
        assert_eq!(offline.doc.cooldown_until, None);

        me.sign_out().unwrap();
        assert_eq!(
            whoami(&engine, true).await.doc.not_checked,
            Some(NotChecked::SignedOut),
            "signed out is why above all"
        );
        let gone = whoami(&engine, false).await;
        assert_eq!(gone.doc.not_checked, Some(NotChecked::SignedOut));
        assert_eq!(gone.doc.alive, Some(false));
        assert_eq!(gone.outcome(), RunOutcome::NoSession);
        assert_eq!(gone.to_json()["error"]["url"], serde_json::Value::Null);

        secrets.session_of(&me).delete().unwrap();
        let none = whoami(&engine, false).await;
        assert_eq!(none.doc.pk, None);
        assert_eq!(none.doc.not_checked, Some(NotChecked::NoSession));
        assert_eq!(none.outcome(), RunOutcome::NoSession);
        assert_eq!(none.doc.viewer.map(|viewer| viewer.pk), Some(ME));
    }
}
