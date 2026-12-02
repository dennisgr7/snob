//! What snob records of its own use, on the engine: an event of the app's
//! is pushed onto the process's recorder (`snob_engine::telemetry`) straight
//! from the window's thread, which never waits for it. **None of it sends
//! anything.**

use snob_core::telemetry::Event;

use super::EngineBackend;
use crate::backend::TelemetryBackend;

impl TelemetryBackend for EngineBackend {
    fn record(&self, event: Event) {
        snob_engine::telemetry::record(event);
    }
}
