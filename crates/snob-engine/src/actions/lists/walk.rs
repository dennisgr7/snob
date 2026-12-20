use crate::store::db::{Store, own_writes, snapshots};
use anyhow::Result;
use snob_core::Epoch;
use snob_core::clock::now;
use snob_core::model::{ListKind, User};
use snob_ig::pace::Pace;
use snob_ig::pager::{ListRequest, ListWalker, OverBudget, WalkError};

use crate::actions::lists::target::Target;
use crate::actions::lists::{ListOutcome, ListQuery, Provenance};
use crate::session::app::Acting;

const ACCOUNTS_PER_REQUEST: u64 = snob_ig::pace::ACCOUNTS_PER_PAGE as u64;

pub fn pages_to_walk(accounts: u64) -> u64 {
    accounts.div_ceil(ACCOUNTS_PER_REQUEST).max(1)
}

pub fn pages_to_walk_at_most(accounts: u64) -> u64 {
    accounts
        .div_ceil(u64::from(snob_ig::pace::ACCOUNTS_PER_PAGE_FEWEST))
        .max(1)
}

pub fn requests_for_pages(pages: u64, browser: bool) -> u64 {
    match pages {
        0 => 0,
        pages if browser => 1 + 2 * pages,
        pages => pages,
    }
}

pub fn requests_to_walk(accounts: u64, browser: bool) -> u64 {
    requests_for_pages(pages_to_walk(accounts), browser)
}

pub async fn fetch(
    app: &mut Acting,
    args: &ListQuery,
    kind: ListKind,
    target: &Target,
    declared: Option<u64>,
) -> Result<(Vec<User>, ListOutcome)> {
    let limited_before = snapshots::newest_limited(app.db().conn(), target.pk, kind)?;
    if let Some(shown) = &limited_before {
        app.warn(&crate::foundations::sentences::limited_before(
            kind,
            shown.shown,
            shown.declared,
            shown.taken_at,
        ));
    }

    let opened = open_snapshot(app, args, kind, target, declared)?;
    let id = opened.id;

    let over_budget = match choose_over_budget(
        app,
        args,
        declared,
        opened.already_stored,
        limited_before.is_some(),
    ) {
        Ok(chosen) => chosen,
        Err(e) => {
            let_go(app.db(), id);
            return Err(e);
        }
    };

    let pace = if target.is_self {
        Pace::default()
    } else {
        Pace::third_party()
    };

    let request = ListRequest {
        pk: target.pk,
        username: target.username.as_deref().unwrap_or_default(),
        direction: kind.into(),
        from: opened.cursor.as_deref(),
        estimated: declared,
        max_pages: args.max_pages,
        already_stored: opened.already_stored,
        over_budget,
    };

    let stop_between_pages = app.stop_between_pages();
    let (client, db, progress) = app.parts();
    let db = std::cell::RefCell::new(db);
    let still_wanted = || Ok(snapshots::keep_claim(&db.borrow(), id)?);
    let stopping = || {
        let stop = stop_between_pages.is_some_and(|stop| stop());
        if stop {
            progress.warn(crate::foundations::sentences::BATTERY_CRITICAL_STOP);
        }
        stop
    };
    let walker = ListWalker::new(client)
        .with_pace(pace)
        .with_heartbeat(&still_wanted)
        .with_stop(&stopping);
    let mut awake = crate::platform::system::power::KeepAwake::new(
        "snob is reading an Instagram list",
        client.is_live(),
    );

    let summary = match walker
        .walk(
            request,
            |page, _| {
                let batch: Vec<User> = page.users.iter().map(User::from).collect();
                Ok(
                    snapshots::save_page(&mut db.borrow_mut(), id, &batch, page.next_cursor())?
                        .added,
                )
            },
            |event| {
                awake.follow(&event);
                progress.event(&event);
            },
        )
        .await
    {
        Ok(summary) => summary,
        Err(error) => {
            let_go(&db.borrow(), id);
            return Err(walk_failed(app, error, target, kind));
        }
    };

    snapshots::close(app.db().conn(), id, summary.reason)?;
    if summary.limited.is_some() {
        snapshots::mark_limited(app.db().conn(), id)?;
    }

    if summary.reason.yields_complete_list()
        && let Err(e) = snapshots::prune(app.db().conn(), now())
    {
        tracing::debug!(error = %e, "old captures could not be expired");
    }

    let resumable = snapshots::is_resumable(app.db().conn(), target.pk, kind)?;

    let stopped_by = summary.error.map(|error| {
        app.warn(&crate::foundations::sentences::what_instagram_said(&error));
        crate::foundations::exit::from_ig_error(&error)
    });

    let taken_at = now();
    let mut members = snapshots::members(app.db().conn(), id)?;
    own_writes::stand(app.db().conn(), &mut members, id, taken_at)?;

    Ok((
        members,
        ListOutcome {
            provenance: Provenance::Walked,
            reason: summary.reason,
            requests: 0,
            started_at: opened.started_at,
            taken_at,
            account_pk: target.pk,
            snapshot_id: id,
            stopped_by,
            resumable,
            own_changes: 0,
            limited: summary.limited,
        },
    ))
}

fn choose_over_budget(
    app: &Acting,
    args: &ListQuery,
    declared: Option<u64>,
    already_stored: usize,
    limited_before: bool,
) -> Result<OverBudget> {
    if let Some(chosen) = args.over_budget {
        return Ok(chosen);
    }
    let Some(declared) = declared else {
        return Ok(OverBudget::Pause);
    };
    if !app.client().is_live() {
        return Ok(OverBudget::Pause);
    }
    let left = u64::from(app.client().pacer().accounts_left()?);
    if let Some(needed) = past_the_day(declared, already_stored, left, limited_before) {
        app.warn(&crate::foundations::sentences::over_the_day(needed, left));
        app.warn(crate::foundations::sentences::PAUSING_BY_DEFAULT);
    }
    Ok(OverBudget::Pause)
}

fn past_the_day(
    declared: u64,
    already_stored: usize,
    left: u64,
    limited_before: bool,
) -> Option<u64> {
    if limited_before {
        return None;
    }
    let needed = declared.saturating_sub(already_stored as u64);
    (needed > left).then_some(needed)
}

fn walk_failed(app: &Acting, error: WalkError, target: &Target, kind: ListKind) -> anyhow::Error {
    match error {
        WalkError::Cooldown { until_ms, .. } => {
            let held = app
                .held()
                .ok()
                .flatten()
                .unwrap_or(crate::session::app::Held {
                    until_ms,
                    braked: Vec::new(),
                });
            crate::foundations::sentences::refuse_cooldown_mid_walk(&held)
        }
        error => {
            let who = crate::foundations::sentences::target_label(target.username.as_deref());
            anyhow::Error::new(error).context(format!("could not read {who}'s {kind} list"))
        }
    }
}

fn let_go(db: &Store, id: i64) {
    if let Err(e) = snapshots::release(db.conn(), id) {
        tracing::debug!(error = %e, "could not let go of the capture");
    }
}

struct Opened {
    id: i64,
    started_at: Epoch,
    cursor: Option<String>,
    already_stored: usize,
}

fn open_snapshot(
    app: &Acting,
    args: &ListQuery,
    kind: ListKind,
    target: &Target,
    declared: Option<u64>,
) -> Result<Opened> {
    let conn = app.db().conn();

    let pending = if args.no_resume {
        None
    } else {
        snapshots::resumable(conn, target.pk, kind)?
    };

    if let Some(snapshot) = pending {
        return Ok(Opened {
            id: snapshot.id,
            started_at: snapshot.started_at,
            cursor: snapshot.next_cursor,
            already_stored: snapshot.member_count as usize,
        });
    }

    if snapshots::walked_elsewhere(conn, target.pk, kind)? {
        return Err(crate::foundations::sentences::walked_elsewhere(
            target.username.as_deref(),
            kind,
        ));
    }
    snapshots::delete_partials(conn, target.pk, kind)?;
    let fresh = snapshots::begin(conn, target.pk, kind, declared)?;
    Ok(Opened {
        id: fresh.id,
        started_at: fresh.started_at,
        cursor: None,
        already_stored: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_shown_only_in_part_before_is_never_promised_past_the_day() {
        assert_eq!(past_the_day(6_000, 0, 1_000, false), Some(6_000));
        assert_eq!(past_the_day(6_000, 5_500, 1_000, false), None);
        assert_eq!(past_the_day(6_000, 0, 1_000, true), None);
        assert_eq!(past_the_day(600, 0, 1_000, false), None);
    }
}
