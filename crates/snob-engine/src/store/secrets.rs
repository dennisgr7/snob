use serde::{Deserialize, Serialize};
use thiserror::Error;

use zeroize::{Zeroize, Zeroizing};

use std::path::PathBuf;

use crate::store::paths::{AccountPaths, AppPaths, PathError};
use snob_core::secret::Secret;
use snob_core::session::{MAX_KEYRING_SECRET_BYTES, Session, keyring_bytes};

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
const KEYRING_PROBE_USER: &str = "write-probe";

#[derive(Debug)]
pub enum Stored {
    Found(Secret),
    Nothing,
    Unreachable,
}

impl Stored {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    WatchToken,
    WatchSigningKey,
    McpKey,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::WatchToken, Kind::WatchSigningKey, Kind::McpKey];

    pub fn entry_name(self) -> &'static str {
        match self {
            Self::WatchToken => "watch-token",
            Self::WatchSigningKey => "watch-signing-key",
            Self::McpKey => "mcp-key",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookSecret {
    Token,
    SigningKey,
}

impl WebhookSecret {
    pub const ALL: [Self; 2] = [Self::Token, Self::SigningKey];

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
    #[error("the system keyring would not delete the stored session: {0}")]
    KeyringRefused(String),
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
    Keyring,
    File,
}

impl Backend {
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

#[derive(Clone)]
pub struct SecretStore {
    backend: Backend,
    paths: AppPaths,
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

    #[doc(hidden)]
    #[must_use]
    pub fn with_service(mut self, service: &str) -> Self {
        self.service = service.to_string();
        self
    }

    pub fn backend(&self) -> Backend {
        self.backend
    }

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
        let probe = self.paths.data_dir().join(".write-probe");
        crate::store::fs_security::replace_private(&probe, &temporary_beside(&probe), b"probe")
            .map_err(write_failed)?;
        let _ = std::fs::remove_file(&probe);
        Ok(())
    }

    #[must_use]
    pub fn using(mut self, backend: Backend) -> Self {
        self.backend = backend;
        self
    }

    pub fn session_of(&self, account: &AccountPaths) -> SessionStore {
        self.session_at(Place::Account(account.clone()))
    }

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

    pub fn save_secret(&self, kind: Kind, value: &Secret) -> Result<(), SecretsError> {
        self.entry_for(kind.entry_name())?
            .set_password(value.expose())
            .map_err(|e| SecretsError::KeyringRefused(e.to_string()))
    }

    pub fn load_secret(&self, kind: Kind) -> Result<Stored, SecretsError> {
        match self.entry_for(kind.entry_name()) {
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

    pub fn forget_secret(&self, kind: Kind) -> Result<(), SecretsError> {
        match self.entry_for(kind.entry_name()) {
            Ok(entry) => match entry.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(e) => Err(SecretsError::KeyringRefused(e.to_string())),
            },
            Err(_) => Ok(()),
        }
    }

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

    pub fn secrets_stored(&self) -> Vec<Kind> {
        Kind::ALL
            .into_iter()
            .filter(|kind| matches!(self.load_secret(*kind), Ok(Stored::Found(_))))
            .collect()
    }

    pub fn sessions_stored(&self, accounts: &[snob_core::Pk]) -> bool {
        self.legacy_session().something_is_stored()
            || accounts.iter().any(|pk| {
                self.session_of(&self.paths.account(*pk))
                    .something_is_stored()
            })
    }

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

    fn probe_entry(&self) -> Result<keyring_core::Entry, SecretsError> {
        self.entry_for(KEYRING_PROBE_USER)
    }

    fn entry_for(&self, user: &str) -> Result<keyring_core::Entry, SecretsError> {
        entry_for(&self.service, user)
    }
}

#[derive(Debug, Clone)]
enum Place {
    Legacy(AppPaths),
    Account(AccountPaths),
}

impl Place {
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

pub struct SessionStore {
    backend: Backend,
    service: String,
    place: Place,
}

impl SessionStore {
    pub fn backend(&self) -> Backend {
        self.backend
    }

    pub fn describe(&self) -> String {
        match self.backend {
            Backend::Keyring => "system keyring".to_string(),
            Backend::File => format!("file {}", self.place.file().display()),
        }
    }

    pub fn storage_path(&self) -> Option<String> {
        self.path_in(self.backend)
    }

    pub fn path_in(&self, backend: Backend) -> Option<String> {
        match backend {
            Backend::Keyring => None,
            Backend::File => Some(self.place.file().display().to_string()),
        }
    }

    pub fn save(&self, session: &Session) -> Result<(), SecretsError> {
        self.save_in(self.backend, session)
    }

    pub fn save_in(&self, backend: Backend, session: &Session) -> Result<(), SecretsError> {
        let json = Zeroizing::new(
            serde_json::to_string(session)
                .map_err(|e| SecretsError::Corrupt(format!("while serializing: {e}")))?,
        );

        match backend {
            Backend::Keyring => {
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

    pub fn load_located(&self) -> Result<Option<(Session, Backend)>, SecretsError> {
        let kept = match self.read_keyring() {
            Err(e @ SecretsError::KeyringUnreadable(_)) => {
                tracing::warn!(error = %e, "trying the file instead");
                None
            }
            read => read?,
        };
        self.located(kept)
    }

    pub(crate) fn load_located_strictly(&self) -> Result<Option<(Session, Backend)>, SecretsError> {
        let kept = self.read_keyring()?;
        self.located(kept)
    }

    fn located(
        &self,
        kept: Option<Zeroizing<String>>,
    ) -> Result<Option<(Session, Backend)>, SecretsError> {
        if let Some(json) = kept {
            return parse_session(&json).map(|s| Some((s, Backend::Keyring)));
        }
        if let Some(json) = self.load_from_file()? {
            return parse_session(&json).map(|s| Some((s, Backend::File)));
        }
        Ok(None)
    }

    pub fn something_is_stored(&self) -> bool {
        !matches!(self.load(), Ok(None))
    }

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

    fn read_keyring(&self) -> Result<Option<Zeroizing<String>>, SecretsError> {
        let entry = match self.entry() {
            Ok(e) => e,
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
        let mut stored = protect(json)?;
        let serialized = serde_json::to_vec_pretty(&stored).map(Zeroizing::new);
        stored.payload.zeroize();
        let serialized =
            serialized.map_err(|e| SecretsError::Corrupt(format!("while wrapping: {e}")))?;
        write_private(&self.place.file(), &serialized)
    }
}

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

const MAX_SESSION_FILE_BYTES: u64 = 64 * 1024;

fn held_to_shape(session: &Session) -> Result<(), SecretsError> {
    use snob_core::session::SessionError;

    let corrupt = |what: String| Err(SecretsError::Corrupt(what));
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

fn write_private(path: &std::path::Path, contents: &[u8]) -> Result<(), SecretsError> {
    crate::store::fs_security::replace_private_alone(path, &temporary_beside(path), contents)
        .map_err(write_failed)
}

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
