//! `purge`: everything snob keeps, or one account's, removed, in a
//! sign-out's sequence (`runtime::purge::carry_out`). **What goes is
//! surveyed from files before anything is asked**: nothing stored is the
//! answer at once, and so is a dry run; otherwise the call needs a yes
//! before anything is removed. What goes is surveyed again once the yes is
//! given, so a purge of everything also takes what came after the person
//! was shown the list (an account signed in meanwhile).

use serde::Serialize;
use snob_core::doc::purge::Purged;

use crate::api::{
    About, Ahead, AskAt, Before, By, Cx, Entry, Failure, Fronts, Offer, Question, Run, Sends, Spec,
    UseCase, Viewer, WhenHeld,
};
use crate::engine::Engine;
use crate::runtime::account::{Registry, Unresolved};
use crate::runtime::exit::ExitError;
use crate::runtime::purge;

pub struct Purge;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {
    /// The one account whose files go, by username or pk, which must be the
    /// one the call acts as; none is everything.
    pub only: Option<String>,
    /// What would go, with nothing removed.
    pub dry_run: bool,
}

/// The account `only` names, when it is the one the call acts as. A name
/// that is nobody's is `no_such_account`, and with nobody signed in here
/// there is no session to purge.
fn whose(
    engine: &Engine,
    only: Option<&str>,
    acting: Option<&Viewer>,
) -> Result<Option<Viewer>, Failure> {
    let Some(name) = only else {
        return Ok(None);
    };
    let registry = Registry::load(engine.paths()).map_err(anyhow::Error::from)?;
    let named = match crate::runtime::account::named(name, &registry) {
        Ok(viewer) => viewer,
        Err(unknown @ Unresolved::Unknown(_)) => {
            let error = unknown.into_error();
            return Err(match error.downcast::<ExitError>() {
                Ok(exit) => exit.with_reason("no_such_account").into(),
                Err(error) => error.into(),
            });
        }
        Err(other) => return Err(other.into_error().into()),
    };
    if acting.map(|viewer| viewer.pk) != Some(named.pk) {
        return Err(ExitError::new(
            crate::runtime::exit::ExitCode::Error,
            "this acts as another account than the one it was asked to purge, so nothing was \
             deleted",
        )
        .with_reason("not_this_account")
        .into());
    }
    Ok(Some(named))
}

/// The question its yes is asked with: our words, and the name as the
/// front validated it.
fn question(only: Option<&str>) -> Question {
    let text = match only {
        Some(account) => format!(
            "Delete everything snob keeps on this computer of the account {account}: its \
             session, its stored lists, its jobs and its browser profile? It cannot be undone."
        ),
        None => "Delete everything snob keeps on this computer: every account's session, \
                 stored lists, jobs and browser profile, the settings, the monitor's \
                 configuration and secrets, and the MCP key? It cannot be undone."
            .to_string(),
    };
    Question {
        text,
        warning: None,
        about: About::Accounts,
    }
}

impl UseCase for Purge {
    /// It sends nothing to Instagram, where the sessions stay active: it
    /// removes what is on this computer, in a cooldown too. The app deletes
    /// an account's history and cache from its storage page (`Storage`).
    const SPEC: Spec = Spec {
        name: "purge",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app removes an account's history and its cache from its storage page \
                 (Storage); removing everything is the uninstaller's or the command line's",
            ),
        },
    };
    type Request = Request;
    type Out = Purged;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Purged>, Failure> {
        let engine = before.engine();
        let only = whose(engine, request.only.as_deref(), before.viewer())?;
        let (plan, watched) = purge::planned(engine.secrets(), engine.paths(), only);
        if plan.is_empty() || request.dry_run {
            let text = if request.dry_run {
                Purged::DRY_RUN
            } else {
                Purged::NOTHING_STORED
            };
            return Ok(Ahead::Settled(purge::document(
                &plan,
                watched.as_ref(),
                None,
                text,
            )));
        }
        Ok(Ahead::Ask {
            question: question(request.only.as_deref()),
            at: AskAt::Now,
        })
    }

    fn run(cx: Cx, request: Request) -> Run<Purged> {
        Box::pin(async move {
            let engine = cx.engine();
            let only = whose(engine, request.only.as_deref(), cx.viewer())?;
            let (plan, watched) = purge::planned(engine.secrets(), engine.paths(), only);
            Ok(purge::carry_out(
                &plan,
                watched.as_ref(),
                engine.secrets(),
                engine.paths(),
                cx.by() == By::Agent,
            )
            .await?)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Purge>())
}

#[cfg(test)]
mod tests {
    use snob_core::doc::Document;
    use snob_core::doc::error::Reason;
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::watch::RunOutcome;
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{By, Call, Who, Yes};
    use crate::engine::{EngineConfig, Layout, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    const ME: Pk = Pk::new(42);
    const OTHER: Pk = Pk::new(43);

    async fn sandbox(name: &str) -> (tempfile::TempDir, Engine, AppPaths, SecretStore) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-purge-case-{name}-{}",
            std::process::id()
        ));
        for (pk, id) in [(ME, "42%3Aabc%3A1"), (OTHER, "43%3Aabc%3A1")] {
            let account = paths.account(pk);
            let session = Session::from_sessionid(id, "Mozilla/5.0", SessionOrigin::Paste).unwrap();
            account.admit_session(session.created_at).unwrap();
            secrets.session_of(&account).save(&session).unwrap();
        }
        Registry::update(&paths, |registry| {
            registry.upsert(ME, "me", Epoch::new(1));
            registry.upsert(OTHER, "other", Epoch::new(2));
            registry.active = Some(ME);
        })
        .unwrap();
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths.clone(), secrets.clone())
        })
        .await
        .unwrap()
        .engine;
        (tmp, engine, paths, secrets)
    }

    /// A dry run says what goes and removes nothing; a person's purge with
    /// a yes removes the one account named and leaves the other's.
    #[tokio::test]
    async fn a_dry_run_removes_nothing_and_a_purge_its_one_account() {
        let (_tmp, engine, paths, secrets) = sandbox("one").await;
        let other = || Some("other".to_string());
        let dry = engine
            .run::<Purge>(
                Call::quiet(Who::given(Some("other"))),
                Request {
                    only: other(),
                    dry_run: true,
                },
            )
            .await
            .unwrap();
        assert!(!dry.removed && dry.session, "{dry:?}");
        assert_eq!(dry.text, Purged::DRY_RUN);
        assert_eq!(dry.account.as_ref().map(|account| account.pk), Some(OTHER));
        assert!(
            secrets
                .session_of(&paths.account(OTHER))
                .load()
                .unwrap()
                .is_some()
        );

        let purged = engine
            .run::<Purge>(
                Call::quiet(Who::given(Some("other"))).with_yes(Yes::Person),
                Request {
                    only: other(),
                    dry_run: false,
                },
            )
            .await
            .unwrap();
        assert!(purged.removed, "{purged:?}");
        assert_eq!(purged.outcome(), RunOutcome::Ok, "{purged:?}");
        assert_eq!(purged.text, Purged::DONE);
        assert!(!paths.account(OTHER).dir().exists());
        assert!(
            secrets
                .session_of(&paths.account(ME))
                .load()
                .unwrap()
                .is_some()
        );
    }

    /// One account's purge names the account the call acts as, and nobody
    /// is no account to purge; without a yes nothing goes.
    #[tokio::test]
    async fn a_purge_is_of_the_account_the_call_acts_as_and_asked_first() {
        let (_tmp, engine, paths, _) = sandbox("asked").await;
        let call = |who: Who| Call {
            by: By::Agent,
            ..Call::quiet(who)
        };
        let request = |only: &str| Request {
            only: Some(only.to_string()),
            dry_run: false,
        };
        let reason = |result: Result<Ahead<Purged>, Failure>| result.err().and_then(|f| f.reason());
        assert_eq!(
            reason(engine.ahead::<Purge>(&call(Who::Active), &request("other"))),
            Some(Reason::NotThisAccount)
        );
        assert_eq!(
            reason(engine.ahead::<Purge>(&call(Who::Active), &request("ghost"))),
            Some(Reason::NoSuchAccount)
        );
        let refused = engine
            .run::<Purge>(call(Who::Active), request("me"))
            .await
            .expect_err("no yes, no purge");
        assert_eq!(refused.reason(), Some(Reason::ConsentRequired));
        assert!(paths.account(ME).dir().exists());
    }

    /// With nothing stored there is nothing to ask about.
    #[tokio::test]
    async fn nothing_stored_is_the_answer_at_once() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-purge-case-nothing-{}",
            std::process::id()
        ));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;
        let call = Call {
            by: By::Agent,
            ..Call::quiet(Who::Nobody)
        };
        let Ok(Ahead::Settled(nothing)) = engine.ahead::<Purge>(&call, &Request::default()) else {
            panic!("nothing stored is settled ahead");
        };
        assert_eq!(nothing.text, Purged::NOTHING_STORED);
        assert!(!nothing.removed);
    }
}
