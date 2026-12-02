//! Session storage: the system keyring (Credential Manager, Keychain or
//! Secret Service), or a file where there is none.
//!
//! What this protects against:
//!
//! - **Other users of the machine**: yes. The keyring is per account, and the
//!   file is `0600` inside a `0700` directory.
//! - **A bare copy of the store, read elsewhere**: yes for the keyring and,
//!   on Windows, the file, both sealed under the user's login (DPAPI, the
//!   login keychain, the Secret Service collection).
//! - **The secret leaving this computer**: no. The Windows credential is
//!   written `CRED_PERSIST_LOCAL_MACHINE` and does not roam, but outside
//!   Windows the file is `Protection::Plain`, plain JSON at `0600`, a working
//!   session wherever it is copied; and a keychain carried off with the
//!   login password opens anywhere.
//! - **Code running as the user**: no, by any backend, as with every
//!   credential store on a desktop. So secondary entropy for
//!   `CryptProtectData` would buy nothing: it would live in the binary.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use zeroize::{Zeroize, Zeroizing};

use std::path::PathBuf;

use crate::store::paths::{AccountPaths, AppPaths, PathError};
use snob_core::secret::Secret;
use snob_core::session::{MAX_KEYRING_SECRET_BYTES, Session, keyring_bytes};

/// Installs the platform's credential store, once per process:
/// `set_default_store` replaces what is there, and a store that could not be
/// built (a server, a container, WSL) is not retried on every entry. That
/// failure is ordinary, and the file is what answers next.
fn use_the_platform_store() -> Result<(), SecretsError> {
    use std::sync::OnceLock;

    static INSTALLED: OnceLock<Result<(), String>> = OnceLock::new();

    let outcome = INSTALLED.get_or_init(|| {
        #[cfg(windows)]
        let store = windows_native_keyring_store::Store::new();
        #[cfg(target_os = "macos")]
        let store = apple_native_keyring_store::keychain::Store::new();
        #[cfg(all(unix, not(target_os = "macos")))]
        let store = zbus_secret_service_keyring_store::Store::new();

        match store {
            Ok(store) => {
                keyring_core::set_default_store(store);
                Ok(())
            }
            Err(e) => Err(e.to_string()),
        }
    });

    outcome.clone().map_err(SecretsError::KeyringUnavailable)
}

const KEYRING_SERVICE: &str = "snob-ig";
const KEYRING_USER: &str = "session";
/// Separate keyring entry used only to check that writing works.
const KEYRING_PROBE_USER: &str = "write-probe";

/// What the credential store said when asked for one secret. "It holds
/// nothing" and "it cannot be reached" are different facts: on the second a
/// webhook report would go out unsigned, and the caller warns.
#[derive(Debug)]
pub enum Stored {
    Found(Secret),
    /// The store answered, and holds nothing under this name.
    Nothing,
    /// The store could not be opened. Whether anything is in it is unknown.
    Unreachable,
}

impl Stored {
    /// The secret, for callers that genuinely do not care why there is none.
    pub fn found(self) -> Option<Secret> {
        match self {
            Self::Found(secret) => Some(secret),
            Self::Nothing | Self::Unreachable => None,
        }
    }

    pub fn is_unreachable(&self) -> bool {
        matches!(self, Self::Unreachable)
    }
}

/// Everything kept in the keyring that is not one account's session.
/// [`SecretStore::delete_all`] walks `ALL`, so a secret added later is purged
/// without anybody remembering to. **No feature gate on any variant**: a
/// build without `snob mcp` still purges a key an earlier build stored. The
/// probe entry is not here: it never holds anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A token the monitor sends as a header to the user's webhook.
    WatchToken,
    /// The key the monitor signs the webhook body with.
    WatchSigningKey,
    /// The key a client presents to reach `snob mcp` over the network
    /// (`snob mcp key`). Not an account's: one server serves whichever
    /// account it is told to.
    McpKey,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::WatchToken, Kind::WatchSigningKey, Kind::McpKey];

    /// The keyring entry's user name. Stable: changing one strands what is
    /// stored under it, where `purge` no longer finds it either.
    pub fn entry_name(self) -> &'static str {
        match self {
            Self::WatchToken => "watch-token",
            Self::WatchSigningKey => "watch-signing-key",
            Self::McpKey => "mcp-key",
        }
    }
}

/// A secret of one webhook of an automation made in the app, kept in the
/// keyring under the automation's id and the webhook's step, never in its
/// file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookSecret {
    /// Sent as `Authorization: Bearer <token>`.
    Token,
    /// What the body is signed with (`X-Snob-Signature`).
    SigningKey,
}

impl WebhookSecret {
    pub const ALL: [Self; 2] = [Self::Token, Self::SigningKey];

    /// The keyring entry's user name. Stable, as [`Kind::entry_name`] is.
    fn entry_name(self, automation: &str, node: u32) -> String {
        let what = match self {
            Self::Token => "token",
            Self::SigningKey => "signing-key",
        };
        format!("automation.{automation}.{node}.{what}")
    }
}

#[derive(Debug, Error)]
pub enum SecretsError {
    #[error("the system keyring is unavailable: {0}")]
    KeyringUnavailable(String),
    /// The keyring answered, and would not give the entry up: unlike
    /// [`SecretsError::KeyringUnavailable`], a session is still stored.
    #[error("the system keyring would not delete the stored session: {0}")]
    KeyringRefused(String),
    /// The keyring answered, and would not hand the entry over.
    #[error("the system keyring would not hand over the stored session: {0}")]
    KeyringUnreadable(String),
    #[error("could not read {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("could not write {path}: {source}")]
    Write {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("the stored session is corrupt: {0}")]
    Corrupt(String),
    #[error(transparent)]
    Paths(#[from] PathError),
    #[cfg(windows)]
    #[error("could not {operation} the session with DPAPI (code {code})")]
    Dpapi { operation: &'static str, code: u32 },
}

impl SecretsError {
    /// This error described with no path on this computer, for an agent
    /// (AGENTS.md, rule 9).
    pub fn without_paths(&self) -> String {
        match self {
            Self::Read { source, .. } => format!("could not read the stored session: {source}"),
            Self::Write { source, .. } => format!("could not write the stored session: {source}"),
            Self::Paths(error) => error.without_paths(),
            other => other.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// The operating system keyring.
    Keyring,
    /// A file in the data directory. On Windows, protected with DPAPI.
    File,
}

impl Backend {
    /// Stable token for machine-readable output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Keyring => "keyring",
            Self::File => "file",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Protection {
    Dpapi,
    Plain,
}

#[derive(Serialize, Deserialize)]
struct StoredSession {
    protection: Protection,
    payload: String,
}

/// What is kept on this machine that is not one account's: the write check,
/// the monitor's secrets, and the removal of every secret at once.
///
/// One account's session is a [`SessionStore`], and [`SecretStore::session_of`]
/// is the only way to get one.
#[derive(Clone)]
pub struct SecretStore {
    backend: Backend,
    paths: AppPaths,
    /// Keyring service name. A field because tests have to point elsewhere:
    /// the keyring is the operating system's, and a test under the real name
    /// would wipe the session of whoever runs the suite.
    service: String,
}

impl SecretStore {
    pub fn new(paths: AppPaths, prefer_file: bool) -> Self {
        let backend = if prefer_file {
            Backend::File
        } else {
            Backend::Keyring
        };
        Self {
            backend,
            paths,
            service: KEYRING_SERVICE.to_string(),
        }
    }

    /// Points at a different set of keyring entries. **Tests and the
    /// sandbox**: forcing [`Backend::File`] is not enough, since this store
    /// reaches the keyring on every backend.
    #[doc(hidden)]
    #[must_use]
    pub fn with_service(mut self, service: &str) -> Self {
        self.service = service.to_string();
        self
    }

    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// Checks that writing works, and reports **where**, before anything is
    /// asked of the user: a two-factor login must not be lost for want of a
    /// D-Bus. With no keyring it falls back to the file, and never silently:
    /// the caller says which backend it landed on.
    pub fn probe_writable(&self) -> Result<Backend, SecretsError> {
        if self.backend == Backend::Keyring {
            match self.probe_keyring() {
                Ok(()) => return Ok(Backend::Keyring),
                Err(e) => {
                    tracing::debug!(error = %e, "no usable keyring; trying the file instead");
                }
            }
        }

        self.probe_file()?;
        Ok(Backend::File)
    }

    fn probe_keyring(&self) -> Result<(), SecretsError> {
        let entry = self.probe_entry()?;
        entry
            .set_password("probe")
            .map_err(|e| SecretsError::KeyringUnavailable(e.to_string()))?;
        let _ = entry.delete_credential();
        Ok(())
    }

    fn probe_file(&self) -> Result<(), SecretsError> {
        self.paths.ensure_dirs()?;
        // Unlocked: nothing is kept at this name, and a lock's file would be.
        let probe = self.paths.data_dir().join(".write-probe");
        crate::store::fs_security::replace_private(&probe, &temporary_beside(&probe), b"probe")
            .map_err(write_failed)?;
        let _ = std::fs::remove_file(&probe);
        Ok(())
    }

    /// Fixes the backend to the one [`SecretStore::probe_writable`] found.
    #[must_use]
    pub fn using(mut self, backend: Backend) -> Self {
        self.backend = backend;
        self
    }

    /// One account's session, under the keyring entry `session.<pk>` or in
    /// the account's own directory.
    pub fn session_of(&self, account: &AccountPaths) -> SessionStore {
        self.session_at(Place::Account(account.clone()))
    }

    /// The single-account layout's session, under the entry `session` or in
    /// the data directory. What the migration reads, and what `delete_all`
    /// removes along with every account's.
    pub(crate) fn legacy_session(&self) -> SessionStore {
        self.session_at(Place::Legacy(self.paths.clone()))
    }

    fn session_at(&self, place: Place) -> SessionStore {
        SessionStore {
            backend: self.backend,
            service: self.service.clone(),
            place,
        }
    }

    /// Stores one of the secrets in [`Kind`]. **Keyring only**: the monitor
    /// runs without its token and the MCP server takes `SNOB_MCP_KEY`, so no
    /// second protected file is invented for them.
    pub fn save_secret(&self, kind: Kind, value: &Secret) -> Result<(), SecretsError> {
        self.entry_for(kind.entry_name())?
            .set_password(value.expose())
            .map_err(|e| SecretsError::KeyringRefused(e.to_string()))
    }

    /// Reads one back, if it is there.
    pub fn load_secret(&self, kind: Kind) -> Result<Stored, SecretsError> {
        match self.entry_for(kind.entry_name()) {
            Ok(entry) => match entry.get_password() {
                Ok(value) => Ok(Stored::Found(Secret::new(value))),
                Err(keyring_core::Error::NoEntry) => Ok(Stored::Nothing),
                Err(e) => Err(SecretsError::KeyringRefused(e.to_string())),
            },
            // Not an error — the tool works without one — but not "nothing is
            // stored" either.
            Err(e) => {
                tracing::debug!(error = %e, "there is no keyring to read from");
                Ok(Stored::Unreachable)
            }
        }
    }

    /// Removes one, for a `setup` that is being run again with no token this
    /// time. Silent about one that was not there.
    pub fn forget_secret(&self, kind: Kind) -> Result<(), SecretsError> {
        match self.entry_for(kind.entry_name()) {
            Ok(entry) => match entry.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(e) => Err(SecretsError::KeyringRefused(e.to_string())),
            },
            Err(_) => Ok(()),
        }
    }

    /// Stores a secret of the webhook `node` of the automation `automation`.
    /// **Keyring only**, as [`Self::save_secret`].
    pub fn save_webhook_secret(
        &self,
        automation: &str,
        node: u32,
        which: WebhookSecret,
        value: &Secret,
    ) -> Result<(), SecretsError> {
        self.entry_for(&which.entry_name(automation, node))?
            .set_password(value.expose())
            .map_err(|e| SecretsError::KeyringRefused(e.to_string()))
    }

    /// Reads one back, if it is there.
    pub fn load_webhook_secret(
        &self,
        automation: &str,
        node: u32,
        which: WebhookSecret,
    ) -> Result<Stored, SecretsError> {
        match self.entry_for(&which.entry_name(automation, node)) {
            Ok(entry) => match entry.get_password() {
                Ok(value) => Ok(Stored::Found(Secret::new(value))),
                Err(keyring_core::Error::NoEntry) => Ok(Stored::Nothing),
                Err(e) => Err(SecretsError::KeyringRefused(e.to_string())),
            },
            Err(e) => {
                tracing::debug!(error = %e, "there is no keyring to read from");
                Ok(Stored::Unreachable)
            }
        }
    }

    /// Removes one. Silent about one that was not there.
    pub fn forget_webhook_secret(
        &self,
        automation: &str,
        node: u32,
        which: WebhookSecret,
    ) -> Result<(), SecretsError> {
        match self.entry_for(&which.entry_name(automation, node)) {
            Ok(entry) => match entry.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(e) => Err(SecretsError::KeyringRefused(e.to_string())),
            },
            Err(_) => Ok(()),
        }
    }

    /// Removes every webhook secret of `automation` whose steps are `nodes`.
    pub fn forget_webhook_secrets(
        &self,
        automation: &str,
        nodes: impl IntoIterator<Item = u32>,
    ) -> Result<(), SecretsError> {
        for node in nodes {
            for which in WebhookSecret::ALL {
                self.forget_webhook_secret(automation, node, which)?;
            }
        }
        Ok(())
    }

    /// Which of the secrets in [`Kind`] are on this machine, so that `purge`
    /// can name what it removes. The removal is `Kind::ALL` whatever this
    /// says.
    pub fn secrets_stored(&self) -> Vec<Kind> {
        Kind::ALL
            .into_iter()
            .filter(|kind| matches!(self.load_secret(*kind), Ok(Stored::Found(_))))
            .collect()
    }

    /// Whether a session is stored for any account in `accounts`, or for the
    /// single-account layout: the sessions [`Self::delete_all`] takes, asked
    /// first so `purge` can name them. A session too corrupt to parse counts.
    pub fn sessions_stored(&self, accounts: &[snob_core::Pk]) -> bool {
        self.legacy_session().something_is_stored()
            || accounts.iter().any(|pk| {
                self.session_of(&self.paths.account(*pk))
                    .something_is_stored()
            })
    }

    /// Removes every secret this tool has written: those in [`Kind`], the
    /// session of every account in `accounts` and the single-account
    /// layout's. `Ok` only if they all went. `snob logout` removes a session
    /// alone ([`SessionStore::delete`]): the monitor still needs its token.
    pub fn delete_all(&self, accounts: &[snob_core::Pk]) -> Result<(), SecretsError> {
        let places: Vec<Place> = accounts
            .iter()
            .map(|pk| Place::Account(self.paths.account(*pk)))
            .chain([Place::Legacy(self.paths.clone())])
            .collect();
        let entries: Vec<String> = Kind::ALL
            .iter()
            .map(|kind| kind.entry_name().to_string())
            .chain(places.iter().map(Place::entry_name))
            .collect();
        let files: Vec<PathBuf> = places.iter().map(Place::file).collect();
        remove(&self.service, &entries, &files)
    }

    /// A separate entry for the write check: probing over a real session
    /// would destroy it whenever the login that follows fails.
    fn probe_entry(&self) -> Result<keyring_core::Entry, SecretsError> {
        self.entry_for(KEYRING_PROBE_USER)
    }

    fn entry_for(&self, user: &str) -> Result<keyring_core::Entry, SecretsError> {
        entry_for(&self.service, user)
    }
}

/// Where one session is kept: its keyring entry and its file.
#[derive(Debug, Clone)]
enum Place {
    /// The single-account layout's: the entry `session` and `session.json` in
    /// the data directory.
    Legacy(AppPaths),
    /// One account's: the entry `session.<pk>` and `session.json` in its
    /// directory.
    Account(AccountPaths),
}

impl Place {
    /// The keyring entry's user name. Stable, as [`Kind::entry_name`] is.
    fn entry_name(&self) -> String {
        match self {
            Self::Legacy(_) => KEYRING_USER.to_string(),
            Self::Account(account) => format!("{KEYRING_USER}.{}", account.pk()),
        }
    }

    fn file(&self) -> PathBuf {
        match self {
            Self::Legacy(paths) => paths.legacy_session_file(),
            Self::Account(account) => account.session_file(),
        }
    }

    fn ensure_dirs(&self) -> Result<(), PathError> {
        match self {
            Self::Legacy(paths) => paths.ensure_dirs(),
            Self::Account(account) => account.ensure_dirs(),
        }
    }
}

/// One session: saved, read back and removed.
pub struct SessionStore {
    backend: Backend,
    service: String,
    place: Place,
}

impl SessionStore {
    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// Where the session lives, for the user to read.
    pub fn describe(&self) -> String {
        match self.backend {
            Backend::Keyring => "system keyring".to_string(),
            Backend::File => format!("file {}", self.place.file().display()),
        }
    }

    /// The file path, when the backend is one.
    pub fn storage_path(&self) -> Option<String> {
        self.path_in(self.backend)
    }

    /// [`Self::storage_path`] for the backend a session was found in
    /// ([`Self::load_located`]), which is not always the store's own.
    pub fn path_in(&self, backend: Backend) -> Option<String> {
        match backend {
            Backend::Keyring => None,
            Backend::File => Some(self.place.file().display().to_string()),
        }
    }

    pub fn save(&self, session: &Session) -> Result<(), SecretsError> {
        self.save_in(self.backend, session)
    }

    /// [`Self::save`], to a backend named here rather than the store's own:
    /// the one [`Self::load_located`] found the session in.
    pub fn save_in(&self, backend: Backend, session: &Session) -> Result<(), SecretsError> {
        // `Zeroizing`: the serialized session is the cookie in plaintext.
        let json = Zeroizing::new(
            serde_json::to_string(session)
                .map_err(|e| SecretsError::Corrupt(format!("while serializing: {e}")))?,
        );

        match backend {
            Backend::Keyring => {
                // The Windows credential has a size ceiling; past it the
                // essentials are stored rather than nothing. In this arm
                // only: a file has no limit, and the essentials lack the
                // CSRF token.
                let json =
                    if keyring_bytes(&json) > MAX_KEYRING_SECRET_BYTES {
                        tracing::warn!(
                            bytes = keyring_bytes(&json),
                            "the session does not fit the keyring whole; storing only the \
                         essential fields"
                        );
                        Zeroizing::new(serde_json::to_string(&session.minimal()).map_err(|e| {
                            SecretsError::Corrupt(format!("while serializing: {e}"))
                        })?)
                    } else {
                        json
                    };

                self.entry()?
                    .set_password(&json)
                    .map_err(|e| SecretsError::KeyringUnavailable(e.to_string()))?;
                // `load` reads the keyring first, so a file left beside the
                // entry is a live cookie nothing reads any more.
                if let Err(e) = std::fs::remove_file(self.place.file())
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!(
                        error = %e,
                        file = %self.place.file().display(),
                        "the session is in the keyring, but its older copy in the file could \
                         not be removed"
                    );
                }
            }
            Backend::File => {
                self.write_file(&json)?;
                // `load` reads the keyring **first**: an entry that will not
                // go is the session every later run picks up.
                if let Ok(entry) = self.entry()
                    && let Err(e) = entry.delete_credential()
                    && !matches!(e, keyring_core::Error::NoEntry)
                {
                    tracing::warn!(
                        error = %e,
                        "the session was written to the file, but the keyring would not give up \
                         its own copy; that copy is the one later runs will read"
                    );
                }
            }
        }
        Ok(())
    }

    pub fn load(&self) -> Result<Option<Session>, SecretsError> {
        Ok(self.load_located()?.map(|(session, _)| session))
    }

    /// The stored session, and the backend it was found in, for writing it
    /// back where it came from: after a login that fell back to the file,
    /// later runs are built without `--no-keyring`.
    pub fn load_located(&self) -> Result<Option<(Session, Backend)>, SecretsError> {
        let kept = match self.read_keyring() {
            // The keyring is there and refused: not "no session stored". The
            // file is tried next, out loud.
            Err(e @ SecretsError::KeyringUnreadable(_)) => {
                tracing::warn!(error = %e, "trying the file instead");
                None
            }
            read => read?,
        };
        self.located(kept)
    }

    /// [`Self::load_located`], except that a keyring which refuses is an
    /// error: the move to the per-account layout deletes what it read from.
    pub(crate) fn load_located_strictly(&self) -> Result<Option<(Session, Backend)>, SecretsError> {
        let kept = self.read_keyring()?;
        self.located(kept)
    }

    fn located(
        &self,
        kept: Option<Zeroizing<String>>,
    ) -> Result<Option<(Session, Backend)>, SecretsError> {
        // Both places, whatever the preferred backend: a session saved with
        // `--no-keyring` still shows up without the flag.
        if let Some(json) = kept {
            return parse_session(&json).map(|s| Some((s, Backend::Keyring)));
        }
        if let Some(json) = self.load_from_file()? {
            return parse_session(&json).map(|s| Some((s, Backend::File)));
        }
        Ok(None)
    }

    /// Whether there is a credential here at all. **Anything but a clean
    /// "nothing there" counts**: a session too corrupt to parse is still on
    /// the disk, and `logout` must not say there was none while deleting it.
    pub fn something_is_stored(&self) -> bool {
        !matches!(self.load(), Ok(None))
    }

    /// Removes the session from everywhere it can be; `Ok` only if it went.
    /// Every location is attempted even after one refuses. `NoEntry` and
    /// having no keyring at all are not refusals.
    pub fn delete(&self) -> Result<(), SecretsError> {
        remove(
            &self.service,
            &[self.place.entry_name()],
            &[self.place.file()],
        )
    }

    fn entry(&self) -> Result<keyring_core::Entry, SecretsError> {
        entry_for(&self.service, &self.place.entry_name())
    }

    /// The keyring's copy: `None` when there is no keyring or no entry, and
    /// [`SecretsError::KeyringUnreadable`] when there is one and it refused.
    fn read_keyring(&self) -> Result<Option<Zeroizing<String>>, SecretsError> {
        let entry = match self.entry() {
            Ok(e) => e,
            // No keyring at all: the session may still be in the file.
            Err(e) => {
                tracing::debug!(error = %e, "there is no keyring to read from");
                return Ok(None);
            }
        };
        match entry.get_password() {
            Ok(json) => Ok(Some(Zeroizing::new(json))),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(SecretsError::KeyringUnreadable(e.to_string())),
        }
    }

    fn load_from_file(&self) -> Result<Option<Zeroizing<String>>, SecretsError> {
        // Read and judged by the answer, never asked about first: a `logout`
        // elsewhere may remove the file in between.
        match read_file(&self.place.file()) {
            Err(SecretsError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                Ok(None)
            }
            read => read.map(Some),
        }
    }

    fn write_file(&self, json: &str) -> Result<(), SecretsError> {
        self.place.ensure_dirs()?;
        // Outside Windows both are the cookie in the clear.
        let mut stored = protect(json)?;
        let serialized = serde_json::to_vec_pretty(&stored).map(Zeroizing::new);
        stored.payload.zeroize();
        let serialized =
            serialized.map_err(|e| SecretsError::Corrupt(format!("while wrapping: {e}")))?;
        write_private(&self.place.file(), &serialized)
    }
}

/// Removes these keyring entries and these files, every one even after one
/// refuses; `Ok` only if they all went. Of two errors the file's wins: it
/// names a path somebody can delete by hand.
fn remove(service: &str, entries: &[String], files: &[PathBuf]) -> Result<(), SecretsError> {
    let mut keyring_refused = None;
    for name in entries {
        match entry_for(service, name) {
            Ok(entry) => match entry.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => {}
                Err(e) => {
                    keyring_refused.get_or_insert(SecretsError::KeyringRefused(e.to_string()));
                }
            },
            Err(e) => tracing::debug!(error = %e, "there is no keyring to delete from"),
        }
    }

    // With each file, the temporary a save killed halfway left beside it:
    // outside Windows it holds the cookie as the file does.
    let mut file_refused = None;
    for file in files
        .iter()
        .flat_map(|file| [file.clone(), temporary_beside(file)])
    {
        let file = &file;
        if let Err(source) = std::fs::remove_file(file)
            && source.kind() != std::io::ErrorKind::NotFound
            && file_refused.is_none()
        {
            file_refused = Some(SecretsError::Write {
                path: file.display().to_string(),
                source,
            });
        }
    }

    match file_refused.or(keyring_refused) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Builds a keyring entry, installing the platform's store the first time.
///
/// **On Windows the credential is asked for local persistence**, which is why
/// this goes to `keyring-core` and a store directly: the default, Enterprise,
/// is visible "to logon sessions for this user on other computers", and the
/// cookie would roam. Checked on Windows 11 against a real Credential
/// Manager: persistence is a field of the record, not part of its key, so an
/// entry written as Enterprise is read unchanged and becomes local the next
/// time it is written. The target name is the store's default,
/// `{user}.{service}`, the one the `keyring` wrapper composes.
fn entry_for(service: &str, user: &str) -> Result<keyring_core::Entry, SecretsError> {
    use_the_platform_store()?;

    #[cfg(windows)]
    {
        let modifiers = std::collections::HashMap::from([("persistence", "Local")]);
        keyring_core::Entry::new_with_modifiers(service, user, &modifiers)
            .map_err(|e| SecretsError::KeyringUnavailable(e.to_string()))
    }
    #[cfg(not(windows))]
    {
        keyring_core::Entry::new(service, user)
            .map_err(|e| SecretsError::KeyringUnavailable(e.to_string()))
    }
}

/// Reads a stored session, clearing what it read: on Unix the payload is the
/// cookie in the clear.
fn read_file(path: &std::path::Path) -> Result<Zeroizing<String>, SecretsError> {
    use std::io::Read as _;

    let unread = |source| SecretsError::Read {
        path: path.display().to_string(),
        source,
    };
    let mut raw = Zeroizing::new(Vec::new());
    std::fs::File::open(path)
        .map_err(unread)?
        .take(MAX_SESSION_FILE_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(unread)?;
    if raw.len() as u64 > MAX_SESSION_FILE_BYTES {
        return Err(SecretsError::Corrupt(format!(
            "the session file is larger than any session is ({} KiB at most)",
            MAX_SESSION_FILE_BYTES / 1024
        )));
    }
    let mut stored: StoredSession = serde_json::from_slice(&raw).map_err(|e| {
        SecretsError::Corrupt(format!("the session file is not valid: {}", shape_of(&e)))
    })?;
    let session = unprotect(&stored);
    stored.payload.zeroize();
    session
}

fn parse_session(json: &str) -> Result<Session, SecretsError> {
    let session: Session = serde_json::from_str(json)
        .map_err(|e| SecretsError::Corrupt(format!("could not parse: {}", shape_of(&e))))?;
    session
        .check_schema()
        .map_err(|e| SecretsError::Corrupt(e.to_string()))?;
    held_to_shape(&session)?;
    Ok(session)
}

/// The most a session's file may weigh, read no further. A session is a
/// handful of cookies, none near a kilobyte, a username and a User-Agent of
/// at most 512 characters (`snob_core::session`): under 4 KiB as JSON, and
/// under 8 KiB once DPAPI has sealed it and base64 spelled the result. Eight
/// times that, so that nothing stored is refused and a file somebody swapped
/// in is not read whole into memory.
const MAX_SESSION_FILE_BYTES: u64 = 64 * 1024;

/// Holds a stored session to what a login can have stored, **naming the field
/// that fails and nothing of what it holds**, as [`shape_of`] does: the
/// sentence is printed, and handed to an agent.
///
/// A pasted `sessionid` and a User-Agent are checked on their way in; a
/// session read back was taken as it was, and every one of these goes into a
/// header: a line break in one is a header of somebody else's choosing.
fn held_to_shape(session: &Session) -> Result<(), SecretsError> {
    use snob_core::session::SessionError;

    let corrupt = |what: String| Err(SecretsError::Corrupt(what));
    // snob-core's own check, as a paste meets it.
    let checked = match Session::from_sessionid(
        session.sessionid.expose(),
        &session.user_agent,
        session.origin,
    ) {
        Ok(checked) => checked,
        Err(SessionError::EmptySessionId | SessionError::MalformedSessionId) => {
            return corrupt("its sessionid is not a cookie's value".into());
        }
        Err(_) => return corrupt("its User-Agent is not a browser's".into()),
    };
    if checked.ds_user_id != session.ds_user_id {
        return corrupt("its sessionid is another account's than the one it names".into());
    }

    let cookies = [
        ("sessionid", Some(session.sessionid.expose())),
        ("csrftoken", session.csrftoken.as_ref().map(Secret::expose)),
        ("mid", session.mid.as_deref()),
        ("ig_did", session.ig_did.as_deref()),
        ("datr", session.datr.as_deref()),
    ];
    for (name, value) in cookies {
        if value.is_some_and(|v| v.chars().any(|c| c.is_whitespace() || c.is_control())) {
            return corrupt(format!(
                "its {name} holds a character no cookie's value does"
            ));
        }
    }
    let lines = [
        ("User-Agent", Some(session.user_agent.as_str())),
        ("username", session.username.as_deref()),
    ];
    for (name, value) in lines {
        if value.is_some_and(|v| v.chars().any(char::is_control)) {
            return corrupt(format!("its {name} holds a control character"));
        }
    }
    Ok(())
}

/// What is wrong with stored JSON, **without serde's own sentence**: that one
/// quotes the value it tripped on, which here can be the cookie.
fn shape_of(e: &serde_json::Error) -> String {
    use serde_json::error::Category;

    let what = match e.classify() {
        Category::Io => "it could not be read",
        Category::Syntax => "it is not JSON",
        Category::Data => "it is not what this version stores",
        Category::Eof => "it ends early",
    };
    format!("{what} (line {}, column {})", e.line(), e.column())
}

/// Writes a session's file with restricted permissions and atomically, one
/// writer at a time (`crate::store::fs_security::replace_private_alone`): a command and the
/// monitor may write back what the browser rotated at the same moment.
fn write_private(path: &std::path::Path, contents: &[u8]) -> Result<(), SecretsError> {
    crate::store::fs_security::replace_private_alone(path, &temporary_beside(path), contents)
        .map_err(write_failed)
}

/// The temporary a file here is written through: one name, in its directory.
fn temporary_beside(path: &std::path::Path) -> PathBuf {
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    dir.join(format!(
        ".{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy()
    ))
}

fn write_failed((path, source): (PathBuf, std::io::Error)) -> SecretsError {
    SecretsError::Write {
        path: path.display().to_string(),
        source,
    }
}

#[cfg(windows)]
fn protect(json: &str) -> Result<StoredSession, SecretsError> {
    let encrypted = dpapi::protect(json.as_bytes())?;
    Ok(StoredSession {
        protection: Protection::Dpapi,
        payload: b64(&encrypted),
    })
}

#[cfg(not(windows))]
fn protect(json: &str) -> Result<StoredSession, SecretsError> {
    // On Unix the protection is the file's 0600 permissions.
    Ok(StoredSession {
        protection: Protection::Plain,
        payload: json.to_string(),
    })
}

fn unprotect(stored: &StoredSession) -> Result<Zeroizing<String>, SecretsError> {
    match stored.protection {
        Protection::Plain => Ok(Zeroizing::new(stored.payload.clone())),
        Protection::Dpapi => {
            #[cfg(windows)]
            {
                let bytes = unb64(&stored.payload)?;
                String::from_utf8(dpapi::unprotect(&bytes)?)
                    .map(Zeroizing::new)
                    .map_err(|e| {
                        let reason = e.utf8_error();
                        e.into_bytes().zeroize();
                        SecretsError::Corrupt(format!("not valid UTF-8: {reason}"))
                    })
            }
            #[cfg(not(windows))]
            {
                Err(SecretsError::Corrupt(
                    "the session is DPAPI-protected and this system is not Windows".into(),
                ))
            }
        }
    }
}

#[cfg(windows)]
fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(windows)]
fn unb64(s: &str) -> Result<Vec<u8>, SecretsError> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|e| SecretsError::Corrupt(format!("invalid base64: {e}")))
}

/// Encryption tied to the Windows user account. A file protected this way is
/// useless copied to another machine or another account.
#[cfg(windows)]
mod dpapi {
    use windows_sys::Win32::Foundation::{GetLastError, LocalFree};
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    use super::SecretsError;

    pub fn protect(plain: &[u8]) -> Result<Vec<u8>, SecretsError> {
        transform(plain, true)
    }

    pub fn unprotect(encrypted: &[u8]) -> Result<Vec<u8>, SecretsError> {
        transform(encrypted, false)
    }

    fn transform(input: &[u8], encrypt: bool) -> Result<Vec<u8>, SecretsError> {
        let length = u32::try_from(input.len())
            .map_err(|_| SecretsError::Corrupt("it is too large to be a session".into()))?;
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: length,
            pbData: input.as_ptr() as *mut u8,
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };

        // SAFETY: both blobs are valid for the duration of the call; the output
        // buffer is allocated by Windows and freed with LocalFree below.
        let ok = unsafe {
            if encrypt {
                CryptProtectData(
                    &in_blob,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out_blob,
                )
            } else {
                CryptUnprotectData(
                    &in_blob,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out_blob,
                )
            }
        };

        if ok == 0 {
            // SAFETY: reads the calling thread's own last-error value and takes
            // no arguments. Read here rather than later because any further call
            // would replace it.
            let code = unsafe { GetLastError() };
            return Err(SecretsError::Dpapi {
                operation: if encrypt { "encrypt" } else { "decrypt" },
                code,
            });
        }

        if out_blob.pbData.is_null() {
            return Ok(Vec::new());
        }
        // SAFETY: on success Windows guarantees pbData is valid for cbData
        // bytes, and it was just checked not to be null.
        let output = unsafe {
            std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec()
        };
        // On the decrypt path this is the session in the clear, in memory
        // `LocalFree` hands back to the heap as it is: wiped first.
        //
        // SAFETY: same pointer and length the read above used, still owned by
        // this function and not yet freed.
        unsafe {
            std::ptr::write_bytes(out_blob.pbData, 0, out_blob.cbData as usize);
            LocalFree(out_blob.pbData as *mut core::ffi::c_void)
        };

        Ok(output)
    }
}

#[cfg(test)]
mod tests;
