//! Scripted telemetry: what the app recorded is kept, in order, for a test
//! to read back ([`Scripted::recorded`]).

use snob_core::telemetry::Event;

use super::Scripted;
use crate::backend::TelemetryBackend;

impl Scripted {
    /// What the app recorded so far, in order.
    pub fn recorded(&self) -> Vec<Event> {
        self.state().recorded.clone()
    }
}

impl TelemetryBackend for Scripted {
    fn record(&self, event: Event) {
        self.state().recorded.push(event);
    }
}
