//! The automations' system timer: a unit that runs `snob watch once
//! --when-due` every [`ASK_EVERY_MINUTES`], printed ([`render::printed`]) or
//! installed, removed and asked after for the user running this
//! ([`install`], [`remove`], [`status`]): a systemd user timer on Linux, a
//! launch agent on macOS, a scheduled task on Windows.
//!
//! - **Installing writes exactly the unit that is printed**, with [`MARK`]
//!   in it, and **never replaces or removes a file or task without it**: one
//!   the person wrote or pasted is theirs. Installing again rewrites what
//!   changed and starts it again; removing undoes what installing did, and
//!   with nothing installed does nothing.
//! - **It runs as the user who installs it**, with that user's data
//!   directory, session and keyring, so it is refused as root (snob's
//!   browser does not run as root). On Linux a user timer runs with nobody
//!   logged in only once lingering is on (`loginctl enable-linger`), which
//!   [`install`] tells the person about. On Windows a task runs while the
//!   user is signed in, unless installed `signed_out`, where Task Scheduler
//!   itself asks for the Windows password and keeps it: a task registered
//!   without one (S4U) has no access to the user's DPAPI keys, so to the
//!   Credential Manager the session is kept in.
//! - **Every program is started through [`Commands`]** and every path is
//!   under a [`Place`], so the tests run neither `systemctl`, `launchctl` nor
//!   `schtasks` and write nothing outside a temporary directory.

pub mod render;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// How often every unit asks. A quarter of an hour is how late a run on a
/// calendar may start, against 96 starts a day that send nothing.
pub const ASK_EVERY_MINUTES: u32 = 15;

/// What every unit runs, after the binary: [`super::exe::Work::WhenDue`].
pub const RUN: [&str; 3] = ["watch", "once", "--when-due"];

/// What every file and task installed says, and how one is told as snob's.
/// No quote, `&`, `<` or `>`: Task Scheduler hands the description back as
/// XML, where it could come back escaped and no longer match.
pub const MARK: &str =
    "Written by snob watch unit --install, and removed by snob watch unit --remove.";

/// The launch agent's label, and the name of its file.
pub const LABEL: &str = "dev.dennisgr7.snob.watch";

/// The scheduled task's name.
pub const TASK: &str = "snob watch";

/// The systemd units' names.
const SERVICE: &str = "snob-watch.service";
const TIMER: &str = "snob-watch.timer";

/// The schedulers a unit is written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Systemd,
    Cron,
    Launchd,
    Schtasks,
}

impl Kind {
    /// The scheduler this system comes with.
    pub fn of_this_platform() -> Self {
        if cfg!(windows) {
            Self::Schtasks
        } else if cfg!(target_os = "macos") {
            Self::Launchd
        } else {
            Self::Systemd
        }
    }
}

/// Refuses a path no scheduler's file can hold: a crontab line ends at a line
/// break, and in a unit file what follows one is read as a directive of its
/// own.
pub fn fits_a_unit(exe: &str) -> Result<()> {
    if exe.chars().any(char::is_control) {
        bail!(
            "the path to snob holds a control character, which no scheduler's file can \
             carry; install snob at a path without one"
        );
    }
    Ok(())
}

/// Where the user's units go, and who the user is.
#[derive(Debug, Clone)]
pub struct Place {
    /// The home directory (`~/Library/LaunchAgents` is under it).
    pub home: PathBuf,
    /// `$XDG_CONFIG_HOME`, or `~/.config`: systemd reads user units from
    /// its `systemd/user`.
    pub config_home: PathBuf,
    /// Where the task's file is written for `schtasks` to read, and removed.
    pub scratch: PathBuf,
    /// The user's id (`launchctl`'s `gui/<uid>` domain, `loginctl`).
    pub uid: Option<u32>,
    /// The user's name as `loginctl` and `schtasks /RU` take it.
    pub user: Option<String>,
    /// Whether this process runs as root.
    pub root: bool,
    /// Whether systemd is this system's manager (`/run/systemd/system`,
    /// what `sd_booted` asks).
    pub systemd: bool,
}

impl Place {
    /// The user running this, with `scratch` for the task's file.
    pub fn of_this_user(scratch: &Path) -> Result<Self> {
        let base = directories::BaseDirs::new().context("could not tell your home directory")?;
        let home = base.home_dir().to_path_buf();
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        #[cfg(unix)]
        // SAFETY: `geteuid` takes nothing, cannot fail and touches no memory.
        let uid = Some(unsafe { libc::geteuid() });
        #[cfg(not(unix))]
        let uid = None;
        let user = if cfg!(windows) {
            let name = std::env::var("USERNAME").ok();
            match (std::env::var("USERDOMAIN").ok(), name) {
                (Some(domain), Some(name)) => Some(format!("{domain}\\{name}")),
                (None, name) => name,
                (_, None) => None,
            }
        } else {
            std::env::var("USER")
                .ok()
                .or_else(|| std::env::var("LOGNAME").ok())
        };
        Ok(Self {
            home,
            config_home,
            scratch: scratch.to_path_buf(),
            root: uid == Some(0),
            uid,
            user,
            systemd: Path::new("/run/systemd/system").is_dir(),
        })
    }

    fn systemd_dir(&self) -> PathBuf {
        self.config_home.join("systemd").join("user")
    }

    fn plist(&self) -> PathBuf {
        self.home
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{LABEL}.plist"))
    }

    fn gui(&self) -> Result<String> {
        let uid = self.uid.context("could not tell your user id")?;
        Ok(format!("gui/{uid}"))
    }
}

/// What a program started through [`Commands`] came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ran {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Ran {
    /// What it said went wrong, for a sentence.
    fn said(&self) -> String {
        let said = if self.stderr.trim().is_empty() {
            self.stdout.trim()
        } else {
            self.stderr.trim()
        };
        snob_core::model::printable(said)
    }
}

/// Starts the scheduler's programs: [`System`] for real, a script in the
/// tests.
pub trait Commands {
    /// Runs `program` with `args`, its output kept.
    fn output(&mut self, program: &str, args: &[OsString]) -> std::io::Result<Ran>;
    /// Runs `program` on this terminal, for one that asks the person something
    /// itself (`schtasks` asking for the Windows password); nothing is kept.
    fn on_the_terminal(&mut self, program: &str, args: &[OsString]) -> std::io::Result<Ran>;
}

/// The programs themselves.
pub struct System;

impl Commands for System {
    fn output(&mut self, program: &str, args: &[OsString]) -> std::io::Result<Ran> {
        let out = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()?;
        Ok(Ran {
            success: out.status.success(),
            stdout: decoded(&out.stdout),
            stderr: decoded(&out.stderr),
        })
    }

    fn on_the_terminal(&mut self, program: &str, args: &[OsString]) -> std::io::Result<Ran> {
        let status = std::process::Command::new(program).args(args).status()?;
        Ok(Ran {
            success: status.success(),
            ..Ran::default()
        })
    }
}

/// A program's output as text: UTF-16LE where it starts with that byte order
/// mark (as `schtasks /XML` may write it), UTF-8 otherwise.
fn decoded(bytes: &[u8]) -> String {
    match bytes {
        [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(
            &rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect::<Vec<_>>(),
        ),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

/// How a scheduled task logs on, on Windows; the other systems take only
/// [`Logon::SignedIn`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Logon {
    /// While the user is signed in, a locked screen and a disconnected
    /// remote desktop included.
    #[default]
    SignedIn,
    /// Whether or not the user is signed in, with the password Task
    /// Scheduler asks for and keeps.
    SignedOut,
}

/// What [`install`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Installed {
    /// The files written, or that already said what they should.
    pub files: Vec<PathBuf>,
    /// Whether it was installed already, exactly so.
    pub unchanged: bool,
    /// Whether it is started now; `false` where it waits for something said
    /// in `notes` (a launch agent's next login).
    pub started: bool,
    /// What the person should know: what it needs to run with nobody signed
    /// in, and how.
    pub notes: Vec<String>,
}

/// What [`remove`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removed {
    /// The files and tasks it removed.
    pub removed: Vec<String>,
    /// Those of the same name it left, not being snob's.
    pub left: Vec<String>,
}

/// What [`status`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// The scheduler asked after.
    pub kind: Option<Kind>,
    /// Whether snob's unit is installed.
    pub installed: bool,
    /// Whether one of the same name is there that is not snob's.
    pub foreign: bool,
    /// What the scheduler says of it: enabled, active, loaded, its logon.
    pub said: Vec<String>,
}

/// Installs the unit of this system's scheduler running `exe`.
pub fn install(
    kind: Kind,
    place: &Place,
    exe: &str,
    logon: Logon,
    commands: &mut dyn Commands,
) -> Result<Installed> {
    fits_a_unit(exe)?;
    if logon == Logon::SignedOut && kind != Kind::Schtasks {
        bail!(
            "--signed-out is for Windows; elsewhere the timer runs with nobody signed in already"
        );
    }
    match kind {
        Kind::Systemd => systemd::install(place, exe, commands),
        Kind::Launchd => launchd::install(place, exe, commands),
        Kind::Schtasks => schtasks::install(place, exe, logon, commands),
        Kind::Cron => bail!(
            "installing a crontab line is not built: print it with \"snob watch unit cron\" \
             and add it with \"crontab -e\""
        ),
    }
}

/// Removes what [`install`] wrote, and only that.
pub fn remove(kind: Kind, place: &Place, commands: &mut dyn Commands) -> Result<Removed> {
    match kind {
        Kind::Systemd => systemd::remove(place, commands),
        Kind::Launchd => launchd::remove(place, commands),
        Kind::Schtasks => schtasks::remove(commands),
        Kind::Cron => bail!("a crontab line is removed with \"crontab -e\""),
    }
}

/// Whether the unit is installed, and what its scheduler says of it.
pub fn status(kind: Kind, place: &Place, commands: &mut dyn Commands) -> Result<State> {
    let mut state = match kind {
        Kind::Systemd => systemd::status(place, commands),
        Kind::Launchd => launchd::status(place, commands),
        Kind::Schtasks => schtasks::status(commands),
        Kind::Cron => bail!("snob installs no crontab line, so it cannot tell"),
    }?;
    state.kind = Some(kind);
    Ok(state)
}

/// A file of ours at `path`: `Some(true)` when it is there with [`MARK`],
/// `Some(false)` when something else is there, `None` when nothing is.
fn ours(path: &Path) -> Result<Option<bool>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).contains(MARK))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("could not read {}", path.display())),
    }
}

/// Refuses a file at `path` that is not snob's.
fn refuse_foreign(path: &Path) -> Result<()> {
    if ours(path)? == Some(false) {
        bail!(
            "{} is there and snob did not write it; remove it first if it is an older copy of \
             what \"snob watch unit\" printed, or keep it and leave this off",
            path.display()
        );
    }
    Ok(())
}

/// Writes `contents` at `path` unless it holds them already: whether it
/// wrote.
fn write_if_changed(path: &Path, contents: &[u8]) -> Result<bool> {
    if std::fs::read(path).is_ok_and(|there| there == contents) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("could not make {}", dir.display()))?;
    }
    std::fs::write(path, contents)
        .with_context(|| format!("could not write {}", path.display()))?;
    Ok(true)
}

/// Removes `path` when it is ours, saying so in `removed`, or in `left`.
fn remove_ours(path: &Path, removed: &mut Removed) -> Result<()> {
    match ours(path)? {
        Some(true) => {
            std::fs::remove_file(path)
                .with_context(|| format!("could not remove {}", path.display()))?;
            removed.removed.push(path.display().to_string());
        }
        Some(false) => removed.left.push(path.display().to_string()),
        None => {}
    }
    Ok(())
}

/// Runs `program`, refusing with what it said when it fails.
fn must(commands: &mut dyn Commands, program: &str, words: &[&str]) -> Result<Ran> {
    let ran = commands
        .output(program, &args(words))
        .with_context(|| format!("could not start {program}"))?;
    if !ran.success {
        bail!("\"{program} {}\" failed: {}", words.join(" "), ran.said());
    }
    Ok(ran)
}

/// Runs `program`, its failure said in the log only: for a step that may
/// find nothing to do.
fn may(commands: &mut dyn Commands, program: &str, words: &[&str]) -> Option<Ran> {
    match commands.output(program, &args(words)) {
        Ok(ran) => {
            if !ran.success {
                tracing::debug!(program, said = %ran.said(), "did nothing");
            }
            Some(ran)
        }
        Err(e) => {
            tracing::debug!(program, error = %e, "could not start");
            None
        }
    }
}

mod systemd {
    use super::*;

    fn refuse_where_it_cannot_run(place: &Place) -> Result<()> {
        if place.root {
            bail!(
                "the timer runs as the user who installs it, with that user's data and session, \
                 and snob's browser does not run as root: run this as the user snob signs in as"
            );
        }
        if !place.systemd {
            bail!(
                "this system does not run systemd; print a crontab line with \"snob watch unit \
                 cron\" and add it with \"crontab -e\""
            );
        }
        Ok(())
    }

    pub(super) fn install(
        place: &Place,
        exe: &str,
        commands: &mut dyn Commands,
    ) -> Result<Installed> {
        refuse_where_it_cannot_run(place)?;
        let dir = place.systemd_dir();
        let files = [
            (
                dir.join(SERVICE),
                render::systemd_installed(&render::systemd_service(exe)),
            ),
            (
                dir.join(TIMER),
                render::systemd_installed(&render::systemd_timer()),
            ),
        ];
        for (path, _) in &files {
            refuse_foreign(path)?;
        }
        let mut wrote = false;
        for (path, contents) in &files {
            wrote |= write_if_changed(path, contents.as_bytes())?;
        }
        must(commands, "systemctl", &["--user", "daemon-reload"])?;
        must(commands, "systemctl", &["--user", "enable", "--now", TIMER])?;
        let mut notes = Vec::new();
        if let Some(note) = linger_note(place, commands) {
            notes.push(note);
        }
        notes.push(
            "With nobody logged in the keyring is usually locked: sign in with \"snob login \
             --no-keyring\" for the runs to find the session; a webhook's token and signing key \
             live only in the keyring."
                .to_string(),
        );
        Ok(Installed {
            files: files.into_iter().map(|(path, _)| path).collect(),
            unchanged: !wrote,
            started: true,
            notes,
        })
    }

    /// What to do for the timer to run with nobody logged in, unless
    /// lingering is on already.
    fn linger_note(place: &Place, commands: &mut dyn Commands) -> Option<String> {
        let user = place.user.clone()?;
        let lingers = may(
            commands,
            "loginctl",
            &["show-user", &user, "--property=Linger", "--value"],
        )
        .filter(|ran| ran.success)
        .is_some_and(|ran| ran.stdout.trim() == "yes");
        (!lingers).then(|| {
            format!(
                "It runs while you are logged in. For it to run with nobody logged in, and from \
                 startup, turn on lingering once: sudo loginctl enable-linger {}",
                snob_core::model::printable(&user)
            )
        })
    }

    pub(super) fn remove(place: &Place, commands: &mut dyn Commands) -> Result<Removed> {
        let dir = place.systemd_dir();
        let (service, timer) = (dir.join(SERVICE), dir.join(TIMER));
        let mut removed = Removed::default();
        if ours(&timer)? == Some(true) {
            may(
                commands,
                "systemctl",
                &["--user", "disable", "--now", TIMER],
            );
        }
        remove_ours(&timer, &mut removed)?;
        remove_ours(&service, &mut removed)?;
        if !removed.removed.is_empty() {
            may(commands, "systemctl", &["--user", "daemon-reload"]);
        }
        Ok(removed)
    }

    pub(super) fn status(place: &Place, commands: &mut dyn Commands) -> Result<State> {
        let dir = place.systemd_dir();
        let found = [ours(&dir.join(SERVICE))?, ours(&dir.join(TIMER))?];
        let mut state = State {
            installed: found.iter().all(|one| *one == Some(true)),
            foreign: found.contains(&Some(false)),
            ..State::default()
        };
        if state.installed {
            for (asked, words) in [
                ("enabled", ["--user", "is-enabled", TIMER]),
                ("active", ["--user", "is-active", TIMER]),
            ] {
                if let Some(ran) = may(commands, "systemctl", &words) {
                    let said = snob_core::model::printable(ran.stdout.trim());
                    state.said.push(format!(
                        "{asked}: {}",
                        if said.is_empty() { "unknown" } else { &said }
                    ));
                }
            }
        }
        Ok(state)
    }
}

mod launchd {
    use super::*;

    pub(super) fn install(
        place: &Place,
        exe: &str,
        commands: &mut dyn Commands,
    ) -> Result<Installed> {
        if place.root {
            bail!(
                "the launch agent runs as the user who installs it, with that user's data and \
                 session: run this as the user snob signs in as, not as root"
            );
        }
        let gui = place.gui()?;
        let plist = place.plist();
        refuse_foreign(&plist)?;
        let wrote = write_if_changed(&plist, render::launchd_installed(exe).as_bytes())?;
        let service = format!("{gui}/{LABEL}");
        // Out first, so a changed file is read again; and enabled, in case it
        // was turned off with `launchctl disable`.
        may(commands, "launchctl", &["bootout", &service]);
        may(commands, "launchctl", &["enable", &service]);
        let plist_text = plist.to_string_lossy().into_owned();
        let loaded = may(commands, "launchctl", &["bootstrap", &gui, &plist_text]);
        let started = loaded.as_ref().is_some_and(|ran| ran.success);
        let mut notes = Vec::new();
        if !started {
            notes.push(format!(
                "It is written, and macOS starts it the next time you log in ({}). On a Mac \
                 nobody logs in to, turn on automatic login for this user (System Settings, \
                 Users & Groups), which also unlocks the Keychain the session is kept in.",
                loaded.map_or_else(|| "launchctl did not start".to_string(), |ran| ran.said())
            ));
        }
        Ok(Installed {
            files: vec![plist],
            unchanged: !wrote && started,
            started,
            notes,
        })
    }

    pub(super) fn remove(place: &Place, commands: &mut dyn Commands) -> Result<Removed> {
        let plist = place.plist();
        let mut removed = Removed::default();
        if ours(&plist)? == Some(true) {
            let service = format!("{}/{LABEL}", place.gui()?);
            may(commands, "launchctl", &["bootout", &service]);
        }
        remove_ours(&plist, &mut removed)?;
        Ok(removed)
    }

    pub(super) fn status(place: &Place, commands: &mut dyn Commands) -> Result<State> {
        let found = ours(&place.plist())?;
        let mut state = State {
            installed: found == Some(true),
            foreign: found == Some(false),
            ..State::default()
        };
        if state.installed {
            let service = format!("{}/{LABEL}", place.gui()?);
            let loaded =
                may(commands, "launchctl", &["print", &service]).is_some_and(|ran| ran.success);
            state.said.push(
                if loaded {
                    "loaded"
                } else {
                    "not loaded: it starts at your next login"
                }
                .to_string(),
            );
        }
        Ok(state)
    }
}

mod schtasks {
    use super::*;

    /// The task registered under [`TASK`]: `Some((ours, its XML))`, or `None`
    /// when there is none.
    fn query(commands: &mut dyn Commands) -> Result<Option<(bool, String)>> {
        let ran = commands
            .output("schtasks", &args(&["/Query", "/TN", TASK, "/XML", "ONE"]))
            .context("could not start schtasks")?;
        if !ran.success {
            return Ok(None);
        }
        Ok(Some((ran.stdout.contains(MARK), ran.stdout)))
    }

    pub(super) fn install(
        place: &Place,
        exe: &str,
        logon: Logon,
        commands: &mut dyn Commands,
    ) -> Result<Installed> {
        let signed_out = logon == Logon::SignedOut;
        let mine = render::task_xml(exe, signed_out);
        let unchanged = match query(commands)? {
            Some((false, _)) => bail!(
                "a scheduled task named \"{TASK}\" is there and snob did not register it; \
                 remove it first if it is an older copy of what \"snob watch unit\" printed \
                 (schtasks /Delete /TN \"{TASK}\"), or keep it and leave this off"
            ),
            Some((true, there)) => !signed_out && same_task(&there, &mine),
            None => false,
        };
        let mut notes = Vec::new();
        if signed_out {
            notes.push(
                "Task Scheduler keeps the password it asked for: after you change your Windows \
                 password, install this again, or the task stops running."
                    .to_string(),
            );
        } else {
            notes.push(
                "It runs while you are signed in to Windows, a locked screen or a disconnected \
                 remote desktop included. For a server nobody stays signed in to, install it \
                 with --signed-out: Task Scheduler, not snob, asks for your Windows password, \
                 which a task needs to reach the Credential Manager your session is kept in."
                    .to_string(),
            );
        }
        if unchanged {
            return Ok(Installed {
                files: Vec::new(),
                unchanged: true,
                started: true,
                notes,
            });
        }
        std::fs::create_dir_all(&place.scratch)
            .with_context(|| format!("could not make {}", place.scratch.display()))?;
        let file = place.scratch.join("snob-watch-task.xml");
        std::fs::write(&file, render::utf16_file(&mine))
            .with_context(|| format!("could not write {}", file.display()))?;
        let mut words = args(&["/Create", "/TN", TASK, "/XML"]);
        words.push(file.clone().into_os_string());
        words.push("/F".into());
        let ran = if signed_out {
            let user = place
                .user
                .clone()
                .context("could not tell your Windows user name")?;
            words.extend(args(&["/RU", &user, "/RP", "*"]));
            commands.on_the_terminal("schtasks", &words)
        } else {
            commands.output("schtasks", &words)
        };
        let _ = std::fs::remove_file(&file);
        let ran = ran.context("could not start schtasks")?;
        if !ran.success {
            bail!("schtasks did not register the task: {}", ran.said());
        }
        Ok(Installed {
            files: Vec::new(),
            unchanged: false,
            started: true,
            notes,
        })
    }

    /// Whether the task registered says what `mine` does: its command and its
    /// logon. Task Scheduler writes the XML back in its own layout.
    fn same_task(there: &str, mine: &str) -> bool {
        let between = |text: &str, tag: &str| -> Option<String> {
            let open = format!("<{tag}>");
            let start = text.find(&open)? + open.len();
            let end = text[start..].find(&format!("</{tag}>"))? + start;
            Some(text[start..end].trim().to_string())
        };
        ["Command", "Arguments", "LogonType", "Interval"]
            .iter()
            .all(|tag| between(there, tag) == between(mine, tag))
    }

    pub(super) fn remove(commands: &mut dyn Commands) -> Result<Removed> {
        let mut removed = Removed::default();
        match query(commands)? {
            Some((true, _)) => {
                must(commands, "schtasks", &["/Delete", "/TN", TASK, "/F"])?;
                removed
                    .removed
                    .push(format!("the scheduled task \"{TASK}\""));
            }
            Some((false, _)) => removed.left.push(format!("the scheduled task \"{TASK}\"")),
            None => {}
        }
        Ok(removed)
    }

    pub(super) fn status(commands: &mut dyn Commands) -> Result<State> {
        let mut state = State::default();
        match query(commands)? {
            Some((true, xml)) => {
                state.installed = true;
                state.said.push(
                    if xml.contains("<LogonType>Password</LogonType>") {
                        "runs whether or not you are signed in"
                    } else {
                        "runs while you are signed in"
                    }
                    .to_string(),
                );
                if xml.contains("<Enabled>false</Enabled>") {
                    state.said.push("disabled in Task Scheduler".to_string());
                }
            }
            Some((false, _)) => state.foreign = true,
            None => {}
        }
        Ok(state)
    }
}

#[cfg(test)]
mod tests;
