//! What snob recorded of its own use, as a person sees and switches it
//! (docs/engine.md, "Telemetry"): whether it records and why not, how much is
//! kept, the export waiting to be offered ([`Telemetry`]), and the newest
//! events ([`Recorded`]). **No agent is handed any of it**: the use cases
//! that answer these are offered on no MCP tool.

use serde::Serialize;

use super::{Document, json};
use crate::EpochMs;
use crate::telemetry::summary::KindCount;
use crate::telemetry::{OfferAfter, Record};

/// Whether snob records, how much it keeps, and what was just done.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Telemetry {
    /// Whether this computer records now.
    pub enabled: bool,
    /// Why it does not; `null` when it does.
    pub off_by: Option<OffBy>,
    pub kept: Kept,
    pub keeps: Keeps,
    /// The export waiting to be offered, after what; `null` when none is.
    pub offer: Option<OfferAfter>,
    pub done: Done,
}

/// Why nothing is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OffBy {
    /// The person turned it off, or the setting's file does not read.
    Setting,
    /// `SNOB_TELEMETRY=0` or `DO_NOT_TRACK=1`, whatever the setting says.
    Environment,
}

/// How much is kept on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Kept {
    pub events: u64,
    /// What its file uses.
    pub bytes: u64,
    /// When the oldest event kept was recorded; `null` with none.
    pub oldest: Option<EpochMs>,
    pub newest: Option<EpochMs>,
}

/// What is kept at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Keeps {
    pub days: u32,
    pub bytes: u64,
}

/// What the call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Done {
    Shown,
    TurnedOn,
    TurnedOff,
    /// Everything recorded was removed.
    Forgotten,
}

impl Document for Telemetry {
    const NAME: &'static str = "telemetry";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// The newest events kept, oldest first, each process's run numbered from 1
/// in the order they appear, and how many of each kind are kept in all.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recorded {
    pub events: Vec<Record>,
    /// Every event kept, by kind, not only those shown.
    pub counts: Vec<KindCount>,
}

impl Document for Recorded {
    const NAME: &'static str = "telemetry_recorded";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// Recording, a month of it kept, a failure waiting to be offered.
#[cfg(any(test, feature = "samples"))]
pub fn shown() -> Telemetry {
    Telemetry {
        enabled: true,
        off_by: None,
        kept: Kept {
            events: 12_480,
            bytes: 3_276_800,
            oldest: Some(EpochMs::new(1_761_955_200_000)),
            newest: Some(EpochMs::new(1_764_547_200_000)),
        },
        keeps: Keeps {
            days: 30,
            bytes: 134_217_728,
        },
        offer: Some(OfferAfter::Failure),
        done: Done::Shown,
    }
}

/// Turned off by the environment, nothing kept.
#[cfg(any(test, feature = "samples"))]
pub fn off() -> Telemetry {
    Telemetry {
        enabled: false,
        off_by: Some(OffBy::Environment),
        kept: Kept {
            events: 0,
            bytes: 0,
            oldest: None,
            newest: None,
        },
        offer: None,
        done: Done::TurnedOff,
        ..shown()
    }
}

/// One event of every kind, as one run recorded them.
#[cfg(any(test, feature = "samples"))]
pub fn recorded() -> Recorded {
    let mut events = crate::telemetry::samples::records();
    for record in &mut events {
        record.run = 1;
    }
    let counts = crate::telemetry::summarize(&events, &[]).kinds;
    Recorded { events, counts }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Telemetry::NAME, shown().to_json()),
        ("telemetry_off", off().to_json()),
        (Recorded::NAME, recorded().to_json()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_documents_serialize_to_the_contract_shape() {
        for (name, told) in samples() {
            insta::assert_snapshot!(name, serde_json::to_string_pretty(&told).unwrap());
        }
    }
}
