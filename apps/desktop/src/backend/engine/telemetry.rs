//! What snob records of its own use, on the engine (`api::telemetry`): seen,
//! switched, forgotten and exported as `snob telemetry` does, and the
//! notice and the export offered once on this front (`telemetry::notice`,
//! `telemetry::offer`). **None of it sends anything.** Recording an event
//! is a push onto the process's recorder, straight from the window's
//! thread: it never waits.

use std::path::PathBuf;

use snob_core::doc::telemetry::{Exported, Recorded, Telemetry};
use snob_core::telemetry::{Depth, Event, Front, OfferAfter, OfferAnswer};
use snob_engine::api::{self, Call, Who};
use snob_engine::platform::log;
use tokio::sync::watch;

use super::EngineBackend;
use crate::backend::{Answer, NotKept, TelemetryBackend};
use crate::state::prefs::Prefs;

impl EngineBackend {
    /// Runs `api::telemetry::Settings` with `request`; `None`, logged, when
    /// it failed.
    fn telemetry_settings(
        &self,
        request: api::telemetry::settings::Request,
    ) -> Answer<Option<Telemetry>> {
        let engine = self.engine.clone();
        self.runtime
            .run(move || async move { settings(&engine, request).await })
    }
}

/// What `api::telemetry::Settings` answers `request`; `None`, logged, when
/// it failed.
async fn settings(
    engine: &api::Engine,
    request: api::telemetry::settings::Request,
) -> Option<Telemetry> {
    match engine
        .run::<api::telemetry::Settings>(Call::quiet(Who::Nobody), request)
        .await
    {
        Ok(told) => Some(told),
        Err(failure) => {
            log::failed(
                &failure
                    .into_error()
                    .context("what snob records could not be read or changed"),
            );
            None
        }
    }
}

/// How much the test build says is recorded with `fixed_storage`: the events
/// of a run are this run's own, as many and as old as it happened to be.
#[cfg(feature = "testing")]
fn fixed_kept() -> snob_core::doc::telemetry::Kept {
    use snob_core::EpochMs;
    snob_core::doc::telemetry::Kept {
        events: 98,
        bytes: 57_344,
        oldest: Some(EpochMs::new(1_789_830_000_000)),
        newest: Some(EpochMs::new(1_790_000_000_000)),
    }
}

impl TelemetryBackend for EngineBackend {
    fn record(&self, event: Event) {
        snob_engine::telemetry::record(event);
    }

    fn telemetry(&self) -> Answer<Option<Telemetry>> {
        #[cfg(feature = "testing")]
        if self.fixed_storage {
            let engine = self.engine.clone();
            return self.runtime.run(move || async move {
                let mut told = settings(&engine, api::telemetry::settings::Request::Show).await?;
                told.kept = fixed_kept();
                Some(told)
            });
        }
        self.telemetry_settings(api::telemetry::settings::Request::Show)
    }

    fn turn_telemetry(&self, on: bool) -> Answer<Option<Telemetry>> {
        self.telemetry_settings(if on {
            api::telemetry::settings::Request::TurnOn
        } else {
            api::telemetry::settings::Request::TurnOff
        })
    }

    fn forget_recorded(&self) -> Answer<Option<Telemetry>> {
        self.telemetry_settings(api::telemetry::settings::Request::Forget)
    }

    fn diagnostics_level(&self) -> Answer<Depth> {
        let paths = self.paths.clone();
        self.runtime
            .run(move || async move { Prefs::load(&paths).diagnostics })
    }

    fn remember_diagnostics_level(&self, depth: Depth) {
        let paths = self.paths.clone();
        drop(self.runtime.run(move || async move {
            Prefs::change(&paths, |prefs| prefs.diagnostics = depth);
        }));
    }

    fn recorded(&self, last: u32) -> Answer<Option<Recorded>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            engine
                .run::<api::telemetry::Recorded>(
                    Call::quiet(Who::Nobody),
                    api::telemetry::recorded::Request { last },
                )
                .await
                .map_err(|failure| {
                    log::failed(
                        &failure
                            .into_error()
                            .context("what snob recorded could not be read"),
                    );
                })
                .ok()
        })
    }

    fn export_recorded(&self, depth: Depth, folder: PathBuf) -> Answer<Result<Exported, NotKept>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            engine
                .run::<api::telemetry::Export>(
                    Call::quiet(Who::Nobody),
                    api::telemetry::export::Request {
                        depth,
                        into: api::telemetry::export::Place::Folder(folder),
                    },
                )
                .await
                .map_err(|failure| {
                    log::failed(
                        &failure
                            .into_error()
                            .context("what snob recorded was not exported"),
                    );
                    NotKept
                })
        })
    }

    fn notice_due(&self) -> Answer<bool> {
        let paths = self.paths.clone();
        self.runtime
            .run(move || async move { snob_engine::telemetry::notice::due(&paths, Front::App) })
    }

    fn notice_shown(&self) {
        let paths = self.paths.clone();
        // A small file written: off the window's thread, and nobody waits.
        drop(self.runtime.run(move || async move {
            snob_engine::telemetry::notice::shown(&paths, Front::App);
        }));
    }

    fn offer_due(&self) -> Answer<Option<OfferAfter>> {
        let paths = self.paths.clone();
        self.runtime
            .run(move || async move { snob_engine::telemetry::offer::due(&paths, Front::App) })
    }

    fn offer_shown(&self) {
        let paths = self.paths.clone();
        drop(self.runtime.run(move || async move {
            snob_engine::telemetry::offer::shown(&paths, Front::App);
        }));
    }

    fn offer_dismissed(&self) {
        let paths = self.paths.clone();
        drop(self.runtime.run(move || async move {
            snob_engine::telemetry::offer::answered(&paths, OfferAnswer::Dismissed);
        }));
    }

    fn offers(&self) -> watch::Receiver<u64> {
        snob_engine::telemetry::offer::changes()
    }
}
