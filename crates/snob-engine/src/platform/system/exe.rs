//! The path to the running binary that a configuration should name, the
//! flags every process the engine starts takes, and what each of those
//! processes is started to do ([`Work`]).
//!
//! **Every process the engine starts takes [`globals`] first**: empty but in
//! a test app, where they are its sandbox, so a `snob` the app starts reads
//! and writes the test's files and keyring, never the person's.
//!
//! **Every line one is started with is a [`Work`]'s** ([`Work::argv`]), and a
//! test of the command line's holds each to a command `snob` takes.

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::sync::{OnceLock, RwLock};

/// The hidden command of the owner of the browsers.
pub const OWNER: &str = "__browser-owner";

/// The hidden command a job is started, and its supervisor run, as.
pub const JOB: &str = "__job";

/// The hidden command of the updater's background processes.
pub const UPDATE: &str = "__update";

/// What a process the engine starts is started to do: **its command line
/// after the globals it is handed** ([`Work::argv`]), one builder for every
/// one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work<'a> {
    /// The owner of the browsers: `__browser-owner`.
    BrowserOwner,
    /// A walk started as a job, by a front that runs none of its own (the
    /// app's scan): `--account <pk> --stop-when-stdin-closes __job start
    /// --started-by <by> -- <command>`.
    JobStart {
        account: snob_core::Pk,
        started_by: &'a str,
        command: &'a [String],
    },
    /// A job's supervisor: `__job run <id>`.
    JobRun { id: &'a str },
    /// A job's walk, by its supervisor: `--spend-alone
    /// --stop-when-stdin-closes --progress-json`, the job's `--max-wait` once
    /// when it has one, in whole seconds, and the command as checked.
    Walk {
        max_wait: Option<std::time::Duration>,
        command: &'a [String],
    },
    /// An automation's run now: `watch once --automation <id>`.
    AutomationRun { id: &'a str },
    /// What is due of every schedule, as a timer asks it: `watch once
    /// --when-due`.
    WhenDue,
    /// The updater's daily check: `__update fetch`.
    UpdateFetch,
    /// A package manager's upgrade, for the binary it is for: `__update apply
    /// --for <exe>`.
    UpdateApply { exe: &'a Path },
}

impl Work<'_> {
    /// `globals`, then what this work is.
    pub fn argv(&self, globals: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
        let mut args: Vec<OsString> = globals.into_iter().collect();
        let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        match *self {
            Self::BrowserOwner => args.push(OWNER.into()),
            Self::JobStart {
                account,
                started_by,
                command,
            } => {
                args.extend(["--account".into(), account.to_string().into()]);
                args.extend(words(&["--stop-when-stdin-closes", JOB, "start"]));
                args.extend(["--started-by".into(), started_by.into(), "--".into()]);
                args.extend(command.iter().map(OsString::from));
            }
            Self::JobRun { id } => args.extend(words(&[JOB, "run", id])),
            Self::Walk { max_wait, command } => {
                args.extend(words(&[
                    "--spend-alone",
                    "--stop-when-stdin-closes",
                    "--progress-json",
                ]));
                if let Some(wait) = max_wait {
                    args.push("--max-wait".into());
                    args.push(format!("{}s", wait.as_secs()).into());
                }
                args.extend(command.iter().map(OsString::from));
            }
            Self::AutomationRun { id } => {
                args.extend(words(&["watch", "once", "--automation", id]));
            }
            Self::WhenDue => args.extend(words(&["watch", "once", "--when-due"])),
            Self::UpdateFetch => args.extend(words(&[UPDATE, "fetch"])),
            Self::UpdateApply { exe } => {
                args.extend(words(&[UPDATE, "apply", "--for"]));
                args.push(exe.into());
            }
        }
        args
    }
}

/// The binary the engine starts: unset, named, or none at all.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
enum Program {
    /// Nobody said: the running binary.
    #[default]
    Unset,
    Named(PathBuf),
    /// The host has none: nothing is started.
    Nothing,
}

impl Program {
    /// What it becomes when a front names `program`: that, unless something
    /// was said first.
    fn named(&mut self, program: PathBuf) {
        if *self == Self::Unset {
            *self = Self::Named(program);
        }
    }

    /// What it becomes when the host has no binary: nothing, unless
    /// something was said first.
    fn nothing(&mut self) {
        if *self == Self::Unset {
            *self = Self::Nothing;
        }
    }

    /// What it becomes when the host that had no binary finds `program`:
    /// that, and a binary named before stays the one named.
    fn found(&mut self, program: PathBuf) {
        if !matches!(self, Self::Named(_)) {
            *self = Self::Named(program);
        }
    }
}

/// Set by [`start_as`], or to nothing by [`start_nothing`]: once, but for a
/// binary found after nothing was to be started ([`found_later`]).
static PROGRAM: RwLock<Program> = RwLock::new(Program::Unset);

fn the_program() -> Program {
    PROGRAM.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Set by [`start_with`].
static GLOBALS: OnceLock<Vec<OsString>> = OnceLock::new();

/// The flags every process the engine starts takes ahead of its command
/// (the owner of the browsers, an automation's run, a scan's job). Set
/// once, before any is started; the command line never sets them, as it
/// passes its own.
pub fn start_with(globals: Vec<OsString>) {
    let _ = GLOBALS.set(globals);
}

/// What [`start_with`] set; empty unless it was.
pub fn globals() -> Vec<OsString> {
    GLOBALS.get().cloned().unwrap_or_default()
}

/// In a test build, logs `program` and `args` as a process this one starts,
/// so a test can hold every one of them to its sandbox. Globals carry no
/// secret, and the value after `--account` is a pk.
pub fn told_of_start(program: &Path, args: &[OsString]) {
    #[cfg(feature = "testing")]
    tracing::info!(
        program = %program.display(),
        args = ?args.iter().map(|arg| arg.to_string_lossy()).collect::<Vec<_>>(),
        "started a process"
    );
    #[cfg(not(feature = "testing"))]
    let _ = (program, args);
}

/// Makes `program` the binary the engine starts for its own processes (the
/// owner of the browsers, a job's supervisor and walk, the updater, a tool
/// call's child) and names in a configuration. Set once, before any is
/// started; unset, it is the running binary.
pub fn start_as(program: PathBuf) {
    PROGRAM
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .named(program);
}

/// Makes `program` the binary the engine starts where it started nothing
/// ([`start_nothing`]): the host found, since it opened the engine, the
/// binary it did not have then (`Engine::look_for_the_helper`).
pub(crate) fn found_later(program: PathBuf) {
    PROGRAM
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .found(program);
}

/// Makes the engine start **no** process of its own, for a host that has no
/// binary with the hidden commands (an engine opened with no helper): every
/// start is refused ([`has_snob`] is false and [`program`] an error naming
/// `no_helper`), never the host itself started in its place. Set once,
/// instead of [`start_as`], by the engine's open alone.
pub(crate) fn start_nothing() {
    PROGRAM.write().unwrap_or_else(|e| e.into_inner()).nothing();
}

/// Whether the engine was opened with no helper, so it starts nothing.
pub fn starts_nothing() -> bool {
    the_program() == Program::Nothing
}

/// What [`program`] says when the engine starts nothing.
pub const NO_HELPER: &str = "this program starts no process of its own (no_helper)";

/// Whether a front named the binary to start ([`start_as`]): an app that is
/// not the command line has none of its hidden commands to run itself.
pub fn was_named() -> bool {
    matches!(the_program(), Program::Named(_))
}

/// Whether a `snob` binary is available to start: named via [`start_as`], or
/// this running binary itself is `snob`; never when it starts nothing
/// ([`starts_nothing`]).
pub fn has_snob() -> bool {
    if starts_nothing() {
        return false;
    }
    was_named()
        || std::env::current_exe().is_ok_and(|running| {
            running
                .file_stem()
                .is_some_and(|stem| stem.eq_ignore_ascii_case("snob"))
        })
}

/// The binary the engine starts for its own processes ([`start_as`]);
/// refused when it starts nothing ([`starts_nothing`]).
pub fn program() -> std::io::Result<PathBuf> {
    match the_program() {
        Program::Named(program) => Ok(program),
        Program::Nothing => Err(std::io::Error::new(std::io::ErrorKind::NotFound, NO_HELPER)),
        Program::Unset => std::env::current_exe(),
    }
}

/// The stable path to this binary, warning with `consequence` when the best
/// there is sits in a directory named after this version.
pub fn to_print(consequence: &str) -> std::io::Result<PathBuf> {
    let current = program()?;
    let path_var = std::env::var_os("PATH");
    let exe = stable_exe(
        &current,
        |path| std::fs::canonicalize(path).ok(),
        path_var.as_deref(),
    );
    if names_a_version(&exe) {
        crate::foundations::host::warn(&format!(
            "{} is in a directory named after this version of snob, so {consequence}",
            exe.display()
        ));
    }
    Ok(exe)
}

/// The path to print for the running binary `current`: one that leads to the
/// same file today and to the upgraded one after an upgrade, when the installer
/// keeps such a path.
///
/// **A candidate is taken only when it leads to the running binary itself**, so
/// a guess about a layout that turns out wrong (another prefix, a link to
/// another version, a shim that is a program and not a link) is never printed:
/// the next rule is tried, and in the end `current` is printed as it is.
pub(crate) fn stable_exe(
    current: &Path,
    lookup: impl Fn(&Path) -> Option<PathBuf>,
    path_var: Option<&OsStr>,
) -> PathBuf {
    let Some(real) = lookup(current) else {
        return current.to_path_buf();
    };
    let Some(file) = real.file_name() else {
        return current.to_path_buf();
    };
    let leads_here = |candidate: &Path| lookup(candidate).is_some_and(|there| there == real);

    let names: Vec<&OsStr> = real
        .components()
        .map(|component| component.as_os_str())
        .collect();
    let mut candidates: Vec<PathBuf> = Vec::new();
    // `<prefix>/Cellar/snob/<version>/bin/snob`, its last five names.
    if let [.., cellar, snob, _version, bin, _file] = names.as_slice()
        && *cellar == "Cellar"
        && *snob == "snob"
        && *bin == "bin"
        && let Some(prefix) = ancestor(&real, 5)
    {
        candidates.push(prefix.join("bin").join(file));
        candidates.push(prefix.join("opt").join("snob").join("bin").join(file));
    }
    // `<root>/apps/snob/<version>/snob.exe`, its last four names.
    if let [.., apps, snob, _version, _file] = names.as_slice()
        && *apps == "apps"
        && *snob == "snob"
        && let Some(app) = ancestor(&real, 2)
    {
        candidates.push(app.join("current").join(file));
    }
    if let Some(found) = candidates
        .into_iter()
        .map(without_verbatim)
        .find(|candidate| leads_here(candidate))
    {
        return found;
    }

    let typed = current.file_name().unwrap_or(file);
    path_var
        .into_iter()
        .flat_map(std::env::split_paths)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(typed))
        .find(|candidate| leads_here(candidate))
        .unwrap_or_else(|| current.to_path_buf())
}

/// `path` with its last `levels` names taken off.
fn ancestor(path: &Path, levels: usize) -> Option<&Path> {
    (0..levels).try_fold(path, |path, _| path.parent())
}

/// A path without the `\\?\` that `canonicalize` puts in front of one on
/// Windows, when what follows is a drive.
fn without_verbatim(path: PathBuf) -> PathBuf {
    let Some(rest) = path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) else {
        return path;
    };
    let bytes = rest.as_bytes();
    if bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':') {
        PathBuf::from(rest)
    } else {
        path
    }
}

/// Whether a directory on the way to `path` is named after a version
/// (`0.7.0`, `0.7.0_1`, `snob-v0.7.0-x86_64-pc-windows-msvc`): three numbers
/// with dots between them, which is how snob's versions are written.
pub(crate) fn names_a_version(path: &Path) -> bool {
    let versioned = |name: &OsStr| {
        name.to_string_lossy()
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .any(|run| {
                let parts: Vec<&str> = run.trim_matches('.').split('.').collect();
                parts.len() >= 3 && parts.iter().all(|part| !part.is_empty())
            })
    };
    path.parent().is_some_and(|dirs| {
        dirs.components().any(|component| match component {
            Component::Normal(name) => versioned(name),
            _ => false,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is said first of the binary to start stands, but for a host that
    /// had none and found it since.
    #[test]
    fn a_binary_found_later_replaces_nothing_and_never_one_named() {
        let (snob, other) = (PathBuf::from("snob"), PathBuf::from("other"));
        let mut program = Program::Unset;
        program.nothing();
        program.named(other.clone());
        assert_eq!(program, Program::Nothing, "naming one is said once");
        program.found(snob.clone());
        assert_eq!(program, Program::Named(snob.clone()));
        program.found(other.clone());
        program.nothing();
        assert_eq!(program, Program::Named(snob.clone()));

        let mut named = Program::Unset;
        named.named(snob.clone());
        named.found(other);
        assert_eq!(named, Program::Named(snob));
    }

    /// An absolute path on the platform the test runs on, written with
    /// forward slashes, which both read as separators.
    fn at(rest: &str) -> PathBuf {
        PathBuf::from(if cfg!(windows) { "C:/" } else { "/" }).join(rest)
    }

    /// A file system of links: each path and where it really leads. A path
    /// not listed leads nowhere.
    fn links(table: &[(PathBuf, PathBuf)]) -> impl Fn(&Path) -> Option<PathBuf> + '_ {
        move |path| {
            table
                .iter()
                .find(|(from, _)| from == path)
                .map(|(_, to)| to.clone())
        }
    }

    fn path_of(dirs: &[PathBuf]) -> std::ffi::OsString {
        std::env::join_paths(dirs).unwrap()
    }

    #[test]
    fn a_homebrew_cellar_path_is_printed_as_the_linked_one() {
        let real = at("opt/homebrew/Cellar/snob/0.7.0/bin/snob");
        let table = [
            (real.clone(), real.clone()),
            (at("opt/homebrew/bin/snob"), real.clone()),
            (at("opt/homebrew/opt/snob/bin/snob"), real.clone()),
        ];
        let printed = stable_exe(&real, links(&table), None);
        assert_eq!(printed, at("opt/homebrew/bin/snob"));
        assert!(names_a_version(&real));
        assert!(!names_a_version(&printed));

        // macOS may report the link it was started by: the same answer.
        let printed = stable_exe(&at("opt/homebrew/bin/snob"), links(&table), None);
        assert_eq!(printed, at("opt/homebrew/bin/snob"));

        // Without the link in bin, the one in opt.
        let printed = stable_exe(&real, links(&table[..1]), None);
        assert_eq!(
            printed, real,
            "nothing links to it, so it is printed as it is"
        );
        let table = [table[0].clone(), table[2].clone()];
        let printed = stable_exe(&real, links(&table), None);
        assert_eq!(printed, at("opt/homebrew/opt/snob/bin/snob"));
    }

    /// While an older version is still running, the links lead to the newer
    /// one, and printing them would describe a binary other than this one.
    #[test]
    fn a_link_to_another_version_is_not_printed() {
        let real = at("home/linuxbrew/.linuxbrew/Cellar/snob/0.7.0/bin/snob");
        let newer = at("home/linuxbrew/.linuxbrew/Cellar/snob/0.8.0/bin/snob");
        let table = [
            (real.clone(), real.clone()),
            (at("home/linuxbrew/.linuxbrew/bin/snob"), newer.clone()),
            (at("home/linuxbrew/.linuxbrew/opt/snob/bin/snob"), newer),
        ];
        assert_eq!(stable_exe(&real, links(&table), None), real);
    }

    #[test]
    fn a_scoop_version_directory_is_printed_as_current() {
        let real = at("Users/someone/scoop/apps/snob/0.7.0/snob.exe");
        let current = at("Users/someone/scoop/apps/snob/current/snob.exe");
        let shims = at("Users/someone/scoop/shims");
        let table = [
            (real.clone(), real.clone()),
            (current.clone(), real.clone()),
            // The shim is a program that starts the binary, not a link to it.
            (shims.join("snob.exe"), shims.join("snob.exe")),
        ];
        let path = path_of(std::slice::from_ref(&shims));
        assert_eq!(stable_exe(&real, links(&table), Some(&path)), current);
        // Started through the shim, the binary reports the junction's path.
        assert_eq!(stable_exe(&current, links(&table), Some(&path)), current);
    }

    #[test]
    fn the_first_snob_on_the_path_that_leads_here_is_printed() {
        let real = at(
            "Users/someone/AppData/Local/Microsoft/WinGet/Packages/dennisgr7.snob_x/\
                       snob-v0.7.0-x86_64-pc-windows-msvc/snob.exe",
        );
        let elsewhere = at("Tools");
        let winget = at("Users/someone/AppData/Local/Microsoft/WinGet/Links");
        let table = [
            (real.clone(), real.clone()),
            // A relative entry, which a client would read from its own
            // directory: skipped even though it leads here today.
            (PathBuf::from("bin").join("snob.exe"), real.clone()),
            (elsewhere.join("snob.exe"), elsewhere.join("snob.exe")),
            (winget.join("snob.exe"), real.clone()),
        ];
        let path = path_of(&[PathBuf::from("bin"), elsewhere, winget.clone()]);
        let printed = stable_exe(&real, links(&table), Some(&path));
        assert_eq!(printed, winget.join("snob.exe"));
        assert!(names_a_version(&real));
        assert!(!names_a_version(&printed));
    }

    #[test]
    fn a_path_nothing_links_to_is_printed_as_it_is() {
        let real = at("dev/snob/target/release/snob");
        let other = at("usr/bin");
        let table = [
            (real.clone(), real.clone()),
            (other.join("snob"), other.join("snob")),
        ];
        let path = path_of(&[other]);
        assert_eq!(stable_exe(&real, links(&table), Some(&path)), real);
        assert!(!names_a_version(&real));
        // And one that leads nowhere at all, which no rule can judge.
        let gone = at("tmp/snob");
        assert_eq!(stable_exe(&gone, links(&table), Some(&path)), gone);
    }

    /// Set once and for the whole process: a second setting changes
    /// nothing, and every command line the engine builds starts with them.
    #[test]
    fn the_globals_set_once_are_what_every_started_process_takes_first() {
        let sandbox: Vec<OsString> = ["--sandbox-root", "/srv/test root"]
            .map(OsString::from)
            .to_vec();
        start_with(sandbox.clone());
        start_with(vec!["--elsewhere".into()]);
        assert_eq!(globals(), sandbox);
        let line = Work::BrowserOwner.argv(globals());
        assert_eq!(line[..2], sandbox[..]);
        assert_eq!(line[2], OWNER);
    }

    #[test]
    fn a_drive_path_loses_the_prefix_canonicalize_gives_it() {
        assert_eq!(
            without_verbatim(PathBuf::from(r"\\?\C:\scoop\apps\snob\current\snob.exe")),
            PathBuf::from(r"C:\scoop\apps\snob\current\snob.exe")
        );
        let share = PathBuf::from(r"\\?\UNC\server\share\snob.exe");
        assert_eq!(without_verbatim(share.clone()), share);
    }
}
