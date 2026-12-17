//! What snob recorded of its own use, as a person sees and switches it
//! (docs/engine.md, "Telemetry"): whether it records and why not, how much is
//! kept, the export waiting to be offered ([`Telemetry`]), the newest
//! events ([`Recorded`]), the file a person hands over ([`Export`]), its
//! text ([`as_file`]) and where it was written ([`Exported`]). **No agent is
//! handed any of it**: the use cases that answer these are offered on no MCP
//! tool.

use serde::Serialize;

use super::{Document, json};
use crate::EpochMs;
use crate::telemetry::summary::KindCount;
use crate::telemetry::{Depth, OfferAfter, Record};

/// Whether snob records, how much it keeps, and what was just done.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Telemetry {
    /// Whether this computer records now.
    pub enabled: bool,
    /// Why it does not; `null` when it does.
    pub off_by: Option<OffBy>,
    /// What turned it off, more precisely than `off_by`; `null` when it
    /// records.
    pub off_source: Option<OffSource>,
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
    /// A variable in the environment, whatever the setting says
    /// (`off_source` says which).
    Environment,
}

/// What turned recording off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OffSource {
    /// The person turned it off, or the setting's file does not read.
    Setting,
    /// `DO_NOT_TRACK` on.
    DoNotTrack,
    /// `SNOB_TELEMETRY` set to an off value.
    SnobTelemetry,
    /// `CI` or `GITHUB_ACTIONS` on, and `SNOB_TELEMETRY` not set on.
    Ci,
}

impl OffSource {
    pub const fn off_by(self) -> OffBy {
        match self {
            Self::Setting => OffBy::Setting,
            Self::DoNotTrack | Self::SnobTelemetry | Self::Ci => OffBy::Environment,
        }
    }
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

/// The file a person hands over, as `snob_core::telemetry::export` builds
/// it: its shape is the contract the owner's tools read.
pub use crate::telemetry::export::Export;

impl Document for Export {
    const NAME: &'static str = "telemetry_export";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// `export` as its file holds it, byte for byte: pretty, with one newline at
/// the end. The export writes it and the preview prints it.
pub fn as_file(export: &Export) -> serde_json::Result<String> {
    let mut text = serde_json::to_string_pretty(&export.to_json())?;
    text.push('\n');
    Ok(text)
}

/// An export written: at what depth, how many events it covers, its size,
/// and where it is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Exported {
    pub depth: Depth,
    pub events: u64,
    pub bytes: u64,
    /// The file written. Never handed to an agent.
    pub file: String,
}

impl Document for Exported {
    const NAME: &'static str = "telemetry_exported";
    const AGENT_DROPS: &'static [&'static str] = &["file"];
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// The sample's records exported at `depth`, with one structure kept.
#[cfg(any(test, feature = "samples"))]
pub fn export(depth: Depth) -> Export {
    use crate::telemetry::export::{Shape, build};
    use crate::telemetry::{Op, Skeleton, Version, samples};
    build(
        depth,
        Version::parse("0.9.0").unwrap_or(Version {
            major: 0,
            minor: 9,
            patch: 0,
            pre: false,
        }),
        samples::machine(),
        samples::records(),
        vec![Shape {
            id: crate::telemetry::ShapeId::new(0x5eed),
            op: Some(Op::Followers),
            skeleton: Skeleton::of(r#"{"users":[{"pk":1,"username":"x"}],"next_max_id":null}"#)
                .expect("the sample's body is JSON"),
            times: 12,
        }],
    )
}

/// An export written into a folder.
#[cfg(any(test, feature = "samples"))]
pub fn exported() -> Exported {
    Exported {
        depth: Depth::Failures,
        events: 12_480,
        bytes: 1_048_576,
        file: "/home/me/snob-telemetry-2026-12-01-failures.json".into(),
    }
}

/// Recording, a month of it kept, a failure waiting to be offered.
#[cfg(any(test, feature = "samples"))]
pub fn shown() -> Telemetry {
    Telemetry {
        enabled: true,
        off_by: None,
        off_source: None,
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

/// Turned off by CI in the environment, nothing kept.
#[cfg(any(test, feature = "samples"))]
pub fn off() -> Telemetry {
    Telemetry {
        enabled: false,
        off_by: Some(OffBy::Environment),
        off_source: Some(OffSource::Ci),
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
        (Exported::NAME, exported().to_json()),
        (Export::NAME, export(Depth::Stats).to_json()),
        (
            "telemetry_export_failures",
            export(Depth::Failures).to_json(),
        ),
        ("telemetry_export_full", export(Depth::Full).to_json()),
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
