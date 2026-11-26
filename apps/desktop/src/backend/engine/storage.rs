//! Local storage, preferences, updates, logging and diagnostic reports on the
//! engine.

use std::path::PathBuf;
use std::sync::Arc;

use snob_core::{Epoch, Pk};
use snob_engine::platform::log;
use snob_engine::runtime::paths::AppPaths;
use snob_engine::runtime::{account, storage};
use tokio::sync::watch;

use super::{Engine, signed_in};
use crate::backend::{
    Account, AccountStorage, Answer, Cleared, Forgotten, Storage, StorageBackend, answered,
};
use crate::report;
use crate::state::flow::Update;
use crate::state::prefs::{Appearance, Placement, Prefs};

/// What the test build says is kept with `fixed_storage`: a disk of 512 GB
/// with a fifth free, a size for each kind, the update and the scratch left
/// empty, the accounts signed in, and one left behind by a sign-out.
#[cfg(feature = "testing")]
fn fixed(accounts: &[Account]) -> Storage {
    use snob_engine::runtime::disk::{Size, Volume};
    use snob_engine::runtime::storage::Kind;
    let size = |bytes: u64, files: u64| Size { bytes, files };
    const GIB: u64 = 1024 * 1024 * 1024;
    let left = AccountStorage {
        pk: Pk::new(9_000_000_001),
        username: Some("left_behind".to_string()),
        signed_in: false,
        history: size(1_153_434, 2),
        cache: size(0, 0),
    };
    Storage {
        disk: Some(Volume {
            total: 512 * GIB,
            free: 102 * GIB + 418 * 1024 * 1024,
        }),
        kinds: vec![
            (Kind::Databases, size(6_815_744, 4)),
            (Kind::Cache, size(3_250_586, 212)),
            (Kind::BrowserProfiles, size(51_904_512, 1_310)),
            (Kind::Jobs, size(18_432, 3)),
            (Kind::Logs, size(2_097_152, 5)),
            (Kind::Update, size(0, 0)),
            (Kind::Scratch, size(0, 0)),
            (Kind::Other, size(41_984, 9)),
        ],
        accounts: accounts
            .iter()
            .map(|account| AccountStorage {
                pk: account.named.pk,
                username: account.named.username.clone(),
                signed_in: true,
                history: size(5_662_310, 5),
                cache: size(3_250_586, 212),
            })
            .chain(std::iter::once(left))
            .collect(),
    }
}

/// What each account with a directory here holds: those signed in in
/// `here`'s order, then the others by id, named as `accounts.toml` keeps
/// them. **One signed out of is listed while its history or cache is still
/// here**, so it can be seen and deleted; a directory with nothing of
/// either left is not.
fn held_by_accounts(
    paths: &AppPaths,
    here: &[Account],
    usage: &storage::Usage,
) -> Vec<AccountStorage> {
    let registry = account::load_registry(paths).ok();
    let named = |pk: Pk| {
        here.iter()
            .find(|account| account.named.pk == pk)
            .and_then(|account| account.named.username.clone())
            .or_else(|| {
                let registered = registry.as_ref()?.accounts.iter().find(|a| a.pk == pk)?;
                Some(snob_core::model::printable(&registered.username))
            })
    };
    let mut held: Vec<AccountStorage> = paths
        .account_dirs()
        .into_iter()
        .map(|pk| {
            let kinds = usage
                .accounts
                .iter()
                .find(|held| held.pk == pk)
                .map(|held| held.kinds.clone())
                .unwrap_or_default();
            AccountStorage {
                pk,
                username: named(pk),
                signed_in: here.iter().any(|account| account.named.pk == pk),
                history: kinds
                    .get(storage::Kind::Databases)
                    .plus(kinds.get(storage::Kind::Jobs)),
                cache: kinds.get(storage::Kind::Cache),
            }
        })
        .filter(|held: &AccountStorage| {
            held.signed_in || held.history.bytes > 0 || held.cache.bytes > 0
        })
        .collect();
    let at = |pk: Pk| {
        here.iter()
            .position(|account| account.named.pk == pk)
            .unwrap_or(usize::MAX)
    };
    held.sort_by_key(|account| (at(account.pk), account.pk));
    held
}

impl StorageBackend for Engine {
    fn storage(&self) -> Answer<Storage> {
        let paths = self.paths.clone();
        #[cfg(feature = "testing")]
        let fixed_storage = self.fixed_storage;
        self.runtime.run(move || async move {
            let here = signed_in(&paths);
            #[cfg(feature = "testing")]
            if fixed_storage {
                return fixed(&here);
            }
            let usage = storage::measure(&paths);
            Storage {
                disk: snob_engine::runtime::disk::volume(paths.data_dir()),
                kinds: usage.kinds.iter().collect(),
                accounts: held_by_accounts(&paths, &here, &usage),
            }
        })
    }

    fn clear_cache(&self, only: Option<Pk>) -> Answer<Cleared> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let cleared = storage::clear_cache(&paths, only);
            tracing::info!(
                freed = cleared.freed.bytes,
                whole = only.is_none(),
                "the cache was cleared"
            );
            if let Some((at, e)) = &cleared.failure {
                // Where, in the log alone, under the code it is logged as.
                let error = anyhow::anyhow!("{}: {e}", at.display())
                    .context("the cache could not be removed whole");
                log::failed(&error);
            }
            Cleared {
                freed: cleared.freed,
                whole: cleared.failure.is_none(),
            }
        })
    }

    fn forget_history(&self, only: Option<Pk>) -> Answer<Forgotten> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let accounts = match only {
                Some(pk) => vec![pk],
                None => paths.account_dirs(),
            };
            let mut forgotten = Forgotten::default();
            for pk in accounts {
                match storage::forget_history(&paths, pk) {
                    Ok(forgot) => forgotten.freed += forgot.freed,
                    Err(storage::NotForgotten::Busy) => forgotten.busy += 1,
                    Err(storage::NotForgotten::Failed(e)) => {
                        log::failed(&e.context("an account's history could not be forgotten"));
                        forgotten.failed += 1;
                    }
                }
            }
            tracing::info!(
                freed = forgotten.freed.bytes,
                busy = forgotten.busy,
                failed = forgotten.failed,
                "history was forgotten"
            );
            forgotten
        })
    }

    fn remember_window(&self, placement: Placement) {
        let paths = self.paths.clone();
        drop(self.runtime.run(move || async move {
            Prefs::change(&paths, |prefs| prefs.window = Some(placement));
        }));
    }

    fn remember_appearance(&self, appearance: Appearance) {
        let paths = self.paths.clone();
        drop(self.runtime.run(move || async move {
            Prefs::change(&paths, |prefs| {
                prefs.theme = appearance.theme;
                prefs.language = appearance.language;
            });
        }));
    }

    // The app's own update comes with its packaging: until there is a
    // release of the app to fetch, there is nothing newer to say.
    fn check_for_update(&self) -> Answer<Update> {
        answered(Update::None)
    }

    fn fetch_update(&self, _: watch::Sender<Option<u8>>) -> Answer<bool> {
        answered(false)
    }

    fn detailed_until(&self) -> Option<Epoch> {
        self.detail.on_until()
    }

    fn set_detailed(&self, on: bool) {
        self.detail.set(on);
        tracing::info!(on, "detailed logging");
    }

    fn logs_dir(&self) -> PathBuf {
        self.files.dir().to_path_buf()
    }

    fn diagnostic_report(&self) -> Answer<String> {
        let (paths, files, about) = (
            self.paths.clone(),
            Arc::clone(&self.files),
            self.about.clone(),
        );
        self.runtime.run(move || async move {
            let crash = log::Crash::newest(&log::dir(&paths));
            report::diagnostic(&about, &files.recent(report::LINES), crash.as_deref())
        })
    }

    fn crash_shown(&self) {
        let paths = self.paths.clone();
        // Files renamed: off the window's thread, and nobody waits for it.
        drop(self.runtime.run(move || async move {
            if let Some(crash) = log::Crash::waiting(&log::dir(&paths)) {
                crash.shown();
            }
        }));
    }
}
