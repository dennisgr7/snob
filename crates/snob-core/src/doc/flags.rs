//! The development flags as a person sees and changes them (docs/engine.md,
//! "Flags"): each flag, whether it is on and why, and whether this build's
//! flags are fixed.

use serde::Serialize;

use super::{Document, json};
use crate::flags::{Flag, Source};

/// Every flag, and what was just done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Flags {
    /// Whether this build's flags are fixed: a released build's are what it
    /// ships, and a change is refused.
    pub fixed: bool,
    pub flags: Vec<Shown>,
    pub done: Done,
}

/// One flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shown {
    pub id: &'static str,
    pub on: bool,
    pub from: Source,
    /// What it shows, in one sentence.
    pub shows: &'static str,
}

/// What the call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Done {
    Shown,
    TurnedOn,
    TurnedOff,
    /// Back to what the build ships.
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

/// A development build with every flag turned on by its file.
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

/// A released build, as it ships.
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
