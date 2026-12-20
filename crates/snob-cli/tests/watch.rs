use snob_core::model::{ListKind, StopReason, User};
use wiremock::MockServer;

use snob_engine::automation::monitor;
use snob_engine::fixtures::{self, SnapshotSeed};
use snob_engine::session::app::Acting;

mod common;
use common::{ME, app_in_memory, user};

fn users(names: &[(u64, &str)]) -> Vec<User> {
    names.iter().map(|&(pk, n)| user(pk, n)).collect()
}

fn walked_in(app: &mut Acting, kind: ListKind, members: &[User]) -> i64 {
    fixtures::seed_snapshot(
        app,
        &SnapshotSeed {
            account: ME,
            is_self: true,
            kind,
            declared: Some(members.len() as u64),
            members,
            cursor: None,
            reason: StopReason::Completed,
        },
    )
    .unwrap()
}

fn cut_short_in(app: &mut Acting, kind: ListKind, members: &[User]) -> i64 {
    fixtures::seed_snapshot(
        app,
        &SnapshotSeed {
            account: ME,
            is_self: true,
            kind,
            declared: Some(9_000),
            members,
            cursor: Some("cursor"),
            reason: StopReason::Truncated,
        },
    )
    .unwrap()
}

#[tokio::test]
async fn a_first_look_reports_nothing_at_all() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a"), (2, "b")]));
    let report = monitor::record_from_store(&mut app, None).unwrap();

    assert!(
        report.changes().is_empty(),
        "a first look has nothing to compare against"
    );
    assert!(matches!(
        report.followers.unwrap().basis,
        snob_core::watch::Basis::Baseline { .. }
    ));
}

#[tokio::test]
async fn a_first_look_leaves_a_mark_so_the_next_one_can_speak() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a"), (2, "b")]));
    monitor::record_from_store(&mut app, None).unwrap();

    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a"), (3, "c")]));

    let report = monitor::record_from_store(&mut app, None).unwrap();
    let changes = report.changes();

    assert_eq!(changes.followers.gained.len(), 1, "one arrived");
    assert_eq!(changes.followers.gained[0].username, "c");
    assert_eq!(changes.followers.lost.len(), 1, "one left");
    assert_eq!(changes.followers.lost[0].username, "b");
}

#[tokio::test]
async fn asking_without_advancing_gives_the_same_answer_twice() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a")]));
    monitor::record_from_store(&mut app, None).unwrap();
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a"), (2, "b")]));

    let first = monitor::from_store(&app, None).unwrap();
    let second = monitor::from_store(&app, None).unwrap();

    assert_eq!(first.changes().len(), 1);
    assert_eq!(
        second.changes().len(),
        first.changes().len(),
        "asking a question must not change its answer"
    );
}

#[tokio::test]
async fn a_change_is_reported_once_and_not_again() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a")]));
    monitor::record_from_store(&mut app, None).unwrap();
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a"), (2, "b")]));

    assert_eq!(
        monitor::record_from_store(&mut app, None)
            .unwrap()
            .changes()
            .len(),
        1
    );
    assert!(
        monitor::record_from_store(&mut app, None)
            .unwrap()
            .changes()
            .is_empty(),
        "the same arrival must not be announced twice"
    );
}

#[tokio::test]
async fn a_list_nothing_has_touched_reads_as_unchanged() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a")]));
    monitor::record_from_store(&mut app, None).unwrap();

    let report = monitor::record_from_store(&mut app, None).unwrap();
    assert!(matches!(
        report.followers.unwrap().basis,
        snob_core::watch::Basis::Unchanged { .. }
    ));
}

#[tokio::test]
async fn a_walk_that_stopped_short_is_never_compared_against() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(
        &mut app,
        ListKind::Followers,
        &users(&[(1, "a"), (2, "b"), (3, "c")]),
    );
    monitor::record_from_store(&mut app, None).unwrap();

    cut_short_in(&mut app, ListKind::Followers, &users(&[(1, "a")]));

    let report = monitor::record_from_store(&mut app, None).unwrap();
    assert!(
        report.changes().is_empty(),
        "two accounts would have been reported as departures because a walk was cut short"
    );
}

#[tokio::test]
async fn reporting_the_followers_does_not_silence_the_following() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a")]));
    walked_in(&mut app, ListKind::Following, &users(&[(5, "e")]));
    monitor::record_from_store(&mut app, None).unwrap();

    walked_in(&mut app, ListKind::Following, &users(&[(5, "e"), (6, "f")]));

    let report = monitor::record_from_store(&mut app, None).unwrap();
    assert_eq!(report.changes().following.gained.len(), 1);
    assert_eq!(report.changes().following.gained[0].username, "f");
}

#[tokio::test]
async fn a_manual_run_between_reports_does_not_swallow_the_changes() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a")]));
    monitor::record_from_store(&mut app, None).unwrap();

    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a"), (2, "b")]));
    walked_in(
        &mut app,
        ListKind::Followers,
        &users(&[(1, "a"), (2, "b"), (3, "c")]),
    );

    let report = monitor::record_from_store(&mut app, None).unwrap();
    let changes = report.changes();
    let gained: Vec<&str> = changes
        .followers
        .gained
        .iter()
        .map(|u| u.username.as_str())
        .collect();

    assert_eq!(
        gained,
        vec!["b", "c"],
        "both arrivals happened since the last report, so both are news"
    );
}

#[tokio::test]
async fn a_rename_is_reported_as_a_rename_and_nothing_else() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "before")]));
    monitor::record_from_store(&mut app, None).unwrap();

    walked_in(&mut app, ListKind::Followers, &users(&[(1, "after")]));

    let report = monitor::record_from_store(&mut app, None).unwrap();
    let changes = report.changes();

    assert!(
        changes.followers.is_empty(),
        "the same person did not leave and arrive"
    );
    assert_eq!(changes.renamed.len(), 1);
    assert_eq!(changes.renamed[0].from, "before");
    assert_eq!(changes.renamed[0].to, "after");
}

#[tokio::test]
async fn a_rename_of_somebody_only_in_the_following_list_is_reported() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a_follower")]));
    walked_in(&mut app, ListKind::Following, &users(&[(2, "before")]));
    monitor::record_from_store(&mut app, None).unwrap();

    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a_follower")]));
    walked_in(&mut app, ListKind::Following, &users(&[(2, "after")]));

    let report = monitor::record_from_store(&mut app, None).unwrap();
    let changes = report.changes();

    assert_eq!(changes.renamed.len(), 1, "they are in a list this watches");
    assert_eq!(changes.renamed[0].from, "before");
    assert_eq!(changes.renamed[0].to, "after");
}

#[tokio::test]
async fn a_rename_is_reported_when_only_the_following_list_moved() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a_follower")]));
    walked_in(&mut app, ListKind::Following, &users(&[(2, "before")]));
    monitor::record_from_store(&mut app, None).unwrap();

    walked_in(&mut app, ListKind::Following, &users(&[(2, "after")]));

    let report = monitor::record_from_store(&mut app, None).unwrap();
    assert_eq!(
        report.changes().renamed.len(),
        1,
        "the list that was walked had a rename in it"
    );
}

#[tokio::test]
async fn a_rename_is_not_repeated_when_one_list_was_refused() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "before")]));
    walked_in(&mut app, ListKind::Following, &users(&[(1, "before")]));
    monitor::record_from_store(&mut app, None).unwrap();

    walked_in(&mut app, ListKind::Followers, &users(&[(1, "after")]));
    cut_short_in(&mut app, ListKind::Following, &users(&[(1, "after")]));

    assert_eq!(
        monitor::record_from_store(&mut app, None)
            .unwrap()
            .changes()
            .renamed
            .len(),
        1,
        "reported once"
    );

    walked_in(&mut app, ListKind::Following, &users(&[(1, "after")]));
    assert!(
        monitor::record_from_store(&mut app, None)
            .unwrap()
            .changes()
            .renamed
            .is_empty(),
        "and not again once the other list catches up"
    );
}

#[tokio::test]
async fn a_rename_filed_while_the_lists_sat_still_is_still_reported() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "before")]));
    walked_in(&mut app, ListKind::Following, &users(&[(1, "before")]));
    monitor::record_from_store(&mut app, None).unwrap();

    fixtures::upsert_user(&app, &user(1, "after")).unwrap();

    let changes = monitor::record_from_store(&mut app, None)
        .unwrap()
        .changes();
    assert_eq!(changes.renamed.len(), 1, "the rename was stepped over");
    assert_eq!(changes.renamed[0].from, "before");

    assert!(
        monitor::record_from_store(&mut app, None)
            .unwrap()
            .changes()
            .renamed
            .is_empty(),
        "and it is not announced a second time"
    );
}

#[tokio::test]
async fn a_list_reported_for_the_first_time_does_not_replay_old_renames() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "before")]));
    monitor::record_from_store(&mut app, None).unwrap();

    walked_in(&mut app, ListKind::Followers, &users(&[(1, "after")]));
    assert_eq!(
        monitor::record_from_store(&mut app, None)
            .unwrap()
            .changes()
            .renamed
            .len(),
        1,
        "reported once, from the only list there is"
    );

    walked_in(&mut app, ListKind::Following, &users(&[(1, "after")]));
    assert!(
        monitor::record_from_store(&mut app, None)
            .unwrap()
            .changes()
            .renamed
            .is_empty(),
        "the rename was announced twice"
    );
}

#[tokio::test]
async fn a_friend_who_renamed_themselves_is_reported_once() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "before")]));
    walked_in(&mut app, ListKind::Following, &users(&[(1, "before")]));
    monitor::record_from_store(&mut app, None).unwrap();

    walked_in(&mut app, ListKind::Followers, &users(&[(1, "after")]));
    walked_in(&mut app, ListKind::Following, &users(&[(1, "after")]));

    let report = monitor::record_from_store(&mut app, None).unwrap();
    assert_eq!(
        report.changes().renamed.len(),
        1,
        "one person changed their name once"
    );
}

#[tokio::test]
async fn an_account_with_nothing_walked_reports_nothing_stored() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);

    let report = monitor::record_from_store(&mut app, None).unwrap();
    assert!(report.followers.is_none());
    assert!(report.following.is_none());
    assert!(report.posts.is_none());
    assert!(report.changes().is_empty());
}

#[tokio::test]
async fn an_unknown_account_is_refused_with_something_to_do_about_it() {
    let server = MockServer::start().await;
    let app = app_in_memory(&server);

    let error =
        monitor::from_store(&app, Some("stranger")).expect_err("nothing is stored about them");
    let text = error.to_string();

    assert!(text.contains("stranger"), "{text}");
    assert!(text.contains("snob followers"), "{text}");
    assert!(
        !text.contains("--cache"),
        "this command has no --cache: {text}"
    );
}

#[tokio::test]
async fn the_rename_cursor_moves_only_over_lists_a_mark_was_written_for() {
    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "before")]));
    walked_in(&mut app, ListKind::Following, &users(&[(2, "before_too")]));
    monitor::record_from_store(&mut app, None).unwrap();

    fixtures::upsert_user(&app, &user(1, "after")).unwrap();

    let report = monitor::record_from_store(&mut app, None).unwrap();
    assert_eq!(report.changes().renamed.len(), 1, "the rename was reported");

    assert!(
        fixtures::watch_rename_cursor(&app, ME).unwrap() > 0,
        "a window that was read is a window that is closed"
    );
    for kind in [ListKind::Followers, ListKind::Following] {
        assert!(
            fixtures::watch_mark(&app, ME, kind).unwrap().is_some(),
            "the cursor closed a window over {kind:?}, which no mark says was reported on"
        );
    }
}

#[tokio::test]
async fn one_list_reported_on_is_not_a_baseline_to_either_reader() {
    use snob_engine::automation::monitor::check::{CheckReport, Verdict, baseline_of};

    let server = MockServer::start().await;
    let mut app = app_in_memory(&server);
    walked_in(&mut app, ListKind::Followers, &users(&[(1, "a")]));
    monitor::record_from_store(&mut app, None).unwrap();

    walked_in(&mut app, ListKind::Following, &users(&[(2, "b")]));

    let both = |app: &Acting| {
        let checked = baseline_of(app, ME);
        let verdict = checked.verdict;
        let wants = CheckReport {
            checked: vec![checked],
        }
        .wants_a_baseline();
        (verdict, wants)
    };

    assert_eq!(
        both(&app),
        (Verdict::Warned, true),
        "one list reported on and one never is not something to compare against"
    );

    monitor::record_from_store(&mut app, None).unwrap();
    assert_eq!(
        both(&app),
        (Verdict::Ok, false),
        "and once both have been reported on, neither reader asks for a baseline"
    );
}
