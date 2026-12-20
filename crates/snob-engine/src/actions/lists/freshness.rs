use crate::store::db::{accounts, snapshots};
use anyhow::Result;
use snob_core::clock::now;
use snob_core::model::{ListKind, User};
use snob_ig::error::IgError;

use crate::actions::lists::target::Target;
use crate::actions::lists::{ListOutcome, ListQuery, Provenance, walk};
use crate::session::app::Acting;

pub async fn decide_and_fetch(
    app: &mut Acting,
    args: &ListQuery,
    kind: ListKind,
    target: &Target,
    stored: Option<snapshots::Snapshot>,
) -> Result<(Vec<User>, ListOutcome)> {
    let declared = match poll(app, target, kind).await {
        Ok(counter) => counter,
        Err(e)
            if e.downcast_ref::<IgError>().is_some_and(|e| {
                e.invalidates_session() || matches!(e, IgError::PageNotReady(_))
            }) =>
        {
            return Err(e);
        }
        Err(e) => {
            if let Some(snapshot) = &stored
                && !args.refresh
            {
                app.warn(&crate::foundations::sentences::poll_failed_serving_stored(
                    &e,
                ));
                return super::serve_stored(app, snapshot, Provenance::PollFailed);
            }
            app.warn(&crate::foundations::sentences::poll_failed(&e));
            None
        }
    };

    if !args.refresh
        && let Some(snapshot) = &stored
        && is_still_good(snapshot, declared, args.max_age)
    {
        return super::serve_stored(app, snapshot, Provenance::CounterVerified);
    }

    if !args.refresh
        && let Some(gap) = args.walk_at_most_every
        && let Some(snapshot) = &stored
        && snapshot.taken_at.unwrap_or_default() + gap > now()
    {
        return super::serve_stored(app, snapshot, Provenance::WalkedRecently);
    }

    walk::fetch(app, args, kind, target, declared).await
}

fn is_still_good(
    snapshot: &snapshots::Snapshot,
    declared: Option<u64>,
    max_age: std::time::Duration,
) -> bool {
    let fresh = snapshot.taken_at.unwrap_or_default() + max_age >= now();
    let unchanged = declared.is_some() && declared == snapshot.declared_count;
    fresh && unchanged
}

pub fn fresh_members(
    app: &Acting,
    account: snob_core::Pk,
    kind: ListKind,
    declared: Option<u64>,
    max_age: std::time::Duration,
) -> Result<Option<Vec<User>>> {
    let Some(snapshot) = snapshots::latest_complete(app.db().conn(), account, kind)? else {
        return Ok(None);
    };
    if !is_still_good(&snapshot, declared, max_age) {
        return Ok(None);
    }
    let mut members = snapshots::members(app.db().conn(), snapshot.id)?;
    if let Some(taken_at) = snapshot.taken_at {
        crate::store::db::own_writes::stand(app.db().conn(), &mut members, snapshot.id, taken_at)?;
    }
    Ok(Some(members))
}

async fn poll(app: &mut Acting, target: &Target, kind: ListKind) -> Result<Option<u64>> {
    let counters = match target.counters {
        Some(counters) => counters,
        None => {
            let Some(counters) = app
                .client()
                .counters(target.pk, target.username.as_deref())
                .await?
            else {
                return Ok(None);
            };
            app.remember_counters(counters);
            if let Some(keeper) = app.cache() {
                keeper.counters(target.pk, counters);
            }
            counters
        }
    };

    accounts::record_poll(
        app.db().conn(),
        target.pk,
        counters.followers,
        counters.following,
    )?;
    Ok(counters.of(kind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Epoch;

    fn snapshot(taken_at: Epoch, declared: Option<u64>) -> snapshots::Snapshot {
        crate::actions::lists::stored_snapshot(taken_at, taken_at, declared)
    }

    const SIX_HOURS: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

    #[test]
    fn fresh_and_unmoved_is_the_only_case_that_is_reused() {
        let recent = snapshot(now(), Some(300));
        assert!(is_still_good(&recent, Some(300), SIX_HOURS));
    }

    #[test]
    fn a_moved_counter_is_walked_however_fresh_the_list_is() {
        let recent = snapshot(now(), Some(300));
        assert!(!is_still_good(&recent, Some(301), SIX_HOURS));
    }

    #[test]
    fn an_old_list_is_walked_however_still_the_counter_is() {
        let old = snapshot(
            now() - SIX_HOURS - std::time::Duration::from_secs(1),
            Some(300),
        );
        assert!(!is_still_good(&old, Some(300), SIX_HOURS));
    }

    #[test]
    fn an_absurd_maximum_age_reuses_rather_than_walks() {
        let ancient = snapshot(Epoch::default(), Some(300));
        let forever = std::time::Duration::from_secs(u64::MAX);

        assert!(
            is_still_good(&ancient, Some(300), forever),
            "the longest age anyone can write is the one that expires nothing"
        );
    }

    #[test]
    fn an_unknown_counter_is_never_taken_as_unchanged() {
        let recent = snapshot(now(), Some(300));
        assert!(!is_still_good(&recent, None, SIX_HOURS));

        let never_counted = snapshot(now(), None);
        assert!(!is_still_good(&never_counted, None, SIX_HOURS));
    }
}
