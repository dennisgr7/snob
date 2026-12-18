//! Local storage, preferences, updates, logging and diagnostic reports on the
//! engine: what is kept, measured, cleared and forgotten, is the engine's
//! `api::accounts::Storage`.

use std::path::PathBuf;
use std::sync::Arc;

use snob_core::{Epoch, Pk};
use snob_engine::api;
use snob_engine::api::accounts::storage::Request;
use snob_engine::local::storage::Outcome;
use snob_engine::platform::log;
use snob_engine::platform::update::app as update;
use tokio::sync::watch;

use super::EngineBackend;
#[cfg(feature = "testing")]
use super::signed_in;
#[cfg(feature = "testing")]
use crate::backend::Account;
use crate::backend::{AccountStorage, Answer, Cleared, Forgotten, Storage, StorageBackend};
use crate::report;
use crate::state::flow::Update;
use crate::state::prefs::{Appearance, Placement, Prefs};
use crate::state::updates::Looked;

/// What the test build says is kept with `fixed_storage`: a disk of 512 GB
/// with a fifth free, a size for each kind, the update and the scratch left
/// empty, the accounts signed in, and one left behind by a sign-out.
#[cfg(feature = "testing")]
fn fixed(accounts: &[Account]) -> Storage {
    use snob_engine::local::disk::{Size, Volume};
    use snob_engine::local::storage::Kind;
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

/// The storage page's question to the engine (`api::accounts::Storage`),
/// answered; a failure to answer at all is logged, and is `None`.
async fn asked(engine: &snob_engine::Engine, request: Request) -> Option<Outcome> {
    super::answered::<api::accounts::Storage>(engine, request, "the storage page was not answered")
        .await
}

impl StorageBackend for EngineBackend {
    fn storage(&self) -> Answer<Storage> {
        let engine = self.engine.clone();
        #[cfg(feature = "testing")]
        let fixed_storage = self.fixed_storage;
        self.runtime.run(move || async move {
            #[cfg(feature = "testing")]
            if fixed_storage {
                return fixed(&signed_in(&engine).await);
            }
            let Some(Outcome::Kept(kept)) = asked(&engine, Request::Measure).await else {
                return Storage::default();
            };
            Storage {
                disk: kept.disk,
                kinds: kept.usage.kinds.iter().collect(),
                accounts: kept
                    .accounts
                    .into_iter()
                    .map(|held| AccountStorage {
                        pk: held.pk,
                        username: held.username,
                        signed_in: held.signed_in,
                        history: held.history,
                        cache: held.cache,
                    })
                    .collect(),
            }
        })
    }

    fn clear_cache(&self, only: Option<Pk>) -> Answer<Cleared> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            let Some(Outcome::Cleared(cleared)) =
                asked(&engine, Request::ClearCache { only }).await
            else {
                return Cleared {
                    freed: Default::default(),
                    whole: false,
                };
            };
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
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            let Some(Outcome::Forgotten(done)) =
                asked(&engine, Request::ForgetHistory { only }).await
            else {
                return Forgotten {
                    failed: 1,
                    ..Forgotten::default()
                };
            };
            let forgotten = Forgotten {
                freed: done.freed,
                busy: done.busy.len(),
                failed: done.failed.len(),
            };
            for (_, e) in done.failed {
                log::failed(&e.context("an account's history could not be forgotten"));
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
        self.remember(move |prefs| prefs.window = Some(placement));
    }

    fn remember_appearance(&self, appearance: Appearance) {
        drop(self.change_app(super::app::change_of(appearance)));
    }

    fn check_for_update(&self) -> Answer<Update> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            match update::check(&paths, cfg!(feature = "testing")).await {
                Ok(update::Offer::Nothing) => Update::None,
                Ok(update::Offer::Ready) => Update::Ready,
                Ok(update::Offer::OnAsk) => Update::OnAsk,
                Ok(update::Offer::Elsewhere) => Update::ByItsManager,
                Err(e) => {
                    log::failed(&e.context("the update check failed"));
                    Update::None
                }
            }
        })
    }

    fn look_for_update(&self) -> Answer<Looked> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let sandboxed = cfg!(feature = "testing");
            if !snob_engine::platform::update::enabled(sandboxed) {
                return Looked::Off;
            }
            match update::look(&paths, sandboxed).await {
                Ok(update::Offer::Nothing) => Looked::Current,
                Ok(update::Offer::Ready | update::Offer::OnAsk) => Looked::Ready,
                Ok(update::Offer::Elsewhere) => Looked::ByItsManager,
                Err(e) => {
                    log::failed(&e.context("the update check failed"));
                    Looked::Unreached
                }
            }
        })
    }

    fn version(&self) -> String {
        self.fixed_version()
            .unwrap_or_else(snob_engine::platform::update::version::written)
            .to_string()
    }

    fn fetch_update(&self, progress: watch::Sender<Option<u8>>) -> Answer<bool> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let told = move |percent| {
                progress.send_if_modified(|was| std::mem::replace(was, percent) != percent);
            };
            update::fetch(&paths, cfg!(feature = "testing"), &told)
                .await
                .unwrap_or_else(|e| {
                    log::failed(&e.context("the update could not be fetched"));
                    false
                })
        })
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

    fn save_before_shutdown(&self, placement: Option<Placement>) -> Answer<()> {
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        let (runtime, saving) = (Arc::clone(&self.runtime), Arc::clone(&self.saving));
        self.runtime.run(move || async move {
            let _one_at_a_time = saving.lock().await;
            if let Some(placement) = placement {
                Prefs::change(&paths, |prefs| prefs.window = Some(placement));
            }
            snob_engine::browser::owner::write_back(&secrets, &paths).await;
            let written = runtime.handle().spawn_blocking(|| {
                snob_engine::telemetry::flush(snob_engine::telemetry::FINISH_WAIT);
            });
            let _ = written.await;
            tracing::info!("saved before the session ends");
        })
    }

    fn prepare_shutdown(&self) -> Answer<()> {
        let (engine, runtime, shutdown) = (
            self.engine.clone(),
            Arc::clone(&self.runtime),
            Arc::clone(&self.shutdown),
        );
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let _ = shutdown
                .get_or_init(|| async move {
                    engine.close().await;
                    let written = runtime.handle().spawn_blocking(move || {
                        // A screen left open as the app quits never lets go
                        // of its scratch files itself; one a decoder still
                        // holds is swept by a later start.
                        for kind in super::SCRATCH {
                            let _ = std::fs::remove_dir_all(super::scratch_dir(&paths, kind));
                        }
                        snob_engine::telemetry::record(snob_core::telemetry::Event::Window {
                            what: snob_core::telemetry::WindowEvent::Closed,
                        });
                        snob_engine::telemetry::finish(snob_core::outcome::Outcome::Ok);
                    });
                    let _ = written.await;
                    tracing::info!("the app stopped");
                })
                .await;
        })
    }
}
