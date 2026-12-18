//! ffmpeg, which joins a video's best tracks into one file, and plays a reel
//! for the app (`play`).

pub mod play;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use snob_core::telemetry::{Event, EventKind, FfmpegEvent};
use snob_ig::error::IgError;
use snob_ig::pace::CancelToken;

/// The variable that names the ffmpeg to use, past the `PATH`.
pub const ENV: &str = "SNOB_FFMPEG";

/// The longest a join may take. A stream copy of the largest best track of
/// the capture of 2026-11-13 (210.6 MB) is seconds of disk; five minutes is
/// a disk that is not working, and the join is then given up.
pub const WITHIN: Duration = Duration::from_secs(5 * 60);

/// How much of what ffmpeg says on failure is kept for the sentence.
const STDERR_KEPT: usize = 4 * 1024;

/// How often a running join is looked at, for its end, a Ctrl+C or its time.
const POLL: Duration = Duration::from_millis(100);

/// The program's name on this system.
const NAME: &str = if cfg!(windows) {
    "ffmpeg.exe"
} else {
    "ffmpeg"
};

/// An ffmpeg found on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ffmpeg {
    path: PathBuf,
}

impl Ffmpeg {
    /// The ffmpeg to use: `named` (`--ffmpeg`), else [`ENV`], else the one
    /// beside the running binary (the desktop edition's), else the first on
    /// the `PATH`, or the program that one only starts ([`past_a_shim`]).
    pub fn find(named: Option<&Path>) -> Option<Self> {
        let found = Self::look_for(named);
        told(found.as_ref());
        found
    }

    fn look_for(named: Option<&Path>) -> Option<Self> {
        let given = named
            .map(Path::to_path_buf)
            .or_else(|| std::env::var_os(ENV).map(PathBuf::from));
        if let Some(path) = given {
            return (path.is_absolute() && path.is_file()).then_some(Self { path });
        }
        if let Some(path) = std::env::current_exe().ok().and_then(|exe| beside(&exe)) {
            return Some(Self { path });
        }
        on_path(&std::env::var_os("PATH")?).map(|path| Self {
            path: past_a_shim(path),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `video` and `audio` copied into one MP4 at `out`, untouched.
    pub async fn join(
        &self,
        video: &Path,
        audio: &Path,
        out: &Path,
        cancel: &CancelToken,
    ) -> Result<()> {
        let paths = [video, audio, out]
            .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()));
        let mut command = Command::new(&self.path);
        command
            .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(&paths[0])
            .arg("-i")
            .arg(&paths[1])
            // The first video of the first input and the first sound of the
            // second, copied; `+faststart` puts the index first so a player
            // starts before the end is read; `-f mp4` because the file it
            // writes ends in `.part`.
            .args([
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-c",
                "copy",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
            ])
            .arg(&paths[2])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let cancel = cancel.clone();
        tokio::task::spawn_blocking(move || run(command, &cancel, WITHIN))
            .await
            .map_err(|e| anyhow!("ffmpeg could not be waited for: {e}"))?
    }
}

/// How long the version of the ffmpeg found is waited for, once a process:
/// `-version` answers at once, and one that does not is recorded without.
const VERSION_WITHIN: Duration = Duration::from_secs(1);

/// Records, once a process, the ffmpeg `found` with its version, or that
/// none was: never its path.
fn told(found: Option<&Ffmpeg>) {
    if !crate::telemetry::first(EventKind::Ffmpeg) {
        return;
    }
    let (what, version) = match found {
        Some(ffmpeg) => (FfmpegEvent::Found, version_of(&ffmpeg.path)),
        None => (FfmpegEvent::Missing, None),
    };
    crate::telemetry::record(Event::Ffmpeg {
        what,
        major: version.map(|(major, _)| major),
        minor: version.map(|(_, minor)| minor),
    });
}

/// Records that an ffmpeg of snob's failed.
pub(crate) fn failed() {
    crate::telemetry::record(Event::Ffmpeg {
        what: FfmpegEvent::Failed,
        major: None,
        minor: None,
    });
}

/// The major and minor version `ffmpeg -version` at `path` says, within
/// [`VERSION_WITHIN`].
fn version_of(path: &Path) -> Option<(u16, u16)> {
    let mut command = Command::new(path);
    command
        .args(["-hide_banner", "-version"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    crate::platform::system::child::without_a_window(&mut command);
    let (said, heard) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("ffmpeg-version".into())
        .spawn(move || {
            let output = {
                let _starting = crate::platform::system::pipe::one_start_at_a_time();
                command.spawn()
            }
            .and_then(std::process::Child::wait_with_output);
            if let Ok(output) = output {
                let _ = said.send(String::from_utf8_lossy(&output.stdout).into_owned());
            }
        })
        .ok()?;
    version_in(&heard.recv_timeout(VERSION_WITHIN).ok()?)
}

/// The version the first line of `-version` names: `ffmpeg version 7.1.1`,
/// `n7.0`; none for a build of the day (`N-112345-g...`).
fn version_in(said: &str) -> Option<(u16, u16)> {
    let rest = said.lines().next()?.strip_prefix("ffmpeg version ")?;
    let rest = rest.strip_prefix('n').unwrap_or(rest);
    let mut numbers = rest
        .split(|c: char| !c.is_ascii_digit())
        .map(str::parse::<u16>);
    let major = numbers.next()?.ok()?;
    let minor = if rest[major.to_string().len()..].starts_with('.') {
        numbers.next()?.ok()?
    } else {
        0
    };
    Some((major, minor))
}

/// The `ffmpeg` in the directory of `exe`, the running binary.
fn beside(exe: &Path) -> Option<PathBuf> {
    let candidate = exe.parent()?.join(NAME);
    (candidate.is_absolute() && candidate.is_file()).then_some(candidate)
}

/// The first `ffmpeg` in the absolute entries of `path`, a `PATH`.
fn on_path(path: &std::ffi::OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(NAME))
        .find(|candidate| candidate.is_file())
}

/// The program a Scoop shim starts in the place of `found`, or `found`.
/// Scoop puts on the `PATH` a launcher with a `.shim` beside it naming the
/// program, so an ffmpeg started through it is two processes, and stopping
/// the launcher leaves the program a moment more, its files still open: a
/// reel's scratch files could not be removed then (2026-12-18). Only a
/// `.shim` that names an absolute `ffmpeg` on this machine and adds no
/// arguments is followed.
fn past_a_shim(found: PathBuf) -> PathBuf {
    let Ok(shim) = std::fs::read_to_string(found.with_extension("shim")) else {
        return found;
    };
    let said = |wanted: &str| {
        shim.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == wanted).then(|| value.trim().trim_matches('"').to_string())
        })
    };
    let named = said("path").map(PathBuf::from).filter(|program| {
        let is_ffmpeg = program
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(NAME));
        is_ffmpeg && program.is_absolute() && program.is_file()
    });
    match named {
        Some(program) if said("args").is_none() => program,
        _ => found,
    }
}

/// Runs `command` to its end, stopping it on `cancel` or past `within`.
fn run(mut command: Command, cancel: &CancelToken, within: Duration) -> Result<()> {
    crate::platform::system::child::without_a_window(&mut command);
    // One start at a time with the browsers' (`pipe`): a command that runs
    // its own browser may be starting it, and ffmpeg must inherit no end of
    // its pipe.
    let spawned = {
        let _starting = crate::platform::system::pipe::one_start_at_a_time();
        command.spawn()
    };
    let mut child = spawned.map_err(|e| anyhow!("ffmpeg would not start: {e}"))?;
    // Read on a thread of its own, so a child that says a lot never stops on
    // a full pipe; what is past the first few kilobytes is read and dropped.
    let said = child.stderr.take().map(|stderr| {
        std::thread::spawn(move || {
            let mut kept = Vec::new();
            let mut stderr = stderr;
            let _ = (&mut stderr)
                .take(STDERR_KEPT as u64)
                .read_to_end(&mut kept);
            let _ = std::io::copy(&mut stderr, &mut std::io::sink());
            kept
        })
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if cancel.is_canceled() => break Err(IgError::Canceled.into()),
            Ok(None) if started.elapsed() > within => {
                break Err(anyhow!(
                    "ffmpeg took longer than {} minutes",
                    within.as_secs() / 60
                ));
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(e) => break Err(anyhow!("ffmpeg could not be waited for: {e}")),
        }
    };
    if status.is_err() {
        // By its own handle, never a pid read from anywhere.
        let _ = child.kill();
        let _ = child.wait();
    }
    let said = said
        .and_then(|reader| reader.join().ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
        .unwrap_or_default();
    let status = status.inspect_err(|e| {
        if !matches!(e.downcast_ref::<IgError>(), Some(IgError::Canceled)) {
            failed();
        }
    })?;
    if status.success() {
        return Ok(());
    }
    failed();
    let why = snob_core::model::printable(said.lines().last().unwrap_or("no reason given"));
    Err(anyhow!(
        "ffmpeg could not join the tracks ({status}): {why}"
    ))
}

/// How to install ffmpeg here, for the one line that says it.
pub fn how_to_install() -> &'static str {
    if cfg!(windows) {
        "winget install Gyan.FFmpeg, or scoop install ffmpeg"
    } else if cfg!(target_os = "macos") {
        "brew install ffmpeg"
    } else {
        "your system's package manager (apt install ffmpeg, dnf install ffmpeg, pacman -S ffmpeg)"
    }
}

/// One shell command that installs ffmpeg on this platform, with no
/// surrounding English prose so localized UI sentences can interpolate it.
pub fn install_command() -> &'static str {
    if cfg!(windows) {
        "winget install Gyan.FFmpeg"
    } else if cfg!(target_os = "macos") {
        "brew install ffmpeg"
    } else {
        "apt install ffmpeg"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_read_off_the_first_line_and_a_build_of_the_day_has_none() {
        assert_eq!(
            version_in("ffmpeg version 7.1.1-1ubuntu1 Copyright (c) 2000-2025\nbuilt with gcc"),
            Some((7, 1))
        );
        assert_eq!(version_in("ffmpeg version n6.0 Copyright"), Some((6, 0)));
        assert_eq!(version_in("ffmpeg version 8 Copyright"), Some((8, 0)));
        assert_eq!(version_in("ffmpeg version N-112345-gabcdef"), None);
        assert_eq!(version_in("not ffmpeg at all"), None);
        assert_eq!(version_in(""), None);
    }

    #[test]
    fn ffmpeg_is_found_on_an_absolute_path_entry_only() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join(NAME);
        std::fs::write(&program, b"").unwrap();
        let path = std::env::join_paths([dir.path()]).unwrap();
        assert_eq!(on_path(&path), Some(program.clone()));
        // A relative entry is not searched, whatever it holds.
        let relative = std::env::join_paths([Path::new("relative-dir")]).unwrap();
        assert_eq!(on_path(&relative), None);
        let empty = tempfile::tempdir().unwrap();
        let none = std::env::join_paths([empty.path()]).unwrap();
        assert_eq!(on_path(&none), None);
    }

    #[test]
    fn a_shim_is_followed_to_the_ffmpeg_it_names_and_to_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let shims = dir.path().join("shims");
        let bin = dir.path().join("apps").join("ffmpeg").join("current");
        std::fs::create_dir_all(&shims).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let (launcher, program) = (shims.join(NAME), bin.join(NAME));
        std::fs::write(&launcher, b"").unwrap();
        std::fs::write(&program, b"").unwrap();
        let shim = launcher.with_extension("shim");
        assert_eq!(past_a_shim(launcher.clone()), launcher, "no shim beside it");

        let names = |what: &Path| format!("path = \"{}\"\n", what.display());
        std::fs::write(&shim, names(&program)).unwrap();
        assert_eq!(past_a_shim(launcher.clone()), program);

        std::fs::write(&shim, format!("{}args = -y\n", names(&program))).unwrap();
        assert_eq!(past_a_shim(launcher.clone()), launcher, "it adds arguments");
        std::fs::write(&shim, names(&bin.join("gone").join(NAME))).unwrap();
        assert_eq!(past_a_shim(launcher.clone()), launcher, "no such file");
        std::fs::write(&shim, "path = \"ffmpeg\"\n").unwrap();
        assert_eq!(past_a_shim(launcher.clone()), launcher, "not absolute");
        let other = bin.join("other.exe");
        std::fs::write(&other, b"").unwrap();
        std::fs::write(&shim, names(&other)).unwrap();
        assert_eq!(past_a_shim(launcher.clone()), launcher, "another program");
    }

    #[test]
    fn install_command_is_one_command_without_english_prose() {
        let cmd = install_command();
        assert!(!cmd.is_empty());
        assert!(cmd.to_ascii_lowercase().contains("ffmpeg"), "{cmd}");
        assert!(
            !cmd.contains(" or "),
            "must not contain English prose: {cmd}"
        );
        assert!(!cmd.contains(','), "must be one command: {cmd}");
        assert!(
            !cmd.contains('('),
            "must not contain prose parentheticals: {cmd}"
        );
    }

    #[test]
    fn ffmpeg_is_found_beside_the_running_binary() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join(if cfg!(windows) {
            "snob-desktop.exe"
        } else {
            "snob-desktop"
        });
        std::fs::write(&exe, b"").unwrap();
        assert_eq!(beside(&exe), None);
        let program = dir.path().join(NAME);
        std::fs::write(&program, b"").unwrap();
        assert_eq!(beside(&exe), Some(program));
    }

    #[test]
    fn a_named_ffmpeg_wins_and_must_be_an_absolute_file() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join(NAME);
        std::fs::write(&program, b"").unwrap();
        assert_eq!(
            Ffmpeg::find(Some(&program)).map(|f| f.path().to_path_buf()),
            Some(program.clone())
        );
        assert_eq!(Ffmpeg::find(Some(Path::new(NAME))), None);
        assert_eq!(Ffmpeg::find(Some(&dir.path().join("missing"))), None);
    }

    /// A program that fails says why, kept short; one that is canceled
    /// stops at once and says it was canceled.
    #[test]
    fn a_join_that_fails_says_why_and_a_canceled_one_stops() {
        let cancel = CancelToken::default();
        let failing = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "echo no such file 1>&2 & exit 1"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "echo no such file >&2; exit 1"]);
            c
        };
        let mut failing = failing;
        failing
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let failed = run(failing, &cancel, WITHIN).unwrap_err().to_string();
        assert!(failed.contains("no such file"), "{failed}");

        let mut waiting = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "ping -n 30 127.0.0.1 >NUL"]);
            c
        } else {
            // `exec`, so what is killed is the process holding the pipe:
            // a shell that forked `sleep` would leave it open for 30 s.
            let mut c = Command::new("sh");
            c.args(["-c", "exec sleep 30"]);
            c
        };
        waiting
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        cancel.cancel();
        let started = Instant::now();
        let stopped = run(waiting, &cancel, WITHIN).unwrap_err();
        assert!(
            stopped
                .chain()
                .any(|c| matches!(c.downcast_ref::<IgError>(), Some(IgError::Canceled))),
            "{stopped}"
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
