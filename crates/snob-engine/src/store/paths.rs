//! Where the tool keeps its data, following each platform's conventions.
//!
//! **Per user, never per directory**: everything comes from `directories`.
//! Data goes to the **local** directory, not the one that roams: the
//! database uses WAL, and WAL on a synced folder (OneDrive, a roaming
//! profile) is a documented cause of SQLite corruption. Configuration stays
//! in the syncable one. The two differ on Windows only.

use std::path::{Path, PathBuf};

use thiserror::Error;

use super::fs_security::{
    create_fresh_private_dir, create_private_dir, create_private_inside, lock_file,
    restrict_to_this_account,
};

const QUALIFIER: &str = "";
const ORGANIZATION: &str = "";
const APPLICATION: &str = "snob-ig";

#[derive(Debug, Error)]
pub enum PathError {
    #[error("could not determine the user's data directory")]
    NoHome,
    #[error("could not create the directory {path}: {source}")]
    Create {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// The directory exists and could not be limited to this account: the
    /// half worth naming, since the database inside is the whole follower
    /// history in the clear.
    #[error("could not restrict {path} to your account: {detail}")]
    NotPrivate { path: PathBuf, detail: String },
    #[error("could not write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

impl PathError {
    /// This error described with no path on this computer, for an agent
    /// (AGENTS.md, rule 9).
    pub fn without_paths(&self) -> String {
        match self {
            Self::NoHome => self.to_string(),
            Self::Create { source, .. } => format!("could not create the directory: {source}"),
            Self::NotPrivate { detail, .. } => {
                format!("could not restrict the directory to your account: {detail}")
            }
            Self::Write { source, .. } => format!("could not write the file: {source}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppPaths {
    config: PathBuf,
    data: PathBuf,
    /// The data directory that roams with the profile, on Windows only.
    /// Nothing reads or writes it; [`Self::owned_dirs`] lists it because a
    /// build older than the first release may have left a session there, and
    /// `purge` leaves nothing behind.
    legacy_data: Option<PathBuf>,
    /// Set by [`Self::rooted_at`]: the scratch directory comes from the
    /// environment, and under a sandbox it must stay under the root like
    /// every other file the run touches.
    sandbox: Option<PathBuf>,
}

impl AppPaths {
    pub fn discover() -> Result<Self, PathError> {
        let dirs = directories::ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION)
            .ok_or(PathError::NoHome)?;

        let data = dirs.data_local_dir().to_path_buf();
        let previous = dirs.data_dir().to_path_buf();

        Ok(Self {
            config: dirs.config_dir().to_path_buf(),
            legacy_data: (previous != data).then_some(previous),
            data,
            sandbox: None,
        })
    }

    /// For tests: puts every directory under one root.
    pub fn rooted_at(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self {
            config: root.join("config"),
            data: root.join("data"),
            // Always defined, so that `purge` removing it is tested on every
            // platform.
            legacy_data: Some(root.join("legacy-data")),
            sandbox: Some(root.to_path_buf()),
        }
    }

    /// Where configuration lives: `watch.toml`, written by `snob watch setup`.
    /// Created by what writes there, never by [`Self::ensure_dirs`].
    pub fn config_dir(&self) -> &Path {
        &self.config
    }

    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    /// Whether every location is under one root ([`Self::rooted_at`]): a
    /// sandbox's run (`--sandbox-root`), which never updates itself.
    pub fn is_a_sandbox(&self) -> bool {
        self.sandbox.is_some()
    }

    /// The accounts' own directories, one per account snob has signed in as.
    pub fn accounts_dir(&self) -> PathBuf {
        self.data.join("accounts")
    }

    /// The accounts snob holds a session for, and which one is active.
    pub fn registry_file(&self) -> PathBuf {
        self.data.join("accounts.toml")
    }

    /// What every account shares: the push-backs any of them received.
    pub fn shared_db_file(&self) -> PathBuf {
        self.data.join("shared.db")
    }

    /// What snob records of its own use (`store::telemetry`): its database,
    /// and what a panic left for the next process to move into it.
    pub fn telemetry_dir(&self) -> PathBuf {
        self.data.join("telemetry")
    }

    /// Where a database whose account could not be told goes, until a login
    /// claims it.
    pub fn unclaimed_dir(&self) -> PathBuf {
        self.accounts_dir().join("unclaimed")
    }

    /// The accounts that have a directory, named after their id, by id: the
    /// order a directory is read in differs between systems.
    pub fn account_dirs(&self) -> Vec<snob_core::Pk> {
        let Ok(entries) = std::fs::read_dir(self.accounts_dir()) else {
            return Vec::new();
        };
        let mut pks: Vec<snob_core::Pk> = entries
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .collect();
        pks.sort();
        pks
    }

    /// Everything that belongs to one account.
    pub fn account(&self, pk: snob_core::Pk) -> AccountPaths {
        AccountPaths {
            app: self.clone(),
            pk,
        }
    }

    // The single-account layout, which the per-account one replaced. Only the
    // migration and the removal of every secret read them.

    /// The single-account layout's database.
    pub(crate) fn legacy_db_file(&self) -> PathBuf {
        self.data.join("snob.db")
    }

    /// The single-account layout's session file, used when the system keyring
    /// is unavailable.
    pub(crate) fn legacy_session_file(&self) -> PathBuf {
        self.data.join("session.json")
    }

    /// The directory every browser profile snob uses lives under. Never the
    /// user's real profile. `snob logout --all` removes every profile in it:
    /// each holds a live session.
    pub fn browser_profile(&self) -> PathBuf {
        self.data.join("browser-profile")
    }

    /// The browser profile of one account: the device its requests are sent
    /// from. **One per account**: a profile shared by two would be emptied at
    /// every switch, and each session would come back from a browser
    /// Instagram had never seen.
    pub fn browser_profile_for(&self, pk: snob_core::Pk) -> PathBuf {
        self.browser_profile().join(pk.to_string())
    }

    /// What the browsers said about this machine, kept once for every profile:
    /// it is about the machine, not about any account.
    pub fn browser_hints_file(&self) -> PathBuf {
        self.data.join("browser-hints.json")
    }

    /// Where a story about to be handed to the system viewer is put: under
    /// the system's temporary directory (`$XDG_RUNTIME_DIR` on Linux,
    /// [`runtime_dir`]), one directory per process. Measured on Windows 11:
    /// the viewers hold no handle on the file, `%TEMP%` and `%LOCALAPPDATA%`
    /// carry identical ACLs, and Windows Search crawls the latter, so the
    /// data directory would buy nothing.
    ///
    /// **The process id is in the name on purpose**: two runs must not share
    /// a directory one of them will delete, and a fixed name in a shared
    /// temporary space is one anybody can create first. `purge` removes the
    /// parent ([`Self::owned_dirs`]): the system's cleaner is not to be
    /// leaned on.
    pub fn story_scratch(&self) -> PathBuf {
        self.stories_root()
            .join(format!("run-{}", std::process::id()))
    }

    /// The parent of every [`Self::story_scratch`], which is what `purge`
    /// removes and what the age sweep walks.
    pub fn stories_root(&self) -> PathBuf {
        // A sandbox root replaces every location a run touches, this one
        // included.
        match &self.sandbox {
            Some(root) => root.join("stories"),
            None => runtime_dir().join("snob-ig-stories"),
        }
    }

    /// Every directory this tool may have created, for `snob purge`: listed
    /// here so that one added later is not forgotten. Deduplicated, since on
    /// macOS the configuration and data directories are the same path.
    pub fn owned_dirs(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        let stories = self.stories_root();
        for dir in [
            Some(&self.data),
            Some(&self.config),
            self.legacy_data.as_ref(),
            // The one location outside the data directory this tool writes to.
            Some(&stories),
        ]
        .into_iter()
        .flatten()
        {
            if !dirs.contains(dir) {
                dirs.push(dir.clone());
            }
        }
        dirs
    }

    /// Creates what every run writes to: the data directory, and only that.
    /// The configuration directory is made by what writes configuration, so
    /// that no empty folder is left in every roaming profile.
    pub fn ensure_dirs(&self) -> Result<(), PathError> {
        create_private_dir(&self.data)
    }
}

/// Where one account's own files are: its database, its session file and its
/// browser profile. A type of its own so that the database and the session
/// file are reachable only from here, never from the [`AppPaths`] it derefs
/// to.
#[derive(Debug, Clone)]
pub struct AccountPaths {
    app: AppPaths,
    pk: snob_core::Pk,
}

impl AccountPaths {
    pub fn pk(&self) -> snob_core::Pk {
        self.pk
    }

    /// The account's directory, named after its id: a username can change,
    /// the id cannot.
    pub fn dir(&self) -> PathBuf {
        self.app.accounts_dir().join(self.pk.to_string())
    }

    /// Its lists, walks, monitor history, budget and cooldowns.
    pub fn db_file(&self) -> PathBuf {
        self.dir().join("snob.db")
    }

    /// Its session, when the system keyring is unavailable.
    pub fn session_file(&self) -> PathBuf {
        self.dir().join("session.json")
    }

    /// The browser profile its requests are sent from.
    pub fn browser_profile(&self) -> PathBuf {
        self.app.browser_profile_for(self.pk)
    }

    /// Held, with [`try_lock_file`], by a run that may send requests for this
    /// account only while no other such run does (`--spend-alone`). The lock
    /// goes with the process; the empty file left behind means nothing.
    pub fn spend_lock(&self) -> PathBuf {
        self.dir().join("spend.lock")
    }

    /// Where the account's jobs are kept (`snob-cli`'s `jobs`), one
    /// directory each, beside the `.lock` every start and every sweep holds.
    pub fn jobs_dir(&self) -> PathBuf {
        self.dir().join("jobs")
    }

    /// Makes [`Self::jobs_dir`], private, **only inside an account directory
    /// that is there**: `false`, and nothing made, when it is not. Never by
    /// `create_dir_all`, which would make the account's directory again when
    /// a `purge` removed it between a look and the making, and with no list
    /// of who is signed in ([`Self::signed_in`]), which sends as every
    /// session.
    pub fn create_jobs_dir(&self) -> Result<bool, PathError> {
        create_private_inside(&self.jobs_dir())
    }

    /// What the account's views show at once while the requests they make
    /// anyway run (`crate::store::cache`). **Everything in it can be fetched
    /// again**, so it is measured, swept and removed whole.
    pub fn cache_dir(&self) -> PathBuf {
        self.dir().join("cache")
    }

    /// Makes [`Self::cache_dir`] and `sub` inside it, both private, under the
    /// rule of [`Self::create_jobs_dir`]: `false`, and nothing made, when the
    /// account's directory is not there.
    pub fn create_cache_dir(&self, sub: &str) -> Result<bool, PathError> {
        let cache = self.cache_dir();
        Ok(create_private_inside(&cache)? && create_private_inside(&cache.join(sub))?)
    }

    /// One job's directory. Only ever from a [`JobId`], which is checked, so
    /// no name read from anywhere can reach outside [`AccountPaths::jobs_dir`].
    pub fn job_dir(&self, id: &JobId) -> PathBuf {
        self.jobs_dir().join(id.as_str())
    }

    /// Creates the data directory and the account's, both private.
    ///
    /// **An account directory made here starts with nobody signed in**
    /// ([`Self::signed_in`], empty): what made it again after a `purge` is
    /// not a login, and a session somebody still holds from before the
    /// purge must stay refused once it is back. A login lets its own session
    /// in after ([`Self::admit_session`]).
    ///
    /// **The directory is never there without that list**, not for a moment:
    /// with none it would send as every session ([`Self::signed_in`]), so it
    /// is made elsewhere with the list inside and moved to its name
    /// ([`make_signed_out`]). One that is there is only restricted, never
    /// made by `create_dir_all`, which would make one that went meanwhile
    /// again, bare.
    pub fn ensure_dirs(&self) -> Result<(), PathError> {
        self.app.ensure_dirs()?;
        let dir = self.dir();
        if !dir.try_exists().unwrap_or(true) {
            make_signed_out(&dir)?;
        }
        restrict_to_this_account(&dir)
    }

    /// Which sessions of the account may be sent as, by any process on this
    /// machine: one `created_at` a line, in whole seconds. There and empty,
    /// none is. **Not there, in a directory that is, every session is sent
    /// as**: a directory from before this file existed. Every way a directory
    /// is made starts one, empty ([`Self::ensure_dirs`], the layout's move),
    /// and the first sign-out or login of an old one starts it.
    ///
    /// A session is named by when it was made because Instagram rotates the
    /// `sessionid` itself, and what the browser rotated is written back with
    /// the `created_at` it had. **Compared for equality only, never
    /// ordered**: a clock set back would make a later login look older.
    ///
    /// **Every rewrite holds [`Self::signed_in_lock`]**. Only making it where
    /// there is none goes without ([`start_signed_out`]): a file made new
    /// cannot put back what another process took out.
    pub fn signed_in(&self) -> PathBuf {
        self.dir().join(SIGNED_IN)
    }

    /// The lock beside [`Self::signed_in`] that its writers take, one at a
    /// time ([`lock_file`]): a login that trims a full list reads it and
    /// moves a copy over it, and a sign-out between the two would be undone
    /// by the move. A separate file because the list itself is replaced.
    /// Readers take none: the move and the appended lines are each seen
    /// whole.
    pub fn signed_in_lock(&self) -> PathBuf {
        self.dir().join(SIGNED_IN_LOCK)
    }

    /// Takes [`Self::signed_in_lock`], waiting for whoever holds it; held
    /// until the file returned is dropped. Never makes the account's
    /// directory: with none it fails as `NotFound`.
    fn hold_signed_in(&self) -> std::io::Result<std::fs::File> {
        pause_at(Seam::Locking);
        lock_file(&self.signed_in_lock())
    }

    /// Signs the account out for every process on this machine: no session
    /// it has now is sent as ([`Self::refuses_session`]) until a login lets
    /// its own in ([`Self::admit_session`]). With no directory it writes
    /// nothing and makes none: a directory that is gone refuses every
    /// session already.
    pub fn sign_out(&self) -> std::io::Result<()> {
        // The lock's file is made in the directory, never the directory, so
        // one that is gone, or goes as this looks, is not made again.
        let _held = match self.hold_signed_in() {
            Ok(held) => held,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        std::fs::File::create(self.signed_in()).map(drop)
    }

    /// Lets the session a login has just made, at `made`, be sent as by every
    /// process: it goes on [`Self::signed_in`], making the account's
    /// directory if it has none.
    ///
    /// **A list not there is started with this one line**, never read as
    /// "every session is sent as": the directory may be one another process
    /// has just made and is about to give its empty list. **Kept to
    /// [`SIGNED_IN_KEPT`] sessions**, the earliest let in going first.
    pub fn admit_session(&self, made: snob_core::Epoch) -> Result<(), PathError> {
        self.ensure_dirs()?;
        let _held = self.hold_signed_in().map_err(|source| PathError::Write {
            path: self.signed_in_lock(),
            source,
        })?;
        self.admit_session_held(made)
    }

    /// [`Self::admit_session`], for a caller holding
    /// [`Self::signed_in_lock`]. Never takes it again: a second lock on the
    /// same file, through another handle, waits for the first even in the
    /// same process.
    fn admit_session_held(&self, made: snob_core::Epoch) -> Result<(), PathError> {
        use std::io::Write as _;
        let list = self.signed_in();
        let wrote = |source| PathError::Write {
            path: list.clone(),
            source,
        };
        let line = format!("{}\n", made.get());
        let read = std::fs::read(&list);
        pause_at(Seam::Read);
        let mut admitted = match read {
            Ok(bytes) => sessions_in(&bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&list)
                {
                    Ok(mut file) => return file.write_all(line.as_bytes()).map_err(wrote),
                    // Made a moment ago by another process, empty or with
                    // another login's line: this one is added to it.
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Vec::new(),
                    Err(e) => return Err(wrote(e)),
                }
            }
            Err(e) => return Err(wrote(e)),
        };
        if admitted.contains(&made.get()) {
            return Ok(());
        }
        if admitted.len() < SIGNED_IN_KEPT {
            // Appended, one write of a whole line: a reader sees it whole or
            // not at all ([`sessions_in`] takes only finished lines).
            return std::fs::OpenOptions::new()
                .append(true)
                .open(&list)
                .and_then(|mut file| file.write_all(line.as_bytes()))
                .map_err(wrote);
        }
        admitted.drain(..=admitted.len() - SIGNED_IN_KEPT);
        admitted.push(made.get());
        let text: String = admitted.iter().map(|at| format!("{at}\n")).collect();
        // Written beside and moved over it, so no reader sees it half done.
        // **Only under the lock**: the move puts back what was read, and a
        // sign-out since would be undone ([`Self::signed_in_lock`]).
        let beside = list.with_extension(format!("{}", std::process::id()));
        std::fs::write(&beside, text)
            .and_then(|()| std::fs::rename(&beside, &list))
            .map_err(|e| {
                let _ = std::fs::remove_file(&beside);
                wrote(e)
            })
    }

    /// Lets a login's session in ([`Self::admit_session`]), where `kept` is
    /// the session stored for the account before it, if any.
    ///
    /// **A login that fails leaves what worked before working.** A login is
    /// let in before Instagram is asked about it. On a directory from before
    /// the list existed (every session sent as), starting the list with the
    /// login alone would refuse the session still stored, so there the stored
    /// one is let in with it, **only in the step that makes the list**: a
    /// list already there, a logout's included, gets the login's line alone.
    /// Both steps hold [`Self::signed_in_lock`].
    pub fn admit_login(
        &self,
        made: snob_core::Epoch,
        kept: Option<snob_core::Epoch>,
    ) -> Result<(), PathError> {
        use std::io::Write as _;
        let Some(kept) = kept else {
            return self.admit_session(made);
        };
        // With no directory, nothing from before is let in: the one a login
        // makes starts empty ([`Self::ensure_dirs`]).
        let _held = match self.hold_signed_in() {
            Ok(held) => held,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return self.admit_session(made);
            }
            Err(source) => {
                return Err(PathError::Write {
                    path: self.signed_in_lock(),
                    source,
                });
            }
        };
        let list = self.signed_in();
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&list)
        {
            Ok(mut file) => {
                let lines = format!("{}\n{}\n", kept.get(), made.get());
                file.write_all(lines.as_bytes())
                    .map_err(|source| PathError::Write { path: list, source })
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                self.admit_session_held(made)
            }
            Err(source) => Err(PathError::Write { path: list, source }),
        }
    }

    /// Runs `f` while holding [`Self::signed_in_lock`], only if the session
    /// made at `made` is still admitted (neither signed out nor its directory
    /// removed). Serializes session writes (login, cookie write-back) against
    /// [`Self::sign_out`] so a sign-out can never be undone by a concurrent
    /// save. Returns `Ok(None)` when the session is already refused.
    pub fn while_signed_in<T, E>(
        &self,
        made: snob_core::Epoch,
        f: impl FnOnce() -> Result<T, E>,
    ) -> Result<Option<T>, E> {
        let _held = match self.hold_signed_in() {
            Ok(held) => held,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                tracing::debug!(error = %e, "could not lock signed-in while saving session");
                if self.refuses_session(made) {
                    return Ok(None);
                }
                return f().map(Some);
            }
        };
        if self.refuses_session(made) {
            return Ok(None);
        }
        f().map(Some)
    }

    /// Whether the session made at `made` may no longer be sent as: the
    /// account was signed out of here since, and no login let that session
    /// in again ([`Self::signed_in`]); or the account's directory is gone, as
    /// `purge` leaves it; or the list cannot be read. A look at one small
    /// file, asked before every request.
    pub fn refuses_session(&self, made: snob_core::Epoch) -> bool {
        match std::fs::read(self.signed_in()) {
            Ok(bytes) => !sessions_in(&bytes).contains(&made.get()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                !self.dir().try_exists().unwrap_or(false)
            }
            Err(_) => true,
        }
    }

    /// Whether any session of this account may be sent as here: its list
    /// holds one, or its directory is from before the list existed, which
    /// refuses nobody. **A look at one small file**: what a program that
    /// shows the accounts at its start can afford, where reading each
    /// session out of the keyring is not.
    pub fn anybody_signed_in(&self) -> bool {
        match std::fs::read(self.signed_in()) {
            Ok(bytes) => !sessions_in(&bytes).is_empty(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.dir().try_exists().unwrap_or(false)
            }
            Err(_) => false,
        }
    }
}

/// How many sessions [`AccountPaths::signed_in`] keeps.
pub const SIGNED_IN_KEPT: usize = 64;

/// The name of [`AccountPaths::signed_in`] in an account's directory.
const SIGNED_IN: &str = "signed-in";

/// The name of [`AccountPaths::signed_in_lock`] in an account's directory.
const SIGNED_IN_LOCK: &str = "signed-in.lock";

/// The points in a rewrite of [`AccountPaths::signed_in`] where a test may
/// hold one thread still, to put another's rewrite in between
/// ([`pause_at`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seam {
    /// About to take [`AccountPaths::signed_in_lock`].
    Locking,
    /// A login has read the list and not yet written it.
    Read,
}

/// What a test runs at a [`Seam`], on its own thread.
#[cfg(test)]
type Pause = Box<dyn Fn(Seam)>;

#[cfg(test)]
thread_local! {
    /// What [`pause_at`] runs on this thread, set by a test; nothing by
    /// default. Per thread, so the other tests, running beside it in the
    /// same process, are never held.
    static PAUSE: std::cell::RefCell<Option<Pause>> = const { std::cell::RefCell::new(None) };
}

/// Nothing outside the tests; in them, whatever this thread's [`PAUSE`] says.
fn pause_at(seam: Seam) {
    #[cfg(test)]
    PAUSE.with_borrow(|pause| {
        if let Some(pause) = pause {
            pause(seam);
        }
    });
    #[cfg(not(test))]
    let _ = seam;
}

/// Starts the list of who is signed in, empty, in `dir`, an account's
/// directory or one about to become it. **Never over a list already there**:
/// another process may have let a login in since.
pub(crate) fn start_signed_out(dir: &Path) -> std::io::Result<()> {
    match std::fs::File::create_new(dir.join(SIGNED_IN)) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    }
}

/// Makes `dir`, an account's directory that is not there, **with its empty
/// list of who is signed in already inside**: built beside it under a name of
/// this process's own, private, and moved to its name in one step, so no
/// process ever finds the directory without the list.
///
/// Another process may make it in between. Then this one's is thrown away
/// and theirs stands, made the same way. (On Unix a move replaces a directory
/// that is there and empty, which is one no list was given: it gets this
/// one's.) What a run killed between the two steps leaves is a directory
/// that is nobody's account, holding an empty file.
fn make_signed_out(dir: &Path) -> Result<(), PathError> {
    static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    let making = dir.with_extension(format!(
        "making-{}-{}",
        std::process::id(),
        MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    create_fresh_private_dir(&making)?;
    let mut moved = start_signed_out(&making);
    if moved.is_ok() {
        // A directory just made can be held for an instant by something that
        // watches the disk; a name taken meanwhile does not wait itself away.
        let mut tries = 0u64;
        moved = loop {
            match std::fs::rename(&making, dir) {
                Ok(()) => break Ok(()),
                Err(e) if tries == 9 || dir.is_dir() => break Err(e),
                Err(_) => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(20 * tries));
                }
            }
        };
    }
    match moved {
        Ok(()) => Ok(()),
        Err(source) => {
            let _ = std::fs::remove_dir_all(&making);
            if dir.is_dir() {
                Ok(())
            } else {
                Err(PathError::Create {
                    path: dir.to_path_buf(),
                    source,
                })
            }
        }
    }
}

/// The sessions a [`AccountPaths::signed_in`] list names: its finished lines,
/// each a number. A line still being written, with no end yet, names
/// nothing, and neither does one that is not a number.
fn sessions_in(bytes: &[u8]) -> Vec<i64> {
    let finished = bytes
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(&[][..], |end| &bytes[..end]);
    String::from_utf8_lossy(finished)
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

impl std::ops::Deref for AccountPaths {
    type Target = AppPaths;

    fn deref(&self) -> &AppPaths {
        &self.app
    }
}

/// The name of one job: `j` and 26 characters of Crockford's base32
/// (`snob-cli`'s `jobs/id.rs` makes them; this only checks them).
///
/// **Parsed, never trusted.** An id arrives from an agent's call and from a
/// directory listing, and becomes a path ([`AccountPaths::job_dir`]): the
/// pattern admits no separator and no dot.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(String);

impl JobId {
    /// The letters Crockford's base32 is written in: the digits and the
    /// upper-case letters but I, L, O and U.
    pub const ALPHABET: &'static [u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

    /// `^j[0-9A-HJKMNP-TV-Z]{26}$`, and nothing else.
    pub fn parse(text: &str) -> Option<Self> {
        let rest = text.strip_prefix('j')?;
        (rest.len() == 26 && rest.bytes().all(|b| Self::ALPHABET.contains(&b)))
            .then(|| Self(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for JobId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The folder name every path here is built from, so that `snob purge`
/// compares against the value `ProjectDirs` was given, not a copy of it.
pub fn app_dir_name() -> &'static str {
    APPLICATION
}

/// Where a file that should not outlive the session goes: `$XDG_RUNTIME_DIR`
/// (owned by the user, `0700`, removed with the session, by specification)
/// when it is an absolute path that exists, else [`std::env::temp_dir`],
/// which is per-user on Windows and macOS.
fn runtime_dir() -> PathBuf {
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        let path = PathBuf::from(runtime);
        if path.is_absolute() && path.is_dir() {
            return path;
        }
    }
    std::env::temp_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every session of an account directory from before the list is sent
    /// as, until its first login, which starts the list with its own. Once
    /// the account is signed out, none it had is, through any later login,
    /// and a login's own always is, whatever the clock said when it was
    /// made. By identity, never by order: a login made "before" the
    /// sign-out, as a clock set back makes one, is let in all the same.
    #[test]
    fn a_session_signed_out_of_stays_refused_and_a_login_is_always_let_in() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        let (walking, again, set_back) = (
            snob_core::Epoch::new(1_800_000_000),
            snob_core::Epoch::new(1_800_000_600),
            snob_core::Epoch::new(1_700_000_000),
        );

        // An account directory from before the list existed.
        create_private_dir(&account.dir()).unwrap();
        assert!(!account.refuses_session(walking), "never signed out");
        account.admit_session(again).unwrap();
        assert!(!account.refuses_session(again), "a login is let in");
        assert!(
            account.refuses_session(walking),
            "and the session it replaced is not, once it started the list"
        );

        account.sign_out().unwrap();
        assert!(account.refuses_session(walking));
        assert!(account.refuses_session(again));
        account.admit_session(again).unwrap();
        assert!(!account.refuses_session(again), "a login is let in");
        assert!(account.refuses_session(walking), "and only its session");
        account.admit_session(set_back).unwrap();
        assert!(
            !account.refuses_session(set_back),
            "a login stamped before the sign-out is let in all the same"
        );
        assert!(account.refuses_session(walking));
        account.sign_out().unwrap();
        assert!(account.refuses_session(again), "a sign-out takes them all");
    }

    /// What a start shows as signed in, from the list alone: nobody where
    /// there is no account, anybody once a login is let in, nobody again
    /// after a sign-out.
    #[test]
    fn whether_anybody_is_signed_in_is_read_off_the_list() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        assert!(!account.anybody_signed_in(), "no directory, nobody");

        // From before the list existed: nobody is refused there.
        create_private_dir(&account.dir()).unwrap();
        assert!(account.anybody_signed_in());

        account
            .admit_session(snob_core::Epoch::new(1_800_000_000))
            .unwrap();
        assert!(account.anybody_signed_in());
        account.sign_out().unwrap();
        assert!(!account.anybody_signed_in());
        account
            .admit_session(snob_core::Epoch::new(1_800_000_600))
            .unwrap();
        assert!(account.anybody_signed_in());
    }

    /// With the account's directory gone, as `purge` leaves it, no session is
    /// sent as, and a sign-out makes nothing. Made again by anything but a
    /// login, the directory still sends none it had before; a login lets in
    /// only its own.
    #[test]
    fn a_session_purged_stays_refused_once_the_directory_is_made_again() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        let (walking, again) = (
            snob_core::Epoch::new(1_800_000_000),
            snob_core::Epoch::new(1_800_000_600),
        );
        create_private_dir(&account.dir()).unwrap();
        assert!(!account.refuses_session(walking));

        std::fs::remove_dir_all(account.dir()).unwrap();
        assert!(account.refuses_session(walking));
        account.sign_out().unwrap();
        assert!(!account.dir().exists(), "a sign-out makes no directory");

        account.ensure_dirs().unwrap();
        assert!(account.refuses_session(walking), "made again, not let in");
        account.ensure_dirs().unwrap();
        assert!(account.refuses_session(walking));
        account.admit_session(again).unwrap();
        assert!(!account.refuses_session(again));
        account.ensure_dirs().unwrap();
        assert!(
            !account.refuses_session(again),
            "a directory already there keeps its list"
        );
        assert!(account.refuses_session(walking));
    }

    /// A login let in while another process is making the account's
    /// directory, between the directory and its empty list, stays let in:
    /// the list it starts is the one the other process finds there, and an
    /// empty one started first is added to.
    #[test]
    fn a_login_let_in_as_the_directory_is_made_elsewhere_stays_let_in() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        let login = snob_core::Epoch::new(1_800_000_000);

        // The other process has made the directory, and not yet its list.
        create_private_dir(&account.dir()).unwrap();
        account.admit_session(login).unwrap();
        start_signed_out(&account.dir()).unwrap();
        assert!(!account.refuses_session(login));

        // The other process's list was there first.
        std::fs::remove_dir_all(account.dir()).unwrap();
        create_private_dir(&account.dir()).unwrap();
        start_signed_out(&account.dir()).unwrap();
        account.admit_session(login).unwrap();
        assert!(!account.refuses_session(login));
    }

    /// On a directory from before the list, a login that then fails leaves
    /// the session stored before it let in; with a list, or with nothing
    /// stored, only the login is.
    #[test]
    fn a_failed_login_on_an_old_directory_keeps_the_stored_session_let_in() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        let (stored, login) = (
            snob_core::Epoch::new(1_700_000_000),
            snob_core::Epoch::new(1_800_000_000),
        );

        // As 0.8.0 left it: the directory, and no list in it.
        create_private_dir(&account.dir()).unwrap();
        account.admit_login(login, Some(stored)).unwrap();
        assert!(!account.refuses_session(stored), "what worked still works");
        assert!(!account.refuses_session(login));

        // Signed out of since: the stored one stays refused.
        account.sign_out().unwrap();
        account.admit_login(login, Some(stored)).unwrap();
        assert!(account.refuses_session(stored));
        assert!(!account.refuses_session(login));

        // Made again after a purge: nothing from before is let in.
        std::fs::remove_dir_all(account.dir()).unwrap();
        account.admit_login(login, None).unwrap();
        assert!(account.refuses_session(stored));
        assert!(!account.refuses_session(login));
    }

    /// **A sign-out that comes while a login trims a full list is not
    /// undone by it.** The login has read the list and is about to move a
    /// trimmed copy over it; the sign-out waits for that move and then
    /// empties what it left, so every session the account had is refused,
    /// the login's own included, as a sign-out after it would leave them.
    /// Without the lock the sign-out empties the list first, and the move
    /// puts the sessions back.
    #[test]
    fn a_sign_out_while_a_login_trims_the_list_is_not_undone() {
        use std::sync::mpsc::channel;
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        account.ensure_dirs().unwrap();
        let login = |n: usize| snob_core::Epoch::new(1_800_000_000 + i64::try_from(n).unwrap());
        for n in 0..SIGNED_IN_KEPT {
            account.admit_session(login(n)).unwrap();
        }

        // The login that trims, held once it has read the full list.
        let (read, has_read) = channel();
        let (go_on, told_to_go_on) = channel::<()>();
        let trimming = std::thread::spawn({
            let account = account.clone();
            move || {
                PAUSE.set(Some(Box::new(move |seam| {
                    if seam == Seam::Read {
                        read.send(()).unwrap();
                        told_to_go_on.recv().unwrap();
                    }
                })));
                account.admit_session(login(SIGNED_IN_KEPT)).unwrap();
            }
        });
        has_read.recv().unwrap();

        let (locking, is_locking) = channel();
        let signing_out = std::thread::spawn({
            let account = account.clone();
            move || {
                PAUSE.set(Some(Box::new(move |seam| {
                    if seam == Seam::Locking {
                        locking.send(()).unwrap();
                    }
                })));
                account.sign_out().unwrap();
            }
        });
        is_locking.recv().unwrap();
        // Ample for a sign-out that does not wait to empty a 64-line file.
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(
            !signing_out.is_finished(),
            "the sign-out waits for the login that read the list"
        );

        go_on.send(()).unwrap();
        trimming.join().unwrap();
        signing_out.join().unwrap();
        for n in 0..=SIGNED_IN_KEPT {
            assert!(account.refuses_session(login(n)), "{n} was let back in");
        }
        account.admit_session(login(SIGNED_IN_KEPT + 1)).unwrap();
        assert!(!account.refuses_session(login(SIGNED_IN_KEPT + 1)));
    }

    /// The jobs directory is made only inside the account's directory, never
    /// with it: one `purge` removed stays gone.
    #[test]
    fn the_jobs_directory_never_makes_the_accounts_again() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        assert!(!account.create_jobs_dir().unwrap());
        assert!(!account.dir().exists());

        account.ensure_dirs().unwrap();
        assert!(account.create_jobs_dir().unwrap());
        assert!(account.create_jobs_dir().unwrap(), "there already");
        assert!(account.jobs_dir().is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(account.jobs_dir())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }

    /// The list keeps the latest [`SIGNED_IN_KEPT`] logins, and a line not
    /// finished yet, or not a number, names nobody.
    #[test]
    fn the_signed_in_list_keeps_the_latest_logins_and_only_whole_lines() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        account.ensure_dirs().unwrap();
        let login = |n: usize| snob_core::Epoch::new(1_800_000_000 + i64::try_from(n).unwrap());
        for n in 0..=SIGNED_IN_KEPT {
            account.admit_session(login(n)).unwrap();
        }
        account.admit_session(login(SIGNED_IN_KEPT)).unwrap();
        assert!(account.refuses_session(login(0)), "the earliest went");
        for n in 1..=SIGNED_IN_KEPT {
            assert!(!account.refuses_session(login(n)), "{n}");
        }
        let kept = std::fs::read(account.signed_in()).unwrap();
        assert_eq!(sessions_in(&kept).len(), SIGNED_IN_KEPT);

        assert_eq!(sessions_in(b"1\n2\n3"), [1, 2]);
        assert_eq!(sessions_in(b"1\nnot one\n\n2\n"), [1, 2]);
        assert!(sessions_in(b"12").is_empty());
    }

    /// **A sandboxed run must not reach the real temporary directory.**
    /// The scratch directory is the one location that comes from the
    /// environment rather than from `directories`, so it is the one that would
    /// escape a root — and "every file this run touches is under one
    /// directory" is what `--sandbox-root` promises (docs/testing.md, "Tests").
    #[test]
    fn a_rooted_run_keeps_its_scratch_under_the_root() {
        let paths = AppPaths::rooted_at("/tmp/test");
        assert!(paths.stories_root().starts_with("/tmp/test"));
        assert!(paths.story_scratch().starts_with(paths.stories_root()));
    }

    /// Two runs at once must not share a directory one of them will delete.
    #[test]
    fn each_run_gets_a_scratch_directory_of_its_own() {
        let paths = AppPaths::rooted_at("/tmp/test");
        let mine = paths.story_scratch();
        assert!(
            mine.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains(&std::process::id().to_string())),
            "the run has to be named in the path: {}",
            mine.display()
        );
    }

    /// An id becomes a path, so only the exact shape passes: no separator, no
    /// dot, no lower case after the `j`, none of the four letters Crockford
    /// leaves out, and exactly 26 after the prefix.
    #[test]
    fn a_job_id_is_refused_unless_it_is_ours() {
        let ours = "j01JCZ3X8K9Q2W4E5R6T7Y8V9A0";
        assert_eq!(ours.len(), 27);
        let id = JobId::parse(ours).expect("one of ours");
        assert_eq!(id.as_str(), ours);
        let paths = AppPaths::rooted_at("/tmp/test").account(snob_core::Pk::new(42));
        assert_eq!(paths.job_dir(&id), paths.jobs_dir().join(ours));
        for refused in [
            "",
            "j",
            "J01JCZ3X8K9Q2W4E5R6T7Y8V9A0",
            "j01jcz3x8k9q2w4e5r6t7y8v9a0",
            "j01JCZ3X8K9Q2W4E5R6T7Y8V9A",
            "j01JCZ3X8K9Q2W4E5R6T7Y8V9A00",
            "j01JCZ3X8K9Q2W4E5R6T7Y8V9AI",
            "j01JCZ3X8K9Q2W4E5R6T7Y8V9AU",
            "j../../../../../../../../..",
            "j01JCZ3X8K9Q2W4E5R6T7Y8V9/0",
            " j01JCZ3X8K9Q2W4E5R6T7Y8V9A0",
        ] {
            assert_eq!(JobId::parse(refused), None, "{refused:?}");
        }
    }

    /// The scratch root is on the list `purge` reads. It is the only thing this
    /// tool writes outside the data directory, so it is the only one that could
    /// be forgotten there.
    #[test]
    fn the_scratch_root_is_something_purge_removes() {
        let paths = AppPaths::rooted_at("/tmp/test");
        assert!(paths.owned_dirs().contains(&paths.stories_root()));
    }

    #[test]
    fn files_hang_off_their_directories() {
        let paths = AppPaths::rooted_at("/tmp/test");
        assert!(paths.browser_profile().starts_with(paths.data_dir()));
        let account = paths.browser_profile_for(snob_core::Pk::new(42));
        assert_eq!(account.parent(), Some(paths.browser_profile().as_path()));
        assert!(paths.browser_hints_file().starts_with(paths.data_dir()));
        for global in [paths.registry_file(), paths.shared_db_file()] {
            assert_eq!(global.parent(), Some(paths.data_dir()));
        }
        assert!(paths.accounts_dir().starts_with(paths.data_dir()));
        assert_eq!(
            paths.unclaimed_dir().parent(),
            Some(paths.accounts_dir().as_path())
        );
    }

    /// An account's files are its own: under a directory named after its id,
    /// and nowhere another account's are.
    #[test]
    fn an_accounts_files_are_under_its_own_directory() {
        let paths = AppPaths::rooted_at("/tmp/test");
        let a = paths.account(snob_core::Pk::new(42));
        let b = paths.account(snob_core::Pk::new(43));

        assert_eq!(a.pk(), snob_core::Pk::new(42));
        assert_eq!(a.dir(), paths.accounts_dir().join("42"));
        for file in [a.db_file(), a.session_file()] {
            assert_eq!(file.parent(), Some(a.dir().as_path()));
            assert!(!file.starts_with(b.dir()));
        }
        assert_eq!(
            a.browser_profile(),
            paths.browser_profile_for(snob_core::Pk::new(42))
        );
        assert_ne!(a.db_file(), paths.legacy_db_file());
        assert_ne!(a.session_file(), paths.legacy_session_file());
        // What is not the account's is the machine's, through the deref.
        assert_eq!(a.data_dir(), paths.data_dir());
    }

    /// Both directories are created, and the account's is private too.
    #[test]
    fn an_account_creates_its_own_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(tmp.path()).account(snob_core::Pk::new(42));
        account.ensure_dirs().unwrap();
        assert!(account.data_dir().is_dir());
        assert!(account.dir().is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(account.dir())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }

    /// Only what gets written to, for the reason [`AppPaths::ensure_dirs`]
    /// gives: somebody who never runs the monitor gets no empty folder in
    /// their roaming profile.
    #[test]
    fn only_the_data_directory_is_created() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();

        assert!(paths.data_dir().is_dir());
        assert!(
            !paths.config_dir().exists(),
            "the directory belongs to whatever writes configuration, not to every run"
        );
    }

    /// A directory with no list sends as every session, so an account's must
    /// not be there without one even for the instant between making it and
    /// writing the list: after a `purge`, that instant handed a session held
    /// from before its account back. Somebody watching the accounts while
    /// many are made never finds one without its list.
    #[test]
    fn an_account_directory_is_never_there_without_its_list() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        std::fs::create_dir_all(paths.accounts_dir()).unwrap();
        let done = std::sync::atomic::AtomicBool::new(false);
        let accounts = 60u64;

        std::thread::scope(|scope| {
            let watcher = scope.spawn(|| {
                let mut bare = Vec::new();
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    for pk in paths.account_dirs() {
                        let account = paths.account(pk);
                        if !account.signed_in().exists() && account.dir().exists() {
                            bare.push(pk);
                        }
                    }
                }
                bare
            });
            for pk in 1..=accounts {
                paths.account(snob_core::Pk::new(pk)).ensure_dirs().unwrap();
            }
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            let bare = watcher.join().unwrap();
            assert!(bare.is_empty(), "found without a list: {bare:?}");
        });

        let made: Vec<_> = std::fs::read_dir(paths.accounts_dir())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(made.len() as u64, accounts, "something was left: {made:?}");
        for pk in 1..=accounts {
            let account = paths.account(snob_core::Pk::new(pk));
            assert_eq!(std::fs::read(account.signed_in()).unwrap(), b"");
            assert!(account.refuses_session(snob_core::Epoch::new(1)));
        }
    }

    /// Where the data goes must not depend on the directory the command was
    /// run from: it is the user's data, not the folder's.
    #[test]
    fn the_paths_do_not_depend_on_the_working_directory() {
        let Ok(paths) = AppPaths::discover() else {
            return; // no HOME in the test environment
        };
        assert!(
            paths
                .account(snob_core::Pk::new(42))
                .db_file()
                .is_absolute(),
            "a relative path would follow whoever ran the command around"
        );
        assert!(paths.data_dir().is_absolute());
    }

    /// Everything `purge` has to take away has to be under something this
    /// returns, or the command quietly stops leaving nothing behind.
    #[test]
    fn every_directory_written_to_is_on_the_purge_list() {
        let paths = AppPaths::rooted_at("/tmp/test");
        let owned = paths.owned_dirs();
        let account = paths.account(snob_core::Pk::new(42));

        for path in [
            account.db_file(),
            account.session_file(),
            account.browser_profile(),
            paths.registry_file(),
            paths.shared_db_file(),
            paths.unclaimed_dir(),
            paths.legacy_db_file(),
            paths.legacy_session_file(),
            paths.browser_profile(),
            paths.browser_hints_file(),
            // The configuration file, which lives outside the data directory.
            crate::store::config::path(&paths),
        ] {
            assert!(
                owned.iter().any(|dir| path.starts_with(dir)),
                "{} is under no directory purge would remove",
                path.display()
            );
        }
    }

    /// On macOS the configuration and data directories are one path. Listed
    /// twice, the second removal fails on what the first already took.
    #[test]
    fn the_purge_list_has_no_repeats() {
        let Ok(paths) = AppPaths::discover() else {
            return; // no HOME in the test environment
        };
        let owned = paths.owned_dirs();
        let mut unique = owned.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), owned.len(), "{owned:?}");
    }

    /// The database must never end up in a directory that syncs. On Windows
    /// that means Local rather than Roaming; elsewhere both coincide and the
    /// check is trivially true.
    #[test]
    fn data_goes_to_the_local_directory() {
        let Ok(paths) = AppPaths::discover() else {
            return; // no HOME in the test environment
        };
        let dirs = directories::ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION).unwrap();
        assert_eq!(paths.data_dir(), dirs.data_local_dir());
        #[cfg(windows)]
        assert!(!paths.accounts_dir().to_string_lossy().contains("Roaming"));
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        /// An agent-supplied or on-disk job id never panics `JobId::parse`.
        #[test]
        fn parsing_a_job_id_never_panics_on_any_text(
            text in prop_oneof![
                any::<String>(),
                "j[0-9A-Z]{0,35}",
            ],
        ) {
            let _ = JobId::parse(&text);
        }
    }
}
