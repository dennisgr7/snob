//! `account list`: the accounts signed in here, sending nothing. **Several
//! signed in with none active is an answer, not a refusal**: it is what this
//! helps with, so the call acts as nobody then (`Who::ActiveIfChosen`).

use serde::Serialize;

use crate::api::{By, Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::session::account;
use snob_core::doc::accounts::Accounts as Listed;

pub struct Accounts;

/// Nothing to choose: every account is listed.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {}

impl UseCase for Accounts {
    const SPEC: Spec = Spec {
        name: "accounts",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app lists the accounts signed in on its own screen, with their pictures \
                 and names (`account::signed_in_accounts`)",
            ),
        },
    };
    type Request = Request;
    type Out = Listed;

    /// The account in use, or nobody when several are signed in and none
    /// is active; a name given is that account or a refusal, as anywhere.
    fn who(_: &Request, given: Who) -> Who {
        match given {
            Who::Active => Who::ActiveIfChosen,
            named => named,
        }
    }

    fn run(cx: Cx, _: Request) -> Run<Listed> {
        Box::pin(async move {
            let engine = cx.engine();
            let listed = account::listed(engine.secrets(), engine.paths(), cx.viewer().cloned())?;
            let mut told = listed.document();
            // An agent is told of no account it may not reach.
            if cx.by() == By::Agent {
                let kept = crate::agents::mcp_server::stored(engine.paths())?;
                told.accounts.retain(|row| kept.exposes(row.pk));
                told.active = told.active.filter(|pk| kept.exposes(*pk));
            }
            Ok(told)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Accounts>())
}

#[cfg(test)]
mod tests {
    use snob_core::doc::accounts::Kept;
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{Call, Engine};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;
    use snob_core::outcome::Outcome;

    const A: Pk = Pk::new(11);
    const B: Pk = Pk::new(22);

    async fn list(engine: &Engine, who: Who) -> Result<Listed, crate::api::Failure> {
        engine.run::<Accounts>(Call::quiet(who), Request {}).await
    }

    /// Nobody, one account, two with none active, and a name: the list is
    /// an answer but for a name that is no account's.
    #[tokio::test]
    async fn the_list_is_an_answer_whoever_is_in_use() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-accounts-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths.clone(), secrets.clone())
        })
        .await
        .unwrap()
        .engine;

        let nobody = list(&engine, Who::Active).await.unwrap();
        assert_eq!(nobody.accounts, []);
        assert_eq!((nobody.active, nobody.viewer), (None, None));

        Registry::update(&paths, |registry| {
            registry.upsert(A, "alice", Epoch::new(1));
            registry.upsert(B, "bob", Epoch::new(2));
        })
        .unwrap();
        let session =
            Session::from_sessionid("11%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        secrets
            .session_of(&paths.account(A))
            .save(&session)
            .unwrap();

        let none_chosen = list(&engine, Who::Active).await.unwrap();
        assert_eq!(
            none_chosen.viewer, None,
            "several and none active is nobody"
        );
        assert_eq!(none_chosen.accounts.len(), 2);
        assert_eq!(none_chosen.accounts[0].session, Some(Kept::File));
        assert_eq!(none_chosen.accounts[1].session, None);

        let named = list(&engine, Who::Named("bob".into())).await.unwrap();
        assert_eq!(named.viewer.map(|viewer| viewer.pk), Some(B));
        let refused = list(&engine, Who::Named("carol".into())).await.unwrap_err();
        assert_eq!(refused.kind(), Outcome::Error);

        Registry::update(&paths, |registry| registry.active = Some(A)).unwrap();
        let chosen = list(&engine, Who::Active).await.unwrap();
        assert_eq!(chosen.active, Some(A));
        assert_eq!(chosen.viewer.map(|viewer| viewer.pk), Some(A));
        assert!(chosen.accounts[0].active && !chosen.accounts[1].active);

        // An agent is told of the accounts exposed to it alone; a person, of all.
        crate::agents::mcp_server::keep(
            &paths,
            &crate::agents::mcp_server::Stored {
                hidden_accounts: vec![B],
                ..Default::default()
            },
        )
        .unwrap();
        let by_agent = Call {
            by: By::Agent,
            ..Call::quiet(Who::Active)
        };
        let told = engine.run::<Accounts>(by_agent, Request {}).await.unwrap();
        assert_eq!(
            told.accounts.iter().map(|row| row.pk).collect::<Vec<_>>(),
            [A]
        );
        assert_eq!(list(&engine, Who::Active).await.unwrap().accounts.len(), 2);
        secrets.session_of(&paths.account(A)).delete().unwrap();
    }
}
