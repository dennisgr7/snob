//! An automation's library: what its runs found, kept on this computer.
//! Files under `automations/<id>/library/` in the data directory, and the
//! ones a step saved in a folder the person chose, pointed at, indexed in
//! `shared.db` (`automation_library`).
//!
//! **A profile picture is always kept here**, and is new when its digest
//! differs from the last one kept for the same step; a step's account read
//! leaves a JSON result with no picture address; post media is pointed at
//! where it was saved, or saved here when the step names no folder. **At
//! most [`MOST_BYTES`] of the library's own files per automation**, the
//! oldest removed first; a file the person's folder holds is never removed
//! by it, and one gone from there is listed as unavailable.

use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde_json::json;
use snob_core::Epoch;
use snob_core::model::{User, printable};

use super::read::{Changes, Found};
use crate::store::db::shared::Shared;
use crate::store::paths::AppPaths;

/// The most bytes of its own files one automation's library keeps: 500 MiB,
/// what the plan of the library settled on.
pub const MOST_BYTES: u64 = 500 * 1024 * 1024;

/// What a result of the library holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Media,
    Accounts,
}

impl Kind {
    pub fn token(self) -> &'static str {
        match self {
            Self::Picture => "picture",
            Self::Media => "media",
            Self::Accounts => "accounts",
        }
    }

    fn of(token: &str) -> Option<Self> {
        [Self::Picture, Self::Media, Self::Accounts]
            .into_iter()
            .find(|kind| kind.token() == token)
    }
}

/// One result of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub id: i64,
    pub node: u32,
    pub kind: Kind,
    /// The account it is about, without its at sign; `None` for the viewer's.
    pub account: Option<String>,
    pub at: Epoch,
    pub path: PathBuf,
    /// Whether the file is the library's own, which it removes.
    pub owned: bool,
    pub bytes: u64,
    /// How many accounts a result of accounts holds.
    pub count: Option<u64>,
    /// Whether the file is still there.
    pub available: bool,
}

/// Where the automation `id` keeps its own files.
pub fn dir(paths: &AppPaths, id: &str) -> PathBuf {
    paths
        .data_dir()
        .join("automations")
        .join(id)
        .join("library")
}

/// The library's folder of `id`, made private when it is new.
fn made(paths: &AppPaths, id: &str, sub: &str) -> Result<PathBuf> {
    let root = paths.data_dir().join("automations");
    if !root.exists() {
        crate::store::fs_security::create_private_dir(&root)?;
    }
    let dir = dir(paths, id).join(sub);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Where the step `node` of `id` saves post media when it names no folder.
pub fn media_dir(paths: &AppPaths, id: &str, node: u32) -> Result<PathBuf> {
    made(paths, id, &format!("media-{node}"))
}

struct Row<'a> {
    automation: &'a str,
    node: u32,
    kind: Kind,
    account: Option<&'a str>,
    at: Epoch,
    path: &'a Path,
    owned: bool,
    bytes: u64,
    digest: Option<&'a str>,
    count: Option<u64>,
}

fn insert(shared: &Shared, row: &Row<'_>) -> Result<()> {
    shared.library().execute(
        "INSERT INTO automation_library
             (automation, node, kind, account, at, path, owned, bytes, digest, count)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            row.automation,
            row.node,
            row.kind.token(),
            row.account,
            row.at.get(),
            row.path.to_string_lossy(),
            row.owned,
            i64::try_from(row.bytes).unwrap_or(i64::MAX),
            row.digest,
            row.count
                .map(|count| i64::try_from(count).unwrap_or(i64::MAX)),
        ],
    )?;
    Ok(())
}

/// A profile picture of the step `node`, kept in the library, and also in
/// `save_to` when the step names a folder. New when no picture was kept for
/// the step before or the last one's digest differs. Answers where it is
/// (in `save_to` when there is one) and whether it is new.
#[allow(clippy::too_many_arguments)]
pub fn keep_picture(
    paths: &AppPaths,
    automation: &str,
    node: u32,
    account: Option<&str>,
    stem: &str,
    extension: &str,
    bytes: &[u8],
    save_to: Option<&Path>,
) -> Result<(PathBuf, bool)> {
    let digest = crate::actions::media::short_digest(bytes);
    let shared = Shared::open(paths)?;
    let last: Option<String> = shared
        .library()
        .query_row(
            "SELECT digest FROM automation_library
             WHERE automation = ?1 AND node = ?2 AND kind = 'picture'
             ORDER BY at DESC, id DESC LIMIT 1",
            params![automation, node],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let new = last.as_deref() != Some(digest.as_str());
    let name = format!("{stem}-{digest}.{extension}");
    crate::platform::files::usable_stem(&format!("{stem}-{digest}"))?;
    let own = made(paths, automation, "pictures")?.join(&name);
    write_once(&own, bytes)?;
    let mut shown = own.clone();
    if let Some(folder) = save_to {
        std::fs::create_dir_all(folder)?;
        let theirs = folder.join(&name);
        write_once(&theirs, bytes)?;
        shown = theirs;
    }
    if new {
        insert(
            &shared,
            &Row {
                automation,
                node,
                kind: Kind::Picture,
                account,
                at: snob_core::clock::now(),
                path: &own,
                owned: true,
                bytes: bytes.len() as u64,
                digest: Some(&digest),
                count: None,
            },
        )?;
        trim(&shared, automation)?;
    }
    Ok((shown, new))
}

fn write_once(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    let mut file = crate::platform::files::create_new(path)?;
    std::io::Write::write_all(&mut file, bytes)?;
    file.sync_all()?;
    Ok(())
}

/// The accounts `found` found, written as a JSON result of the step: every
/// account its filters let through and what came and went, each with no
/// picture address.
pub fn keep_accounts(paths: &AppPaths, automation: &str, found: &Found, at: Epoch) -> Result<()> {
    if !found.what.finds_accounts() {
        return Ok(());
    }
    let account = |user: &User| {
        json!({
            "pk": user.pk.to_string(),
            "username": printable(&user.username),
            "full_name": printable(user.full_name.as_deref().unwrap_or("")),
            "is_private": user.is_private,
            "is_verified": user.is_verified,
        })
    };
    let changes = match &found.changes {
        Some(Changes::Since { added, removed, .. }) => json!({
            "added": added.iter().map(account).collect::<Vec<_>>(),
            "removed": removed.iter().map(account).collect::<Vec<_>>(),
        }),
        Some(Changes::Baseline) => json!("baseline"),
        None => serde_json::Value::Null,
    };
    let body = json!({
        "automation": automation,
        "node": found.node,
        "read": found.what.as_str(),
        "account": found.username,
        "at": at.get(),
        "total": found.total,
        "accounts": found.accounts.iter().map(account).collect::<Vec<_>>(),
        "changes": changes,
    });
    let bytes = serde_json::to_vec_pretty(&body)?;
    let path =
        made(paths, automation, "results")?.join(format!("{}-{}.json", found.node, at.get()));
    if path.exists() {
        return Ok(());
    }
    write_once(&path, &bytes)?;
    let shared = Shared::open(paths)?;
    insert(
        &shared,
        &Row {
            automation,
            node: found.node,
            kind: Kind::Accounts,
            account: found.username.as_deref(),
            at,
            path: &path,
            owned: true,
            bytes: bytes.len() as u64,
            digest: None,
            count: Some(found.accounts.len() as u64),
        },
    )?;
    trim(&shared, automation)
}

/// Post media a run saved for the step `node`: pointed at, and the
/// library's own when it is in the library's folder.
pub fn keep_media(
    paths: &AppPaths,
    automation: &str,
    node: u32,
    account: Option<&str>,
    files: &[PathBuf],
    at: Epoch,
) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let own_root = dir(paths, automation);
    let shared = Shared::open(paths)?;
    for file in files {
        let bytes = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
        insert(
            &shared,
            &Row {
                automation,
                node,
                kind: Kind::Media,
                account,
                at,
                path: file,
                owned: file.starts_with(&own_root),
                bytes,
                digest: None,
                count: None,
            },
        )?;
    }
    trim(&shared, automation)
}

/// Removes the oldest of the library's own files until they are at most
/// [`MOST_BYTES`]. A file of the person's is never removed.
fn trim(shared: &Shared, automation: &str) -> Result<()> {
    let total: i64 = shared.library().query_row(
        "SELECT COALESCE(SUM(bytes), 0) FROM automation_library
         WHERE automation = ?1 AND owned = 1",
        params![automation],
        |row| row.get(0),
    )?;
    let mut over = u64::try_from(total).unwrap_or(0).saturating_sub(MOST_BYTES);
    if over == 0 {
        return Ok(());
    }
    let oldest: Vec<(i64, String, i64)> = {
        let mut statement = shared.library().prepare(
            "SELECT id, path, bytes FROM automation_library
             WHERE automation = ?1 AND owned = 1 ORDER BY at, id",
        )?;
        statement
            .query_map(params![automation], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<Result<_, _>>()?
    };
    for (id, path, bytes) in oldest {
        if over == 0 {
            break;
        }
        let _ = std::fs::remove_file(&path);
        shared
            .library()
            .execute("DELETE FROM automation_library WHERE id = ?1", params![id])?;
        over = over.saturating_sub(u64::try_from(bytes).unwrap_or(0));
    }
    Ok(())
}

/// Every result of the automation `id`, the newest first.
pub fn list(paths: &AppPaths, id: &str) -> Result<Vec<Kept>> {
    let Some(shared) = Shared::read_existing(paths)? else {
        return Ok(Vec::new());
    };
    let mut statement = shared.library().prepare(
        "SELECT id, node, kind, account, at, path, owned, bytes, count
         FROM automation_library WHERE automation = ?1 ORDER BY at DESC, id DESC",
    )?;
    let rows = statement
        .query_map(params![id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, u32>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, bool>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, Option<i64>>(8)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, node, kind, account, at, path, owned, bytes, count)| {
            let path = PathBuf::from(path);
            Some(Kept {
                id,
                node,
                kind: Kind::of(&kind)?,
                account,
                at: Epoch::new(at),
                available: path.is_file(),
                path,
                owned,
                bytes: u64::try_from(bytes).unwrap_or(0),
                count: count.and_then(|count| u64::try_from(count).ok()),
            })
        })
        .collect())
}

/// Removes the library of the automation `id`: its own files and its index.
pub fn forget(paths: &AppPaths, id: &str) -> Result<()> {
    let root = paths.data_dir().join("automations").join(id);
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    if paths.shared_db_file().exists() {
        Shared::open(paths)?.library().execute(
            "DELETE FROM automation_library WHERE automation = ?1",
            params![id],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_own_files_go_past_the_cap_and_the_persons_stay() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let shared = Shared::open(&paths).unwrap();
        let theirs = tmp.path().join("mine.jpg");
        std::fs::write(&theirs, b"x").unwrap();
        let own = made(&paths, "a1", "pictures").unwrap();
        let (old, young) = (own.join("old.jpg"), own.join("young.jpg"));
        std::fs::write(&old, b"x").unwrap();
        std::fs::write(&young, b"x").unwrap();
        for (path, owned, at, bytes) in [
            (&theirs, false, 1, MOST_BYTES),
            (&old, true, 2, MOST_BYTES / 2 + 1),
            (&young, true, 3, MOST_BYTES / 2),
        ] {
            insert(
                &shared,
                &Row {
                    automation: "a1",
                    node: 1,
                    kind: Kind::Picture,
                    account: None,
                    at: Epoch::new(at),
                    path,
                    owned,
                    bytes,
                    digest: None,
                    count: None,
                },
            )
            .unwrap();
        }
        trim(&shared, "a1").unwrap();
        let kept = list(&paths, "a1").unwrap();
        let paths_kept: Vec<_> = kept.iter().map(|kept| kept.path.clone()).collect();
        assert_eq!(paths_kept, [young.clone(), theirs.clone()]);
        assert!(!old.exists() && young.exists() && theirs.exists());

        std::fs::remove_file(&theirs).unwrap();
        assert!(
            !list(&paths, "a1").unwrap()[1].available,
            "gone, unavailable"
        );

        forget(&paths, "a1").unwrap();
        assert!(list(&paths, "a1").unwrap().is_empty());
        assert!(!young.exists());
    }
}
