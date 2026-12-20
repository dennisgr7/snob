use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use thiserror::Error;

use crate::store::config::{self, ConfigError};
use crate::store::fs_security::{create_private_dir, rename_patiently};
use crate::store::paths::{AccountPaths, AppPaths, PathError, start_signed_out};
use crate::store::registry::{Registry, RegistryError};
use crate::store::secrets::{Kind, SecretStore, SecretsError, Stored};
use snob_core::Pk;

#[derive(Debug, Error)]
pub enum LayoutError {
    #[error("could not {what} {path}: {source}")]
    Io {
        what: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(
        "the database at {path} is still in use, most likely by an older snob such as a \
         scheduled \"snob watch\".\nStop it, then run the command again."
    )]
    InUse { path: PathBuf },
    #[error("could not read the database at {path}: {source}")]
    Database {
        path: PathBuf,
        #[source]
        source: rusqlite::Error,
    },
    #[error(
        "{from} was to be moved to {to}, where there is one already.\nMove one of the two \
         away by hand."
    )]
    Occupied { from: PathBuf, to: PathBuf },
    #[error(
        "the session saved for account {pk} did not read back as the one stored before; \
         the earlier copy was kept"
    )]
    SessionChanged { pk: Pk },
    #[error(transparent)]
    Secrets(#[from] SecretsError),
    #[error(transparent)]
    Registry(#[from] RegistryError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Store(#[from] crate::store::db::StoreError),
    #[error(transparent)]
    Paths(#[from] PathError),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settled {
    pub parked: Option<PathBuf>,
    pub unreadable: Option<String>,
}

const DATABASE: [&str; 3] = ["snob.db-wal", "snob.db-shm", "snob.db"];

const STAGING: &str = "moving";

const BUSY: Duration = Duration::from_secs(2);

pub fn pending(paths: &AppPaths) -> bool {
    !paths.registry_file().exists()
        || paths.legacy_db_file().exists()
        || paths.legacy_session_file().exists()
        || !stagings(paths).is_empty()
}

pub fn settle(paths: &AppPaths, secrets: &SecretStore) -> Result<Settled, LayoutError> {
    paths.ensure_dirs()?;
    let _lock = lock(paths)?;
    if !pending(paths) {
        return Ok(Settled::default());
    }

    let legacy = secrets.legacy_session();
    let mut unreadable = None;
    let found = match legacy.load_located_strictly() {
        Err(e @ SecretsError::KeyringUnreadable(_)) => return Err(e.into()),
        Err(e) => {
            set_aside_unreadable(paths)?;
            unreadable = Some(e.to_string());
            None
        }
        Ok(found) => found,
    };
    let pk = match &found {
        Some((session, _)) => Some(session.ds_user_id),
        None => lone_account(paths),
    };

    let parked = move_database(paths, pk)?;

    let session = match found {
        Some((session, backend)) => {
            paths
                .account(session.ds_user_id)
                .admit_session(session.created_at)?;
            let account = secrets.session_of(&paths.account(session.ds_user_id));
            account.save_in(backend, &session)?;
            let back = account.load()?;
            if back.map(|s| s.fingerprint()) != Some(session.fingerprint()) {
                return Err(LayoutError::SessionChanged {
                    pk: session.ds_user_id,
                });
            }
            legacy.delete()?;
            Some(session)
        }
        None => match pk.map(|pk| {
            secrets
                .session_of(&paths.account(pk))
                .load_located_strictly()
        }) {
            Some(Err(e @ SecretsError::KeyringUnreadable(_))) => return Err(e.into()),
            Some(Ok(Some((session, _)))) => Some(session),
            _ => None,
        },
    };

    let account = session.map(|session| (session.ds_user_id, session.username));
    if let Some((pk, username)) = &account {
        name_the_viewer(paths, secrets, *pk, username.as_deref())?;
    }
    Registry::update(paths, |registry| {
        if let Some((pk, username)) = &account {
            if registry.get(*pk).is_none() {
                let username = username.clone().unwrap_or_default();
                registry.upsert(*pk, &username, snob_core::clock::now());
            }
            registry.active.get_or_insert(*pk);
        }
    })?;

    if let Some(parked) = &parked {
        tracing::warn!(to = %parked.display(), "a database was set aside rather than written over");
    }
    Ok(Settled { parked, unreadable })
}

fn set_aside_unreadable(paths: &AppPaths) -> Result<(), LayoutError> {
    let file = paths.legacy_session_file();
    if file.exists() {
        let aside = file.with_extension("json.unreadable");
        tracing::warn!(to = %aside.display(), "the old session does not read, and was set aside");
        rename(&file, &aside)?;
    }
    Ok(())
}

pub fn adopt(paths: &AppPaths, pk: Pk) -> Result<bool, LayoutError> {
    let unclaimed = paths.unclaimed_dir();
    let db = unclaimed.join("snob.db");
    if !db.exists() {
        return Ok(false);
    }
    let _lock = lock(paths)?;
    if !db.exists() || paths.account(pk).db_file().exists() {
        return Ok(false);
    }
    if recorded_owner(&db)?.is_some_and(|owner| owner != pk) {
        return Ok(false);
    }
    let staging = paths.account(pk).dir().with_extension(STAGING);
    rename(&unclaimed, &staging)?;
    land(paths, &staging)?;
    Ok(true)
}

pub fn unadopt(paths: &AppPaths, pk: Pk) -> Result<bool, LayoutError> {
    let _lock = lock(paths)?;
    let account = paths.account(pk);
    if paths.unclaimed_dir().exists() || !account.db_file().exists() {
        return Ok(false);
    }
    let staging = paths.unclaimed_dir().with_extension(STAGING);
    create_private_dir(&staging)?;
    move_database_files(&account.dir(), &staging)?;
    land(paths, &staging)?;
    remove_if_only_the_list(&account);
    Ok(true)
}

fn remove_if_only_the_list(account: &AccountPaths) {
    let dir = account.dir();
    let only_the_list = std::fs::read_dir(&dir).is_ok_and(|entries| {
        entries.flatten().all(|entry| {
            entry.path() == account.signed_in()
                || entry.path().extension().is_some_and(|e| e == "lock")
        })
    });
    if !only_the_list {
        return;
    }
    let aside = dir.with_extension(format!("leaving-{}", std::process::id()));
    if rename_patiently(&dir, &aside).is_ok() {
        let _ = std::fs::remove_dir_all(&aside);
    }
}

fn recorded_owner(db: &Path) -> Result<Option<Pk>, LayoutError> {
    let conn =
        Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|source| {
            LayoutError::Database {
                path: db.to_path_buf(),
                source,
            }
        })?;
    crate::store::db::defend(&conn).map_err(|source| LayoutError::Database {
        path: db.to_path_buf(),
        source,
    })?;
    Ok(crate::store::db::accounts::own(&conn)?)
}

fn name_the_viewer(
    paths: &AppPaths,
    secrets: &SecretStore,
    pk: Pk,
    username: Option<&str>,
) -> Result<(), LayoutError> {
    let mut watch = match config::load(paths) {
        Ok(Some(watch)) if watch.schema == 1 => watch,
        Ok(_) => return Ok(()),
        Err(e) => {
            tracing::warn!(error = %e, "watch.toml was left as it is");
            return Ok(());
        }
    };
    let file = config::path(paths);
    let backup = file.with_extension("toml.schema1.bak");
    std::fs::copy(&file, &backup).map_err(|source| LayoutError::Io {
        what: "copy",
        path: file.clone(),
        source,
    })?;
    watch.upgrade(pk);
    let signed = watch.webhook.is_some()
        && matches!(
            secrets.load_secret(Kind::WatchSigningKey),
            Ok(Stored::Found(_))
        );
    let text = config::template(&watch, signed, |viewer| {
        username.filter(|_| viewer == pk).map(str::to_string)
    });
    config::write(paths, &text)?;
    Ok(())
}

fn lock(paths: &AppPaths) -> Result<File, LayoutError> {
    let path = paths.data_dir().join(".layout.lock");
    crate::store::fs_security::lock_file(&path).map_err(|source| LayoutError::Io {
        what: "lock",
        path,
        source,
    })
}

fn lone_account(paths: &AppPaths) -> Option<Pk> {
    match paths.account_dirs().as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

fn stagings(paths: &AppPaths) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(paths.accounts_dir()) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && path.extension().is_some_and(|e| e == STAGING))
        .collect()
}

fn move_database(paths: &AppPaths, pk: Option<Pk>) -> Result<Option<PathBuf>, LayoutError> {
    if paths.legacy_db_file().exists() {
        checkpoint(&paths.legacy_db_file())?;
        let destination = pk.map_or_else(|| paths.unclaimed_dir(), |pk| paths.account(pk).dir());
        let staging = destination.with_extension(STAGING);
        create_private_dir(&paths.accounts_dir())?;
        create_private_dir(&staging)?;
        move_database_files(paths.data_dir(), &staging)?;
    }

    let mut parked = None;
    for staging in stagings(paths) {
        if let Some(to) = land(paths, &staging)? {
            parked = Some(to);
        }
    }
    Ok(parked)
}

fn checkpoint(db: &Path) -> Result<(), LayoutError> {
    let failed = |source| LayoutError::Database {
        path: db.to_path_buf(),
        source,
    };
    let conn =
        Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(failed)?;
    conn.busy_timeout(BUSY).map_err(failed)?;
    crate::store::db::defend(&conn).map_err(failed)?;
    let busy: i64 = match conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0)) {
        Ok(busy) => busy,
        Err(e) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => 1,
        Err(e) => return Err(failed(e)),
    };
    conn.close().map_err(|(_, e)| failed(e))?;
    if busy != 0 || held_elsewhere(db) {
        return Err(LayoutError::InUse {
            path: db.to_path_buf(),
        });
    }
    Ok(())
}

#[cfg(windows)]
fn held_elsewhere(file: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt as _;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(file)
        .is_err_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
}

#[cfg(not(windows))]
fn held_elsewhere(_: &Path) -> bool {
    false
}

fn land(paths: &AppPaths, staging: &Path) -> Result<Option<PathBuf>, LayoutError> {
    let destination = staging.with_extension("");
    let occupied = destination.join("snob.db").exists()
        || DATABASE
            .iter()
            .any(|name| staging.join(name).exists() && destination.join(name).exists());
    if occupied {
        let parked = paths
            .accounts_dir()
            .join(format!("conflict-{}", snob_core::clock::now_ms().get()));
        rename(staging, &parked)?;
        return Ok(Some(parked));
    }

    if !destination.exists() {
        if is_an_accounts(paths, &destination) {
            start_signed_out(staging).map_err(|source| LayoutError::Io {
                what: "write into",
                path: staging.to_path_buf(),
                source,
            })?;
        }
        rename(staging, &destination)?;
        return Ok(None);
    }
    move_database_files(staging, &destination)?;
    std::fs::remove_dir(staging).map_err(|source| LayoutError::Io {
        what: "remove",
        path: staging.to_path_buf(),
        source,
    })?;
    Ok(None)
}

fn is_an_accounts(paths: &AppPaths, dir: &Path) -> bool {
    dir.parent() == Some(paths.accounts_dir().as_path())
        && dir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.parse::<Pk>().is_ok())
}

fn move_database_files(from: &Path, to: &Path) -> Result<(), LayoutError> {
    for name in DATABASE {
        let file = from.join(name);
        if file.exists() {
            move_new(&file, &to.join(name))?;
        }
    }
    Ok(())
}

fn move_new(from: &Path, to: &Path) -> Result<(), LayoutError> {
    if to.exists() {
        return Err(LayoutError::Occupied {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
        });
    }
    rename(from, to)
}

fn rename(from: &Path, to: &Path) -> Result<(), LayoutError> {
    tracing::debug!(from = %from.display(), to = %to.display(), "moving");
    rename_patiently(from, to).map_err(|source| LayoutError::Io {
        what: "move",
        path: from.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::secrets::Backend;
    use snob_core::session::{Session, SessionOrigin};

    #[test]
    fn a_keyring_session_moved_without_a_database_is_found_again() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let secrets = SecretStore::new(paths.clone(), false)
            .with_service(&format!("snob-ig-test-layout-unit-{}", std::process::id()));
        if !matches!(secrets.probe_writable(), Ok(Backend::Keyring)) {
            return;
        }
        let session = Session::from_sessionid(
            "71234567890%3AAbCdEfGhIjKl%3A20",
            "Mozilla/5.0",
            SessionOrigin::Paste,
        )
        .unwrap();
        let pk = session.ds_user_id;
        secrets
            .legacy_session()
            .save_in(Backend::Keyring, &session)
            .unwrap();

        settle(&paths, &secrets).unwrap();
        std::fs::remove_file(paths.registry_file()).unwrap();
        let again = settle(&paths, &secrets);

        let registry = Registry::load(&paths).unwrap();
        secrets.delete_all(&[pk]).unwrap();
        again.unwrap();
        assert_eq!(registry.active, Some(pk));
        assert_eq!(registry.get(pk).map(|a| a.username.as_str()), Some(""));
    }
}
