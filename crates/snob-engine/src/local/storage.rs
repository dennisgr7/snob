//! How much room what snob keeps takes, by kind and by account, the one
//! kind that can be cleared (the cache, `crate::store::cache`), and an
//! account's history, which can be forgotten ([`forget_history`]).
//!
//! **Measuring opens nothing**: sizes come from metadata (`crate::store::disk`),
//! so a database is never opened, for writing or at all. **Clearing removes
//! only what can be fetched again**: never a session, a stored list or
//! capture, `watch.toml`, `accounts.toml`, a job or its result, a log, the
//! browser profiles (each holds a live session), a downloaded update (the
//! updater's state names it), nor anything saved for the person, which is
//! never in the data directory. Both block on the disk: run them off the
//! async workers.

use std::path::{Path, PathBuf};

use crate::store::disk::{self, Size};
use crate::store::paths::AppPaths;
use snob_core::Pk;

/// What a file is kept for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// Each account's lists, walks, budget and monitor history, `shared.db`
    /// and a database no login has claimed yet.
    Databases,
    /// What a view shows at once; the only kind [`clear_cache`] removes.
    Cache,
    /// The browser each account's requests leave from.
    BrowserProfiles,
    /// Jobs and their results.
    Jobs,
    /// An app's log and its crash reports.
    Logs,
    /// The updater's state and the version it downloaded.
    Update,
    /// Stories handed to the system viewer, in the system's temporary
    /// directory.
    Scratch,
    /// The rest: sessions kept in files, cards, locks, configuration.
    Other,
    /// What snob records of its own use (`store::telemetry`): never
    /// cleared with the cache, and forgotten on its own.
    Telemetry,
    /// What automations keep of their runs (`automations::results`): never
    /// cleared with the cache, removed with their automation.
    Automations,
}

impl Kind {
    pub const ALL: [Self; 10] = [
        Self::Databases,
        Self::Cache,
        Self::BrowserProfiles,
        Self::Jobs,
        Self::Logs,
        Self::Update,
        Self::Scratch,
        Self::Other,
        Self::Telemetry,
        Self::Automations,
    ];

    /// Whether [`clear_cache`] removes this kind.
    pub fn clearable(self) -> bool {
        self == Self::Cache
    }
}

/// What each [`Kind`] weighs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kinds([Size; Kind::ALL.len()]);

impl Kinds {
    pub fn get(&self, kind: Kind) -> Size {
        self.0[kind as usize]
    }

    fn add(&mut self, kind: Kind, size: Size) {
        self.0[kind as usize] += size;
    }

    /// Every kind together.
    pub fn total(&self) -> Size {
        self.0
            .iter()
            .fold(Size::default(), |all, size| all.plus(*size))
    }

    /// Each kind with what it weighs, in [`Kind::ALL`]'s order.
    pub fn iter(&self) -> impl Iterator<Item = (Kind, Size)> + '_ {
        Kind::ALL.into_iter().map(|kind| (kind, self.get(kind)))
    }
}

/// What one account holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountUsage {
    pub pk: Pk,
    pub kinds: Kinds,
}

/// What snob keeps on this machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    /// By kind, every account's included.
    pub kinds: Kinds,
    /// What of that each account holds, by pk: its databases, cache, jobs,
    /// browser profile and other files.
    pub accounts: Vec<AccountUsage>,
}

impl Usage {
    pub fn total(&self) -> Size {
        self.kinds.total()
    }

    fn add(&mut self, account: Option<Pk>, kind: Kind, size: Size) {
        self.kinds.add(kind, size);
        if let Some(pk) = account {
            let at = match self.accounts.binary_search_by_key(&pk, |a| a.pk) {
                Ok(at) => at,
                Err(at) => {
                    self.accounts.insert(
                        at,
                        AccountUsage {
                            pk,
                            kinds: Kinds::default(),
                        },
                    );
                    at
                }
            };
            self.accounts[at].kinds.add(kind, size);
        }
    }
}

/// Measures everything snob keeps: the data directory, the configuration and
/// the stories' scratch ([`AppPaths::owned_dirs`]). **Reads metadata only.**
pub fn measure(paths: &AppPaths) -> Usage {
    let mut usage = Usage::default();
    let data = paths.data_dir();
    let accounts = paths.accounts_dir();
    let browsers = paths.browser_profile();
    let logs = crate::platform::log::dir(paths);
    let telemetry = paths.telemetry_dir();
    let automations = data.join("automations");
    let shared = paths.shared_db_file();
    let shared = shared.file_name().unwrap_or_default().to_string_lossy();
    for (path, name) in entries(data) {
        if path == accounts {
            measure_accounts(paths, &mut usage);
        } else if path == browsers {
            for (profile, name) in entries(&path) {
                usage.add(
                    name.parse().ok(),
                    Kind::BrowserProfiles,
                    disk::tree(&profile),
                );
            }
        } else if path == logs {
            usage.add(None, Kind::Logs, disk::tree(&path));
        } else if path == telemetry {
            usage.add(None, Kind::Telemetry, disk::tree(&path));
        } else if path == automations {
            usage.add(None, Kind::Automations, disk::tree(&path));
        } else if name.starts_with("update") {
            // `update/`, `update.json` and the updater's locks (`update::state`).
            usage.add(None, Kind::Update, disk::tree(&path));
        } else if name.starts_with(&*shared) || name.starts_with("snob.db") {
            // `snob.db`: the single-account layout's, before its migration.
            usage.add(None, Kind::Databases, disk::tree(&path));
        } else {
            usage.add(None, Kind::Other, disk::tree(&path));
        }
    }
    let stories = paths.stories_root();
    for dir in paths.owned_dirs() {
        if dir == stories {
            usage.add(None, Kind::Scratch, disk::tree(&dir));
        } else if !dir.starts_with(data) && !data.starts_with(&dir) {
            usage.add(None, Kind::Other, disk::tree(&dir));
        }
    }
    usage
}

fn measure_accounts(paths: &AppPaths, usage: &mut Usage) {
    for (dir, name) in entries(&paths.accounts_dir()) {
        let Ok(pk) = name.parse::<Pk>() else {
            let kind = if dir == paths.unclaimed_dir() {
                Kind::Databases
            } else {
                Kind::Other
            };
            usage.add(None, kind, disk::tree(&dir));
            continue;
        };
        let account = paths.account(pk);
        let jobs = account.jobs_dir();
        for (path, name) in entries(&dir) {
            let kind = if crate::store::cache::holds(&account, &path) {
                Kind::Cache
            } else if path == jobs {
                Kind::Jobs
            } else if name.starts_with("snob.db") {
                Kind::Databases
            } else {
                Kind::Other
            };
            usage.add(Some(pk), kind, disk::tree(&path));
        }
    }
}

/// What [`forget_history`] gave back to the disk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Forgot {
    pub freed: Size,
}

/// Why [`forget_history`] did nothing.
#[derive(Debug)]
pub enum NotForgotten {
    /// A job of the account runs, or a run that may send for it holds its
    /// `spend.lock` or its jobs lock: nothing is touched while it does.
    Busy,
    /// The disk or the database refused; what was done stays done.
    Failed(anyhow::Error),
}

/// Forgets `pk`'s history: what its database holds of lists, captures,
/// walks and the monitor's work (`crate::store::db::forget::FORGOTTEN`),
/// its jobs and their results, and its views' cache. **What paces the
/// account stays** (`forget::KEPT`: its budget, sitting, cooldown, accounts
/// read in the last day, latest answers, agents' writes, when the monitor
/// last read its posts), and so do its session, its browser profile, its
/// card, `accounts.toml`, `watch.toml` and `shared.db`'s push-backs.
///
/// Refused while a job of the account runs or a run holds its `spend.lock`
/// or its jobs lock, whose lock it holds while it works. Blocks on the disk.
pub fn forget_history(paths: &AppPaths, pk: Pk) -> Result<Forgot, NotForgotten> {
    let account = paths.account(pk);
    if !account.dir().is_dir() {
        return Ok(Forgot::default());
    }
    let failed = |e: std::io::Error| NotForgotten::Failed(e.into());
    let Some(_spending) =
        crate::store::fs_security::try_lock_file(&account.spend_lock()).map_err(failed)?
    else {
        return Err(NotForgotten::Busy);
    };
    let jobs = account.jobs_dir();
    let _jobs_held = if jobs.is_dir() {
        let Some(held) =
            crate::store::fs_security::try_lock_file(&jobs.join(".lock")).map_err(failed)?
        else {
            return Err(NotForgotten::Busy);
        };
        let now = snob_core::clock::now().get();
        let seen = crate::jobs::all(&account, now).map_err(failed)?;
        if seen.iter().any(|job| !job.status.is_over()) {
            return Err(NotForgotten::Busy);
        }
        Some(held)
    } else {
        None
    };

    let weighed = || {
        let database = entries(&account.dir())
            .into_iter()
            .filter(|(_, name)| name.starts_with("snob.db"))
            .fold(Size::default(), |all, (path, _)| {
                all.plus(disk::tree(&path))
            });
        database
            .plus(disk::tree(&jobs))
            .plus(crate::store::cache::size(&account))
    };
    let before = weighed();
    if let Some(mut store) = crate::store::db::Store::open_existing(&account)
        .map_err(|e| NotForgotten::Failed(e.into()))?
    {
        store
            .forget_history()
            .map_err(|e| NotForgotten::Failed(e.into()))?;
    }
    for (dir, _) in entries(&jobs) {
        if dir.is_dir() {
            std::fs::remove_dir_all(&dir).map_err(failed)?;
        }
    }
    crate::store::cache::forget(&account).map_err(failed)?;
    let after = weighed();
    Ok(Forgot {
        freed: Size {
            bytes: before.bytes.saturating_sub(after.bytes),
            files: before.files.saturating_sub(after.files),
        },
    })
}

/// The entries of `dir` with their names: none when it cannot be read.
fn entries(dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    read.flatten()
        .map(|entry| {
            (
                entry.path(),
                entry.file_name().to_string_lossy().into_owned(),
            )
        })
        .collect()
}

/// What [`clear_cache`] removed, and what refused to go.
#[derive(Debug, Default)]
pub struct Cleared {
    pub freed: Size,
    /// The first cache that could not be removed whole, and why.
    pub failure: Option<(PathBuf, std::io::Error)>,
}

/// Removes the cache of `only`, or with none of every account here: what a
/// view showed at once, which the requests it makes anyway fetch again.
/// **Nothing else**: see this module's header. A process still running for
/// an account may keep an entry again as its next answer arrives.
pub fn clear_cache(paths: &AppPaths, only: Option<Pk>) -> Cleared {
    let accounts = match only {
        Some(pk) => vec![pk],
        None => paths.account_dirs(),
    };
    let mut cleared = Cleared::default();
    for pk in accounts {
        let account = paths.account(pk);
        let before = crate::store::cache::size(&account);
        let removed = crate::store::cache::forget(&account);
        let after = crate::store::cache::size(&account);
        cleared.freed += Size {
            bytes: before.bytes.saturating_sub(after.bytes),
            files: before.files.saturating_sub(after.files),
        };
        if let Err(e) = removed {
            cleared.failure.get_or_insert((account.cache_dir(), e));
        }
    }
    cleared
}

/// What one account with a directory here holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub pk: Pk,
    pub username: Option<String>,
    /// Whether a session of it is signed in here; one that is not left its
    /// files behind.
    pub signed_in: bool,
    /// Its database and its jobs.
    pub history: Size,
    pub cache: Size,
}

/// What is kept: the disk, by kind, and by account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub disk: Option<disk::Volume>,
    pub usage: Usage,
    pub accounts: Vec<Held>,
}

/// Everything [`Kept`] says, measured (see [`measure`]), and what each
/// account with a directory here holds: **those signed in first, in the
/// order the app lists them** (the one in use first), then the others by
/// id, named as `accounts.toml` keeps them. One signed out of is listed
/// while its history or its cache is still here, so it can be seen and
/// deleted; a directory with nothing of either left is not.
pub fn kept(paths: &AppPaths) -> Kept {
    let here = crate::session::account::signed_in_accounts(paths);
    let usage = measure(paths);
    let registry = crate::store::registry::Registry::load(paths).ok();
    let named = |pk: Pk| {
        here.iter()
            .find(|account| account.pk == pk)
            .and_then(|account| account.username.clone())
            .or_else(|| {
                let registered = registry.as_ref()?.accounts.iter().find(|a| a.pk == pk)?;
                Some(snob_core::model::printable(&registered.username))
            })
    };
    let mut accounts: Vec<Held> = paths
        .account_dirs()
        .into_iter()
        .map(|pk| {
            let kinds = usage
                .accounts
                .iter()
                .find(|held| held.pk == pk)
                .map(|held| held.kinds.clone())
                .unwrap_or_default();
            Held {
                pk,
                username: named(pk),
                signed_in: here.iter().any(|account| account.pk == pk),
                history: kinds.get(Kind::Databases).plus(kinds.get(Kind::Jobs)),
                cache: kinds.get(Kind::Cache),
            }
        })
        .filter(|held| held.signed_in || held.history.bytes > 0 || held.cache.bytes > 0)
        .collect();
    let at = |pk: Pk| {
        here.iter()
            .position(|account| account.pk == pk)
            .unwrap_or(usize::MAX)
    };
    accounts.sort_by_key(|account| (at(account.pk), account.pk));
    Kept {
        disk: disk::volume(paths.data_dir()),
        usage,
        accounts,
    }
}

/// What forgetting the history of several accounts came to.
#[derive(Debug, Default)]
pub struct Forgotten {
    pub freed: Size,
    /// Accounts left alone because a job or a run of theirs was going.
    pub busy: Vec<Pk>,
    /// Accounts the disk or the database refused, and why.
    pub failed: Vec<(Pk, anyhow::Error)>,
}

/// [`forget_history`] of `only`, or of every account with a directory
/// here, each on its own: one busy or refused stops none of the others.
pub fn forget_every(paths: &AppPaths, only: Option<Pk>) -> Forgotten {
    let accounts = match only {
        Some(pk) => vec![pk],
        None => paths.account_dirs(),
    };
    let mut forgotten = Forgotten::default();
    for pk in accounts {
        match forget_history(paths, pk) {
            Ok(forgot) => forgotten.freed += forgot.freed,
            Err(NotForgotten::Busy) => forgotten.busy.push(pk),
            Err(NotForgotten::Failed(e)) => forgotten.failed.push((pk, e)),
        }
    }
    forgotten
}

/// What the storage use case answers: what is kept, or what clearing or
/// forgetting it came to, with what refused, for the host's log.
#[derive(Debug)]
pub enum Outcome {
    Kept(Kept),
    Cleared(Cleared),
    Forgotten(Forgotten),
}

impl Outcome {
    /// The document of it ([`snob_core::doc::storage`]).
    pub fn document(&self) -> snob_core::doc::storage::Storage {
        use snob_core::doc::storage as doc;
        let size = |size: Size| doc::Size {
            bytes: size.bytes,
            files: size.files,
        };
        match self {
            Self::Kept(kept) => doc::Storage::Kept {
                disk: kept.disk.map(|volume| doc::Volume {
                    total: volume.total,
                    free: volume.free,
                }),
                kinds: kept
                    .usage
                    .kinds
                    .iter()
                    .map(|(kind, weighs)| doc::Weighed {
                        kind: kind.document(),
                        size: size(weighs),
                    })
                    .collect(),
                accounts: kept
                    .accounts
                    .iter()
                    .map(|held| doc::Held {
                        pk: held.pk,
                        username: held.username.clone(),
                        signed_in: held.signed_in,
                        history: size(held.history),
                        cache: size(held.cache),
                    })
                    .collect(),
            },
            Self::Cleared(cleared) => doc::Storage::Cleared {
                freed: size(cleared.freed),
                whole: cleared.failure.is_none(),
            },
            Self::Forgotten(forgotten) => doc::Storage::Forgotten {
                freed: size(forgotten.freed),
                busy: forgotten.busy.clone(),
                failed: forgotten.failed.iter().map(|(pk, _)| *pk).collect(),
            },
        }
    }
}

impl Kind {
    /// The kind as the document writes it.
    fn document(self) -> snob_core::doc::storage::Kind {
        use snob_core::doc::storage::Kind as K;
        match self {
            Self::Databases => K::Databases,
            Self::Cache => K::Cache,
            Self::BrowserProfiles => K::BrowserProfiles,
            Self::Jobs => K::Jobs,
            Self::Logs => K::Logs,
            Self::Update => K::Update,
            Self::Scratch => K::Scratch,
            Self::Other => K::Other,
            Self::Telemetry => K::Telemetry,
            Self::Automations => K::Automations,
        }
    }
}

impl snob_core::doc::Document for Outcome {
    const NAME: &'static str = "storage";
    fn to_json(&self) -> serde_json::Value {
        snob_core::doc::json(&self.document())
    }
}

/// Each answer, as the core document's samples are, which the test below
/// holds the two to: read by no other code, it is the documents guard's
/// (`snob-core`'s `tests/documents.rs`).
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    use snob_core::doc::Document;
    let size = |bytes: u64, files: u64| Size { bytes, files };
    let mut kinds = Kinds::default();
    for (kind, weighs) in [
        (Kind::Databases, size(6_815_744, 4)),
        (Kind::Cache, size(3_250_586, 212)),
        (Kind::BrowserProfiles, size(51_904_512, 1_310)),
        (Kind::Jobs, size(18_432, 3)),
        (Kind::Logs, size(2_097_152, 5)),
        (Kind::Other, size(41_984, 9)),
        (Kind::Telemetry, size(1_310_720, 3)),
        (Kind::Automations, size(204_800, 6)),
    ] {
        kinds.add(kind, weighs);
    }
    let kept = Outcome::Kept(Kept {
        disk: Some(disk::Volume {
            total: 549_755_813_888,
            free: 109_961_457_664,
        }),
        usage: Usage {
            kinds,
            accounts: Vec::new(),
        },
        accounts: vec![
            Held {
                pk: Pk::new(42),
                username: Some("me".into()),
                signed_in: true,
                history: size(5_662_310, 5),
                cache: size(3_250_586, 212),
            },
            Held {
                pk: Pk::new(9_000_000_001),
                username: Some("left_behind".into()),
                signed_in: false,
                history: size(1_153_434, 2),
                cache: size(0, 0),
            },
        ],
    });
    let cleared = Outcome::Cleared(Cleared {
        freed: size(3_250_586, 212),
        failure: Some((PathBuf::from("cache"), std::io::ErrorKind::Other.into())),
    });
    let forgotten = Outcome::Forgotten(Forgotten {
        freed: size(5_662_310, 5),
        busy: vec![Pk::new(43)],
        failed: vec![(Pk::new(44), anyhow::anyhow!("the disk refused"))],
    });
    vec![
        (Outcome::NAME, kept.to_json()),
        ("storage_cleared", cleared.to_json()),
        ("storage_forgotten", forgotten.to_json()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine's answers are the core document's samples, key for key,
    /// pinned by the same snapshot.
    #[test]
    fn each_answer_is_the_storage_document() {
        let core = snob_core::doc::storage::samples();
        assert_eq!(samples(), core);
        insta::assert_snapshot!(
            "storage",
            serde_json::to_string_pretty(&samples()[0].1).unwrap()
        );
    }

    fn write(path: &Path, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![b'x'; bytes]).unwrap();
    }

    /// An account with a database holding a list and a budget, a session,
    /// a browser profile, a job's result and a cache.
    fn with_history(root: &Path) -> (AppPaths, crate::store::paths::AccountPaths) {
        let paths = AppPaths::rooted_at(root);
        let account = paths.account(Pk::new(42));
        let store = crate::store::db::Store::open(&account).unwrap();
        store
            .conn()
            .execute_batch(
                "INSERT INTO users (pk, username, first_seen, last_seen) VALUES (42, 'me', 0, 0);
                 INSERT INTO accounts (pk, is_self, added_at) VALUES (42, 1, 0);
                 INSERT INTO snapshots (account_pk, kind, source, started_at)
                   VALUES (42, 'followers', 'live', 0);
                 INSERT INTO cooldowns (scope, until_ms, set_at_ms, reason)
                   VALUES ('session', 9, 0, 'rate_limited');",
            )
            .unwrap();
        drop(store);
        write(&account.session_file(), 10);
        write(
            &paths
                .browser_profile_for(Pk::new(42))
                .join("Default/Cookies"),
            500,
        );
        write(&account.jobs_dir().join("one").join("result.json"), 2000);
        write(&account.cached_picture(Pk::new(7)), 40);
        (paths, account)
    }

    fn count(account: &crate::store::paths::AccountPaths, table: &str) -> i64 {
        let store = crate::store::db::Store::open(account).unwrap();
        store
            .conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    #[test]
    fn forgetting_an_account_s_history_keeps_its_cooldown_session_and_browser() {
        let root = tempfile::tempdir().unwrap();
        let (paths, account) = with_history(root.path());

        let forgot = forget_history(&paths, Pk::new(42)).unwrap();

        assert!(forgot.freed.bytes >= 2040, "{forgot:?}");
        assert_eq!(count(&account, "snapshots"), 0);
        assert_eq!(count(&account, "cooldowns"), 1, "the cooldown stays");
        assert!(account.session_file().exists());
        assert!(
            paths
                .browser_profile_for(Pk::new(42))
                .join("Default/Cookies")
                .exists()
        );
        assert!(!account.jobs_dir().join("one").exists());
        assert_eq!(crate::store::cache::size(&account).bytes, 0);
    }

    #[test]
    fn a_run_holding_the_account_s_spend_lock_or_jobs_lock_stops_the_forgetting() {
        let root = tempfile::tempdir().unwrap();
        let (paths, account) = with_history(root.path());
        for lock in [account.spend_lock(), account.jobs_dir().join(".lock")] {
            let held = crate::store::fs_security::try_lock_file(&lock)
                .unwrap()
                .unwrap();
            assert!(matches!(
                forget_history(&paths, Pk::new(42)),
                Err(NotForgotten::Busy)
            ));
            assert_eq!(count(&account, "snapshots"), 1, "nothing was touched");
            assert!(account.jobs_dir().join("one").exists());
            drop(held);
        }
        assert!(forget_history(&paths, Pk::new(42)).is_ok(), "once let go");
    }

    /// Two accounts, and a file of every kind snob keeps.
    fn kept(root: &Path) -> AppPaths {
        let paths = AppPaths::rooted_at(root);
        for (pk, n) in [(42u64, 1usize), (43, 2)] {
            let account = paths.account(Pk::new(pk));
            write(&account.db_file(), 1000 * n);
            write(&account.dir().join("snob.db-wal"), 100 * n);
            write(&account.session_file(), 10 * n);
            write(&account.jobs_dir().join("one").join("result.json"), 20 * n);
            write(&account.cached_profile(Pk::new(7)), 30 * n);
            write(&account.cached_picture(Pk::new(7)), 40 * n);
            write(
                &paths
                    .browser_profile_for(Pk::new(pk))
                    .join("Default/Cookies"),
                500 * n,
            );
        }
        write(&paths.shared_db_file(), 7);
        write(&crate::platform::log::dir(&paths).join("snob.log"), 9);
        write(&paths.telemetry_dir().join("telemetry.db"), 17);
        write(
            &paths.data_dir().join("update").join("staged").join("snob"),
            11,
        );
        write(&paths.data_dir().join("update.json"), 2);
        write(&paths.registry_file(), 3);
        write(&paths.config_dir().join("watch.toml"), 5);
        write(&paths.stories_root().join("run-1").join("a.jpg"), 13);
        paths
    }

    #[test]
    fn everything_kept_is_counted_once_by_kind_and_by_account() {
        let root = tempfile::tempdir().unwrap();
        let paths = kept(root.path());

        let usage = measure(&paths);

        let bytes = |kind| usage.kinds.get(kind).bytes;
        assert_eq!(bytes(Kind::Databases), 1100 + 2200 + 7);
        assert_eq!(bytes(Kind::Cache), 70 + 140);
        assert_eq!(bytes(Kind::Jobs), 20 + 40);
        assert_eq!(bytes(Kind::BrowserProfiles), 500 + 1000);
        assert_eq!(bytes(Kind::Logs), 9);
        assert_eq!(bytes(Kind::Update), 13);
        assert_eq!(bytes(Kind::Scratch), 13);
        assert_eq!(bytes(Kind::Other), 10 + 20 + 3 + 5);
        assert_eq!(bytes(Kind::Telemetry), 17);
        assert_eq!(usage.total().bytes, disk::tree(root.path()).bytes);

        let pks: Vec<Pk> = usage.accounts.iter().map(|a| a.pk).collect();
        assert_eq!(pks, [Pk::new(42), Pk::new(43)]);
        let second = &usage.accounts[1].kinds;
        assert_eq!(second.get(Kind::Databases).bytes, 2200);
        assert_eq!(
            second.get(Kind::Cache),
            Size {
                bytes: 140,
                files: 2
            }
        );
        assert_eq!(second.get(Kind::BrowserProfiles).bytes, 1000);
        assert_eq!(second.get(Kind::Jobs).bytes, 40);
        assert_eq!(second.get(Kind::Other).bytes, 20);
    }

    #[test]
    fn measuring_makes_no_file_and_opens_no_database() {
        let root = tempfile::tempdir().unwrap();
        let paths = kept(root.path());
        let before = listing(root.path());

        measure(&paths);

        assert_eq!(listing(root.path()), before);
    }

    fn listing(root: &Path) -> Vec<(PathBuf, u64)> {
        let mut found = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let meta = entry.metadata().unwrap();
                if meta.is_dir() {
                    pending.push(entry.path());
                } else {
                    found.push((entry.path(), meta.len()));
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn clearing_the_cache_removes_it_and_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let paths = kept(root.path());
        let legacy = paths.account(Pk::new(42)).dir().join("viewer.jpg");
        write(&legacy, 50);
        let before = measure(&paths);
        assert_eq!(before.kinds.get(Kind::Cache).bytes, 70 + 140 + 50);
        assert_eq!(before.accounts[0].kinds.get(Kind::Other).bytes, 10);

        let cleared = clear_cache(&paths, None);

        assert!(cleared.failure.is_none());
        assert_eq!(
            cleared.freed,
            Size {
                bytes: 260,
                files: 5
            }
        );
        let after = measure(&paths);
        for kind in Kind::ALL {
            let expected = if kind.clearable() {
                Size::default()
            } else {
                before.kinds.get(kind)
            };
            assert_eq!(after.kinds.get(kind), expected, "{kind:?}");
        }
        for pk in [42, 43] {
            let account = paths.account(Pk::new(pk));
            assert!(account.db_file().exists() && account.session_file().exists());
            assert!(!account.cache_dir().exists());
        }
        assert!(!legacy.exists());
        assert!(paths.registry_file().exists());
        assert!(paths.config_dir().join("watch.toml").exists());
    }

    #[test]
    fn clearing_one_accounts_cache_leaves_the_others() {
        let root = tempfile::tempdir().unwrap();
        let paths = kept(root.path());

        clear_cache(&paths, Some(Pk::new(42)));

        assert!(!paths.account(Pk::new(42)).cache_dir().exists());
        assert!(paths.account(Pk::new(43)).cache_dir().exists());
    }
}
