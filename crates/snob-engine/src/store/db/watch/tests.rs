use super::*;
use crate::store::db::{Store, accounts, snapshots, users};
use snob_core::model::User;
use snob_core::outcome::Outcome;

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

fn head_now(conn: &Connection) -> i64 {
    history_head(conn).unwrap()
}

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

#[test]
fn the_run_retention_keeps_is_the_run_status_shows() {
    let db = Store::in_memory().unwrap();
    users::upsert(db.conn(), &user(7, "me")).unwrap();
    accounts::upsert(db.conn(), Pk::new(7), true).unwrap();
    let now = Epoch::new(2_000_000_000);
    let long_ago = now - Duration::from_secs(KEEP_RUNS_FOR_SECS as u64 + 1);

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

#[test]
fn how_long_a_capture_and_a_run_are_kept_are_the_documented_ones() {
    assert_eq!(KEEP_FOR_SECS, 30 * 24 * 3_600, "thirty days of captures");
    assert_eq!(KEEP_RUNS_FOR_SECS, 30 * 24 * 3_600, "thirty days of runs");
}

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

#[test]
fn a_rename_filed_after_the_head_was_read_waits_for_the_next_window() {
    let mut db = Store::in_memory().unwrap();
    let id = account_with_capture(&mut db, Pk::new(7), &[user(1, "before"), user(2, "other")]);

    users::upsert(db.conn(), &user(1, "after")).unwrap();
    let head = head_now(db.conn());

    users::upsert(db.conn(), &user(2, "other_after")).unwrap();

    let found = renames_since(db.conn(), id, 0, head).unwrap();
    assert_eq!(found.len(), 1, "only what was inside the window: {found:?}");
    assert_eq!(found[0].pk, Pk::new(1));

    let next = renames_since(db.conn(), id, head, head_now(db.conn())).unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].pk, Pk::new(2));
}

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

#[test]
fn an_empty_history_starts_where_an_unreported_mark_does() {
    let db = Store::in_memory().unwrap();
    assert_eq!(history_head(db.conn()).unwrap(), 0);
}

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

#[test]
fn the_capture_a_mark_points_at_is_kept_however_old_it_is() {
    let mut db = Store::in_memory().unwrap();
    let marked = account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);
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

#[test]
fn a_report_still_waiting_is_never_pruned() {
    let mut db = Store::in_memory().unwrap();
    account_with_capture(&mut db, Pk::new(7), &[user(1, "one")]);

    let now = snob_core::clock::now();
    let long_ago = now - Duration::from_secs(365 * 24 * 3_600);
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
