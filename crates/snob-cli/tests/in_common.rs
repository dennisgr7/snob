//! The people you both know, end to end.
//!
//! Checked against a real database rather than in isolation because the whole
//! point of the feature is where the answer comes from: your own stored
//! `following` list, with no request spent. A unit test over two vectors would
//! prove the intersection and miss that entirely.

use std::path::Path;
use std::time::Duration;

use snob_core::Pk;
use snob_core::model::{ListKind, StopReason, User};
use wiremock::MockServer;

use snob_engine::actions::lists::people::{self, FollowedBy};
use snob_engine::fixtures::{self, OwnWriteVerb, SnapshotSeed};
use snob_engine::session::app::Acting;

mod common;
use common::{ME, user};

/// Stores a complete list for an account, the way a finished walk would.
fn store_list(app: &mut Acting, account: Pk, kind: ListKind, members: &[User]) {
    fixtures::upsert_user(app, &user(account.get(), &format!("account{account}"))).unwrap();
    fixtures::seed_snapshot(
        app,
        &SnapshotSeed {
            account,
            is_self: account == ME,
            kind,
            declared: Some(members.len() as u64),
            members,
            cursor: None,
            reason: StopReason::Completed,
        },
    )
    .unwrap();
}

/// Stores a list and leaves it half-finished, which is what an interrupted
/// walk produces.
fn store_partial(app: &mut Acting, account: Pk, kind: ListKind, members: &[User]) {
    fixtures::upsert_user(app, &user(account.get(), &format!("account{account}"))).unwrap();
    fixtures::seed_snapshot(
        app,
        &SnapshotSeed {
            account,
            is_self: account == ME,
            kind,
            declared: Some(999),
            members,
            cursor: Some("more"),
            reason: StopReason::Canceled,
        },
    )
    .unwrap();
}

async fn app_over(root: &Path) -> (MockServer, Acting) {
    let server = MockServer::start().await;
    let app = common::app(&server, root);
    (server, app)
}

fn followed_by(app: &Acting, theirs: &[User]) -> FollowedBy {
    people::followed_by(
        app,
        ME,
        theirs,
        false,
        Duration::from_secs(6 * 3600),
        snob_core::clock::now(),
    )
    .unwrap()
}

fn names(people: &[User]) -> Vec<&str> {
    people.iter().map(|u| u.username.as_str()).collect()
}

/// The answer is the accounts you follow who are also among theirs, and it
/// costs nothing: the mock server is mounted with no routes at all, so any
/// request would fail the test rather than pass it quietly.
#[tokio::test]
async fn it_names_the_accounts_you_follow_who_follow_them_too() {
    let tmp = tempfile::tempdir().unwrap();
    let (server, mut app) = app_over(tmp.path()).await;

    store_list(
        &mut app,
        ME,
        ListKind::Following,
        &[user(1, "ana"), user(2, "luis"), user(3, "eva")],
    );

    // Their followers: two people I follow, one I do not.
    let theirs = vec![user(2, "luis"), user(9, "stranger"), user(1, "ana")];

    let FollowedBy::Current(found) = followed_by(&app, &theirs) else {
        panic!("expected a current overlap");
    };

    // Ordered by my own following list, not by theirs: these are names I am
    // meant to recognize, and that is the list I know.
    assert_eq!(names(&found.people), vec!["ana", "luis"]);
    assert!(
        found.taken_at > snob_core::Epoch::default(),
        "the answer says which capture it was worked out from"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

/// "Nobody" and "we could not look" are different answers and the caller
/// prints them differently, so they must not collapse into one here.
#[tokio::test]
async fn nobody_in_common_is_not_the_same_as_nothing_stored() {
    let tmp = tempfile::tempdir().unwrap();
    let (_server, mut app) = app_over(tmp.path()).await;
    store_list(&mut app, ME, ListKind::Following, &[user(1, "ana")]);

    let strangers = vec![user(9, "stranger")];
    assert!(
        matches!(followed_by(&app, &strangers), FollowedBy::Current(f) if f.people.is_empty()),
        "an empty overlap is an answer"
    );

    // A second database, with no list of my own in it at all.
    let empty = tempfile::tempdir().unwrap();
    let (_server, app) = app_over(empty.path()).await;
    assert!(
        matches!(followed_by(&app, &strangers), FollowedBy::NothingStored),
        "with nothing stored there is no answer to give"
    );
}

/// A partial list of my own following would leave people out of the overlap,
/// and naming two acquaintances when there are nine is worse than naming none.
#[tokio::test]
async fn a_half_finished_list_of_my_own_is_not_used() {
    let tmp = tempfile::tempdir().unwrap();
    let (_server, mut app) = app_over(tmp.path()).await;
    store_partial(&mut app, ME, ListKind::Following, &[user(1, "ana")]);

    let theirs = vec![user(1, "ana")];

    assert!(
        matches!(followed_by(&app, &theirs), FollowedBy::NothingStored),
        "an incomplete list of my own would understate the overlap"
    );
}

/// My followers are not my following. Crossing the wrong one would answer
/// "people who follow me and follow them", which is a different question.
#[tokio::test]
async fn the_wrong_list_of_mine_does_not_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let (_server, mut app) = app_over(tmp.path()).await;
    store_list(&mut app, ME, ListKind::Followers, &[user(1, "ana")]);

    assert!(
        matches!(
            followed_by(&app, &[user(1, "ana")]),
            FollowedBy::NothingStored
        ),
        "only my own following list can answer this"
    );
}

/// An account unfollowed through snob after the capture of my own following
/// is not one I follow, and one followed since is, as every stored list of
/// my own following is handed out.
#[tokio::test]
async fn my_own_writes_since_the_capture_change_who_i_follow_in_common() {
    let tmp = tempfile::tempdir().unwrap();
    let (server, mut app) = app_over(tmp.path()).await;
    let followed = |pk, name| User {
        you_follow: Some(true),
        you_requested: Some(false),
        ..user(pk, name)
    };
    store_list(
        &mut app,
        ME,
        ListKind::Following,
        &[followed(1, "ana"), followed(2, "luis")],
    );
    fixtures::upsert_user(&app, &user(3, "eva")).unwrap();
    let taken_at = fixtures::latest_complete_snapshot(&app, ME, ListKind::Following)
        .unwrap()
        .unwrap()
        .taken_at
        .unwrap();
    let later = taken_at + std::time::Duration::from_secs(60);
    fixtures::record_own_write(&app, Pk::new(2), OwnWriteVerb::Unfollow, later).unwrap();
    fixtures::record_own_write(&app, Pk::new(3), OwnWriteVerb::Follow, later).unwrap();

    let theirs = vec![user(1, "ana"), user(2, "luis"), user(3, "eva")];
    let FollowedBy::Current(found) = followed_by(&app, &theirs) else {
        panic!("expected a current overlap");
    };

    assert_eq!(names(&found.people), vec!["eva", "ana"]);
    assert!(
        found.people.iter().all(|u| u.you_follow == Some(true)),
        "every account in common is one I follow now"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}
