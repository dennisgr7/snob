//! Keeping snob up to date: finding how it was installed ([`how`]), asking
//! GitHub once a day whether a newer release is out ([`github`]), fetching it
//! ahead of time, and applying it when snob next starts with no other snob
//! running ([`running`]), or when the person runs `snob update`.
//!
//! **Nothing here talks to Instagram or reads an account.**
//!
//! **Every command a person or a program runs takes part** ([`at_start`]): it
//! applies a version waiting to be applied when it is alone, says once what was
//! applied or is waiting, and starts the day's check, detached (`detach`), when
//! one is due, so no command waits on GitHub.
//!
//! **Never here**: a developer's build (`how::a_build`), a sandbox, a build
//! whose own version is a pre-release, a machine snob has no release for, `CI`
//! set, or `SNOB_NO_UPDATE_CHECK` set ([`enabled`]).
//!
//! **One integrity check: the release's `SHA256SUMS`**, the same one the
//! install scripts make, over HTTPS to GitHub's hosts only.
//!
//! **An install is updated as the edition it is** ([`edition`]): the app
//! and `ffmpeg` beside `snob` come from the same archive and are replaced
//! with it.

pub mod app;
pub mod apply;
pub mod edition;
pub mod github;
pub mod how;
mod integrate;
pub(crate) mod running;
pub mod state;
pub mod version;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::platform::system::exe::Work;
use crate::store::paths::AppPaths;
use serde_json::{Value, json};
use snob_core::telemetry::{Event, UpdateEvent};

use self::edition::Edition;
use self::how::{Applies, Method};
use self::state::{Auto, Files, State};
use self::version::Version;

/// The repository releases come from.
pub(crate) const REPO: &str = "dennisgr7/snob";

/// The hidden command: `snob __update fetch|apply`.
pub const COMMAND: &str = crate::platform::system::exe::UPDATE;

/// How long after a check the next one is due.
const CHECK_EVERY_SECS: i64 = 24 * 60 * 60;

/// The release target this build is, whose archive the command line updates
/// from; the desktop edition's is `edition::APP_TARGET`.
pub(crate) const TARGET: Option<&str> = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("x86_64-unknown-linux-musl")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("aarch64-unknown-linux-musl")
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("aarch64-apple-darwin")
} else if cfg!(all(windows, target_arch = "x86_64")) {
    Some("x86_64-pc-windows-msvc")
} else if cfg!(all(windows, target_arch = "aarch64")) {
    Some("aarch64-pc-windows-msvc")
} else {
    None
};

/// Whether this process may check for and apply updates at all.
pub fn enabled(sandboxed: bool) -> bool {
    if crate::platform::system::env::flag("SNOB_NO_UPDATE_CHECK")
        || crate::platform::system::env::flag("CI")
    {
        return false;
    }
    if Version::current().is_none() || TARGET.is_none() {
        return false;
    }
    if test_origin().is_some() {
        return true;
    }
    !sandboxed && !how::this_is_a_build()
}

/// Whether `snob update` may run here, which a person asking for it settles
/// for everything [`enabled`] leaves to the automatic update (`CI`,
/// `SNOB_NO_UPDATE_CHECK`) but not for a build snob cannot replace.
pub fn may_update_by_hand(sandboxed: bool) -> anyhow::Result<()> {
    use crate::foundations::exit::ExitError;
    use snob_core::outcome::Outcome;
    let refused = |why: &str| -> anyhow::Result<()> {
        Err(ExitError::new(Outcome::Error, why.to_string()).into())
    };
    if Version::current().is_none() {
        return refused("this snob is a pre-release build, which never updates");
    }
    if TARGET.is_none() {
        return refused("snob has no release for this machine; build it from source instead");
    }
    if test_origin().is_some() {
        return Ok(());
    }
    if sandboxed {
        return refused("a sandbox never updates");
    }
    if how::this_is_a_build() {
        return Err(ExitError::new(
            Outcome::Error,
            "this snob is a build from source, which never replaces itself",
        )
        .with_hint("update it with git pull and cargo build")
        .into());
    }
    Ok(())
}

/// A fake GitHub a sandboxed test points the updater at, and the one way a
/// build in `target` or a sandbox updates.
#[cfg(feature = "testing")]
fn test_origin() -> Option<github::Origin> {
    let base = std::env::var("SNOB_TEST_UPDATE_ORIGIN").ok()?;
    url::Url::parse(&base)
        .ok()
        .map(|base| github::Origin::at(&base))
}

#[cfg(not(feature = "testing"))]
fn test_origin() -> Option<github::Origin> {
    None
}

pub fn origin() -> github::Origin {
    test_origin().unwrap_or_else(github::Origin::github)
}

/// The binary that is running, every link followed: the file a script
/// install replaces.
pub fn this_exe() -> std::io::Result<PathBuf> {
    how::real_exe()
}

/// How a command takes part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A command: applies, tells, checks, and counts as running.
    Command,
    /// Counts as running and nothing more: a job's supervisor, and the app
    /// for as long as it is open.
    Counted,
}

/// What a command holds while it runs: its place in `running.lock`.
pub struct Taking(#[allow(dead_code)] Option<std::fs::File>);

/// What `main` does at the start of every command that takes part (all but
/// `snob mcp`, the owner of the browsers, the plumbing of a job, `snob update`
/// and this module's own processes).
pub fn at_start(paths: &AppPaths, sandboxed: bool, role: Role, globals: &[OsString]) -> Taking {
    if !enabled(sandboxed) {
        return Taking(None);
    }
    let files = Files::of(paths);
    if crate::store::fs_security::create_private_dir(paths.data_dir()).is_err() {
        return Taking(None);
    }
    if role == Role::Counted {
        return Taking(running::count_me(&files.running_lock()));
    }
    if let Ok(exe) = this_exe() {
        apply::sweep_old(&exe);
        apply::sweep_old(&edition::app_beside(&exe));
        apply::sweep_old(&edition::ffmpeg_beside(&exe));
    }
    let state = state::load(&files);
    if state.auto == Auto::Apply
        && state.staged.is_some()
        && let Some(alone) = running::alone(&files.running_lock())
    {
        apply_when_alone(&files, &state, globals);
        drop(alone);
    }
    let taking = Taking(running::count_me(&files.running_lock()));
    tell(&files);
    let state = state::load(&files);
    if state.auto != Auto::Off && due(&state) {
        start_detached(&files, globals, Work::UpdateFetch);
    }
    taking
}

/// Whether the day's check is due.
fn due(state: &State) -> bool {
    state
        .last_check
        .is_none_or(|at| state::now().saturating_sub(at) >= CHECK_EVERY_SECS || at > state::now())
}

/// Starts `snob __update <what...>` detached, its errors appended to the
/// log.
fn start_detached(files: &Files, globals: &[OsString], work: Work<'_>) {
    let applying = matches!(work, Work::UpdateApply { .. });
    let started = (|| -> anyhow::Result<()> {
        std::fs::create_dir_all(files.dir())?;
        let program = applier(files, applying)?;
        let args = work.argv(globals.iter().cloned());
        crate::platform::system::detach::spawn(&program, &args, None, &files.log())?;
        Ok(())
    })();
    if let Err(e) = started {
        tracing::debug!(error = %e, ?work, "the updater could not be started");
    }
}

/// The program `snob __update <what>` runs from: this binary, but for a
/// package manager's upgrade on Windows, which refuses while the
/// `snob.exe` it would replace runs, and so runs from a copy in the data
/// directory.
fn applier(files: &Files, applying: bool) -> anyhow::Result<PathBuf> {
    let exe = crate::platform::system::exe::program()?;
    if !(cfg!(windows) && applying) {
        return Ok(exe);
    }
    let copy = files.dir().join(format!("applier-{}", apply::EXE));
    std::fs::copy(&exe, &copy)?;
    Ok(copy)
}

/// Applies the version waiting, this process being the only snob running.
fn apply_when_alone(files: &Files, state: &State, globals: &[OsString]) {
    let Some(staged) = &state.staged else {
        return;
    };
    let method = how::this_binary();
    match method.applies() {
        Applies::Itself => {
            let Ok(exe) = this_exe() else {
                return;
            };
            match put_in_place(&exe, staged) {
                Ok(()) => {
                    note_applied(files, &staged.version);
                    #[cfg(unix)]
                    {
                        // This process becomes the new one: what it recorded
                        // is written first.
                        crate::telemetry::flush(crate::telemetry::FINISH_WAIT);
                        let failed = apply::run_again(&exe);
                        note_failure(files, &format!("snob could not start again: {failed}"));
                    }
                }
                Err(e) => {
                    let _ = state::change(files, |s| s.staged = None);
                    note_failure(files, &format!("{e:#}"));
                    crate::telemetry::failed(&e);
                }
            }
        }
        // The binary it is for is named, since on Windows the upgrade runs
        // from a copy whose own path says nothing of how snob was installed.
        Applies::Manager => {
            if let Ok(exe) = this_exe() {
                start_detached(files, globals, Work::UpdateApply { exe: &exe });
            }
        }
        Applies::ByHand | Applies::Never => {}
    }
}

/// Checks the staged binaries are the ones downloaded and builds the ordered
/// swap list for `exe`: for the desktop edition, `ffmpeg` first (when the
/// archive held one), the app next, and `snob` last.
fn swaps_for(exe: &Path, staged: &state::Staged) -> anyhow::Result<Vec<apply::Swap>> {
    let (Some(file), Some(sha256)) = (&staged.file, &staged.sha256) else {
        anyhow::bail!("the downloaded version has no file to apply");
    };
    let unchanged = |file: &Path, sha256: &str| -> anyhow::Result<()> {
        anyhow::ensure!(
            github::sha256_of(file)? == sha256,
            "the downloaded binary changed since it was checked; it is downloaded again"
        );
        Ok(())
    };
    unchanged(file, sha256)?;
    let mut swaps = Vec::new();
    match (Edition::of(exe), &staged.app) {
        (Edition::Desktop, Some(app)) => {
            unchanged(&app.file, &app.sha256)?;
            if let Some(ffmpeg) = &staged.ffmpeg {
                unchanged(&ffmpeg.file, &ffmpeg.sha256)?;
                swaps.push(apply::Swap {
                    exe: edition::ffmpeg_beside(exe),
                    new: ffmpeg.file.clone(),
                });
            }
            swaps.push(apply::Swap {
                exe: edition::app_beside(exe),
                new: app.file.clone(),
            });
        }
        (Edition::Desktop, None) => anyhow::bail!(
            "the downloaded version is the command line alone, and the app is now beside \
             it; it is downloaded again"
        ),
        // An app taken away since: the command line is updated alone.
        (Edition::Cli, _) => {}
    }
    // The command line last: a swap cut short before it leaves it the older
    // version, which the next check sees and puts right.
    swaps.push(apply::Swap {
        exe: exe.to_path_buf(),
        new: file.clone(),
    });
    Ok(swaps)
}

/// Checks the staged binaries are the ones downloaded, and puts them at
/// `exe` (with `ffmpeg` and the app beside it when the install is the
/// desktop edition's), then what tells the system about them
/// ([`integrate`]).
pub fn put_in_place(exe: &Path, staged: &state::Staged) -> anyhow::Result<()> {
    let swaps = swaps_for(exe, staged)?;
    apply::replace_all(&swaps)?;
    integrate::refresh(exe, staged);
    Ok(())
}

pub fn note_applied(files: &Files, to: &str) {
    stepped(UpdateEvent::Applied);
    let from = env!("CARGO_PKG_VERSION").to_string();
    let to = to.to_string();
    let _ = state::change(files, |s| {
        s.staged = None;
        s.asked = None;
        s.error = None;
        s.applied = Some(state::Applied {
            from,
            to,
            at: state::now(),
            told: false,
        });
    });
    let _ = std::fs::remove_dir_all(files.staged_dir());
}

pub fn note_failure(files: &Files, message: &str) {
    stepped(UpdateEvent::Failed);
    let message = message.to_string();
    let _ = state::change(files, |s| {
        s.error = Some(state::Failure {
            at: state::now(),
            message,
        });
    });
}

/// Records what came of a step of the updater: never a version or a message.
fn stepped(what: UpdateEvent) {
    crate::telemetry::record(Event::Update { what });
}

/// Says, once each and on a terminal only, what was applied and what is
/// waiting. Standard error, never standard output, which carries data.
fn tell(files: &Files) {
    use std::io::IsTerminal;
    if !std::io::stderr().is_terminal() {
        return;
    }
    let state = state::load(files);
    let current = Version::current();
    let mut said = Vec::new();
    let mut applied_told = false;
    if let Some(applied) = &state.applied
        && !applied.told
        && Version::parse(&applied.to) == current
    {
        said.push(format!(
            "snob was updated from {} to {}.",
            applied.from, applied.to
        ));
        applied_told = true;
    }
    let waiting = state
        .latest
        .as_deref()
        .and_then(Version::parse)
        .filter(|latest| Some(*latest) > current);
    let mut told = None;
    if let Some(latest) = waiting
        && state.told.as_deref() != Some(&latest.to_string())
    {
        let method = how::this_binary();
        let staged = state
            .staged
            .as_ref()
            .is_some_and(|s| s.version == latest.to_string());
        let line = match (method.applies(), staged, state.auto) {
            (Applies::Itself | Applies::Manager, true, Auto::Apply) => Some(format!(
                "snob {latest} is downloaded, and is applied the next time snob starts \
                 with no other snob running (or after a restart); \"snob update\" \
                 applies it now."
            )),
            (Applies::Itself | Applies::Manager, true, _) => Some(format!(
                "snob {latest} is downloaded; \"snob update\" applies it."
            )),
            (Applies::Never, ..) => None,
            _ => method
                .by_hand(state.staged.as_ref().and_then(|s| s.file.as_deref()))
                .map(|command| format!("snob {latest} is out. Update with: {command}")),
        };
        if let Some(line) = line {
            said.push(line);
            told = Some(latest.to_string());
        }
    }
    if said.is_empty() {
        return;
    }
    for line in &said {
        crate::foundations::host::info(line);
    }
    let _ = state::change(files, |s| {
        if applied_told && let Some(applied) = &mut s.applied {
            applied.told = true;
        }
        if told.is_some() {
            s.told = told;
        }
    });
}

/// `snob __update fetch`: the day's check, and the download when a newer
/// version is out and the setting allows it.
pub async fn fetch(paths: &AppPaths) -> anyhow::Result<()> {
    let files = Files::of(paths);
    std::fs::create_dir_all(files.dir())?;
    let Some(_alone) = crate::store::fs_security::try_lock_file(&files.fetch_lock())? else {
        return Ok(());
    };
    let state = state::load(&files);
    if state.auto == Auto::Off {
        return Ok(());
    }
    let checked = check(&files, &origin()).await;
    match checked {
        Ok(Some(latest)) if state.auto != Auto::Notify => {
            if let Err(e) = stage(&files, &origin(), latest, &how::this_binary()).await {
                note_failure(&files, &format!("{e:#}"));
                crate::telemetry::failed(&e);
            }
        }
        Ok(_) => {}
        Err(e) => note_failure(&files, &format!("{e:#}")),
    }
    Ok(())
}

/// Asks GitHub, writes down what it said, and returns the newest version
/// when it is newer than this one.
pub async fn check(files: &Files, origin: &github::Origin) -> anyhow::Result<Option<Version>> {
    let (etag, latest) = state::change(files, |s| {
        s.last_check = Some(state::now());
        (s.etag.clone(), s.latest.clone())
    })?
    .0;
    let named = match github::latest(origin, etag.as_deref()).await? {
        github::Latest::Unchanged => latest.as_deref().and_then(Version::parse),
        github::Latest::Release { version, etag } => {
            state::change(files, |s| {
                // Never moved back: an older release named later is no
                // version to move to.
                let seen = s.latest.as_deref().and_then(Version::parse);
                if seen.is_none_or(|seen| version > seen) {
                    s.latest = Some(version.to_string());
                }
                s.etag = etag;
                s.error = None;
            })?;
            let seen = state::load(files).latest;
            seen.as_deref().and_then(Version::parse)
        }
    };
    let newer = named.filter(|named| Some(*named) > Version::current());
    stepped(if newer.is_some() {
        UpdateEvent::Checked
    } else {
        UpdateEvent::UpToDate
    });
    Ok(newer)
}

/// Fetches `version` ahead of applying it, as `method` allows, and writes it
/// down as staged.
pub async fn stage(
    files: &Files,
    origin: &github::Origin,
    version: Version,
    method: &Method,
) -> anyhow::Result<()> {
    stage_telling(files, origin, version, method, &|_| {}).await
}

/// [`stage`], telling `told` how far the download has come, where there is
/// one: a package manager's own fetch says nothing.
pub async fn stage_telling(
    files: &Files,
    origin: &github::Origin,
    version: Version,
    method: &Method,
    told: github::Told<'_>,
) -> anyhow::Result<()> {
    stage_for(files, origin, version, method, &this_exe()?, told).await
}

/// [`stage_telling`] for the install whose `snob` is at `exe`.
pub(crate) async fn stage_for(
    files: &Files,
    origin: &github::Origin,
    version: Version,
    method: &Method,
    exe: &Path,
    told: github::Told<'_>,
) -> anyhow::Result<()> {
    let state = state::load(files);
    if state
        .staged
        .as_ref()
        .is_some_and(|s| s.version == version.to_string())
    {
        return Ok(());
    }
    let target = TARGET.ok_or_else(|| anyhow::anyhow!("snob has no release for this machine"))?;
    // Earlier downloads go: only one version is ever staged.
    let dir = files.staged_dir();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let mut app = None;
    let mut ffmpeg = None;
    let mut share = None;
    let (file, sha256) = match method.applies() {
        Applies::Itself => {
            let installed = Edition::of(exe);
            let (top, name) = installed.archive(version)?;
            let sums = github::sums(origin, version).await?;
            let expected = github::listed(&sums, &name)
                .ok_or_else(|| anyhow::anyhow!("{name} is not listed in SHA256SUMS"))?;
            let archive = dir.join(&name);
            github::download(origin, version, &name, &expected, &archive, told).await?;
            let held = apply::unpack(&archive, &dir.join("x"), &top)?;
            let (staged, sha256, staged_app, staged_ffmpeg) =
                stage_unpacked(&held, &dir, installed)?;
            app = staged_app;
            ffmpeg = staged_ffmpeg;
            share = integrate::stage_share(&held, &dir, installed)?;
            let _ = std::fs::remove_dir_all(dir.join("x"));
            let _ = std::fs::remove_file(&archive);
            (Some(staged), Some(sha256))
        }
        Applies::ByHand if *method == Method::Deb => {
            let name = format!("snob-v{version}-{target}.deb");
            let sums = github::sums(origin, version).await?;
            let expected = github::listed(&sums, &name)
                .ok_or_else(|| anyhow::anyhow!("{name} is not listed in SHA256SUMS"))?;
            let deb = dir.join(&name);
            github::download(origin, version, &name, &expected, &deb, told).await?;
            (Some(deb), Some(expected))
        }
        Applies::Manager => {
            let steps = method.prefetch();
            let log = files.log();
            tokio::task::spawn_blocking(move || {
                apply::run_steps(&steps, &apply::Output::Log(&log))
            })
            .await??;
            (None, None)
        }
        Applies::ByHand | Applies::Never => return Ok(()),
    };
    state::change(files, |s| {
        s.staged = Some(state::Staged {
            version: version.to_string(),
            file,
            sha256,
            app,
            ffmpeg,
            share,
            at: state::now(),
        });
        s.error = None;
    })?;
    stepped(UpdateEvent::Staged);
    Ok(())
}

/// Moves the release binaries out of the unpacked directory `held` into `dir`
/// under their staged `.new` names, recording each SHA-256.
fn stage_unpacked(
    held: &Path,
    dir: &Path,
    installed: Edition,
) -> anyhow::Result<(
    PathBuf,
    String,
    Option<state::StagedApp>,
    Option<state::StagedApp>,
)> {
    let keep = |name: &str| -> anyhow::Result<(PathBuf, String)> {
        let staged = dir.join(format!("{name}.new"));
        std::fs::rename(apply::file_in(held, name)?, &staged)?;
        let sha256 = github::sha256_of(&staged)?;
        Ok((staged, sha256))
    };
    let (staged, sha256) = keep(apply::EXE)?;
    let mut app = None;
    let mut ffmpeg = None;
    if installed == Edition::Desktop {
        let (file, sha256) = keep(edition::APP)?;
        app = Some(state::StagedApp { file, sha256 });
        // A release archive from before ffmpeg was bundled carries none and
        // still updates the app and `snob`; when an entry of that name exists,
        // it must be a regular file.
        match held.join(edition::FFMPEG).symlink_metadata() {
            Ok(_) => {
                let (file, sha256) = keep(edition::FFMPEG)?;
                ffmpeg = Some(state::StagedApp { file, sha256 });
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok((staged, sha256, app, ffmpeg))
}

/// `snob __update apply`: a package manager's upgrade to the staged version,
/// once no snob runs.
pub fn apply_detached(paths: &AppPaths, exe: &Path) -> anyhow::Result<()> {
    let files = Files::of(paths);
    let Some(_once) = crate::store::fs_security::try_lock_file(&files.dir().join("apply.lock"))?
    else {
        return Ok(());
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30 * 60);
    let alone = loop {
        if let Some(alone) = running::alone(&files.running_lock()) {
            break alone;
        }
        if std::time::Instant::now() >= deadline {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    };
    let state = state::load(&files);
    let Some(staged) = state.staged else {
        return Ok(());
    };
    let real = std::fs::canonicalize(exe)?;
    let method = how::detect(&real, &how::System);
    let steps = method.apply(&staged.version);
    let applied = apply::run_steps(&steps, &apply::Output::Log(&files.log()))
        .map(|()| method.missing(&real, &staged.version));
    drop(alone);
    match applied {
        Ok(None) => note_applied(&files, &staged.version),
        // Dropped, not kept: the next day's check stages it again, once the
        // manager's `update` can bring it.
        Ok(Some(missing)) => {
            let _ = state::change(&files, |s| s.staged = None);
            note_failure(&files, &missing);
        }
        Err(e) => {
            let _ = state::change(&files, |s| s.staged = None);
            note_failure(&files, &format!("{e:#} (see {})", files.log().display()));
            crate::telemetry::failed(&e);
        }
    }
    Ok(())
}

/// The state, for `snob status --json`, `snob update --status --json` and
/// anything that shows it: stable tokens and numbers, moments in seconds with
/// an ISO twin, as the monitor's reports give them.
pub fn report(paths: &AppPaths, sandboxed: bool) -> Value {
    report_as(paths, sandboxed, Version::current())
}

/// [`report`], `current` being the version installed: this process's, or the
/// one `snob update` has just put in its place.
pub fn report_as(paths: &AppPaths, sandboxed: bool, current: Option<Version>) -> Value {
    let files = Files::of(paths);
    let state = state::load(&files);
    let method = how::this_binary();
    let latest = state.latest.as_deref().and_then(Version::parse);
    let available = latest.filter(|latest| Some(*latest) > current);
    let deb = state.staged.as_ref().and_then(|s| s.file.as_deref());
    let at = |seconds: i64| {
        json!({
            "at": seconds,
            "at_iso": jiff::Timestamp::from_second(seconds)
                .ok()
                .map(|moment| moment.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()),
        })
    };
    let staged = state.staged.as_ref().map(|s| {
        let mut staged = at(s.at);
        staged["version"] = json!(s.version);
        staged
    });
    let applies = match (method.applies(), state.auto) {
        (_, _) if !enabled(sandboxed) => "never",
        (Applies::Itself | Applies::Manager, Auto::Apply) => "next_cold_start",
        (Applies::Itself | Applies::Manager, _) => "update_command",
        (Applies::ByHand, _) => "by_hand",
        (Applies::Never, _) => "never",
    };
    let installed = this_exe().map_or(Edition::Cli, |exe| Edition::of(&exe));
    json!({
        "current": current.map(|v| v.to_string()),
        "method": method.as_str(),
        "edition": installed.as_str(),
        "enabled": enabled(sandboxed),
        "auto": state.auto.as_str(),
        "last_check": state.last_check.map(&at),
        "latest": state.latest,
        "available": available.map(|v| v.to_string()),
        "staged": staged,
        "applies": applies,
        "by_hand": available.and(method.by_hand(deb)),
        "applied": state.applied.as_ref().map(|a| {
            let mut applied = at(a.at);
            applied["from"] = json!(a.from);
            applied["to"] = json!(a.to);
            applied
        }),
        "error": state.error.as_ref().map(|e| {
            let mut error = at(e.at);
            error["message"] = json!(e.message);
            error
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staged_file(dir: &Path, name: &str, body: &str) -> state::StagedApp {
        let file = dir.join(name);
        std::fs::write(&file, body).unwrap();
        let sha256 = github::sha256_of(&file).unwrap();
        state::StagedApp { file, sha256 }
    }

    #[test]
    fn a_desktop_update_orders_ffmpeg_first_the_app_next_and_snob_last() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        let stage = tmp.path().join("stage");
        std::fs::create_dir(&bin).unwrap();
        std::fs::create_dir(&stage).unwrap();

        let exe = bin.join(apply::EXE);
        let app = bin.join(edition::APP);
        let ffmpeg = bin.join(edition::FFMPEG);
        std::fs::write(&exe, "old snob").unwrap();
        std::fs::write(&app, "old app").unwrap();
        std::fs::write(&ffmpeg, "old ffmpeg").unwrap();

        let new_exe = staged_file(&stage, "snob.new", "new snob");
        let new_app = staged_file(&stage, "app.new", "new app");
        let new_ffmpeg = staged_file(&stage, "ffmpeg.new", "new ffmpeg");
        let staged = state::Staged {
            version: "9.9.9".into(),
            file: Some(new_exe.file),
            sha256: Some(new_exe.sha256),
            app: Some(new_app),
            ffmpeg: Some(new_ffmpeg),
            share: None,
            at: 1,
        };

        let targets: Vec<_> = swaps_for(&exe, &staged)
            .unwrap()
            .into_iter()
            .map(|swap| swap.exe)
            .collect();
        assert_eq!(targets, [ffmpeg.clone(), app.clone(), exe.clone()]);

        put_in_place(&exe, &staged).unwrap();
        assert_eq!(std::fs::read_to_string(&ffmpeg).unwrap(), "new ffmpeg");
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "new app");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new snob");
    }

    #[test]
    fn an_older_desktop_install_without_ffmpeg_gains_it_on_update() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        let stage = tmp.path().join("stage");
        std::fs::create_dir(&bin).unwrap();
        std::fs::create_dir(&stage).unwrap();

        let exe = bin.join(apply::EXE);
        let app = bin.join(edition::APP);
        let ffmpeg = bin.join(edition::FFMPEG);
        std::fs::write(&exe, "old snob").unwrap();
        std::fs::write(&app, "old app").unwrap();
        assert!(!ffmpeg.exists());

        let new_exe = staged_file(&stage, "snob.new", "new snob");
        let new_app = staged_file(&stage, "app.new", "new app");
        let new_ffmpeg = staged_file(&stage, "ffmpeg.new", "new ffmpeg");
        let staged = state::Staged {
            version: "9.9.9".into(),
            file: Some(new_exe.file),
            sha256: Some(new_exe.sha256),
            app: Some(new_app),
            ffmpeg: Some(new_ffmpeg),
            share: None,
            at: 1,
        };

        put_in_place(&exe, &staged).unwrap();
        assert_eq!(std::fs::read_to_string(&ffmpeg).unwrap(), "new ffmpeg");
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "new app");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new snob");
    }

    #[test]
    fn a_desktop_archive_without_ffmpeg_still_updates_the_app_and_snob() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        let stage = tmp.path().join("stage");
        std::fs::create_dir(&bin).unwrap();
        std::fs::create_dir(&stage).unwrap();

        let exe = bin.join(apply::EXE);
        let app = bin.join(edition::APP);
        std::fs::write(&exe, "old snob").unwrap();
        std::fs::write(&app, "old app").unwrap();

        let new_exe = staged_file(&stage, "snob.new", "new snob");
        let new_app = staged_file(&stage, "app.new", "new app");
        let staged = state::Staged {
            version: "9.9.9".into(),
            file: Some(new_exe.file),
            sha256: Some(new_exe.sha256),
            app: Some(new_app),
            ffmpeg: None,
            share: None,
            at: 1,
        };

        put_in_place(&exe, &staged).unwrap();
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "new app");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new snob");
        assert!(!bin.join(edition::FFMPEG).exists());
    }

    #[test]
    fn a_tampered_staged_ffmpeg_leaves_every_binary_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        let stage = tmp.path().join("stage");
        std::fs::create_dir(&bin).unwrap();
        std::fs::create_dir(&stage).unwrap();

        let exe = bin.join(apply::EXE);
        let app = bin.join(edition::APP);
        let ffmpeg = bin.join(edition::FFMPEG);
        std::fs::write(&exe, "old snob").unwrap();
        std::fs::write(&app, "old app").unwrap();
        std::fs::write(&ffmpeg, "old ffmpeg").unwrap();

        let new_exe = staged_file(&stage, "snob.new", "new snob");
        let new_app = staged_file(&stage, "app.new", "new app");
        let new_ffmpeg = staged_file(&stage, "ffmpeg.new", "new ffmpeg");
        std::fs::write(&new_ffmpeg.file, "tampered").unwrap();
        let staged = state::Staged {
            version: "9.9.9".into(),
            file: Some(new_exe.file),
            sha256: Some(new_exe.sha256),
            app: Some(new_app),
            ffmpeg: Some(new_ffmpeg),
            share: None,
            at: 1,
        };

        assert!(put_in_place(&exe, &staged).is_err());
        assert_eq!(std::fs::read_to_string(&ffmpeg).unwrap(), "old ffmpeg");
        assert_eq!(std::fs::read_to_string(&app).unwrap(), "old app");
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old snob");
    }

    #[test]
    fn an_unpacked_desktop_archive_stages_an_optional_regular_ffmpeg_alone() {
        let tmp = tempfile::tempdir().unwrap();

        // A desktop archive with all three binaries stages all three.
        let held = tmp.path().join("with-ffmpeg");
        let dir = tmp.path().join("stage-with");
        std::fs::create_dir(&held).unwrap();
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(held.join(apply::EXE), "snob").unwrap();
        std::fs::write(held.join(edition::APP), "app").unwrap();
        std::fs::write(held.join(edition::FFMPEG), "ffmpeg").unwrap();
        let (exe, exe_sum, app, ffmpeg) = stage_unpacked(&held, &dir, Edition::Desktop).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "snob");
        assert_eq!(github::sha256_of(&exe).unwrap(), exe_sum);
        let app = app.expect("app staged");
        assert_eq!(std::fs::read_to_string(&app.file).unwrap(), "app");
        let ffmpeg = ffmpeg.expect("ffmpeg staged");
        assert_eq!(std::fs::read_to_string(&ffmpeg.file).unwrap(), "ffmpeg");

        // A pre-P1 desktop archive without ffmpeg still stages the app and snob.
        let held = tmp.path().join("without-ffmpeg");
        let dir = tmp.path().join("stage-without");
        std::fs::create_dir(&held).unwrap();
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(held.join(apply::EXE), "snob").unwrap();
        std::fs::write(held.join(edition::APP), "app").unwrap();
        let (_, _, app, ffmpeg) = stage_unpacked(&held, &dir, Edition::Desktop).unwrap();
        assert!(app.is_some());
        assert!(ffmpeg.is_none());

        // A non-regular ffmpeg entry (e.g. a directory) is refused.
        let held = tmp.path().join("bad-ffmpeg");
        let dir = tmp.path().join("stage-bad");
        std::fs::create_dir(&held).unwrap();
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(held.join(apply::EXE), "snob").unwrap();
        std::fs::write(held.join(edition::APP), "app").unwrap();
        std::fs::create_dir(held.join(edition::FFMPEG)).unwrap();
        assert!(stage_unpacked(&held, &dir, Edition::Desktop).is_err());
    }
}
