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
    legacy_data: Option<PathBuf>,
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

    pub fn rooted_at(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref();
        Self {
            config: root.join("config"),
            data: root.join("data"),
            legacy_data: Some(root.join("legacy-data")),
            sandbox: Some(root.to_path_buf()),
        }
    }

    pub fn config_dir(&self) -> &Path {
        &self.config
    }

    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    pub fn is_a_sandbox(&self) -> bool {
        self.sandbox.is_some()
    }

    pub fn accounts_dir(&self) -> PathBuf {
        self.data.join("accounts")
    }

    pub fn registry_file(&self) -> PathBuf {
        self.data.join("accounts.toml")
    }

    pub fn shared_db_file(&self) -> PathBuf {
        self.data.join("shared.db")
    }

    pub fn telemetry_dir(&self) -> PathBuf {
        self.data.join("telemetry")
    }

    pub fn unclaimed_dir(&self) -> PathBuf {
        self.accounts_dir().join("unclaimed")
    }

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

    pub fn account(&self, pk: snob_core::Pk) -> AccountPaths {
        AccountPaths {
            app: self.clone(),
            pk,
        }
    }

    pub(crate) fn legacy_db_file(&self) -> PathBuf {
        self.data.join("snob.db")
    }

    pub(crate) fn legacy_session_file(&self) -> PathBuf {
        self.data.join("session.json")
    }

    pub fn browser_profile(&self) -> PathBuf {
        self.data.join("browser-profile")
    }

    pub fn browser_profile_for(&self, pk: snob_core::Pk) -> PathBuf {
        self.browser_profile().join(pk.to_string())
    }

    pub fn browser_hints_file(&self) -> PathBuf {
        self.data.join("browser-hints.json")
    }

    pub fn story_scratch(&self) -> PathBuf {
        self.stories_root()
            .join(format!("run-{}", std::process::id()))
    }

    pub fn stories_root(&self) -> PathBuf {
        match &self.sandbox {
            Some(root) => root.join("stories"),
            None => runtime_dir().join("snob-ig-stories"),
        }
    }

    pub fn owned_dirs(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        let stories = self.stories_root();
        for dir in [
            Some(&self.data),
            Some(&self.config),
            self.legacy_data.as_ref(),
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

    pub fn ensure_dirs(&self) -> Result<(), PathError> {
        create_private_dir(&self.data)
    }
}

#[derive(Debug, Clone)]
pub struct AccountPaths {
    app: AppPaths,
    pk: snob_core::Pk,
}

impl AccountPaths {
    pub fn pk(&self) -> snob_core::Pk {
        self.pk
    }

    pub fn dir(&self) -> PathBuf {
        self.app.accounts_dir().join(self.pk.to_string())
    }

    pub fn db_file(&self) -> PathBuf {
        self.dir().join("snob.db")
    }

    pub fn session_file(&self) -> PathBuf {
        self.dir().join("session.json")
    }

    pub fn browser_profile(&self) -> PathBuf {
        self.app.browser_profile_for(self.pk)
    }

    pub fn spend_lock(&self) -> PathBuf {
        self.dir().join("spend.lock")
    }

    pub fn jobs_dir(&self) -> PathBuf {
        self.dir().join("jobs")
    }

    pub fn create_jobs_dir(&self) -> Result<bool, PathError> {
        create_private_inside(&self.jobs_dir())
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.dir().join("cache")
    }

    pub fn create_cache_dir(&self, sub: &str) -> Result<bool, PathError> {
        let cache = self.cache_dir();
        Ok(create_private_inside(&cache)? && create_private_inside(&cache.join(sub))?)
    }

    pub fn job_dir(&self, id: &JobId) -> PathBuf {
        self.jobs_dir().join(id.as_str())
    }

    pub fn ensure_dirs(&self) -> Result<(), PathError> {
        self.app.ensure_dirs()?;
        let dir = self.dir();
        if !dir.try_exists().unwrap_or(true) {
            make_signed_out(&dir)?;
        }
        restrict_to_this_account(&dir)
    }

    pub fn signed_in(&self) -> PathBuf {
        self.dir().join(SIGNED_IN)
    }

    pub fn signed_in_lock(&self) -> PathBuf {
        self.dir().join(SIGNED_IN_LOCK)
    }

    fn hold_signed_in(&self) -> std::io::Result<std::fs::File> {
        pause_at(Seam::Locking);
        lock_file(&self.signed_in_lock())
    }

    pub fn sign_out(&self) -> std::io::Result<()> {
        let _held = match self.hold_signed_in() {
            Ok(held) => held,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        std::fs::File::create(self.signed_in()).map(drop)
    }

    pub fn admit_session(&self, made: snob_core::Epoch) -> Result<(), PathError> {
        self.ensure_dirs()?;
        let _held = self.hold_signed_in().map_err(|source| PathError::Write {
            path: self.signed_in_lock(),
            source,
        })?;
        self.admit_session_held(made)
    }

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
            return std::fs::OpenOptions::new()
                .append(true)
                .open(&list)
                .and_then(|mut file| file.write_all(line.as_bytes()))
                .map_err(wrote);
        }
        admitted.drain(..=admitted.len() - SIGNED_IN_KEPT);
        admitted.push(made.get());
        let text: String = admitted.iter().map(|at| format!("{at}\n")).collect();
        let beside = list.with_extension(format!("{}", std::process::id()));
        std::fs::write(&beside, text)
            .and_then(|()| std::fs::rename(&beside, &list))
            .map_err(|e| {
                let _ = std::fs::remove_file(&beside);
                wrote(e)
            })
    }

    pub fn admit_login(
        &self,
        made: snob_core::Epoch,
        kept: Option<snob_core::Epoch>,
    ) -> Result<(), PathError> {
        use std::io::Write as _;
        let Some(kept) = kept else {
            return self.admit_session(made);
        };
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

    pub fn refuses_session(&self, made: snob_core::Epoch) -> bool {
        match std::fs::read(self.signed_in()) {
            Ok(bytes) => !sessions_in(&bytes).contains(&made.get()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                !self.dir().try_exists().unwrap_or(false)
            }
            Err(_) => true,
        }
    }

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

pub const SIGNED_IN_KEPT: usize = 64;

const SIGNED_IN: &str = "signed-in";

const SIGNED_IN_LOCK: &str = "signed-in.lock";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seam {
    Locking,
    Read,
}

#[cfg(test)]
type Pause = Box<dyn Fn(Seam)>;

#[cfg(test)]
thread_local! {
    static PAUSE: std::cell::RefCell<Option<Pause>> = const { std::cell::RefCell::new(None) };
}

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

pub(crate) fn start_signed_out(dir: &Path) -> std::io::Result<()> {
    match std::fs::File::create_new(dir.join(SIGNED_IN)) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(String);

impl JobId {
    pub const ALPHABET: &'static [u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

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

pub fn app_dir_name() -> &'static str {
    APPLICATION
}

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

    #[test]
    fn a_session_signed_out_of_stays_refused_and_a_login_is_always_let_in() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        let (walking, again, set_back) = (
            snob_core::Epoch::new(1_800_000_000),
            snob_core::Epoch::new(1_800_000_600),
            snob_core::Epoch::new(1_700_000_000),
        );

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

    #[test]
    fn whether_anybody_is_signed_in_is_read_off_the_list() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        assert!(!account.anybody_signed_in(), "no directory, nobody");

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

    #[test]
    fn a_login_let_in_as_the_directory_is_made_elsewhere_stays_let_in() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        let login = snob_core::Epoch::new(1_800_000_000);

        create_private_dir(&account.dir()).unwrap();
        account.admit_session(login).unwrap();
        start_signed_out(&account.dir()).unwrap();
        assert!(!account.refuses_session(login));

        std::fs::remove_dir_all(account.dir()).unwrap();
        create_private_dir(&account.dir()).unwrap();
        start_signed_out(&account.dir()).unwrap();
        account.admit_session(login).unwrap();
        assert!(!account.refuses_session(login));
    }

    #[test]
    fn a_failed_login_on_an_old_directory_keeps_the_stored_session_let_in() {
        let root = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(root.path()).account(snob_core::Pk::new(42));
        let (stored, login) = (
            snob_core::Epoch::new(1_700_000_000),
            snob_core::Epoch::new(1_800_000_000),
        );

        create_private_dir(&account.dir()).unwrap();
        account.admit_login(login, Some(stored)).unwrap();
        assert!(!account.refuses_session(stored), "what worked still works");
        assert!(!account.refuses_session(login));

        account.sign_out().unwrap();
        account.admit_login(login, Some(stored)).unwrap();
        assert!(account.refuses_session(stored));
        assert!(!account.refuses_session(login));

        std::fs::remove_dir_all(account.dir()).unwrap();
        account.admit_login(login, None).unwrap();
        assert!(account.refuses_session(stored));
        assert!(!account.refuses_session(login));
    }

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

    #[test]
    fn a_rooted_run_keeps_its_scratch_under_the_root() {
        let paths = AppPaths::rooted_at("/tmp/test");
        assert!(paths.stories_root().starts_with("/tmp/test"));
        assert!(paths.story_scratch().starts_with(paths.stories_root()));
    }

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
        assert_eq!(a.data_dir(), paths.data_dir());
    }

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

    #[test]
    fn the_paths_do_not_depend_on_the_working_directory() {
        let Ok(paths) = AppPaths::discover() else {
            return;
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
            crate::store::config::path(&paths),
        ] {
            assert!(
                owned.iter().any(|dir| path.starts_with(dir)),
                "{} is under no directory purge would remove",
                path.display()
            );
        }
    }

    #[test]
    fn the_purge_list_has_no_repeats() {
        let Ok(paths) = AppPaths::discover() else {
            return;
        };
        let owned = paths.owned_dirs();
        let mut unique = owned.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), owned.len(), "{owned:?}");
    }

    #[test]
    fn data_goes_to_the_local_directory() {
        let Ok(paths) = AppPaths::discover() else {
            return;
        };
        let dirs = directories::ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION).unwrap();
        assert_eq!(paths.data_dir(), dirs.data_local_dir());
        #[cfg(windows)]
        assert!(!paths.accounts_dir().to_string_lossy().contains("Roaming"));
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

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
