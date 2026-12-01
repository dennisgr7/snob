//! The tests of `watch`.

use super::*;
use crate::store::db::{Store, accounts, snapshots, users};
use snob_core::model::User;
use snob_core::outcome::Outcome;

/// The newest run of one account, read out of the answer the production
/// code reads.
fn one_of(runs: &[Run], account_pk: Pk) -> &Run {
    runs.iter()
        .find(|run| run.account_pk == account_pk)
        .unwrap_or_else(|| panic!("no run recorded for {account_pk}"))
}

fn user(pk: u64, name: &str) -> User {
    User {
        pk: Pk::new(pk),
        username: name.into(),
        full_name: None,
        is_private: None,
        is_verified: None,
        pfp_url: None,
        pfp_anonymous: None,
        you_follow: None,
        you_requested: None,
    }
}

/// The top of the rename window, for a test that only cares about the
/// bottom of it. A run reads this before comparing, so "everything filed so
/// far" is what these are asking for.
fn head_now(conn: &Connection) -> i64 {
    history_head(conn).unwrap()
}

/// An account with one capture holding `members`, ready to be marked.
fn account_with_capture(db: &mut Store, pk: Pk, members: &[User]) -> i64 {
    users::ensure(db.conn(), pk).unwrap();
    accounts::upsert(db.conn(), pk, true).unwrap();
    let opened = snapshots::begin(db.conn(), pk, ListKind::Followers, None).unwrap();
    snapshots::save_page(db, opened.id, members, None).unwrap();
    snapshots::close(
        db.conn(),
        opened.id,
        snob_core::model::StopReason::Completed,
    )
    .unwrap();
    opened.id
}

#[test]
fn an_account_that_was_never_watched_has_no_mark() {
    let db = Store::in_memory().unwrap();
    assert_eq!(
        mark(db.conn(), Pk::new(7), ListKind::Followers).unwrap(),
        None
    );
}

#[test]
fn a_mark_is_written_and_read_back() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    set_mark(
        db.conn(),
        Pk::new(7),
        ListKind::Followers,
        id,
        Epoch::new(1_700),
    )
    .unwrap();
    assert_eq!(
        mark(db.conn(), Pk::new(7), ListKind::Followers).unwrap(),
        Some(Mark {
            snapshot_id: Some(id),
            compared_at: Epoch::new(1_700),
        })
    );
}

/// The two lists are marked separately. Sharing a row would make walking
/// the followers list look like the following list had been reported too,
/// and the changes in it would never be announced.
#[test]
fn the_two_lists_are_marked_apart() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    set_mark(
        db.conn(),
        Pk::new(7),
        ListKind::Followers,
        id,
        Epoch::new(1_700),
    )
    .unwrap();
    assert_eq!(
        mark(db.conn(), Pk::new(7), ListKind::Following).unwrap(),
        None
    );
}

#[test]
fn marking_again_moves_the_mark_rather_than_failing() {
    let mut db = Store::in_memory().unwrap();
    let first = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    let second = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    set_mark(
        db.conn(),
        Pk::new(7),
        ListKind::Followers,
        first,
        Epoch::new(1_700),
    )
    .unwrap();
    set_mark(
        db.conn(),
        Pk::new(7),
        ListKind::Followers,
        second,
        Epoch::new(1_800),
    )
    .unwrap();
    assert_eq!(
        mark(db.conn(), Pk::new(7), ListKind::Followers).unwrap(),
        Some(Mark {
            snapshot_id: Some(second),
            compared_at: Epoch::new(1_800),
        })
    );
}

/// The run retention keeps is the run `status` shows.
///
/// "The newest run of each account" was spelled twice, forty lines apart:
/// `prune` exempts it from the thirty-day sweep so `status` never says "it
/// has not run yet" about a monitor that has been failing for weeks, and
/// `last_runs` reads it to say what happened.
///
/// `started_at` is whole seconds, so two runs of one account inside the same
/// second are a tie -- reachable through `snob watch once` beside a
/// scheduled tick, which consults no schedule and no gap. The `id DESC`
/// tie-break is what breaks it, and added to one site and not the other,
/// prune keeps one of the two rows while `last_runs` reads the other: the
/// run a person is shown is deleted on the next settle and the survivor is
/// one nothing displays. Nothing fails and the suite stays green.
///
/// Both rows are older than the window, so the only thing keeping either of
/// them is the exemption -- which is what makes this a test of the exemption
/// and not of the sweep. And it is asked by id rather than by count: prune
/// keeping *a* row while the reader reads *the other* leaves one row either
/// way, which is exactly why the disagreement was invisible.
#[test]
fn the_run_retention_keeps_is_the_run_status_shows() {
    let db = Store::in_memory().unwrap();
    users::upsert(db.conn(), &user(7, "me")).unwrap();
    accounts::upsert(db.conn(), Pk::new(7), true).unwrap();
    let now = Epoch::new(2_000_000_000);
    let long_ago = now - Duration::from_secs(KEEP_RUNS_FOR_SECS as u64 + 1);

    // Two runs of one account in the same second, which `started_at` cannot
    // tell apart.
    for _ in 0..2 {
        record_run(
            db.conn(),
            &Run {
                account_pk: Pk::new(7),
                started_at: long_ago,
                finished_at: Some(long_ago),
                requests: 1,
                outcome: Some(Outcome::Ok.into()),
                changes: 0,
                posts_skipped: None,
                due_at: None,
                began_at: None,
            },
        )
        .unwrap();
    }

    // The row `status` would show, before anything is swept.
    let shown: i64 = db
        .conn()
        .query_row("SELECT id FROM newest_run", [], |row| row.get(0))
        .unwrap();

    prune(db.conn(), now).unwrap();

    let kept: Vec<i64> = db
        .conn()
        .prepare("SELECT id FROM watch_runs ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        kept,
        vec![shown],
        "retention keeps exactly the row the reader reads, and nothing else"
    );
    assert_eq!(
        last_runs(db.conn()).unwrap().len(),
        1,
        "and the reader still finds it"
    );
}

/// Why a run skipped the posts is kept with the run and read back with
/// the newest one, through the view, which takes a new column as it comes.
#[test]
fn why_a_run_skipped_the_posts_is_read_back_with_it() {
    let mut db = Store::in_memory().unwrap();
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    record_run(
        db.conn(),
        &Run {
            account_pk: Pk::new(7),
            started_at: Epoch::new(1_000),
            finished_at: Some(Epoch::new(1_000)),
            requests: 1,
            outcome: None,
            changes: 0,
            posts_skipped: Some("no_browser".into()),
            due_at: None,
            began_at: None,
        },
    )
    .unwrap();
    assert_eq!(
        last_runs(db.conn()).unwrap()[0].posts_skipped.as_deref(),
        Some("no_browser")
    );
}

/// When a run was due and when it began are kept with it.
#[test]
fn when_a_run_was_due_and_began_is_read_back_with_it() {
    let mut db = Store::in_memory().unwrap();
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    record_run(
        db.conn(),
        &Run {
            account_pk: Pk::new(7),
            started_at: Epoch::new(5_000),
            finished_at: Some(Epoch::new(5_100)),
            requests: 1,
            outcome: None,
            changes: 0,
            posts_skipped: None,
            due_at: Some(Epoch::new(1_000)),
            began_at: Some(Epoch::new(4_900)),
        },
    )
    .unwrap();
    let run = &last_runs(db.conn()).unwrap()[0];
    assert_eq!(run.due_at, Some(Epoch::new(1_000)));
    assert_eq!(run.began_at, Some(Epoch::new(4_900)));
}

/// The two retention windows this file owns, written out.
///
/// Every fixture below is expressed as a multiple of the constant it
/// exercises -- `KEEP_FOR_SECS * 5`, `KEEP_RUNS_FOR_SECS + 1` -- so all of
/// them agree with any value at all: set the capture window to an hour and
/// the whole suite still passes while a month of history disappears
/// overnight, or set it to a decade and the database grows without end. A
/// relative fixture tests the arithmetic. This tests the decision.
#[test]
fn how_long_a_capture_and_a_run_are_kept_are_the_documented_ones() {
    assert_eq!(KEEP_FOR_SECS, 30 * 24 * 3_600, "thirty days of captures");
    assert_eq!(KEEP_RUNS_FOR_SECS, 30 * 24 * 3_600, "thirty days of runs");
}

/// A report this store queues is always addressed, and the type is what
/// says so.
///
/// `Queued::destination` says why it is not an `Option`.
#[test]
fn a_queued_report_carries_the_address_it_was_made_for() {
    const HERE: &str = "https://n8n.local/webhook/snob";
    const THE_TEST_RUN: &str = "https://n8n.local/webhook-test/snob";

    let mut db = Store::in_memory().unwrap();
    let capture = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    commit_report(
        &mut db,
        Pk::new(7),
        &[(ListKind::Followers, capture)],
        Epoch::new(1_700),
        None,
        &[],
        None,
        Some(Queued {
            run_id: "run-1",
            body: "{}",
            destination: HERE,
            form: None,
        }),
    )
    .unwrap();

    assert!(
        crate::store::db::deliveries::due(db.conn(), Epoch::new(1_700), 10, THE_TEST_RUN)
            .unwrap()
            .is_empty(),
        "a report committed for {HERE} was drained to {THE_TEST_RUN}"
    );
    assert_eq!(
        crate::store::db::deliveries::due(db.conn(), Epoch::new(1_700), 10, HERE)
            .unwrap()
            .len(),
        1,
        "and it is still owed where it was addressed"
    );
}

/// The posts a report names are written with it or not at all: a report
/// that cannot be queued (here, a run id already used) leaves no post
/// recorded as reported, so the next run names it again.
#[test]
fn a_report_and_the_posts_it_names_land_together_or_not_at_all() {
    use crate::store::db::watch_posts;

    let mut db = Store::in_memory().unwrap();
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    let queued = |run_id| Queued {
        run_id,
        body: "{}",
        destination: "https://n8n.local/webhook/snob",
        form: None,
    };
    commit_report(
        &mut db,
        Pk::new(7),
        &[],
        Epoch::new(1_700),
        None,
        &[],
        None,
        Some(queued("run-1")),
    )
    .unwrap();

    let posts = watch_posts::Commit {
        seen: vec![watch_posts::Seen {
            media_pk: 9,
            code: "C9".to_string(),
            taken_at: Epoch::new(1_600),
            pinned: false,
        }],
        news: vec![9],
        floor: Epoch::new(1_600),
        ..watch_posts::Commit::default()
    };
    let refused = commit_report(
        &mut db,
        Pk::new(7),
        &[],
        Epoch::new(1_800),
        None,
        &[],
        Some(&posts),
        Some(queued("run-1")),
    );
    assert!(refused.is_err(), "the run id was used already");
    assert_eq!(watch_posts::mark(db.conn(), Pk::new(7)).unwrap(), None);
    assert!(
        watch_posts::newest(db.conn(), Pk::new(7), 12)
            .unwrap()
            .is_empty()
    );

    commit_report(
        &mut db,
        Pk::new(7),
        &[],
        Epoch::new(1_800),
        None,
        &[],
        Some(&posts),
        Some(queued("run-2")),
    )
    .unwrap();
    assert_eq!(
        watch_posts::mark(db.conn(), Pk::new(7))
            .unwrap()
            .unwrap()
            .reported_at,
        Some(Epoch::new(1_800))
    );
    assert_eq!(
        watch_posts::newest(db.conn(), Pk::new(7), 12).unwrap(),
        vec![9]
    );
}

/// The quiet run: the same capture, a later moment.
///
/// This is `Basis::Unchanged`, whose `mark_to()` is the id already in the
/// row, and it is the common case -- two unmoved counters, one request. It
/// is a tripwire for the guard somebody will reach for: an upsert
/// conditioned on `excluded.snapshot_id > watch_marks.snapshot_id` declines
/// this write, and `compared_at` -- what `snob watch status` prints as "last
/// reported on" -- stops moving on a monitor that is working perfectly.
#[test]
fn a_quiet_run_moves_the_moment_without_moving_the_capture() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    set_mark(
        db.conn(),
        Pk::new(7),
        ListKind::Followers,
        id,
        Epoch::new(1_700),
    )
    .unwrap();
    set_mark(
        db.conn(),
        Pk::new(7),
        ListKind::Followers,
        id,
        Epoch::new(1_800),
    )
    .unwrap();

    assert_eq!(
        mark(db.conn(), Pk::new(7), ListKind::Followers).unwrap(),
        Some(Mark {
            snapshot_id: Some(id),
            compared_at: Epoch::new(1_800),
        }),
        "a run that found nothing still reported, and status says when"
    );
}

/// And a receipt whose capture retention took can be marked again.
///
/// The other tripwire, and the sharper one. `snapshot_id` is nullable by
/// `ON DELETE SET NULL` -- the neighboring test pins that state -- so an
/// ordering guard written as `excluded.snapshot_id >= watch_marks.snapshot_id`
/// compares against NULL, which is NULL, which `DO UPDATE ... WHERE` reads as
/// false. The write is declined with no error, the account never gets a new
/// baseline, and every run from then on is a `Basis::Baseline` that reports
/// nothing. A monitor gone silent for good, closed by the guard meant to
/// protect it.
#[test]
fn a_receipt_whose_capture_was_pruned_can_be_marked_again() {
    let mut db = Store::in_memory().unwrap();
    let first = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    set_mark(
        db.conn(),
        Pk::new(7),
        ListKind::Followers,
        first,
        Epoch::new(1_700),
    )
    .unwrap();

    db.conn()
        .execute("DELETE FROM snapshots WHERE id = ?1", params![first])
        .unwrap();
    assert_eq!(
        mark(db.conn(), Pk::new(7), ListKind::Followers)
            .unwrap()
            .unwrap()
            .snapshot_id,
        None,
        "the fixture depends on the receipt outliving its capture"
    );

    let second = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    set_mark(
        db.conn(),
        Pk::new(7),
        ListKind::Followers,
        second,
        Epoch::new(1_800),
    )
    .unwrap();

    assert_eq!(
        mark(db.conn(), Pk::new(7), ListKind::Followers).unwrap(),
        Some(Mark {
            snapshot_id: Some(second),
            compared_at: Epoch::new(1_800),
        }),
        "the next run lays a new baseline, and this is where it is recorded"
    );
}

/// What happens when retention takes the capture a mark points at.
///
/// The row has to survive with its `compared_at` intact: the baseline is
/// gone, so the next run lays down a new one and reports nothing — but the
/// left edge of the rename window is still known, which is why this is
/// `ON DELETE SET NULL` and not `CASCADE`. With CASCADE the whole receipt
/// would go and the next run would have no idea which renames it had
/// already announced.
#[test]
fn pruning_the_marked_capture_leaves_the_receipt_behind() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    set_mark(
        db.conn(),
        Pk::new(7),
        ListKind::Followers,
        id,
        Epoch::new(1_700),
    )
    .unwrap();

    db.conn()
        .execute("DELETE FROM snapshots WHERE id = ?1", params![id])
        .unwrap();

    assert_eq!(
        mark(db.conn(), Pk::new(7), ListKind::Followers).unwrap(),
        Some(Mark {
            snapshot_id: None,
            compared_at: Epoch::new(1_700),
        }),
        "the baseline is gone but what has already been reported is not"
    );
}

#[test]
fn a_rename_inside_the_window_is_reported_with_both_names() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "before")]);

    // The walk that sees the new name is what files the history row.
    users::upsert(db.conn(), &user(1, "after")).unwrap();

    let found = renames_since(db.conn(), id, 0, head_now(db.conn())).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].pk, Pk::new(1));
    assert_eq!(found[0].from, "before");
    assert_eq!(found[0].to, "after");
}

#[test]
fn renames_between_two_moments_name_the_first_and_the_last_name() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "first")]);
    users::upsert(db.conn(), &user(1, "second")).unwrap();
    users::upsert(db.conn(), &user(1, "third")).unwrap();
    let now = snob_core::clock::now();

    let found = renames_between(db.conn(), &[id], Epoch::new(0), now).unwrap();
    assert_eq!(found.len(), 1, "one account, one rename: {found:?}");
    assert_eq!(
        (found[0].from.as_str(), found[0].to.as_str()),
        ("first", "third")
    );

    // A window that ended before the renames holds none, and nor does a
    // capture the account is not in.
    assert!(
        renames_between(db.conn(), &[id], Epoch::new(0), Epoch::new(1))
            .unwrap()
            .is_empty()
    );
    assert!(
        renames_between(db.conn(), &[id + 99], Epoch::new(0), now)
            .unwrap()
            .is_empty()
    );
}

/// The bound that stops one event being announced by two runs in a row.
///
/// The whole point of bounding by id: this holds even though both the
/// rename and both reports happen inside the same second, which is exactly
/// the case a `changed_at` comparison cannot decide.
#[test]
fn a_rename_already_reported_is_not_reported_again() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "before")]);
    users::upsert(db.conn(), &user(1, "after")).unwrap();

    assert_eq!(
        renames_since(db.conn(), id, 0, head_now(db.conn()))
            .unwrap()
            .len(),
        1
    );

    let head = history_head(db.conn()).unwrap();
    assert!(
        renames_since(db.conn(), id, head, head_now(db.conn()))
            .unwrap()
            .is_empty(),
        "the run that reported it stopped at that id, so the next window starts after it"
    );
}

/// The window has a top as well as a bottom, and a rename filed above it is
/// left for the next run.
///
/// `renames_since` says why the top matters.
#[test]
fn a_rename_filed_after_the_head_was_read_waits_for_the_next_window() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "before"), user(2, "other")]);

    // What this run will report on, and the head it read before comparing.
    users::upsert(db.conn(), &user(1, "after")).unwrap();
    let head = head_now(db.conn());

    // And what another process files while the comparison is running.
    users::upsert(db.conn(), &user(2, "other_after")).unwrap();

    let found = renames_since(db.conn(), id, 0, head).unwrap();
    assert_eq!(found.len(), 1, "only what was inside the window: {found:?}");
    assert_eq!(found[0].pk, Pk::new(1));

    // And the next run, starting where this one stopped, picks up the one
    // that arrived late rather than losing it.
    let next = renames_since(db.conn(), id, head, head_now(db.conn())).unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].pk, Pk::new(2));
}

/// The newest run of each account outlives the retention window.
///
/// The delete was unqualified where every other rule in `prune` protects the
/// newest row of its kind, and its comment said nothing else read the table
/// back — false about this very module, since `watch::status::health` reads
/// `last_runs` and decides from it whether the monitor is working. So a
/// monitor whose session expired went, after thirty days, from "the last run
/// ended in no_session" and exit 1 to "it has not run yet" and exit 0, and a
/// probe polling that code watched it turn green with nothing fixed.
///
/// Reachable without anything else running: `settle` calls `prune` on the
/// no-session branch of `once`, which records no run of its own.
#[test]
fn the_last_run_of_an_account_is_never_pruned() {
    let mut db = Store::in_memory().unwrap();
    let _ = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    let long_ago = Epoch::new(1_000);
    for started_at in [long_ago, long_ago + Duration::from_secs(1)] {
        record_run(
            db.conn(),
            &Run {
                account_pk: Pk::new(7),
                started_at,
                finished_at: Some(started_at),
                requests: 0,
                outcome: Some(Outcome::NoSession.into()),
                changes: 0,
                posts_skipped: None,
                due_at: None,
                began_at: None,
            },
        )
        .unwrap();
    }

    prune(
        db.conn(),
        long_ago + Duration::from_secs(KEEP_RUNS_FOR_SECS as u64 + 10),
    )
    .unwrap();

    let runs = last_runs(db.conn()).unwrap();
    assert_eq!(runs.len(), 1, "the newest one stays: {runs:?}");
    assert_eq!(runs[0].started_at, long_ago + Duration::from_secs(1));
    assert_eq!(
        runs[0].outcome,
        Some(Outcome::NoSession.into()),
        "and it still says what stopped it, which is the whole point"
    );
}

/// Zero is what a mark that has never reported carries, and an empty
/// history has to agree with it — otherwise the first window is off by one
/// row in whichever direction the disagreement goes.
#[test]
fn an_empty_history_starts_where_an_unreported_mark_does() {
    let db = Store::in_memory().unwrap();
    assert_eq!(history_head(db.conn()).unwrap(), 0);
}

/// Back-dates a capture, so retention can be tested without waiting a
/// month. Raw SQL for the same reason `tests/cache.rs` uses it: there is no
/// legitimate way to write a `taken_at` in the past.
fn age(db: &Store, id: i64, seconds: i64) {
    db.conn()
        .execute(
            "UPDATE snapshots SET taken_at = taken_at - ?2, started_at = started_at - ?2
                 WHERE id = ?1",
            params![id, seconds],
        )
        .unwrap();
}

#[test]
fn an_old_capture_nothing_needs_is_removed_with_its_members() {
    let mut db = Store::in_memory().unwrap();
    let old = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    // The one `snob changes` compares the newest with, which is kept.
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    let newer = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    age(&db, old, KEEP_FOR_SECS + 1);

    assert_eq!(
        prune(db.conn(), snob_core::clock::now()).unwrap().captures,
        1
    );
    assert!(snapshots::find_usable(db.conn(), old).unwrap().is_none());
    assert!(snapshots::find_usable(db.conn(), newer).unwrap().is_some());

    let members: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM snapshot_members WHERE snapshot_id = ?1",
            params![old],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(members, 0, "the members go with the capture");
}

#[test]
fn the_capture_before_the_newest_is_kept_however_old_it_is() {
    let mut db = Store::in_memory().unwrap();
    let before = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    let newest = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    age(&db, before, KEEP_FOR_SECS * 5);

    assert_eq!(
        snapshots::prune(db.conn(), snob_core::clock::now()).unwrap(),
        0
    );
    let whole: Vec<i64> = snapshots::usable(db.conn(), Pk::new(7), ListKind::Followers)
        .unwrap()
        .iter()
        .map(|capture| capture.id)
        .collect();
    assert_eq!(whole, [newest, before]);
}

/// The sweep a walk runs is of captures alone: a report still owed is the
/// monitor's to give up on, since only the monitor's run can say so.
#[test]
fn sweeping_captures_expires_no_report() {
    let mut db = Store::in_memory().unwrap();
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    let long_ago = Epoch::new(1_000);
    let id = super::super::deliveries::enqueue(
        db.conn(),
        "run-1",
        Pk::new(7),
        "{}",
        long_ago,
        "https://example.test/hook",
    )
    .unwrap();

    snapshots::prune(db.conn(), snob_core::clock::now()).unwrap();
    assert_eq!(
        super::super::deliveries::state(db.conn(), id)
            .unwrap()
            .as_deref(),
        Some("pending")
    );
}

#[test]
fn the_monitors_last_start_and_a_window_of_renames_are_sought() {
    let db = Store::in_memory().unwrap();
    let last = crate::store::db::plan(db.conn(), LAST_STARTED);
    assert!(last.contains("watch_runs_started"), "{last}");
    assert!(!last.contains("TEMP B-TREE"), "it is sorted: {last}");

    let renames = crate::store::db::plan(db.conn(), RENAMES_BETWEEN);
    assert!(renames.contains("username_history_changed"), "{renames}");
    assert!(!renames.contains("SCAN h"), "{renames}");
}

/// The rule the whole of retention has to respect. Taking the marked
/// capture leaves the next run with no baseline, so it reports nothing —
/// one silently missed report, and no error anywhere.
/// `snob changes`, asked nothing else, compares a list's newest whole
/// capture with the one before it. A list walked less than once a month
/// would otherwise lose that one to the sweep its own next walk runs.
#[test]
fn the_capture_a_mark_points_at_is_kept_however_old_it_is() {
    let mut db = Store::in_memory().unwrap();
    let marked = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    // A newer one, so the marked capture is not kept merely for being last.
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    set_mark(
        db.conn(),
        Pk::new(7),
        ListKind::Followers,
        marked,
        Epoch::new(1_000),
    )
    .unwrap();
    age(&db, marked, KEEP_FOR_SECS * 10);

    prune(db.conn(), snob_core::clock::now()).unwrap();
    assert!(
        snapshots::find_usable(db.conn(), marked).unwrap().is_some(),
        "the baseline of the next diff was pruned"
    );
}

/// However old everything is, the newest of each list stays: it is what the
/// cache serves and what a crossing reads.
#[test]
fn the_newest_capture_of_each_list_is_always_kept() {
    let mut db = Store::in_memory().unwrap();
    let followers = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    users::ensure(db.conn(), Pk::new(7)).unwrap();
    let opened = snapshots::begin(db.conn(), Pk::new(7), ListKind::Following, None).unwrap();
    snapshots::save_page(&mut db, opened.id, &[user(2, "two")], None).unwrap();
    snapshots::close(
        db.conn(),
        opened.id,
        snob_core::model::StopReason::Completed,
    )
    .unwrap();

    age(&db, followers, KEEP_FOR_SECS * 5);
    age(&db, opened.id, KEEP_FOR_SECS * 5);

    assert_eq!(
        prune(db.conn(), snob_core::clock::now()).unwrap().captures,
        0
    );
    assert!(
        snapshots::find_usable(db.conn(), followers)
            .unwrap()
            .is_some()
    );
    assert!(
        snapshots::find_usable(db.conn(), opened.id)
            .unwrap()
            .is_some()
    );
}

/// An interrupted walk is resumed from its rows. Taking them would end a
/// resume somebody is in the middle of, and the resume window is what
/// decides when a partial stops being useful — not this.
#[test]
fn an_unfinished_walk_is_left_alone() {
    let mut db = Store::in_memory().unwrap();
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    let partial = snapshots::begin(db.conn(), Pk::new(7), ListKind::Followers, None)
        .unwrap()
        .id;
    snapshots::save_page(&mut db, partial, &[user(3, "three")], Some("cursor")).unwrap();
    age(&db, partial, KEEP_FOR_SECS * 5);

    prune(db.conn(), snob_core::clock::now()).unwrap();
    let still_there: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM snapshots WHERE id = ?1",
            params![partial],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(still_there, 1);
}

/// A report still owed is work, not history. Deleting one would lose a
/// change that was still going to be delivered.
#[test]
fn a_report_still_waiting_is_never_pruned() {
    let mut db = Store::in_memory().unwrap();
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    let now = snob_core::clock::now();
    // A year, written out rather than taken from the constant it is meant
    // to exercise. `deliveries` owns that number now, and
    // `how_long_a_settled_report_is_kept_is_the_documented_one` is what pins
    // it; a fixture expressed as a multiple of it agrees with anything.
    let long_ago = now - Duration::from_secs(365 * 24 * 3_600);
    // Owed, and young enough to still be news — the other half of the rule
    // is the test below.
    let owed = crate::store::db::deliveries::enqueue(
        db.conn(),
        "owed",
        Pk::new(7),
        "{}",
        now - Duration::from_secs(60),
        "https://receiver.example",
    )
    .unwrap();
    let done = crate::store::db::deliveries::enqueue(
        db.conn(),
        "done",
        Pk::new(7),
        "{}",
        long_ago,
        "https://receiver.example",
    )
    .unwrap();
    crate::store::db::deliveries::delivered(db.conn(), done, 200, long_ago).unwrap();

    prune(db.conn(), now).unwrap();

    assert_eq!(
        crate::store::db::deliveries::state(db.conn(), owed)
            .unwrap()
            .as_deref(),
        Some("pending"),
        "a report that has not been delivered is still owed"
    );
    assert!(
        crate::store::db::deliveries::state(db.conn(), done)
            .unwrap()
            .is_none(),
        "a settled one from a week ago is only a record"
    );
}

/// The other half: a report nothing ever retried does not stay owed forever.
///
/// `deliveries::failed` is reached only by a run that *tries* the report,
/// so removing `[webhook]` from the configuration, or a walk that failed
/// before the delivery step, must not leave rows owed indefinitely. Marked
/// rather than deleted, so `status` can still say why.
#[test]
fn a_report_too_old_to_be_news_stops_being_owed() {
    let mut db = Store::in_memory().unwrap();
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    let now = snob_core::clock::now();
    let stale = now - Duration::from_secs(crate::store::db::deliveries::MAX_AGE_SECS as u64 + 1);
    let id = crate::store::db::deliveries::enqueue(
        db.conn(),
        "stale",
        Pk::new(7),
        "{}",
        stale,
        "https://receiver.example",
    )
    .unwrap();
    assert_eq!(crate::store::db::deliveries::pending(db.conn()).unwrap(), 1);

    prune(db.conn(), now).unwrap();

    assert_eq!(
        crate::store::db::deliveries::state(db.conn(), id)
            .unwrap()
            .as_deref(),
        Some("expired")
    );
    assert!(
        crate::store::db::deliveries::due(db.conn(), now, 10, "https://receiver.example")
            .unwrap()
            .is_empty(),
        "and it does not go out as news"
    );
}

/// Runs are a log. `--every 30m` over three accounts writes some fifty
/// thousand rows a year, and they have to be swept.
#[test]
fn the_run_log_does_not_grow_without_end() {
    let mut db = Store::in_memory().unwrap();
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    let now = snob_core::clock::now();
    for age in [KEEP_RUNS_FOR_SECS as u64 + 1, 60] {
        record_run(
            db.conn(),
            &Run {
                account_pk: Pk::new(7),
                started_at: now - Duration::from_secs(age),
                finished_at: Some(now - Duration::from_secs(age)),
                requests: 1,
                outcome: Some(Outcome::Ok.into()),
                changes: 0,
                posts_skipped: None,
                due_at: None,
                began_at: None,
            },
        )
        .unwrap();
    }

    prune(db.conn(), now).unwrap();

    let left: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM watch_runs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, 1, "the old one goes and the recent one stays");
    assert_eq!(
        one_of(&last_runs(db.conn()).unwrap(), Pk::new(7)).started_at,
        now - Duration::from_secs(60)
    );
}

/// A run belongs to an account, and `status` speaks per account.
///
/// One query with no predicate always answered with whichever account came
/// last in the configuration, so `status` said "found nothing" on a tick
/// where an earlier account had found five.
#[test]
fn the_last_run_is_the_last_run_of_that_account() {
    let mut db = Store::in_memory().unwrap();
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
    account_with_capture(&mut db, Pk::new(8), &[user(2, "two")]);

    let now = snob_core::clock::now();
    for (pk, changes) in [(Pk::new(7), 5u32), (Pk::new(8), 0)] {
        record_run(
            db.conn(),
            &Run {
                account_pk: pk,
                started_at: now,
                finished_at: Some(now),
                requests: 1,
                outcome: Some(Outcome::Ok.into()),
                changes,
                posts_skipped: None,
                due_at: None,
                began_at: None,
            },
        )
        .unwrap();
    }

    assert_eq!(
        one_of(&last_runs(db.conn()).unwrap(), Pk::new(7)).changes,
        5
    );
    assert_eq!(
        one_of(&last_runs(db.conn()).unwrap(), Pk::new(8)).changes,
        0
    );
}

/// `username_history` holds everybody this tool has ever seen. A diff about
/// one list may only speak about the people in it.
#[test]
fn somebody_outside_the_capture_is_not_reported() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    users::upsert(db.conn(), &user(2, "stranger")).unwrap();
    users::upsert(db.conn(), &user(2, "stranger_renamed")).unwrap();

    assert!(
        renames_since(db.conn(), id, 0, head_now(db.conn()))
            .unwrap()
            .is_empty()
    );
}

/// Somebody who changed their name twice moved once, from where they
/// started. Reading the latest history row instead would report the middle
/// name as the old one, which is a name the user never saw.
#[test]
fn two_renames_in_one_window_are_one_move_from_the_first_name() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "first")]);

    users::upsert(db.conn(), &user(1, "second")).unwrap();
    users::upsert(db.conn(), &user(1, "third")).unwrap();

    let found = renames_since(db.conn(), id, 0, head_now(db.conn())).unwrap();
    assert_eq!(found.len(), 1, "one account moved, so one line about it");
    assert_eq!(found[0].from, "first");
    assert_eq!(found[0].to, "third");
}

/// Renamed and renamed back is not news. The history has two rows and the
/// current name equals the original, which would otherwise be announced as
/// "@someone is now @someone".
#[test]
fn a_name_that_came_back_to_where_it_started_is_not_a_rename() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "original")]);

    users::upsert(db.conn(), &user(1, "briefly")).unwrap();
    users::upsert(db.conn(), &user(1, "original")).unwrap();

    assert!(
        renames_since(db.conn(), id, 0, head_now(db.conn()))
            .unwrap()
            .is_empty()
    );
}
