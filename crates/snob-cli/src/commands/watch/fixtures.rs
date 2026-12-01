//! What the tests of `commands::watch` build their reports out of.

use std::time::Duration;

use snob_core::model::{ListKind, User};
use snob_core::session::{Session, SessionOrigin};
use snob_core::watch::{Basis, ListDiff, Rename};
use snob_core::{Epoch, Pk};
use snob_engine::actions::posts::Post;
use snob_engine::automation::monitor::posts::PostsReport;
use snob_engine::automation::monitor::{ListReport, WatchReport};
use snob_engine::fixtures;
use snob_engine::foundations::ig::{IgClient, PostMedia};
use snob_engine::foundations::pace::Pacer;
use snob_engine::local::paths::AccountPaths;
use snob_engine::local::watch_config::{self, WatchConfig};
use snob_engine::session::app::{Acting, Viewer};

pub(in crate::commands::watch) fn user(pk: Pk, name: &str) -> User {
    User {
        pk,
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

pub(in crate::commands::watch) fn report_with(
    followers: Option<ListReport>,
    renamed: Vec<Rename>,
) -> WatchReport {
    WatchReport {
        account_pk: Pk::new(42),
        username: Some("me".into()),
        is_self: true,
        followers,
        following: None,
        renamed,
        posts: None,
    }
}

pub(in crate::commands::watch) fn list(
    basis: Basis,
    diff: ListDiff,
    since: Option<Epoch>,
) -> ListReport {
    ListReport {
        kind: ListKind::Followers,
        basis,
        since,
        until: Epoch::new(2_000),
        diff,
        total: 10,
    }
}

/// Post `n` of `someone`, a photo taken `n` seconds after 1,790,000,000 and
/// captioned `caption`, as the grid would describe it.
pub(in crate::commands::watch) fn post(n: u64, caption: &str) -> Post {
    let media = serde_json::json!({
        "pk": (3_800_000_000_000_000_000u64 + n).to_string(),
        "media_type": 1,
        "taken_at": 1_790_000_000 + n as i64,
        "caption": { "text": caption },
        "user": { "pk": "9001", "username": "someone" },
        "image_versions2": { "candidates": [
            { "url": format!("https://x.cdninstagram.com/{n}.jpg"), "width": 1080, "height": 1350 },
        ]},
    });
    Post::from_media(
        &serde_json::from_value::<PostMedia>(media).unwrap(),
        "someone",
    )
}

/// A comparison of an account's posts that found `news`, read in one page.
pub(in crate::commands::watch) fn posts_report(news: Vec<Post>) -> PostsReport {
    PostsReport {
        basis: snob_core::watch::posts::Basis::Compared,
        since: Some(Epoch::new(1_699_913_600)),
        until: Epoch::new(1_700_000_000),
        news,
        pages: 1,
        complete: true,
        saved: Vec::new(),
    }
}

/// Opens an in-process test [`Acting`] on `paths`'s database with a dummy client.
pub(in crate::commands::watch) fn test_app(paths: &AccountPaths, pk: Pk, name: &str) -> Acting {
    let session =
        Session::from_sessionid("42%3AAbCdEfGh%3A20", "Mozilla/5.0", SessionOrigin::Paste)
            .expect("valid test session");
    let client = IgClient::new(session, Pacer::unlimited()).expect("valid test client");
    Acting::for_test_account(
        client,
        paths,
        Viewer {
            pk,
            username: Some(name.into()),
        },
    )
    .expect("test account app opens")
}

/// A `watch.toml` as the tool would read one.
pub(in crate::commands::watch) fn watch_toml(body: &str) -> WatchConfig {
    watch_config::parse(body, std::path::Path::new("watch.toml")).expect("the fixture parses")
}

/// A report queued longer ago than it can be news for, in a store at `paths`.
pub(in crate::commands::watch) fn owed_long_ago(paths: &AccountPaths, now: Epoch) -> i64 {
    let app = test_app(paths, Pk::new(42), "me");
    fixtures::upsert_user(&app, &user(Pk::new(42), "me")).unwrap();
    fixtures::upsert_account(&app, Pk::new(42), true).unwrap();
    fixtures::enqueue_delivery(
        &app,
        "run-old",
        Pk::new(42),
        "{}",
        now - Duration::from_secs(fixtures::DELIVERY_MAX_AGE_SECS as u64 + 1),
        "https://receiver.example",
    )
    .unwrap()
}
