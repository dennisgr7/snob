//! `account list`: the accounts signed in here, sending nothing. **Several
//! signed in with none active is an answer, not a refusal**: it is what this
//! helps with, so the call acts as nobody then (`Who::ActiveIfChosen`).

use std::ops::Deref;

use serde::Serialize;

use crate::api::{By, Cx, Fronts, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::session::account::{self, Registry, SignedInAccount};
use snob_core::doc::accounts::{Access, AccountRow, Accounts as AccountsDoc};
use snob_core::doc::{Document, ViewerRef};

pub struct Accounts;

/// What to read: every registered account's session status (`cards: false`,
/// the default for the command line and MCP), or the signed-in cards read
/// from files without touching the system keyring (`cards: true`, for the app).
#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {
    /// Read signed-in account cards (names, bio, cached picture) and repair
    /// the active pointer without reading the system keyring.
    pub cards: bool,
}

/// The registered accounts document, and for `cards: true` the signed-in
/// account cards read from files. Its JSON contract is [`AccountsDoc`]: no
/// path reaches JSON or an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub doc: AccountsDoc,
    pub signed_in: Vec<SignedInAccount>,
}

impl Deref for Listed {
    type Target = AccountsDoc;

    fn deref(&self) -> &Self::Target {
        &self.doc
    }
}

impl Document for Listed {
    const NAME: &'static str = "accounts";

    fn to_json(&self) -> serde_json::Value {
        self.doc.to_json()
    }
}

impl UseCase for Accounts {
    const SPEC: Spec = Spec {
        name: "accounts",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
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

    fn run(cx: Cx, request: Request) -> Run<Listed> {
        Box::pin(async move {
            let engine = cx.engine();
            if request.cards && cx.by() != By::Agent {
                let signed_in = account::signed_in_accounts(engine.paths());
                let registry = Registry::load(engine.paths()).unwrap_or_default();
                let active = registry.active_account().map(|account| account.pk);
                let accounts = registry
                    .accounts
                    .iter()
                    .map(|row| AccountRow {
                        pk: row.pk,
                        username: row.username.clone(),
                        active: active == Some(row.pk),
                        session: None,
                        last_used: None,
                        access: Access::Allowed,
                        note: None,
                    })
                    .collect();
                let viewer = cx.viewer().map(|viewer| ViewerRef {
                    pk: viewer.pk,
                    username: viewer.safe_username(),
                });
                return Ok(Listed {
                    doc: AccountsDoc {
                        active,
                        accounts,
                        viewer,
                    },
                    signed_in,
                });
            }
            let listed = account::listed(engine.secrets(), engine.paths(), cx.viewer().cloned())?;
            let mut told = listed.document();
            // **Every front is told which accounts agents may not use**, an
            // agent too, with what to tell the person: acting as one stays
            // refused.
            if cx.by() == By::Agent {
                let kept = crate::agents::mcp_server::stored(engine.paths())?;
                for row in told.accounts.iter_mut().filter(|row| !kept.exposes(row.pk)) {
                    row.access = Access::NotAllowed;
                    row.note = Some(crate::agents::mcp_server::NOT_ALLOWED.into());
                }
            }
            Ok(Listed {
                doc: told,
                signed_in: Vec::new(),
            })
        })
    }
}

/// Read by no code: pins [`Listed`] to the `accounts` document for the
/// documents guard (`snob-core`'s `tests/documents.rs`).
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    let listed = Listed {
        doc: snob_core::doc::accounts::listed(),
        signed_in: Vec::new(),
    };
    vec![(Listed::NAME, listed.to_json())]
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
        engine
            .run::<Accounts>(Call::quiet(who), Request::default())
            .await
    }

    #[test]
    fn listed_accounts_serialize_to_the_contract_shape() {
        let listed = Listed {
            doc: snob_core::doc::accounts::listed(),
            signed_in: Vec::new(),
        };
        assert_eq!(listed.to_json(), listed.doc.to_json());
        insta::assert_snapshot!(
            Listed::NAME,
            serde_json::to_string_pretty(&listed.to_json()).unwrap()
        );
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
        assert_eq!((nobody.active, &nobody.viewer), (None, &None));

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
        assert_eq!(named.viewer.as_ref().map(|viewer| viewer.pk), Some(B));
        let refused = list(&engine, Who::Named("carol".into())).await.unwrap_err();
        assert_eq!(refused.kind(), Outcome::Error);

        Registry::update(&paths, |registry| registry.active = Some(A)).unwrap();
        let chosen = list(&engine, Who::Active).await.unwrap();
        assert_eq!(chosen.active, Some(A));
        assert_eq!(chosen.viewer.as_ref().map(|viewer| viewer.pk), Some(A));
        assert!(chosen.accounts[0].active && !chosen.accounts[1].active);

        // An agent is told of every account, the ones not exposed to it marked
        // as such; a person, of all as allowed.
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
        let told = engine
            .run::<Accounts>(by_agent, Request::default())
            .await
            .unwrap();
        assert_eq!(
            told.accounts
                .iter()
                .map(|row| (row.pk, row.access))
                .collect::<Vec<_>>(),
            [(A, Access::Allowed), (B, Access::NotAllowed)]
        );
        assert_eq!(told.accounts[0].note, None);
        let note = told.accounts[1].note.as_deref().unwrap();
        assert!(note.contains("Accounts to expose") && note.contains("--expose-account"));
        let seen = list(&engine, Who::Active).await.unwrap();
        assert_eq!(seen.accounts.len(), 2);
        assert!(
            seen.accounts
                .iter()
                .all(|row| row.access == Access::Allowed)
        );
        secrets.session_of(&paths.account(A)).delete().unwrap();
    }
}
