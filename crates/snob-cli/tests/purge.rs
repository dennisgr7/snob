use snob_cli::cli::{ConsentArgs, PurgeArgs};
use snob_cli::commands::purge;
use snob_core::outcome::Outcome;
use snob_core::session::{Session, SessionOrigin};
use snob_engine::fixtures;
use snob_engine::local::paths::{AccountPaths, AppPaths};
use snob_engine::local::secrets::{Kind, SecretStore};
use snob_engine::session::account;
use snob_engine::session::budget;
use snob_engine::{Engine, EngineConfig, Layout, Transport};

mod common;
use common::{ME, SID, UA};

fn mine(paths: &AppPaths) -> AccountPaths {
    paths.account(ME)
}

fn service(name: &str) -> String {
    format!("snob-ig-test-purge-{name}-{}", std::process::id())
}

fn keyring_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct Held {
    store: SecretStore,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.store.delete_all(&[ME, snob_core::Pk::new(43)]);
    }
}

fn setup(name: &str) -> (tempfile::TempDir, AppPaths, SecretStore, Held) {
    let lock = keyring_lock();
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    let store = SecretStore::new(paths.clone(), true).with_service(&service(name));
    let held = Held {
        store: store.clone(),
        _lock: lock,
    };
    (tmp, paths, store, held)
}

fn populate(paths: &AppPaths, store: &SecretStore) {
    store
        .session_of(&mine(paths))
        .save(&Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap())
        .unwrap();

    drop(budget::rate_budget_for_test(&mine(paths)).unwrap());

    let profile = mine(paths).browser_profile();
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("Cookies"), b"a logged-in profile").unwrap();
}

fn purge_as(
    paths: &AppPaths,
    store: SecretStore,
    args: PurgeArgs,
    only: Option<&str>,
    someone_is_there: bool,
) -> anyhow::Result<Outcome> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let engine = Engine::open(EngineConfig {
                transport: Transport::Nothing,
                layout: Layout::LeaveAsIs,
                ..EngineConfig::new(paths.clone(), store)
            })
            .await?
            .engine;
            purge::run_on(&engine, args, only, someone_is_there).await
        })
}

fn purge_everything(
    paths: &AppPaths,
    store: SecretStore,
    args: PurgeArgs,
) -> anyhow::Result<Outcome> {
    purge_as(paths, store, args, None, false)
}

fn purge_now() -> PurgeArgs {
    PurgeArgs {
        consent: ConsentArgs { yes: true },
        dry_run: false,
        output: Default::default(),
    }
}

#[test]
fn purge_removes_the_session_the_database_and_the_browser_profile() {
    let (_tmp, paths, store, _keyring) = setup("everything");
    populate(&paths, &store);

    assert!(mine(&paths).session_file().exists());
    assert!(mine(&paths).db_file().exists());
    assert!(paths.browser_profile().exists());

    purge_everything(&paths, store, purge_now()).unwrap();

    assert!(
        !mine(&paths).session_file().exists(),
        "the credential survived"
    );
    assert!(!mine(&paths).db_file().exists());
    assert!(!paths.browser_profile().exists());
    assert!(!paths.data_dir().exists());
}

#[test]
fn the_session_an_earlier_version_left_behind_goes_too() {
    let (tmp, paths, store, _keyring) = setup("legacy");
    let legacy = tmp.path().join("legacy-data").join("session.json");
    std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    std::fs::write(&legacy, b"{\"protection\":\"plain\",\"payload\":\"{}\"}").unwrap();

    purge_everything(&paths, store, purge_now()).unwrap();

    assert!(!legacy.exists());
    assert!(!legacy.parent().unwrap().exists());
}

#[test]
fn purge_removes_every_accounts_session() {
    let (_tmp, paths, store, _keyring) = setup("every-account");
    populate(&paths, &store);
    let other = paths.account(snob_core::Pk::new(43));
    store
        .session_of(&other)
        .save(&Session::from_sessionid("43%3AZyXwVuTs%3A20", UA, SessionOrigin::Paste).unwrap())
        .unwrap();
    account::register_for_test(&paths, ME, "me", false).unwrap();

    let plan = snob_engine::accounts::purge::survey(&store, &paths);
    assert!(plan.session);
    assert!(plan.accounts.contains(&ME) && plan.accounts.contains(&other.pk()));

    purge_everything(&paths, store, purge_now()).unwrap();

    let after = SecretStore::new(paths.clone(), true).with_service(&service("every-account"));
    assert!(!after.sessions_stored(&[ME, other.pk()]));
}

#[test]
fn a_dry_run_deletes_nothing() {
    let (_tmp, paths, store, _keyring) = setup("dry-run");
    populate(&paths, &store);

    let args = PurgeArgs {
        consent: ConsentArgs { yes: false },
        dry_run: true,
        output: Default::default(),
    };
    purge_everything(&paths, store, args).unwrap();

    assert!(mine(&paths).session_file().exists());
    assert!(mine(&paths).db_file().exists());
    assert!(paths.browser_profile().exists());
}

#[test]
fn purging_a_machine_with_nothing_on_it_succeeds() {
    let (_tmp, paths, store, _keyring) = setup("nothing");

    let plan = snob_engine::accounts::purge::survey(&store, &paths);
    assert!(plan.is_empty());

    purge_everything(&paths, store, purge_now()).unwrap();
}

#[test]
fn the_plan_names_the_session_and_every_directory_that_exists() {
    let (_tmp, paths, store, _keyring) = setup("plan");
    populate(&paths, &store);

    let plan = snob_engine::accounts::purge::survey(&store, &paths);

    assert!(plan.session);
    assert!(plan.directories.contains(&paths.data_dir().to_path_buf()));
    assert!(
        !plan.directories.contains(&paths.config_dir().to_path_buf()),
        "a directory that does not exist is not listed as something to remove"
    );
    assert_eq!(plan.lines().len(), 1 + plan.directories.len());
}

#[test]
fn a_corrupt_session_is_still_something_to_remove() {
    let (_tmp, paths, store, _keyring) = setup("corrupt");
    mine(&paths).ensure_dirs().unwrap();
    std::fs::write(mine(&paths).session_file(), b"this is not json").unwrap();

    assert!(snob_engine::accounts::purge::survey(&store, &paths).session);

    purge_everything(&paths, store, purge_now()).unwrap();
    assert!(!mine(&paths).session_file().exists());
}

#[test]
fn a_session_that_will_not_go_is_reported_and_the_exit_is_not_zero() {
    let (_tmp, paths, store, _keyring) = setup("refused");
    populate(&paths, &store);

    let holding = mine(&paths).session_file();
    std::fs::remove_file(&holding).unwrap();
    std::fs::create_dir(&holding).unwrap();

    assert!(
        snob_engine::accounts::purge::survey(&store, &paths).session,
        "a session that cannot be read is still one to remove"
    );

    let error = purge_everything(&paths, store, purge_now())
        .expect_err("a credential that survived is not a success");
    assert_eq!(
        snob_engine::foundations::exit::from_chain(&error),
        Some(Outcome::Error)
    );

    assert!(!paths.browser_profile().exists());
}

#[test]
fn an_unattended_run_without_yes_is_refused_rather_than_assumed_no() {
    let (_tmp, paths, store, _keyring) = setup("unattended");
    populate(&paths, &store);

    let args = PurgeArgs {
        consent: ConsentArgs { yes: false },
        dry_run: false,
        output: Default::default(),
    };
    let error = purge_everything(&paths, store, args)
        .expect_err("silence is not consent, and it is not success either");

    assert_eq!(
        snob_engine::foundations::exit::from_chain(&error),
        Some(Outcome::Interrupted)
    );
    assert!(
        error.to_string().contains("terminal"),
        "it has to say why it could not ask: {error}"
    );
    assert!(
        error.to_string().contains("--yes"),
        "and how to do it unattended: {error}"
    );
    assert!(
        mine(&paths).session_file().exists(),
        "nothing may be deleted without an answer"
    );
    assert!(paths.browser_profile().exists());
}

#[test]
fn a_typed_yes_needs_nobody_to_confirm_at() {
    let (_tmp, paths, store, _keyring) = setup("typed-yes");
    populate(&paths, &store);

    purge_everything(&paths, store, purge_now()).unwrap();
    assert!(!mine(&paths).session_file().exists());
}

#[test]
fn purge_removes_the_monitors_secrets_with_no_session_stored() {
    use snob_core::secret::Secret;

    let (_tmp, paths, store, _keyring) = setup("monitor-secrets");
    let stored = [
        (Kind::WatchToken, "Bearer team"),
        (Kind::WatchSigningKey, "shared-secret"),
        (Kind::McpKey, "snob_mcp_a-key-that-is-only-stored-here"),
    ]
    .into_iter()
    .all(|(kind, value)| store.save_secret(kind, &Secret::new(value)).is_ok());
    if !stored {
        return;
    }

    let plan = snob_engine::accounts::purge::survey(&store, &paths);
    assert!(!plan.session, "this is the case with no session at all");
    assert!(
        !plan.is_empty(),
        "two live credentials are not nothing to remove"
    );
    assert!(
        plan.lines().iter().any(|l| l.contains("webhook token")),
        "an answer given to an incomplete list is not consent to the rest: {:?}",
        plan.lines()
    );
    assert!(
        plan.lines().iter().any(|l| l.contains("the MCP key")),
        "{:?}",
        plan.lines()
    );

    purge_everything(&paths, store, purge_now()).unwrap();

    let after = SecretStore::new(paths.clone(), true).with_service(&service("monitor-secrets"));
    assert!(
        after
            .load_secret(Kind::WatchToken)
            .unwrap()
            .found()
            .is_none()
    );
    assert!(
        after
            .load_secret(Kind::WatchSigningKey)
            .unwrap()
            .found()
            .is_none()
    );
    assert!(
        after.load_secret(Kind::McpKey).unwrap().found().is_none(),
        "the MCP key survived a purge"
    );
}

#[test]
fn purging_one_account_forgets_its_push_backs() {
    let (_tmp, paths, store, _keyring) = setup("one-account-push-backs");
    populate(&paths, &store);
    let other = snob_core::Pk::new(43);
    account::register_for_test(&paths, ME, "me", false).unwrap();
    account::register_for_test(&paths, other, "other", false).unwrap();
    let now = snob_core::clock::now_ms();
    fixtures::shared_record_pushback(&paths, ME, now, now, "429").unwrap();
    fixtures::shared_record_pushback(&paths, other, now, now, "429").unwrap();

    purge_as(&paths, store, purge_now(), Some("other"), false).unwrap();

    let left = fixtures::shared_pushback_pks(&paths, now).unwrap();
    assert_eq!(left, vec![ME]);
}
