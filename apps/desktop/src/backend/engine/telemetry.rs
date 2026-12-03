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
        self.runtime.run(move || async move {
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
        })
    }
}

impl TelemetryBackend for EngineBackend {
    fn record(&self, event: Event) {
        snob_engine::telemetry::record(event);
    }

    fn telemetry(&self) -> Answer<Option<Telemetry>> {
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
