//! Filesystem permissions, Windows DACLs, file locks, safe scratch sweeps, and
//! cautious removal/replacement primitives.

use std::path::{Path, PathBuf};

use super::paths::PathError;

/// Whether somebody holds the lock on `path`, asked **without writing
/// anything** (`snob status` and `--dry-run` promise that): `None` when
/// there is no file. Opens what is there for reading, tries the lock and
/// lets it go at once.
pub fn lock_is_held(path: &Path) -> std::io::Result<Option<bool>> {
    let file = match std::fs::OpenOptions::new().read(true).open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    match file.try_lock() {
        Ok(()) => Ok(Some(false)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(Some(true)),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

/// Whether a directory is plausible as one of ours, and so may be deleted
/// whole: a `ProjectDirs` that resolved oddly (an empty `HOME`) must not turn
/// `purge` into something far worse. Anything this tool creates sits at
/// least two levels below the root and is never the home directory.
pub fn is_safe_to_remove(dir: &Path) -> bool {
    // Rejects `/`, `C:\`, `/data` and `C:\data` alike.
    if dir.parent().is_none_or(|parent| parent.parent().is_none()) {
        return false;
    }

    match directories::BaseDirs::new() {
        Some(base) => dir != base.home_dir(),
        None => true,
    }
}

/// Removes what earlier runs left in the scratch directory, by age: a
/// process id is reused, and nothing else cleans up after a killed process.
/// `older_than` is generous; every failure is ignored.
///
/// **It walks only a root that is this user's own.** The root sits at a
/// predictable name in a directory anybody can write to, and the sweep runs
/// before [`create_fresh_scratch_dir`] refuses a foreign one. On Unix the
/// root is opened without following a link and the descriptor is asked
/// whether it is a directory, the effective user's and closed to everybody
/// else ([`own_private_dir`]); on Linux the walk goes through
/// `/proc/self/fd`, so it is of the directory that was checked. Windows
/// keeps the link check alone: its temporary directory is the user's own.
pub fn sweep_old_scratch(root: &Path, older_than: std::time::Duration) {
    let Some(walk) = ScratchWalk::of(root) else {
        return; // nothing has ever run, which is the common case
    };
    let Ok(entries) = std::fs::read_dir(&walk.path) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        // `DirEntry::metadata` does not follow a link, and `remove_dir_all`
        // removes a link as itself, so an entry is never reached through.
        let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        if now
            .duration_since(modified)
            .is_ok_and(|age| age > older_than)
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The scratch root as [`sweep_old_scratch`] may walk it, or `None` when it
/// must not be walked at all.
struct ScratchWalk {
    /// The path the walk reads and removes through.
    path: PathBuf,
    /// Held open for the walk, so `/proc/self/fd/<n>` in `path` keeps naming
    /// the directory that was checked.
    #[cfg(unix)]
    _held: std::fs::File,
}

impl ScratchWalk {
    #[cfg(unix)]
    fn of(root: &Path) -> Option<Self> {
        let (held, found) = own_private_dir(root).ok()?;
        let path = through_descriptor(&held, &found).unwrap_or_else(|| root.to_path_buf());
        Some(Self { path, _held: held })
    }

    /// Never through a link at the root: `read_dir` follows one, and the root
    /// could be a link into somebody's home with everything in it older than
    /// the cutoff. A link is left alone here; creating the scratch afterwards
    /// removes it as a link, the same as at the leaf.
    #[cfg(not(unix))]
    fn of(root: &Path) -> Option<Self> {
        let found = std::fs::symlink_metadata(root).ok()?;
        found.is_dir().then(|| Self {
            path: root.to_path_buf(),
        })
    }
}

/// Opens `dir` without following a link at its name, and answers the
/// descriptor with what `fstat` read from it, if it is a real directory. A
/// name swapped afterwards does not move the check.
#[cfg(unix)]
fn open_dir(dir: &Path) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    use std::os::unix::fs::OpenOptionsExt as _;

    let held = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(dir)?;
    let found = held.metadata()?;
    if !found.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotADirectory,
            "it is not a directory",
        ));
    }
    Ok((held, found))
}

/// An `Err` of kind `PermissionDenied` unless what `found` describes is owned
/// by the user `me`.
#[cfg(unix)]
fn owned_by(found: &std::fs::Metadata, me: u32) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt as _;

    if found.uid() != me {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "it belongs to another account",
        ));
    }
    Ok(())
}

/// The effective user of this process.
#[cfg(unix)]
fn effective_user() -> u32 {
    // SAFETY: `geteuid` takes no argument, touches no memory of ours and
    // cannot fail.
    unsafe { libc::geteuid() }
}

/// [`open_dir`], provided the directory is the effective user's own; an
/// `Err` of kind `PermissionDenied` for one that is somebody else's.
#[cfg(unix)]
fn own_dir(dir: &Path) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    let (held, found) = open_dir(dir)?;
    owned_by(&found, effective_user())?;
    Ok((held, found))
}

/// [`own_dir`], and also closed to everybody else: no group or other bits,
/// which is what [`create_private_root`] leaves it. A root this user owns but
/// left open may hold entries somebody else put there, so it is not walked.
#[cfg(unix)]
fn own_private_dir(dir: &Path) -> std::io::Result<(std::fs::File, std::fs::Metadata)> {
    use std::os::unix::fs::MetadataExt as _;

    let (held, found) = own_dir(dir)?;
    if found.mode() & 0o077 != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "it is open to other accounts",
        ));
    }
    Ok((held, found))
}

/// The path that reaches the directory `held` is open on, rather than
/// whatever is at its name now: `/proc/self/fd/<n>` is a link the kernel
/// resolves to the open directory itself. Taken only when what it reaches is
/// the same directory (`st_dev` and `st_ino`), so a `/proc` that is missing,
/// or mounted so as to hide it, falls back to the name.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn through_descriptor(held: &std::fs::File, found: &std::fs::Metadata) -> Option<PathBuf> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::MetadataExt as _;

    let path = PathBuf::from(format!("/proc/self/fd/{}", held.as_raw_fd()));
    let seen = std::fs::metadata(&path).ok()?;
    (seen.dev() == found.dev() && seen.ino() == found.ino()).then_some(path)
}

/// No `/proc` to go through: the walk goes by the name.
#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
fn through_descriptor(_held: &std::fs::File, _found: &std::fs::Metadata) -> Option<PathBuf> {
    None
}

/// Replaces `path` with `contents` by way of `temporary`, written whole
/// ([`write_new_private`]) and renamed over it, so a reader never sees half
/// a file. The error carries the path of the step that failed.
pub fn replace_private(
    path: &Path,
    temporary: &Path,
    contents: &[u8],
) -> Result<(), (PathBuf, std::io::Error)> {
    write_new_private(temporary, contents).map_err(|e| (temporary.to_path_buf(), e))?;
    std::fs::rename(temporary, path).map_err(|e| (path.to_path_buf(), e))
}

/// [`replace_private`] for a file two processes may save at once (a session,
/// `watch.toml`): one writer at a time, under a lock on `<temporary>.lock`.
///
/// Unlocked, a second writer removes the first's temporary and makes its own,
/// the first moves that one into place half written, and the second fails on
/// a temporary that is gone. **A lock, not a temporary of each writer's
/// own**: with its one name, what a killed writer leaves (for a session, the
/// cookie) is removed by the next save and by a sign-out, where names of
/// their own would pile up with nobody able to say which are dead.
pub fn replace_private_alone(
    path: &Path,
    temporary: &Path,
    contents: &[u8],
) -> Result<(), (PathBuf, std::io::Error)> {
    let mut lock = temporary.as_os_str().to_owned();
    lock.push(".lock");
    let lock = PathBuf::from(lock);
    let _held = lock_file(&lock).map_err(|e| (lock.clone(), e))?;
    replace_private(path, temporary, contents)
}

/// Opens `path`, creating it empty when it is not there, and takes an
/// exclusive lock on it that lasts until the returned file is dropped.
///
/// Bind the result to a name for as long as the lock has to hold: `let _ =`
/// drops the file, and the lock with it, at once.
pub fn lock_file(path: &Path) -> std::io::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

/// [`lock_file`] that does not wait: `None` when another holder has the lock,
/// in this process or another, and the lock otherwise, held until the file is
/// dropped.
pub fn try_lock_file(path: &Path) -> std::io::Result<Option<std::fs::File>> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

/// Creates a file only its owner can read, at exactly this name, synced to
/// disk before returning.
///
/// - What a failed run left is removed first, so `create_new` works at a
///   fixed name.
/// - `create_new`, never `create`: an existing file keeps the permissions it
///   had, and a link planted while the directory was lax would be followed.
/// - On Unix the mode is set **at creation**: a later chmod leaves a window.
/// - `sync_all`, or a rename could put a file in place with its contents
///   still in the page cache.
pub(crate) fn write_new_private(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let _ = std::fs::remove_file(path);
    let mut file = options.open(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

/// Creates the directory and restricts it to its owner: `0700` on Unix; on
/// Windows a protected DACL (inheritance stopped, not added to) with one
/// entry, for this user, since the ACL inherited from `%LOCALAPPDATA%`
/// limits nothing where the profile's is not the default. Administrators
/// and `SYSTEM` are not listed: they can take ownership anyway.
///
/// **A failure is an error, not a warning**: the database and the browser
/// profile are the follower history and a live session in the clear.
pub fn create_private_dir(dir: &Path) -> Result<(), PathError> {
    std::fs::create_dir_all(dir).map_err(|source| PathError::Create {
        path: dir.to_path_buf(),
        source,
    })?;
    restrict_to_this_account(dir)
}

/// Where the parent of a fresh directory sits ([`create_fresh_private_dir`],
/// [`create_fresh_scratch_dir`]), which is who could have made a directory at
/// its name before this run did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Root {
    /// The scratch root, at a predictable name in a temporary directory
    /// anybody can write to (`/tmp`, wherever `$XDG_RUNTIME_DIR` is unset):
    /// a directory found there must be this account's own.
    Shared,
    /// A directory under the data directory, which only this account can
    /// enter, or the data directory itself. **A link found at such a name is
    /// the person's own** (a data directory moved to another disk), so it is
    /// followed and what it reaches made private. The owner is not asked: a
    /// filesystem may report a wrong one (NFSv4 with broken id mapping, sshfs
    /// without `idmap=user`) while letting this account change the mode.
    Private,
}

/// Creates and restricts the parent of a fresh directory: a
/// [`Root::Private`] name with [`create_private_dir`], and the
/// [`Root::Shared`] name, which somebody else can predict, without ever
/// following a link.
///
/// The shared name is the scratch root, which [`sweep_old_scratch`] walks
/// with `remove_dir_all`: `create_dir_all` answers `Ok` over a planted link,
/// and the `0700` would land on whatever it points at. A link or a stray
/// file there is removed as itself; a real directory is kept (it holds other
/// runs' scratch), and refused when it is somebody else's.
///
/// On Unix the `0700` goes on through a descriptor opened without following
/// a link ([`open_dir`]), never through the name again, and the descriptor
/// is asked who owns it, so a planted directory is refused even for root.
fn create_private_root(dir: &Path, root: Root) -> Result<(), PathError> {
    if root == Root::Private {
        return create_private_dir(dir);
    }
    #[cfg(unix)]
    {
        create_shared_root_as(dir, effective_user())
    }
    #[cfg(not(unix))]
    {
        // Windows' temporary directory is the user's own, so nobody else
        // could have made the scratch root there either; a link or a
        // junction found at its name is still taken away, not followed.
        create_root_entry(dir)?;
        restrict_to_this_account(dir)
    }
}

/// The first half of [`create_private_root`] at the [`Root::Shared`] name: a
/// real directory at the name, whatever was there before it. **Never for a
/// [`Root::Private`] name**, where what it removes is the person's own link.
fn create_root_entry(dir: &Path) -> Result<(), PathError> {
    let create = |source| PathError::Create {
        path: dir.to_path_buf(),
        source,
    };
    if let Err(e) = std::fs::create_dir(dir) {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(create(e));
        }
        // `symlink_metadata` does not follow, so a link is seen as a link.
        let found = std::fs::symlink_metadata(dir).map_err(create)?;
        if !found.is_dir() {
            remove_entry(dir, &found).map_err(create)?;
            std::fs::create_dir(dir).map_err(create)?;
        }
    }
    Ok(())
}

/// [`create_private_root`] at the [`Root::Shared`] name for the user `me`,
/// which a test can make somebody the filesystem does not report as the
/// owner.
#[cfg(unix)]
fn create_shared_root_as(dir: &Path, me: u32) -> Result<(), PathError> {
    use std::os::unix::fs::PermissionsExt as _;

    create_root_entry(dir)?;
    let not_private = |e: std::io::Error| PathError::NotPrivate {
        path: dir.to_path_buf(),
        detail: e.to_string(),
    };
    let (held, found) = open_dir(dir).map_err(not_private)?;
    owned_by(&found, me).map_err(not_private)?;
    held.set_permissions(std::fs::Permissions::from_mode(0o700))
        .map_err(not_private)
}

/// Creates a private directory that **did not exist a moment ago**, under a
/// parent in the data directory that is made private first. For a name
/// somebody else can predict, such as one with the process id:
/// [`create_private_dir`] would adopt whatever is at the path, a link
/// included. The scratch, outside the data directory, is
/// [`create_fresh_scratch_dir`].
pub fn create_fresh_private_dir(dir: &Path) -> Result<(), PathError> {
    create_fresh(dir, Root::Private)
}

/// [`create_fresh_private_dir`] for the scratch, whose root sits at a
/// predictable name in a temporary directory anybody can write to: a
/// `run-<pid>` planted there as a link would choose where a run writes every
/// story it fetches.
///
/// The parent is created and restricted first ([`create_private_root`],
/// [`Root::Shared`]), and the leaf is made with `create_dir`, which fails
/// rather than adopts. What is already there (an earlier run's directory
/// under a reused process id) is removed, a link as the link itself, and the
/// creation tried once more.
pub fn create_fresh_scratch_dir(dir: &Path) -> Result<(), PathError> {
    create_fresh(dir, Root::Shared)
}

/// What [`create_fresh_private_dir`] and [`create_fresh_scratch_dir`] share.
fn create_fresh(dir: &Path, root: Root) -> Result<(), PathError> {
    let create = |source| PathError::Create {
        path: dir.to_path_buf(),
        source,
    };
    if let Some(parent) = dir.parent() {
        create_private_root(parent, root)?;
    }
    if let Err(e) = std::fs::create_dir(dir) {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(create(e));
        }
        remove_tree(dir).map_err(create)?;
        std::fs::create_dir(dir).map_err(create)?;
    }
    restrict_to_this_account(dir)
}

/// Removes a directory tree, or a link found at the name as the link itself:
/// `purge` reaches the scratch root in the shared temporary directory, and
/// what a planted link points at is left alone.
pub fn remove_tree(dir: &Path) -> std::io::Result<()> {
    let found = std::fs::symlink_metadata(dir)?;
    if found.is_dir() {
        std::fs::remove_dir_all(dir)
    } else {
        remove_entry(dir, &found)
    }
}

/// Removes an entry already judged not to be a real directory, as itself, by
/// the metadata the caller read: whatever appears at the name in between, no
/// directory's contents are removed.
fn remove_entry(dir: &Path, found: &std::fs::Metadata) -> std::io::Result<()> {
    if is_link_to_a_directory(found) {
        std::fs::remove_dir(dir)
    } else {
        std::fs::remove_file(dir)
    }
}

/// [`remove_tree`], tried a few times over a few seconds; a tree already
/// gone is removed. For a browser profile: Windows keeps a directory while a
/// handle inside it is open.
pub fn remove_tree_patiently(dir: &Path) -> std::io::Result<()> {
    patiently(|| match remove_tree(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    })
}

/// A rename, tried the way [`remove_tree_patiently`] tries a removal.
pub fn rename_patiently(from: &Path, to: &Path) -> std::io::Result<()> {
    patiently(|| std::fs::rename(from, to))
}

/// Ten attempts over about five seconds. Blocks the thread, so a caller on an
/// async runtime whose workers are all needed runs it off them. Nothing is
/// retried once the name is not there: that does not wait itself away.
fn patiently(mut attempt: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let mut tries = 0u64;
    loop {
        match attempt() {
            Ok(()) => return Ok(()),
            Err(e) if tries == 9 || e.kind() == std::io::ErrorKind::NotFound => return Err(e),
            Err(_) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100 * tries));
            }
        }
    }
}

/// Whether a directory entry is a link whose target is a directory, which
/// only Windows tells apart: it goes with `RemoveDirectory`, and `DeleteFile`
/// answers `ERROR_ACCESS_DENIED` on it.
fn is_link_to_a_directory(found: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt as _;
        found.file_type().is_symlink_dir()
    }
    #[cfg(not(windows))]
    {
        let _ = found;
        false
    }
}

/// Makes `dir`, private, only when its parent is there: `false`, and nothing
/// made, when it is not. Never `create_dir_all`, which would make a parent a
/// `purge` removed again.
pub(crate) fn create_private_inside(dir: &Path) -> Result<bool, PathError> {
    match std::fs::create_dir(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && dir.is_dir() => {}
        Err(source) => {
            return Err(PathError::Create {
                path: dir.to_path_buf(),
                source,
            });
        }
    }
    restrict_to_this_account(dir)?;
    Ok(true)
}

/// The half of [`create_private_dir`] that makes the directory private.
pub(crate) fn restrict_to_this_account(dir: &Path) -> Result<(), PathError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(dir, perms).map_err(|source| PathError::NotPrivate {
            path: dir.to_path_buf(),
            detail: source.to_string(),
        })?;
    }

    #[cfg(windows)]
    windows_acl::restrict_to_owner(dir)?;
    #[cfg(windows)]
    keep_out_of_the_search_index(dir);

    Ok(())
}

/// Marks a directory so that Windows Search does not index what is inside:
/// a query against the live index returned files out of the browser profile.
/// `FILE_ATTRIBUTE_NOT_CONTENT_INDEXED` is inherited by files created inside
/// afterwards, so it is set once, at creation. Failure is ignored: this is
/// defense in depth on top of the ACL.
#[cfg(windows)]
fn keep_out_of_the_search_index(dir: &Path) {
    use std::os::windows::ffi::OsStrExt;

    let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    wide.push(0);

    // SAFETY: `SetFileAttributesW` reads a null-terminated wide string and
    // returns a boolean. The buffer above is null-terminated and outlives the
    // call, and the attribute value is a documented constant. Microsoft
    // documents that it does not clear other attributes when the value is
    // combined, so the directory bit is preserved by reading first.
    unsafe {
        let existing = windows_sys::Win32::Storage::FileSystem::GetFileAttributesW(wide.as_ptr());
        if existing == windows_sys::Win32::Storage::FileSystem::INVALID_FILE_ATTRIBUTES {
            return;
        }
        windows_sys::Win32::Storage::FileSystem::SetFileAttributesW(
            wide.as_ptr(),
            existing | windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NOT_CONTENT_INDEXED,
        );
    }
}

/// Giving a directory a DACL that names only the user running this process:
/// protected, with exactly one entry, which
/// `the_data_directory_is_not_readable_by_other_accounts` reads back. The
/// user and the ACL are [`crate::store::windows_user`]'s.
#[cfg(windows)]
mod windows_acl {
    use std::collections::BTreeSet;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        GetNamedSecurityInfoW, SE_FILE_OBJECT, SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION, AclSizeInformation, CONTAINER_INHERIT_ACE,
        DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation,
        GetSecurityDescriptorControl, OBJECT_INHERIT_ACE, PROTECTED_DACL_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED, SECURITY_DESCRIPTOR_CONTROL,
    };
    use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;

    use super::PathError;
    use crate::store::windows_user::{OneUserAcl, User};

    /// What the entry hands on: to the directories and the files inside,
    /// because the point is the database and the browser profile rather than
    /// the folder itself.
    const INHERITANCE: u32 = CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE;

    /// `ACCESS_ALLOWED_ACE_TYPE`, as an entry's header spells it.
    const ACCESS_ALLOWED: u8 = 0;

    /// The directories this process has already given the DACL.
    ///
    /// `SetNamedSecurityInfoW` hands the entry on to everything already
    /// inside, whether or not anything changes: about 0.75 s for a tree of
    /// 5,000 files (Windows 11, 2026-11-14), and one command asks for the
    /// data directory several times. So that walk is paid once a process for
    /// each directory, and a later call only reads the DACL back
    /// ([`is_owners_alone`]): a directory removed and made again since
    /// inherits its parent's, is not read as private, and is written again.
    static RESTRICTED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

    fn failed(dir: &Path, what: &str, error: std::io::Error) -> PathError {
        PathError::NotPrivate {
            path: dir.to_path_buf(),
            detail: format!("{what} failed: {error}"),
        }
    }

    pub(super) fn restrict_to_owner(dir: &Path) -> Result<(), PathError> {
        let user = User::this_process().map_err(|e| failed(dir, "reading this user", e))?;
        let mut wide: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let restricted = || RESTRICTED.lock().unwrap_or_else(|e| e.into_inner());
        if restricted().contains(dir) && is_owners_alone(&mut wide, &user) {
            return Ok(());
        }

        let mut acl =
            OneUserAcl::new(&user, INHERITANCE).map_err(|e| failed(dir, "building the ACL", e))?;

        // `PROTECTED_DACL_SECURITY_INFORMATION` is the half that matters:
        // without it the inherited entries stay.
        //
        // SAFETY: a null-terminated path, and an ACL that outlives the call.
        let set = unsafe {
            SetNamedSecurityInfoW(
                wide.as_mut_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                acl.as_ptr(),
                std::ptr::null_mut(),
            )
        };
        if set != 0 {
            return Err(PathError::NotPrivate {
                path: dir.to_path_buf(),
                detail: format!("SetNamedSecurityInfo failed: Windows error {set}"),
            });
        }
        restricted().insert(dir.to_path_buf());
        Ok(())
    }

    /// Whether the DACL of the directory `wide` names is the one
    /// [`restrict_to_owner`] writes: protected, and one entry of its own that
    /// allows `user` everything and is handed on to what is inside. `false`
    /// for anything else and for whatever cannot be read, which is then
    /// written again.
    fn is_owners_alone(wide: &mut [u16], user: &User) -> bool {
        let mut acl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: a null-terminated path and out-parameters; the descriptor,
        // which `acl` points into, is freed below.
        let read = unsafe {
            GetNamedSecurityInfoW(
                wide.as_mut_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut acl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if read != 0 {
            return false;
        }

        let mut control: SECURITY_DESCRIPTOR_CONTROL = 0;
        let mut revision: u32 = 0;
        let mut sizes = ACL_SIZE_INFORMATION {
            AceCount: 0,
            AclBytesInUse: 0,
            AclBytesFree: 0,
        };
        let mut entry: *mut std::ffi::c_void = std::ptr::null_mut();
        // SAFETY: `descriptor` is the one just read and `acl`, checked not to
        // be null (no DACL at all lets everybody in), points into it; both
        // live until the `LocalFree` below. The out-parameters are locals of
        // the types asked for. Entry 0 is asked for only of an ACL that says
        // it has one, and is read as an allowed entry (its header, the mask,
        // then the SID) only once its header says it is one.
        let ours = unsafe {
            !acl.is_null()
                && GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) != 0
                && control & SE_DACL_PROTECTED != 0
                && GetAclInformation(
                    acl,
                    (&raw mut sizes).cast(),
                    std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                    AclSizeInformation,
                ) != 0
                && sizes.AceCount == 1
                && GetAce(acl, 0, &mut entry) != 0
                && {
                    let allowed = entry.cast::<ACCESS_ALLOWED_ACE>();
                    (*allowed).Header.AceType == ACCESS_ALLOWED
                        && u32::from((*allowed).Header.AceFlags) == INHERITANCE
                        && (*allowed).Mask == FILE_ALL_ACCESS
                        && EqualSid((&raw mut (*allowed).SidStart).cast(), user.sid()) != 0
                }
        };
        // SAFETY: the descriptor the read produced, freed once.
        unsafe { LocalFree(descriptor) };
        ours
    }

    /// [`is_owners_alone`] for this process's user, by the directory's path.
    #[cfg(test)]
    pub(super) fn reads_as_private(dir: &Path) -> bool {
        let mut wide: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let user = User::this_process().expect("this process has a token");
        is_owners_alone(&mut wide, &user)
    }

    /// What the directory's DACL actually says, for the test that reads it
    /// back. Returns whether the DACL is protected, and every SID in it.
    #[cfg(test)]
    pub(super) fn describe(dir: &Path) -> (bool, Vec<String>) {
        use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
        use windows_sys::Win32::Security::{ACE_HEADER, PSID};

        let mut wide: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut acl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = std::ptr::null_mut();

        // SAFETY: a null-terminated path and out-parameters; the descriptor is
        // freed below.
        let read = unsafe {
            GetNamedSecurityInfoW(
                wide.as_mut_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut acl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        assert_eq!(read, 0, "GetNamedSecurityInfo failed");

        let mut control: SECURITY_DESCRIPTOR_CONTROL = 0;
        let mut revision: u32 = 0;
        // SAFETY: a descriptor the call above produced.
        unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) };
        let protected = control & SE_DACL_PROTECTED != 0;

        // SAFETY: an out parameter of three integers, which `GetAclInformation`
        // fills below; all-zero is a valid starting value for every one of them.
        let mut sizes: ACL_SIZE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the ACL points into the descriptor, which is still alive.
        unsafe {
            GetAclInformation(
                acl,
                &mut sizes as *mut _ as *mut std::ffi::c_void,
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        };

        let mut sids = Vec::new();
        for index in 0..sizes.AceCount {
            let mut ace: *mut std::ffi::c_void = std::ptr::null_mut();
            // SAFETY: index is below the count the ACL just reported.
            if unsafe { GetAce(acl, index, &mut ace) } == 0 {
                continue;
            }
            // Every ACE type this can produce puts its SID immediately after
            // the access mask, which is one `u32` past the header.
            //
            // SAFETY: the layout of an access-allowed ACE.
            let sid = unsafe {
                (ace as *const u8)
                    .add(std::mem::size_of::<ACE_HEADER>() + std::mem::size_of::<u32>())
                    as PSID
            };
            let mut text: *mut u16 = std::ptr::null_mut();
            // SAFETY: a SID inside the descriptor, and an out-parameter freed
            // immediately after it is read.
            unsafe {
                if ConvertSidToStringSidW(sid, &mut text) != 0 {
                    let mut length = 0;
                    while *text.add(length) != 0 {
                        length += 1;
                    }
                    sids.push(String::from_utf16_lossy(std::slice::from_raw_parts(
                        text, length,
                    )));
                    LocalFree(text as *mut std::ffi::c_void);
                }
            }
        }

        // SAFETY: the descriptor the read produced, freed once.
        unsafe { LocalFree(descriptor) };
        (protected, sids)
    }

    /// This process's user, as a string SID, so a test can compare.
    #[cfg(test)]
    pub(super) fn current_user_sid() -> String {
        use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;

        let user = User::this_process().expect("this process has a token");
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: a SID this function owns, and an out-parameter freed after
        // it is read.
        unsafe {
            assert_ne!(ConvertSidToStringSidW(user.sid(), &mut text), 0);
            let mut length = 0;
            while *text.add(length) != 0 {
                length += 1;
            }
            let out = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
            LocalFree(text as *mut std::ffi::c_void);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::paths::AppPaths;

    /// A lock somebody holds is refused at once rather than waited for, by a
    /// second handle in the same process as by another process, and is free
    /// again once its holder lets go.
    #[test]
    fn a_held_lock_is_refused_without_waiting_and_free_once_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("spend.lock");
        let held = try_lock_file(&path).unwrap().expect("nobody holds it yet");
        assert!(try_lock_file(&path).unwrap().is_none(), "it is held");
        drop(held);
        assert!(try_lock_file(&path).unwrap().is_some(), "it was let go");
    }

    /// Asking whether a job is running creates nothing: a missing lock file
    /// is "nobody", and a present one is held or not without being changed.
    #[test]
    fn liveness_is_read_without_creating_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lock");
        assert_eq!(lock_is_held(&path).unwrap(), None);
        assert!(!path.exists(), "asking made the file");

        let held = try_lock_file(&path).unwrap().expect("nobody holds it yet");
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(lock_is_held(&path).unwrap(), Some(true));
        drop(held);
        assert_eq!(lock_is_held(&path).unwrap(), Some(false));
        // And asking took nothing: the lock is still there to be had.
        assert!(try_lock_file(&path).unwrap().is_some());
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            before
        );
    }

    /// The sweep takes what is old and leaves what is not. Both halves matter:
    /// deleting a live run's directory takes the file out from under the viewer
    /// it was just handed to.
    #[test]
    fn the_sweep_takes_the_abandoned_and_leaves_the_living() {
        let tmp = tempfile::tempdir().unwrap();
        // Made the way every run makes it: the sweep walks no other kind.
        let root = tmp.path().join("snob-ig-stories");
        create_private_root(&root, Root::Shared).unwrap();
        let old = root.join("run-old");
        let fresh = root.join("run-fresh");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&fresh).unwrap();
        std::fs::write(old.join("story.jpg"), b"x").unwrap();

        // Zero, so everything already on disk counts as abandoned; then a
        // generous one, so nothing does. Testing it this way rather than by
        // waiting keeps the suite off the wall clock.
        sweep_old_scratch(&root, std::time::Duration::ZERO);
        assert!(!old.exists(), "an abandoned directory should have gone");

        std::fs::create_dir_all(&fresh).unwrap();
        sweep_old_scratch(&root, std::time::Duration::from_secs(3600));
        assert!(fresh.exists(), "a live directory must be left alone");
    }

    /// A root this account owns but left open to others may hold entries
    /// somebody else put there, and is not walked: what was planted in it is
    /// theirs to swap for a link between the look and the removal.
    #[cfg(unix)]
    #[test]
    fn the_sweep_walks_no_root_that_is_open_to_other_accounts() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("snob-ig-stories");
        let old = root.join("run-old");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o777)).unwrap();

        sweep_old_scratch(&root, std::time::Duration::ZERO);
        assert!(old.exists(), "a root open to others was walked");

        // Closed again, the same root is swept: the refusal was the mode.
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        sweep_old_scratch(&root, std::time::Duration::ZERO);
        assert!(
            !old.exists(),
            "a private root of this account's was not swept"
        );
    }

    /// A link planted at the root's name is not walked, whatever it points
    /// at: this account's home has plenty in it older than the cutoff.
    #[cfg(unix)]
    #[test]
    fn the_sweep_never_walks_through_a_link_at_the_root() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir(home.join("documents")).unwrap();
        let root = tmp.path().join("snob-ig-stories");
        std::os::unix::fs::symlink(&home, &root).unwrap();

        sweep_old_scratch(&root, std::time::Duration::ZERO);
        assert!(
            home.join("documents").exists(),
            "the sweep followed the link"
        );
    }

    /// On Linux the walk goes through the descriptor that was checked, so a
    /// name renamed away and replaced by a link after the check still walks
    /// the directory the check was about.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn the_sweep_walks_the_directory_it_checked_not_what_the_name_became() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("snob-ig-stories");
        create_private_root(&root, Root::Shared).unwrap();
        std::fs::create_dir(root.join("run-ours")).unwrap();
        let home = tmp.path().join("home");
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir(home.join("documents")).unwrap();

        let walk = ScratchWalk::of(&root).expect("a private root of ours is walked");
        assert!(
            walk.path.starts_with("/proc/self/fd"),
            "{}",
            walk.path.display()
        );

        std::fs::rename(&root, tmp.path().join("moved")).unwrap();
        std::os::unix::fs::symlink(&home, &root).unwrap();
        let seen: Vec<_> = std::fs::read_dir(&walk.path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(seen, vec![std::ffi::OsString::from("run-ours")]);
    }

    /// A root that does not exist is not an error. It is the common case: the
    /// first run of `snob stories` on a machine.
    #[test]
    fn sweeping_a_root_nothing_has_created_is_quiet() {
        sweep_old_scratch(
            Path::new("/nonexistent-snob-scratch"),
            std::time::Duration::ZERO,
        );
    }

    /// The data directory is limited to this account, and says so to the
    /// operating system rather than in a comment.
    ///
    /// Two things are read back, and the first is the one that is easy to lose:
    /// the DACL has to be **protected**, because a DACL set without that flag
    /// keeps every inherited entry and the exposure is exactly those entries.
    /// The second is that the only account named is this one.
    #[cfg(windows)]
    #[test]
    fn the_data_directory_is_not_readable_by_other_accounts() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();

        let (protected, sids) = windows_acl::describe(paths.data_dir());
        assert!(
            protected,
            "the DACL is not protected, so whatever the profile grants still applies"
        );
        assert_eq!(
            sids,
            vec![windows_acl::current_user_sid()],
            "somebody other than this account is named in the directory's DACL"
        );
    }

    /// Two processes saving one file at once (a session the browser rotated,
    /// written back by a command and by the monitor) each go through the one
    /// temporary. Unlocked, one removed the other's and the other moved a
    /// half-written file into place; a reader must only ever find a whole
    /// one, and no writer may fail.
    #[test]
    fn two_writers_of_one_file_never_leave_half_of_one() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("session.json");
        let temporary = tmp.path().join(".session.json.tmp");
        let whole = |byte: u8| vec![byte; 64 * 1024];

        std::thread::scope(|scope| {
            let writers: Vec<_> = b"ab"
                .iter()
                .map(|&byte| {
                    let (path, temporary) = (&path, &temporary);
                    scope.spawn(move || {
                        for _ in 0..40 {
                            replace_private_alone(path, temporary, &whole(byte))
                                .unwrap_or_else(|(at, e)| panic!("{}: {e}", at.display()));
                        }
                    })
                })
                .collect();
            while writers.iter().any(|writer| !writer.is_finished()) {
                if let Ok(read) = std::fs::read(&path) {
                    assert!(
                        read == whole(b'a') || read == whole(b'b'),
                        "half a file was in place: {} bytes",
                        read.len()
                    );
                }
            }
        });
        assert!(!temporary.exists(), "a temporary was left behind");
    }

    /// The DACL is written once a process for each directory and only read
    /// back after that. A directory removed and made again at the same name
    /// inherits whatever its parent grants: the read has to see that it is
    /// not the one written, or the skip would leave it open.
    #[cfg(windows)]
    #[test]
    fn a_directory_made_again_is_restricted_again() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("data");

        create_private_dir(&dir).unwrap();
        assert!(
            windows_acl::reads_as_private(&dir),
            "the DACL just written is not read back as the one written, so every call \
             would write it again"
        );

        std::fs::remove_dir(&dir).unwrap();
        std::fs::create_dir(&dir).unwrap();
        assert!(
            !windows_acl::reads_as_private(&dir),
            "a directory with the DACL it inherited reads as private"
        );

        create_private_dir(&dir).unwrap();
        let (protected, sids) = windows_acl::describe(&dir);
        assert!(protected, "the directory made again kept what it inherited");
        assert_eq!(sids, vec![windows_acl::current_user_sid()]);
    }

    /// A scratch directory with a guessable name is never adopted.
    ///
    /// The planted entry is a symbolic link to a directory of the victim's
    /// own. `create_dir_all` answers `Ok` on it and the permissions land on the
    /// target, and every story fetched afterwards would be written wherever the
    /// link points. The fresh variant removes the link as a link -- the target
    /// is untouched -- and makes a real directory.
    #[test]
    fn a_planted_link_under_the_scratch_name_is_replaced_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("theirs.txt"), b"untouched").unwrap();

        let root = tmp.path().join("snob-ig-stories");
        std::fs::create_dir(&root).unwrap();
        let leaf = root.join("run-1234");
        #[cfg(unix)]
        let planted = std::os::unix::fs::symlink(&elsewhere, &leaf).is_ok();
        // A link to a directory needs a privilege on Windows that a test
        // runner does not always have; without it the case is a leftover
        // directory, which the second half covers.
        #[cfg(windows)]
        let planted = std::os::windows::fs::symlink_dir(&elsewhere, &leaf).is_ok();

        create_fresh_scratch_dir(&leaf).unwrap();

        let made = std::fs::symlink_metadata(&leaf).unwrap();
        assert!(made.is_dir() && !made.is_symlink(), "a link was adopted");
        assert!(
            elsewhere.join("theirs.txt").exists(),
            "removing the link must not reach through it"
        );
        let _ = planted;

        // An earlier run's directory under a reused process id is replaced,
        // and what it held does not survive into the new run.
        std::fs::write(leaf.join("stale.jpg"), b"x").unwrap();
        create_fresh_scratch_dir(&leaf).unwrap();
        assert!(!leaf.join("stale.jpg").exists());
        assert!(leaf.is_dir());
    }

    /// The parent is made private before the leaf, so on a first run nobody
    /// else can put an entry inside it.
    #[cfg(unix)]
    #[test]
    fn the_scratch_root_is_private_too() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let leaf = tmp.path().join("snob-ig-stories").join("run-1");
        create_fresh_scratch_dir(&leaf).unwrap();
        for dir in [leaf.parent().unwrap(), leaf.as_path()] {
            let mode = std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{}", dir.display());
        }
    }

    /// A filesystem may report an owner other than the account that can
    /// change the mode there. Under the data directory, which nobody else can
    /// enter, the parent is not asked who owns it, so a login is not refused
    /// on such a home; the scratch root, at a name anybody could take first,
    /// still is.
    #[cfg(unix)]
    #[test]
    fn only_the_scratch_root_is_refused_for_an_owner_that_is_not_this_account() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let somebody_else = effective_user().wrapping_add(1);

        let profiles = tmp.path().join("browser-profile");
        create_private_root(&profiles, Root::Private).unwrap();
        let mode = std::fs::metadata(&profiles).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);

        let scratch = tmp.path().join("snob-ig-stories");
        std::fs::create_dir(&scratch).unwrap();
        std::fs::set_permissions(&scratch, std::fs::Permissions::from_mode(0o755)).unwrap();
        let refused = create_shared_root_as(&scratch, somebody_else);
        assert!(
            matches!(refused, Err(PathError::NotPrivate { .. })),
            "{refused:?}"
        );
        let mode = std::fs::metadata(&scratch).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755, "a refused root was made private");

        // As the account it is, the same root is made private.
        create_shared_root_as(&scratch, effective_user()).unwrap();
        let mode = std::fs::metadata(&scratch).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    /// A data directory (or a directory of browser profiles) the person
    /// moved to another disk and linked back is theirs: a fresh directory
    /// under it is made through the link, which is still there afterwards,
    /// and what it reaches is made private. Removing it would leave every
    /// later run an empty directory, with no sessions and no databases.
    #[cfg(unix)]
    #[test]
    fn a_linked_data_directory_is_kept_and_a_fresh_directory_made_through_it() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let moved = tmp.path().join("big-disk").join("snob-ig");
        std::fs::create_dir_all(&moved).unwrap();
        std::fs::set_permissions(&moved, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(moved.join("accounts.toml"), b"kept").unwrap();
        let data = tmp.path().join("snob-ig");
        std::os::unix::fs::symlink(&moved, &data).unwrap();

        let probe = data.join("browser-probe-1-0");
        create_fresh_private_dir(&probe).unwrap();

        let found = std::fs::symlink_metadata(&data).unwrap();
        assert!(found.is_symlink(), "the person's link was taken away");
        assert_eq!(std::fs::read(moved.join("accounts.toml")).unwrap(), b"kept");
        assert!(
            moved.join("browser-probe-1-0").is_dir(),
            "not made through the link"
        );
        let mode = std::fs::metadata(&moved).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "what the link reaches was left open");
    }

    /// A failed replacement names the step that failed: the temporary when it
    /// could not be written, the file itself when the rename could not land.
    #[test]
    fn a_failed_replacement_names_the_path_that_failed() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("file.toml");
        let temporary = tmp.path().join("file.toml.new");

        std::fs::create_dir(&temporary).unwrap();
        let (failed, _) = replace_private(&path, &temporary, b"x").unwrap_err();
        assert_eq!(failed, temporary);
        std::fs::remove_dir(&temporary).unwrap();

        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("inside"), b"x").unwrap();
        let (failed, _) = replace_private(&path, &temporary, b"x").unwrap_err();
        assert_eq!(failed, path);
    }

    /// A link or a stray file planted at the scratch root's name is taken as
    /// itself and replaced by a private directory; what a link pointed at is
    /// left alone.
    #[cfg(unix)]
    #[test]
    fn a_planted_entry_at_the_scratch_root_is_replaced_not_followed() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o755)).unwrap();

        let root = tmp.path().join("snob-ig-stories");
        std::os::unix::fs::symlink(&elsewhere, &root).unwrap();
        create_fresh_scratch_dir(&root.join("run-1")).unwrap();
        let made = std::fs::symlink_metadata(&root).unwrap();
        assert!(made.is_dir() && !made.is_symlink(), "the link was followed");
        assert_eq!(made.permissions().mode() & 0o777, 0o700);
        let theirs = std::fs::metadata(&elsewhere).unwrap().permissions().mode();
        assert_eq!(theirs & 0o777, 0o755, "the link's target was made private");
        assert!(!elsewhere.join("run-1").exists());

        std::fs::remove_dir_all(&root).unwrap();
        std::fs::write(&root, b"stray").unwrap();
        create_fresh_scratch_dir(&root.join("run-1")).unwrap();
        let made = std::fs::symlink_metadata(&root).unwrap();
        assert!(made.is_dir(), "the stray file is still there");
        assert_eq!(made.permissions().mode() & 0o777, 0o700);
    }

    /// The real directories have to survive the guard, or purge removes
    /// nothing at all — a failure that would look exactly like success.
    #[test]
    fn the_real_directories_are_removable() {
        let Ok(paths) = AppPaths::discover() else {
            return; // no HOME in the test environment
        };
        for dir in paths.owned_dirs() {
            assert!(is_safe_to_remove(&dir), "{}", dir.display());
        }
    }

    #[test]
    fn nothing_near_the_root_is_removable() {
        for dangerous in ["/", "/home", "/data", "C:\\", "C:\\Users"] {
            assert!(
                !is_safe_to_remove(Path::new(dangerous)),
                "{dangerous} should never be removable"
            );
        }
    }

    /// A `ProjectDirs` that resolved to the home directory itself would take
    /// everything the user owns with it.
    #[test]
    fn the_home_directory_is_not_removable() {
        let Some(base) = directories::BaseDirs::new() else {
            return;
        };
        assert!(!is_safe_to_remove(base.home_dir()));
    }
}
