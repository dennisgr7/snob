//! `account use`: the account the next commands act as, here and in the
//! terminal. **The call acts as the account it makes active** (`who`), so an
//! agent's yes is bound to that one; an agent needs one, a person does not
//! (`AskAt::OfAnAgent`). Sends nothing to Instagram.

use serde::Serialize;

use crate::api::{
    About, Ahead, AskAt, Before, Cx, Entry, Failure, Fronts, Offer, Question, Run, Sends, Spec,
    UseCase, WhenHeld, Who,
};
use crate::session::account;
use snob_core::doc::accounts::Used;

pub struct UseAccount;

/// Which account to make active.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// By username or pk, as the accounts here are listed.
    pub target: String,
}

impl UseCase for UseAccount {
    const SPEC: Spec = Spec {
        name: "use_account",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app switches between the accounts its own screen lists, signed in here, \
                 by their pk (`account::set_active`), and asks no name",
            ),
        },
    };
    type Request = Request;
    type Out = Used;

    /// The account named, whichever the call was given: a name that is no
    /// account's is refused before anybody is asked.
    fn who(request: &Request, _: Who) -> Who {
        Who::Named(request.target.clone())
    }

    /// Nobody signed in here is no session, before anybody is asked.
    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Used>, Failure> {
        before
            .viewer()
            .ok_or_else(crate::foundations::sentences::no_session)?;
        Ok(Ahead::Ask {
            question: Question {
                text: format!(
                    "Make {} the active account of snob on this computer? Every later call \
                     that names no account, here and in the terminal, acts as it.",
                    request.target
                ),
                warning: None,
                about: About::Accounts,
            },
            at: AskAt::OfAnAgent,
        })
    }

    /// The account made active is the one resolved, by its pk: the one the
    /// yes is bound to, even if the name now means another.
    fn run(cx: Cx, _: Request) -> Run<Used> {
        Box::pin(async move {
            let pk = cx
                .viewer()
                .map(|viewer| viewer.pk)
                .ok_or_else(crate::foundations::sentences::no_session)?;
            let engine = cx.engine();
            let used = account::made_active(pk, engine.secrets(), engine.paths())?;
            Ok(used.document())
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<UseAccount>())
}

#[cfg(test)]
mod tests {
    use snob_core::doc::error::Reason;
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{By, Call, Engine};
    use crate::engine::{EngineConfig, Transport};
    use crate::foundations::exit::ExitCode;
    use crate::store::paths::AppPaths;
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;

    const A: Pk = Pk::new(11);
    const B: Pk = Pk::new(22);

    fn using(target: &str) -> Request {
        Request {
            target: target.into(),
        }
    }

    /// A person makes an account active with no question, whatever account
    /// the run was given; an agent needs a yes; a name that is no account's
    /// is refused before anything; nobody signed in is no session, before
    /// anybody is asked.
    #[tokio::test]
    async fn an_account_is_made_active_as_its_own_call() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-use-account-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;
        let run = async |who: Who, by: By, target: &str| {
            let mut call = Call::quiet(who);
            call.by = by;
            engine.run::<UseAccount>(call, using(target)).await
        };

        for by in [By::Person, By::Agent] {
            let nobody = run(Who::Active, by, "alice").await.unwrap_err();
            assert_eq!(nobody.kind(), ExitCode::NoSession, "nobody is asked first");
        }

        Registry::update(&paths, |registry| {
            registry.upsert(A, "alice", Epoch::new(1));
            registry.upsert(B, "bob", Epoch::new(2));
            registry.active = Some(A);
        })
        .unwrap();
        let unknown = run(Who::Active, By::Person, "carol").await.unwrap_err();
        assert_eq!(unknown.reason(), Some(Reason::NoSuchAccount));
        let asked = run(Who::Active, By::Agent, "bob").await.unwrap_err();
        assert_eq!(asked.reason(), Some(Reason::ConsentRequired));
        assert_eq!(
            Registry::load(&paths).unwrap().active,
            Some(A),
            "nothing changed"
        );

        // Given another account to act as, as `--account alice` is.
        let used = run(Who::Named("alice".into()), By::Person, "@bob")
            .await
            .unwrap();
        assert_eq!(used.active.pk, B);
        assert_eq!(used.previous.as_ref().map(|previous| previous.pk), Some(A));
        assert!(!used.has_session);
        assert_eq!(
            used.text,
            "Active account: @bob (was @alice)\n@bob has no session stored here; sign in as it \
             with \"snob login --account 22\""
        );
        assert_eq!(Registry::load(&paths).unwrap().active, Some(B));

        let again = run(Who::Active, By::Person, "22").await.unwrap();
        assert_eq!(again.previous, None, "the same one is no previous one");
        assert!(
            again.text.starts_with("Active account: @bob\n"),
            "{}",
            again.text
        );

        // If the account an agent confirmed disappears before execution, the
        // refusal carries `no_such_account` rather than `reason: null`.
        Registry::update(&paths, |registry| {
            registry.remove(B);
        })
        .unwrap();
        let gone_direct = account::made_active(B, engine.secrets(), engine.paths()).unwrap_err();
        assert_eq!(
            Failure::of(gone_direct).reason(),
            Some(Reason::NoSuchAccount)
        );
        let gone = engine
            .run::<UseAccount>(
                Call {
                    by: By::Agent,
                    ..Call::quiet(Who::Active).with_yes(crate::api::Yes::Agent(
                        crate::api::AgentYes {
                            via: crate::api::Via::Chat,
                            client: None,
                            bound_to: B,
                        },
                    ))
                },
                using("bob"),
            )
            .await
            .unwrap_err();
        assert_eq!(gone.reason(), Some(Reason::NoSuchAccount));
    }
}
