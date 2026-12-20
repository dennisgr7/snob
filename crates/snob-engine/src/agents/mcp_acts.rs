use std::time::Duration;

use crate::store::db::Store;
use crate::store::db::mcp_acts::{self, NewAct, Recorded};
pub use crate::store::db::mcp_acts::{
    Act, BY_THE_PERSON, MOST_WRITES_A_DAY, SIGN_IN, Via, WRITES_A_DAY, is_write,
};
use crate::store::db::rate_budget::BudgetState;
use crate::store::fs_security::lock_is_held;
use crate::store::paths::AccountPaths;
use crate::store::secrets::SessionStore;
use anyhow::Result;
use snob_core::doc::mcp::AgentKind;
use snob_core::session::Session;
use snob_core::{EpochMs, Pk};

use crate::foundations::exit::ExitError;
use crate::session::app::Acting;
use snob_core::outcome::Outcome;

#[derive(Debug, Clone, Copy)]
pub struct Confirmation<'a> {
    pub via: Via,
    pub client: Option<&'a str>,
    pub agent: Option<AgentKind>,
}

pub fn record(
    app: &mut Acting,
    confirmation: Option<Confirmation<'_>>,
    action: &str,
    target: Option<&str>,
    write_cap: Option<u32>,
) -> Result<Option<i64>> {
    let Some(confirmation) = confirmation else {
        return Ok(None);
    };
    if !mcp_acts::is_write(action) && app.held()?.is_some() {
        return Ok(None);
    }
    let cap = mcp_acts::is_write(action).then(|| write_cap.unwrap_or(mcp_acts::WRITES_A_DAY));
    let act = NewAct {
        action,
        target: target.map(crate::actions::lists::target::clean),
        via: confirmation.via,
        client: confirmation.client.filter(|client| !client.is_empty()),
        agent: confirmation.agent,
    };
    match mcp_acts::record(app.db_mut(), &act, cap, snob_core::clock::now_ms())? {
        Recorded::Done(id) => Ok(Some(id)),
        Recorded::Capped { writes, free_at } => Err(write_cap_reached(writes, free_at)),
    }
}

pub fn record_unsent(
    paths: &AccountPaths,
    confirmation: Confirmation<'_>,
    action: &str,
    target: Option<&str>,
) -> Result<()> {
    let mut store = Store::open(paths)?;
    let act = NewAct {
        action,
        target,
        via: confirmation.via,
        client: confirmation.client.filter(|client| !client.is_empty()),
        agent: confirmation.agent,
    };
    mcp_acts::record(&mut store, &act, None, snob_core::clock::now_ms())?;
    Ok(())
}

pub fn signed_in(
    paths: &AccountPaths,
    via: Option<Via>,
    client: Option<&str>,
    agent: Option<AgentKind>,
) {
    let recorded = Store::open(paths).and_then(|mut store| {
        mcp_acts::signed_in(
            &mut store,
            via,
            client.filter(|client| !client.is_empty()),
            agent,
            snob_core::clock::now_ms(),
        )
    });
    if let Err(e) = recorded {
        tracing::debug!(error = %e, "a sign-in an agent started could not be recorded");
    }
}

pub fn resolved(app: &Acting, act_id: Option<i64>, pk: Pk) {
    if let Some(id) = act_id
        && let Err(e) = mcp_acts::resolved(app.db().conn(), id, pk)
    {
        tracing::debug!(error = %e, "the account an act was about could not be stored");
    }
}

pub(crate) fn check_write_cap(store: &Store, write_cap: Option<u32>, now: EpochMs) -> Result<()> {
    let cap = write_cap.unwrap_or(mcp_acts::WRITES_A_DAY);
    if let Some(Recorded::Capped { writes, free_at }) =
        mcp_acts::over_the_cap(store.conn(), cap, now)?
    {
        return Err(write_cap_reached(writes, free_at));
    }
    Ok(())
}

pub fn write_cap_reached(writes: u32, free_at: EpochMs) -> anyhow::Error {
    ExitError::new(
        Outcome::Error,
        format!(
            "agents made {writes} writes (follows, unfollows and likes) through snob mcp \
             in the last 24 hours, as many as it allows in a day; nothing was sent"
        ),
    )
    .with_reason("mcp_write_cap")
    .with_retry_at(free_at)
    .with_hint(format!(
        "the next is allowed {}; the person can still follow, unfollow and like in their \
         own terminal, or start the server with a higher --max-writes-per-day",
        crate::foundations::sentences::stored_on(free_at.to_epoch_not_before())
    ))
    .into()
}

pub fn session_ahead(secrets: &SessionStore, paths: &AccountPaths) -> Result<Session> {
    let Some(session) = secrets.load()? else {
        return Err(crate::foundations::sentences::no_session());
    };
    if session.ds_user_id != paths.pk() {
        anyhow::bail!(
            "the session stored for account {} is account {}'s; log in again with \
             \"snob login\"",
            paths.pk(),
            session.ds_user_id
        );
    }
    if crate::browser::owner::signed_out(paths, &session) {
        return Err(crate::foundations::sentences::signed_out_here());
    }
    Ok(session)
}

pub fn alone_ahead(secrets: &SessionStore, paths: &AccountPaths, now: EpochMs) -> Result<Session> {
    let session = session_ahead(secrets, paths)?;
    if let Some(going) = crate::jobs::all(paths, now.get())?
        .into_iter()
        .find(|seen| !seen.status.is_over())
    {
        return Err(ExitError::new(
            Outcome::Error,
            format!(
                "{} of this account is walking a list, and only one run started by an agent \
                 may use the account on Instagram at a time; nothing was sent",
                going.id
            ),
        )
        .with_reason("busy")
        .with_hint(format!(
            "ask again once it has ended, which \"snob jobs show {id}\" tells, or stop it \
             with \"snob jobs cancel {id}\"",
            id = going.id
        ))
        .into());
    }
    if lock_is_held(&paths.spend_lock())?.unwrap_or(false) {
        return Err(crate::session::app::held_elsewhere());
    }
    Ok(session)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitKind {
    None,
    Request,
    Write,
}

#[derive(Debug, Clone, Copy)]
pub struct AheadOptions<'a> {
    pub cooldown_doing: &'a str,
    pub write_cap: Option<Option<u32>>,
    pub wait: WaitKind,
    pub max_wait: Option<Duration>,
}

pub struct Ahead {
    pub session: Session,
    pub(crate) store: Store,
    pub budget: BudgetState,
}

pub fn check_ahead(
    secrets: &SessionStore,
    paths: &AccountPaths,
    now: EpochMs,
    options: AheadOptions<'_>,
    after_session: impl FnOnce(&Session) -> Result<()>,
) -> Result<Ahead> {
    let session = alone_ahead(secrets, paths, now)?;
    after_session(&session)?;
    let (store, budget) = crate::session::app::standing(paths, now)?;
    if let Some(held) = crate::session::app::held_in(&budget, paths, now) {
        return Err(crate::foundations::sentences::refuse_held(
            &held,
            options.cooldown_doing,
        ));
    }
    if let Some(cap) = options.write_cap {
        check_write_cap(&store, cap, now)?;
    }
    if options.wait != WaitKind::None
        && let Some(limit) = options.max_wait
    {
        let next_at = match options.wait {
            WaitKind::Write => budget.next_write_at,
            WaitKind::Request => budget.next_request_at(),
            WaitKind::None => unreachable!(),
        };
        let owed = next_at.get().saturating_sub(now.get());
        let wait = Duration::from_millis(u64::try_from(owed).unwrap_or(0));
        if wait > limit {
            return Err(snob_ig::error::IgError::WaitTooLong { wait, limit }.into());
        }
    }
    Ok(Ahead {
        session,
        store,
        budget,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;
    use snob_core::session::SessionOrigin;

    fn setup(name: &str) -> (tempfile::TempDir, AppPaths, AccountPaths, SessionStore) {
        let tmp = tempfile::tempdir().unwrap();
        let app = AppPaths::rooted_at(tmp.path());
        let secrets = SecretStore::new(app.clone(), true).with_service(&format!(
            "snob-ig-test-mcp-acts-{name}-{}",
            std::process::id()
        ));
        let account = app.account(Pk::new(42));
        let store = secrets.session_of(&account);
        (tmp, app, account, store)
    }

    #[test]
    fn session_ahead_rejects_missing_wrong_account_and_signed_out() {
        let (_tmp, _app, account, secrets) = setup("session");
        let err = session_ahead(&secrets, &account).unwrap_err();
        assert_eq!(
            crate::foundations::exit::from_chain(&err),
            Some(Outcome::NoSession)
        );

        let wrong =
            Session::from_sessionid("99%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        secrets.save(&wrong).unwrap();
        let err = session_ahead(&secrets, &account).unwrap_err();
        assert!(err.to_string().contains("account 99's"), "{err}");

        let right =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        secrets.save(&right).unwrap();
        let err = session_ahead(&secrets, &account).unwrap_err();
        assert_eq!(
            crate::foundations::exit::from_chain(&err),
            Some(Outcome::NoSession)
        );
        assert!(err.to_string().contains("signed out"), "{err}");

        account.admit_session(right.created_at).unwrap();
        let ok = session_ahead(&secrets, &account).unwrap();
        assert_eq!(ok.ds_user_id, Pk::new(42));
        secrets.delete().unwrap();
    }

    #[test]
    fn check_ahead_enforces_write_cap_and_max_wait() {
        let (_tmp, _app, account, secrets) = setup("ahead");
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        account.admit_session(session.created_at).unwrap();
        secrets.save(&session).unwrap();

        let now = snob_core::clock::now_ms();
        {
            let mut db = Store::open(&account).unwrap();
            let act = NewAct {
                action: "follow",
                target: Some("someone"),
                via: Via::Chat,
                client: None,
                agent: None,
            };
            assert!(matches!(
                mcp_acts::record(&mut db, &act, Some(1), now).unwrap(),
                Recorded::Done(_)
            ));
        }

        let err = check_ahead(
            &secrets,
            &account,
            now,
            AheadOptions {
                cooldown_doing: "nothing can be sent",
                write_cap: Some(Some(1)),
                wait: WaitKind::Write,
                max_wait: None,
            },
            |_| Ok(()),
        )
        .err()
        .expect("write cap should refuse");
        assert_eq!(
            err.downcast_ref::<ExitError>().and_then(ExitError::reason),
            Some("mcp_write_cap")
        );

        let ahead = check_ahead(
            &secrets,
            &account,
            now,
            AheadOptions {
                cooldown_doing: "nothing can be sent",
                write_cap: Some(Some(2)),
                wait: WaitKind::Write,
                max_wait: Some(Duration::from_secs(60)),
            },
            |_| Ok(()),
        )
        .expect("within write cap and wait");
        assert_eq!(ahead.session.ds_user_id, Pk::new(42));
        secrets.delete().unwrap();
    }
}
