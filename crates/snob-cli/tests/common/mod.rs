#![allow(dead_code)]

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

pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

pub const SID: &str = "42%3AAbCdEfGh%3A20";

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

pub fn args_for(target: &str) -> ListArgs {
    ListArgs {
        target: Some(target.to_string()),
        ..args()
    }
}

pub const ME: Pk = Pk::new(42);

pub fn client_with(server: &MockServer, budget: Arc<dyn RateBudget>) -> IgClient {
    let session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    IgClient::new(session, Pacer::new(budget))
        .unwrap()
        .with_base_url(Url::parse(&server.uri()).unwrap())
}

pub fn client(server: &MockServer) -> IgClient {
    client_with(server, Arc::new(UnlimitedRateBudget))
}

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

pub fn app(server: &MockServer, root: &Path) -> Acting {
    app_with_at(server, &db_path(root), Arc::new(UnlimitedRateBudget))
}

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

pub fn db_path(root: &Path) -> PathBuf {
    root.join("test.db")
}

pub fn account_at(root: &Path) -> AccountPaths {
    AppPaths::rooted_at(root).account(ME)
}

pub fn budget_at(root: &Path) -> (AccountPaths, Arc<dyn RateBudget>) {
    let paths = account_at(root);
    let budget = budget::rate_budget_for_test(&paths).unwrap();
    (paths, budget)
}

pub const HOUR: Duration = Duration::from_secs(3600);

pub fn start_cooldown(budget: &Arc<dyn RateBudget>, length: Duration) {
    budget.start_cooldown("rate_limit", length).unwrap();
}

pub fn secrets(paths: &AccountPaths, name: &str) -> SecretStore {
    SecretStore::new(AppPaths::clone(paths), false)
        .with_service(&format!("snob-ig-test-{name}-{}", std::process::id()))
}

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

pub async fn requests(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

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

pub fn fake_ffmpeg(dir: &Path, failing: bool) -> std::path::PathBuf {
    if cfg!(windows) {
        let path = dir.join("ffmpeg.cmd");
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
