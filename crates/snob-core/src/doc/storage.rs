use serde::Serialize;

use super::{Document, json};
use crate::Pk;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Size {
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Volume {
    pub total: u64,
    pub free: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Databases,
    Cache,
    BrowserProfiles,
    Jobs,
    Logs,
    Update,
    Scratch,
    Other,
    Telemetry,
    Automations,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Weighed {
    pub kind: Kind,
    pub size: Size,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Held {
    pub pk: Pk,
    pub username: Option<String>,
    pub signed_in: bool,
    pub history: Size,
    pub cache: Size,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "done", rename_all = "snake_case")]
pub enum Storage {
    Kept {
        disk: Option<Volume>,
        kinds: Vec<Weighed>,
        accounts: Vec<Held>,
    },
    Cleared {
        freed: Size,
        whole: bool,
    },
    Forgotten {
        freed: Size,
        busy: Vec<Pk>,
        failed: Vec<Pk>,
    },
}

impl Document for Storage {
    const NAME: &'static str = "storage";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[cfg(any(test, feature = "samples"))]
fn size(bytes: u64, files: u64) -> Size {
    Size { bytes, files }
}

#[cfg(any(test, feature = "samples"))]
pub fn kept() -> Storage {
    let kinds = [
        (Kind::Databases, size(6_815_744, 4)),
        (Kind::Cache, size(3_250_586, 212)),
        (Kind::BrowserProfiles, size(51_904_512, 1_310)),
        (Kind::Jobs, size(18_432, 3)),
        (Kind::Logs, size(2_097_152, 5)),
        (Kind::Update, size(0, 0)),
        (Kind::Scratch, size(0, 0)),
        (Kind::Other, size(41_984, 9)),
        (Kind::Telemetry, size(1_310_720, 3)),
        (Kind::Automations, size(204_800, 6)),
    ];
    Storage::Kept {
        disk: Some(Volume {
            total: 549_755_813_888,
            free: 109_961_457_664,
        }),
        kinds: kinds
            .into_iter()
            .map(|(kind, size)| Weighed { kind, size })
            .collect(),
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
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn cleared() -> Storage {
    Storage::Cleared {
        freed: size(3_250_586, 212),
        whole: false,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn forgotten() -> Storage {
    Storage::Forgotten {
        freed: size(5_662_310, 5),
        busy: vec![Pk::new(43)],
        failed: vec![Pk::new(44)],
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Storage::NAME, json(&kept())),
        ("storage_cleared", json(&cleared())),
        ("storage_forgotten", json(&forgotten())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_serializes_to_the_contract_shape() {
        for (name, storage) in [
            ("storage", kept()),
            ("storage_cleared", cleared()),
            ("storage_forgotten", forgotten()),
        ] {
            insta::assert_snapshot!(
                name,
                serde_json::to_string_pretty(&storage.to_json()).unwrap()
            );
        }
    }
}
