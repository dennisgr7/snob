//! Development flags: whether a build offers something still being made,
//! and how it is shown (docs/engine.md, "Flags"). **A flag decides what is
//! offered, never a rule of the engine.**
//!
//! The registry is [`Flag`] and its three matches; the resolution is a pure
//! function of the kind of build, what the file holds and what `SNOB_FLAGS`
//! says ([`resolve`]). A released build is what the registry says it ships.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A flag. Call sites name a variant, never its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Flag {
    Search,
}

impl Flag {
    /// Every flag, in the order they are listed.
    pub const ALL: [Self; 1] = [Self::Search];

    /// Its name in the file, in `SNOB_FLAGS` and on the command line.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Search => "search",
        }
    }

    /// What a released build is.
    pub const fn ships(self) -> bool {
        match self {
            Self::Search => false,
        }
    }

    /// What it shows, in one sentence.
    pub const fn shows(self) -> &'static str {
        match self {
            Self::Search => "The app's Search section: its place on the rail and in the palette.",
        }
    }

    /// The flag named `id`; `None` for one this build does not know.
    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|flag| flag.id() == id)
    }

    const fn at(self) -> usize {
        self as usize
    }
}

/// Written as its id.
impl Serialize for Flag {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.id())
    }
}

/// Which kind of build this is: decided at compile time, in one place of the
/// engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Build {
    /// What a release packages: its flags are fixed.
    Released,
    /// A debug build, or one with the `testing` seam: its flags change.
    Development,
}

/// Where a flag's value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The registry: what the build ships.
    Build,
    /// `flags.json`.
    File,
    /// `SNOB_FLAGS`.
    Environment,
}

/// One flag, resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Value {
    pub on: bool,
    pub from: Source,
}

/// Every flag, resolved: what a front reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flags {
    build: Build,
    values: [Value; Flag::ALL.len()],
}

impl Flags {
    /// What the registry says, whatever the file and the environment hold.
    pub fn shipped(build: Build) -> Self {
        Self {
            build,
            values: Flag::ALL.map(|flag| Value {
                on: flag.ships(),
                from: Source::Build,
            }),
        }
    }

    pub fn on(&self, flag: Flag) -> bool {
        self.values[flag.at()].on
    }

    pub fn value(&self, flag: Flag) -> Value {
        self.values[flag.at()]
    }

    /// Whether they cannot be changed: a released build's.
    pub fn fixed(&self) -> bool {
        self.build == Build::Released
    }
}

impl crate::doc::flags::Flags {
    /// The resolved flag snapshot carried by this document.
    pub fn resolved(&self) -> Flags {
        let build = if self.fixed {
            Build::Released
        } else {
            Build::Development
        };
        let mut resolved = Flags::shipped(build);
        for shown in &self.flags {
            if let Some(flag) = Flag::parse(shown.id) {
                resolved.values[flag.at()] = Value {
                    on: shown.on,
                    from: shown.from,
                };
            }
        }
        resolved
    }
}

/// What this build writes as `schema`.
pub const SCHEMA: u32 = 1;

/// What `flags.json` holds: only what was changed, by id. **An id this build
/// does not know is kept** when the file is written again, so a newer
/// snob's flag is neither lost nor a reason the file does not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub schema: u32,
    pub set: BTreeMap<String, bool>,
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            set: BTreeMap::new(),
        }
    }
}

impl Stored {
    pub fn get(&self, flag: Flag) -> Option<bool> {
        self.set.get(flag.id()).copied()
    }

    pub fn turn(&mut self, flag: Flag, on: bool) {
        self.set.insert(flag.id().to_string(), on);
    }

    /// Back to what the build ships: the key goes.
    pub fn reset(&mut self, flag: Flag) {
        self.set.remove(flag.id());
    }
}

/// What `SNOB_FLAGS` says: the flags it sets, in order, and the names this
/// build does not know, for the log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Env {
    pub set: Vec<(Flag, bool)>,
    pub unknown: Vec<String>,
}

impl Env {
    /// The last word on `flag`.
    fn get(&self, flag: Flag) -> Option<bool> {
        self.set
            .iter()
            .rev()
            .find_map(|(each, on)| (*each == flag).then_some(*on))
    }
}

/// Reads `SNOB_FLAGS`: names apart by commas, a name turns its flag on and a
/// leading `-` turns it off, the last word on a flag wins. Blanks around a
/// name and empty names are nothing; an unknown name is ignored and
/// reported.
pub fn parse_env(text: &str) -> Env {
    let mut env = Env::default();
    for word in text
        .split(',')
        .map(str::trim)
        .filter(|word| !word.is_empty())
    {
        let (name, on) = match word.strip_prefix('-') {
            Some(name) => (name.trim(), false),
            None => (word, true),
        };
        match Flag::parse(name) {
            Some(flag) => env.set.push((flag, on)),
            None => env.unknown.push(word.to_string()),
        }
    }
    env
}

/// Every flag's value: a released build's is the registry's, whatever the
/// file and the environment hold; a development build's is the
/// environment's, else the file's, else the registry's.
pub fn resolve(build: Build, file: &Stored, env: &Env) -> Flags {
    let mut flags = Flags::shipped(build);
    if build == Build::Released {
        return flags;
    }
    for flag in Flag::ALL {
        if let Some(on) = env.get(flag) {
            flags.values[flag.at()] = Value {
                on,
                from: Source::Environment,
            };
        } else if let Some(on) = file.get(flag) {
            flags.values[flag.at()] = Value {
                on,
                from: Source::File,
            };
        }
    }
    flags
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn file(set: &[(&str, bool)]) -> Stored {
        Stored {
            set: set.iter().map(|(id, on)| (id.to_string(), *on)).collect(),
            ..Stored::default()
        }
    }

    #[test]
    fn every_flag_has_one_lowercase_id_and_reads_back_from_it() {
        for (at, flag) in Flag::ALL.into_iter().enumerate() {
            assert_eq!(flag.at(), at);
            assert_eq!(Flag::parse(flag.id()), Some(flag));
            assert!(
                flag.id()
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_'),
                "{}",
                flag.id()
            );
            assert!(flag.shows().ends_with('.'), "{}", flag.shows());
            assert_eq!(serde_json::to_value(flag).unwrap(), flag.id());
        }
        assert_eq!(Flag::parse("Search"), None);
        assert!(!Flag::Search.ships(), "Search is under way");
    }

    #[test]
    fn a_released_build_is_what_it_ships_whatever_it_is_told() {
        let told = resolve(
            Build::Released,
            &file(&[("search", true)]),
            &parse_env("search"),
        );
        assert_eq!(told, Flags::shipped(Build::Released));
        assert!(told.fixed() && !told.on(Flag::Search));
        assert_eq!(told.value(Flag::Search).from, Source::Build);
    }

    #[test]
    fn a_development_build_takes_the_environment_over_the_file_over_the_build() {
        let shipped = resolve(Build::Development, &Stored::default(), &Env::default());
        assert_eq!(shipped, Flags::shipped(Build::Development));
        assert!(!shipped.fixed());

        let filed = resolve(
            Build::Development,
            &file(&[("search", true)]),
            &Env::default(),
        );
        assert_eq!(
            filed.value(Flag::Search),
            Value {
                on: true,
                from: Source::File
            }
        );

        let told = resolve(
            Build::Development,
            &file(&[("search", true)]),
            &parse_env("-search"),
        );
        assert_eq!(
            told.value(Flag::Search),
            Value {
                on: false,
                from: Source::Environment
            }
        );
        for snapshot in [shipped, filed, told, Flags::shipped(Build::Released)] {
            let doc = crate::doc::flags::Flags::of(&snapshot, crate::doc::flags::Done::Shown);
            assert_eq!(doc.resolved(), snapshot);
        }
    }

    #[test]
    fn the_environment_turns_on_and_off_and_reports_what_it_does_not_know() {
        let env = parse_env(" search , -other,, -search ,later");
        assert_eq!(
            env.set,
            [(Flag::Search, true), (Flag::Search, false)],
            "{env:?}"
        );
        assert_eq!(env.unknown, ["-other", "later"]);
        assert_eq!(env.get(Flag::Search), Some(false), "the last word wins");
        assert_eq!(parse_env(""), Env::default());
        assert_eq!(parse_env(" , ,"), Env::default());
        assert_eq!(parse_env("- search").set, [(Flag::Search, false)]);
    }

    #[test]
    fn the_file_keeps_only_what_changed_and_what_it_does_not_know() {
        let read: Stored =
            serde_json::from_str(r#"{"schema": 1, "set": {"search": true, "newer": false}}"#)
                .unwrap();
        assert_eq!(read.get(Flag::Search), Some(true));
        let mut kept = read.clone();
        kept.reset(Flag::Search);
        assert_eq!(kept.get(Flag::Search), None);
        assert_eq!(
            serde_json::to_value(&kept).unwrap(),
            serde_json::json!({"schema": 1, "set": {"newer": false}})
        );
        kept.turn(Flag::Search, false);
        assert_eq!(kept.get(Flag::Search), Some(false));
        let newer: Stored =
            serde_json::from_str(r#"{"schema": 2, "set": {"search": true}, "more": [1]}"#).unwrap();
        assert_eq!(newer.get(Flag::Search), Some(true));
        assert_eq!(
            serde_json::from_str::<Stored>("{}").unwrap(),
            Stored::default()
        );
    }

    proptest! {
        /// Whatever the environment holds, it reads: every name is either a
        /// flag set or reported, and what is set is what was said last.
        #[test]
        fn any_environment_reads_and_accounts_for_every_name(text in "\\PC{0,64}") {
            let env = parse_env(&text);
            let words = text.split(',').filter(|word| !word.trim().is_empty()).count();
            prop_assert_eq!(env.set.len() + env.unknown.len(), words);
            let flags = resolve(Build::Development, &Stored::default(), &env);
            for flag in Flag::ALL {
                prop_assert_eq!(flags.on(flag), env.get(flag).unwrap_or(flag.ships()));
            }
        }

        #[test]
        fn a_list_of_flags_reads_back_as_written(said in proptest::collection::vec(any::<bool>(), 0..8)) {
            let text: Vec<String> = said
                .iter()
                .map(|on| format!("{}{}", if *on { "" } else { "-" }, Flag::Search.id()))
                .collect();
            let env = parse_env(&text.join(","));
            prop_assert!(env.unknown.is_empty());
            prop_assert_eq!(env.set.len(), said.len());
            prop_assert_eq!(env.get(Flag::Search), said.last().copied());
        }
    }
}
