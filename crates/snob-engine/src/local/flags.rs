//! The development flags of this computer (docs/engine.md, "Flags"): which
//! kind of build this is ([`BUILD`], decided here alone), `flags.json` in
//! the configuration directory, written whole under a lock as
//! `telemetry.json` is, and `SNOB_FLAGS`. **A released build reads none of
//! it** and refuses every change.

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use snob_core::flags::{Build, Flag, Flags, Stored};
use snob_core::outcome::Outcome;

use crate::foundations::exit::ExitError;
use crate::store::paths::AppPaths;

/// This build: a release packages neither `debug_assertions` nor the
/// `testing` seam, and is the one whose flags are fixed.
pub const BUILD: Build = if cfg!(any(debug_assertions, feature = "testing")) {
    Build::Development
} else {
    Build::Released
};

/// The variable a development build takes its flags from first.
const ENV: &str = "SNOB_FLAGS";

/// The file, in the configuration directory.
const FILE: &str = "flags.json";

pub fn file(paths: &AppPaths) -> PathBuf {
    paths.config_dir().join(FILE)
}

/// Every flag of this build, from the file and the environment where they
/// count. A file that does not read counts as none, said in the log.
pub fn read(paths: &AppPaths) -> Flags {
    if BUILD == Build::Released {
        return Flags::shipped(BUILD);
    }
    let file = stored(paths).unwrap_or_else(|e| {
        tracing::warn!(error = %format!("{e:#}"), "the flags' file does not read; the build's values hold");
        Stored::default()
    });
    let env = snob_core::flags::parse_env(&std::env::var(ENV).unwrap_or_default());
    if !env.unknown.is_empty() {
        tracing::warn!(names = ?env.unknown, "{ENV} names flags this build does not know; they are ignored");
    }
    snob_core::flags::resolve(BUILD, &file, &env)
}

/// What the file holds; nothing changed when there is none.
fn stored(paths: &AppPaths) -> Result<Stored> {
    let path = file(paths);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} does not read as snob's flags", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Stored::default()),
        Err(e) => Err(e).with_context(|| format!("could not read {}", path.display())),
    }
}

/// Turns `flags` on or off, or back to what the build ships when `to` is
/// `None` (every flag this build knows, when `flags` is empty), and keeps
/// it. **Refused in a released build** before anything is read or written.
pub fn change(paths: &AppPaths, flags: &[Flag], to: Option<bool>) -> Result<()> {
    if BUILD == Build::Released {
        return Err(fixed().into());
    }
    // A file that does not read is replaced: the person said what they want.
    let mut kept = stored(paths).unwrap_or_default();
    let every = Flag::ALL;
    let named = if flags.is_empty() && to.is_none() {
        &every[..]
    } else {
        flags
    };
    for flag in named {
        match to {
            Some(on) => kept.turn(*flag, on),
            None => kept.reset(*flag),
        }
    }
    keep(paths, &kept)
}

/// Why a change is refused here.
pub fn fixed() -> ExitError {
    ExitError::new(
        Outcome::Error,
        "this build's flags are fixed: a released snob is what it ships, and nothing was changed",
    )
    .with_reason("flags_fixed")
}

/// Keeps `stored`, whole, readable by this user alone.
fn keep(paths: &AppPaths, stored: &Stored) -> Result<()> {
    crate::store::fs_security::create_private_dir(paths.config_dir())?;
    let path = file(paths);
    let text = serde_json::to_string_pretty(stored)?;
    crate::store::fs_security::replace_private_alone(
        &path,
        &path.with_extension("json.new"),
        text.as_bytes(),
    )
    .map_err(|(path, source)| anyhow::anyhow!("could not write {}: {source}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test build is a development build.
    #[test]
    fn a_test_build_changes_its_flags() {
        assert_eq!(BUILD, Build::Development);
    }

    #[test]
    fn a_change_is_kept_and_a_reset_removes_it_but_what_this_build_does_not_know() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        assert_eq!(stored(&paths).unwrap(), Stored::default());
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(file(&paths), r#"{"schema": 1, "set": {"newer": true}}"#).unwrap();

        change(&paths, &[Flag::Search], Some(true)).unwrap();
        let kept = stored(&paths).unwrap();
        assert_eq!(kept.get(Flag::Search), Some(true));
        assert_eq!(kept.set.get("newer"), Some(&true));

        change(&paths, &[], None).unwrap();
        let kept = stored(&paths).unwrap();
        assert_eq!(kept.get(Flag::Search), None);
        assert_eq!(
            kept.set.get("newer"),
            Some(&true),
            "a newer snob's flag stays"
        );
    }

    #[test]
    fn a_file_that_does_not_read_is_the_build_s_values_and_the_next_change_rewrites_it() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(file(&paths), "{ not json").unwrap();
        assert!(stored(&paths).is_err());
        let file_says = snob_core::flags::resolve(BUILD, &Stored::default(), &Default::default());
        if std::env::var_os(ENV).is_none() {
            assert_eq!(read(&paths), file_says);
        }
        change(&paths, &[Flag::Search], Some(false)).unwrap();
        assert_eq!(stored(&paths).unwrap().get(Flag::Search), Some(false));
    }

    #[test]
    fn a_change_refused_says_its_reason() {
        let error = anyhow::Error::from(fixed());
        assert_eq!(
            crate::foundations::exit::exit_code_for(&error),
            Outcome::Error
        );
        assert!(format!("{error}").contains("fixed"), "{error}");
    }
}
