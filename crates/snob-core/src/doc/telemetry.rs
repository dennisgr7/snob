use serde::Serialize;

use super::{Document, json};
use crate::EpochMs;
use crate::telemetry::summary::KindCount;
use crate::telemetry::{Depth, OfferAfter, Record};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Telemetry {
    pub enabled: bool,
    pub off_by: Option<OffBy>,
    pub off_source: Option<OffSource>,
    pub kept: Kept,
    pub keeps: Keeps,
    pub offer: Option<OfferAfter>,
    pub done: Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OffBy {
    Setting,
    Environment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OffSource {
    Setting,
    DoNotTrack,
    SnobTelemetry,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Kept {
    pub events: u64,
    pub bytes: u64,
    pub oldest: Option<EpochMs>,
    pub newest: Option<EpochMs>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Keeps {
    pub days: u32,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Done {
    Shown,
    TurnedOn,
    TurnedOff,
    Forgotten,
}

impl Document for Telemetry {
    const NAME: &'static str = "telemetry";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recorded {
    pub events: Vec<Record>,
    pub counts: Vec<KindCount>,
}

impl Document for Recorded {
    const NAME: &'static str = "telemetry_recorded";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

pub use crate::telemetry::export::Export;

impl Document for Export {
    const NAME: &'static str = "telemetry_export";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

pub fn as_file(export: &Export) -> serde_json::Result<String> {
    let mut text = serde_json::to_string_pretty(&export.to_json())?;
    text.push('\n');
    Ok(text)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Exported {
    pub depth: Depth,
    pub events: u64,
    pub bytes: u64,
    pub file: String,
}

impl Document for Exported {
    const NAME: &'static str = "telemetry_exported";
    const AGENT_DROPS: &'static [&'static str] = &["file"];
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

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

#[cfg(any(test, feature = "samples"))]
pub fn exported() -> Exported {
    Exported {
        depth: Depth::Failures,
        events: 12_480,
        bytes: 1_048_576,
        file: "/home/me/snob-telemetry-2026-12-01-failures.json".into(),
    }
}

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
