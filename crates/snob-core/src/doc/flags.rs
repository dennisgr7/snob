use serde::Serialize;

use super::{Document, json};
use crate::flags::{Flag, Source};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Flags {
    pub fixed: bool,
    pub flags: Vec<Shown>,
    pub done: Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shown {
    pub id: &'static str,
    pub on: bool,
    pub from: Source,
    pub shows: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Done {
    Shown,
    TurnedOn,
    TurnedOff,
    Reset,
}

impl Flags {
    pub fn of(flags: &crate::flags::Flags, done: Done) -> Self {
        Self {
            fixed: flags.fixed(),
            flags: Flag::ALL
                .into_iter()
                .map(|flag| {
                    let value = flags.value(flag);
                    Shown {
                        id: flag.id(),
                        on: value.on,
                        from: value.from,
                        shows: flag.shows(),
                    }
                })
                .collect(),
            done,
        }
    }
}

impl Document for Flags {
    const NAME: &'static str = "flags";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn changed() -> Flags {
    use crate::flags::{Build, Stored, resolve};
    let mut file = Stored::default();
    for flag in Flag::ALL {
        file.turn(flag, true);
    }
    Flags::of(
        &resolve(Build::Development, &file, &crate::flags::Env::default()),
        Done::TurnedOn,
    )
}

#[cfg(any(test, feature = "samples"))]
pub fn fixed() -> Flags {
    Flags::of(
        &crate::flags::Flags::shipped(crate::flags::Build::Released),
        Done::Shown,
    )
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Flags::NAME, changed().to_json()),
        ("flags_fixed", fixed().to_json()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_documents_serialize_to_the_contract_shape() {
        for (name, told) in samples() {
            insta::assert_snapshot!(name, serde_json::to_string_pretty(&told).unwrap());
        }
    }
}
