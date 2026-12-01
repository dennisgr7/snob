//! Fixtures shared by the integration tests.
//!
//! The credentials, the default `ListArgs` and the `Acting` builder live here once,
//! so adding a flag to `ListArgs` touches this file and not every suite that is
//! testing something else.
//!
//! Not every binary uses every item, and a `tests/common/mod.rs` is compiled
//! separately into each one that declares it, so anything one of them does not
//! touch is reported as dead code there. `allow` rather than `expect`: whether
//! anything is in fact unused differs per binary, and `expect` warns about
//! itself in the binaries that happen to use all of it.
#![allow(dead_code)]

/// The fake Instagram in the web app's shapes, and a tab on it with no
/// browser (`snob-fake-ig`). Only a `testing` build can hand a client a page
/// of its own (`IgClient::with_page`), and most of the binaries that compile
/// this file are not one.
#[cfg(feature = "testing")]
pub use snob_fake_ig::{tab, world as ig};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use snob_cli::cli::{
    BrowseArgs, ConsentArgs, FilterArgs, ListArgs, OutputArgs, ProgressArgs, WalkArgs,
};
use snob_core::Pk;
use snob_core::budget::{RateBudget, UnlimitedRateBudget};
use snob_core::model::User;
use snob_core::session::{Session, SessionOrigin};
use snob_engine::fixtures;
use snob_engine::foundations::ig::IgClient;
use snob_engine::foundations::pace::Pacer;
use snob_engine::local::paths::{AccountPaths, AppPaths};
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::app::{Acting, Viewer};
use snob_engine::session::budget;
use url::Url;
use wiremock::MockServer;

/// A plausible desktop Chrome User-Agent. The session is tied to one, and
/// Instagram checks that the two agree.
pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

/// A `sessionid` in the shape Instagram issues: the account id, a token and a
/// version, percent-encoded as the cookie carries them.
pub const SID: &str = "42%3AAbCdEfGh%3A20";

/// The arguments a list command gets with no flags given.
///
/// `no_progress` and `yes` are the two that differ from the real defaults, and
/// deliberately: a bar drawing into the test harness is noise, and a test that
/// stops to ask for consent hangs.
pub fn args() -> ListArgs {
    ListArgs {
        target: None,
        filter: FilterArgs::default(),
        output: OutputArgs::default(),
        limit: None,
        browse: BrowseArgs::default(),
        walk: WalkArgs {
            progress: ProgressArgs { no_progress: true },
            consent: ConsentArgs { yes: true },
            ..WalkArgs::default()
        },
        agent: Default::default(),
        background: false,
    }
}

/// The same arguments, aimed at somebody else's account.
pub fn args_for(target: &str) -> ListArgs {
    ListArgs {
        target: Some(target.to_string()),
        ..args()
    }
}

/// The account every fixture signs in as: the id inside [`SID`].
pub const ME: Pk = Pk::new(42);

/// A client of the mock server, signed in with the pasted [`SID`] and spending
/// from `budget`.
pub fn client_with(server: &MockServer, budget: Arc<dyn RateBudget>) -> IgClient {
    let session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    IgClient::new(session, Pacer::new(budget))
        .unwrap()
        .with_base_url(Url::parse(&server.uri()).unwrap())
}

/// [`client_with`] on an unlimited budget.
pub fn client(server: &MockServer) -> IgClient {
    client_with(server, Arc::new(UnlimitedRateBudget))
}

/// An `Acting` over [`client_with`] backed by `db_path`, viewing as [`ME`] under "me".
pub fn app_with_at(server: &MockServer, db_path: &Path, budget: Arc<dyn RateBudget>) -> Acting {
    Acting::for_test_at(
        client_with(server, budget),
        db_path,
        Viewer {
            pk: ME,
            username: Some("me".into()),
        },
    )
    .unwrap()
}

/// An `Acting` over [`client_with`] backed by `account`'s database, viewing as [`ME`].
pub fn app_account_with(
    server: &MockServer,
    account: &AccountPaths,
    budget: Arc<dyn RateBudget>,
) -> Acting {
    Acting::for_test_account(
        client_with(server, budget),
        account,
        Viewer {
            pk: ME,
            username: Some("me".into()),
        },
    )
    .unwrap()
}

/// [`app_with_at`] on an unlimited budget over `root/test.db`: what almost every test wants.
pub fn app(server: &MockServer, root: &Path) -> Acting {
    app_with_at(server, &db_path(root), Arc::new(UnlimitedRateBudget))
}

/// An `Acting` over an in-memory store, viewing as [`ME`] under "me".
pub fn app_in_memory(server: &MockServer) -> Acting {
    Acting::for_test_in_memory(
        client(server),
        Viewer {
            pk: ME,
            username: Some("me".into()),
        },
    )
    .unwrap()
}

/// An `Acting` of `server`, as [`app_account_with`] builds one, that asks and sends
/// through a [`tab::TestTab`] on `world`: the browser path, with no browser.
#[cfg(feature = "testing")]
pub fn app_web(
    server: &MockServer,
    world: &ig::World,
    db_path: &Path,
    budget: Arc<dyn RateBudget>,
    viewer: Viewer,
) -> Acting {
    let client = client_with(server, budget);
    let tab = tab::TestTab::new(world, client.session());
    Acting::for_test_at(client.with_page(Arc::new(tab)), db_path, viewer).unwrap()
}

/// The path to the database a test keeps under its own temporary root.
pub fn db_path(root: &Path) -> PathBuf {
    root.join("test.db")
}

/// Account [`ME`]'s files under a test's own root.
pub fn account_at(root: &Path) -> AccountPaths {
    AppPaths::rooted_at(root).account(ME)
}

/// A budget over account [`ME`]'s database under `root`, and where it is.
pub fn budget_at(root: &Path) -> (AccountPaths, Arc<dyn RateBudget>) {
    let paths = account_at(root);
    let budget = budget::rate_budget_for_test(&paths).unwrap();
    (paths, budget)
}

pub const HOUR: Duration = Duration::from_secs(3600);

/// Puts the account in a rate-limit cooldown of `length`, as a push-back does.
pub fn start_cooldown(budget: &Arc<dyn RateBudget>, length: Duration) {
    budget.start_cooldown("rate_limit", length).unwrap();
}

/// A secret store beside `paths`, on a keyring service named after the test
/// and this process: the real service belongs to the operating system.
pub fn secrets(paths: &AccountPaths, name: &str) -> SecretStore {
    SecretStore::new(AppPaths::clone(paths), false)
        .with_service(&format!("snob-ig-test-{name}-{}", std::process::id()))
}

/// A user as a list page names one: an id and a name, nothing else known.
pub fn user(pk: u64, name: &str) -> User {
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

/// How many requests the mock server has answered.
pub async fn requests(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

/// Puts the follow and unfollow mutation ids in account [`ME`]'s database
/// under a sandbox `root`, as a machine that has already discovered them
/// would have.
///
/// **Discovery cannot be exercised by the binary tests, deliberately.** It
/// walks `static.cdninstagram.com`, and the host is fixed in
/// `graphql::bundles_in` rather than taken from the page — the property that
/// makes walking a document's URLs safe at all, and therefore one that cannot
/// be pointed at a mock server without giving it up. The walk's two halves
/// are pure functions with tests of their own; what the binary tests exercise
/// is the request built from what they found.
///
/// Written through the same `Store` the binary uses, so the row lands where the
/// run will look for it rather than where the test thinks it should.
pub fn remember_doc_ids(root: &Path) {
    let account = account_at(root);
    for (name, id) in [
        ("usePolarisFollowMutation", "26508036048874888"),
        ("usePolarisUnfollowMutation", "27789106940691111"),
    ] {
        fixtures::remember_at(&account, &format!("graphql.doc_id.{name}"), id)
            .expect("the sandbox database is writable");
    }
}

/// An ffmpeg of the test's own in `dir`: one that writes its two inputs,
/// one after the other, where its last argument says, as a join would put
/// both into one file; or, `failing`, one that says why and exits 1.
pub fn fake_ffmpeg(dir: &Path, failing: bool) -> std::path::PathBuf {
    if cfg!(windows) {
        let path = dir.join("ffmpeg.cmd");
        // The output is the twentieth argument; cmd reaches past the ninth
        // only by shifting.
        let script = if failing {
            "@echo off\r\necho the input is not a video 1>&2\r\nexit /b 1\r\n".to_string()
        } else {
            format!(
                "@echo off\r\nsetlocal\r\nset \"V=%~7\"\r\nset \"A=%~9\"\r\n{}copy /b \"%V%\"+\"%A%\" \"%~9\" >NUL\r\n",
                "shift\r\n".repeat(11)
            )
        };
        std::fs::write(&path, script).unwrap();
        path
    } else {
        let path = dir.join("ffmpeg");
        let script = if failing {
            "#!/bin/sh\necho the input is not a video >&2\nexit 1\n"
        } else {
            "#!/bin/sh\ncat \"$7\" \"$9\" > \"${20}\"\n"
        };
        std::fs::write(&path, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}
