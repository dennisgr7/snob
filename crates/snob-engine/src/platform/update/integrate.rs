//! What tells the system about an install, beside its binaries, kept in step
//! when an update replaces them: on Linux, the applications menu's entry and
//! the icons `install.sh` copied from the desktop archive's `share/` (its
//! `integrate`); on Windows, the version the installer's entry in the
//! person's list of installed apps shows, which WinGet reads too.
//!
//! **Only this install's is touched**: the menu entry whose `Exec` starts
//! this install's app, the uninstall entry of the installer whose
//! uninstaller is beside it. **Never a reason to call an update failed**: the
//! binaries are in place by then.

use std::path::{Path, PathBuf};

use super::edition::{self, Edition};
use super::state::Staged;

/// The desktop entry's name, the window's app id (docs/icons.md).
const ENTRY: &str = "dev.dennisgr7.snob.desktop";

/// Moves the unpacked archive's `share/` into `dir`, for the desktop edition
/// on a system whose archive carries one.
pub(super) fn stage_share(
    held: &Path,
    dir: &Path,
    installed: Edition,
) -> std::io::Result<Option<PathBuf>> {
    let share = held.join("share");
    if installed != Edition::Desktop || !share.is_dir() {
        return Ok(None);
    }
    let kept = dir.join("share");
    std::fs::rename(&share, &kept)?;
    Ok(Some(kept))
}

/// After `staged` was put in place at `exe`.
pub(super) fn refresh(exe: &Path, staged: &Staged) {
    if let Some(share) = &staged.share
        && let Some(base) = directories::BaseDirs::new()
        && let Err(e) = menu(share, &edition::app_beside(exe), base.data_dir())
    {
        tracing::debug!(error = %e, "the applications menu was not refreshed");
    }
    #[cfg(windows)]
    if exe
        .parent()
        .is_some_and(|dir| dir.join(super::how::UNINSTALLER).exists())
        && let Err(e) = windows::show_version(&staged.version)
    {
        tracing::debug!(error = %e, "the uninstall entry's version was not changed");
    }
}

/// Copies the icons and the entry from `share` under `data`, the entry's
/// `Exec` kept, when the entry there starts `app`; whether it did.
fn menu(share: &Path, app: &Path, data: &Path) -> std::io::Result<bool> {
    let entry = data.join("applications").join(ENTRY);
    let Ok(installed) = std::fs::read_to_string(&entry) else {
        return Ok(false);
    };
    let Some(exec) = installed.lines().find(|line| line.starts_with("Exec=")) else {
        return Ok(false);
    };
    // `install.sh` writes `Exec="<path>"`, refusing a path that would need
    // escaping in it.
    let started = Path::new(exec["Exec=".len()..].trim().trim_matches('"'));
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if !same(started, app) {
        return Ok(false);
    }
    copy_tree(&share.join("icons"), &data.join("icons"))?;
    let new = std::fs::read_to_string(share.join("applications").join(ENTRY))?;
    let text: String = new
        .lines()
        .map(|line| {
            if line.starts_with("Exec=") {
                exec
            } else {
                line
            }
        })
        .flat_map(|line| [line, "\n"])
        .collect();
    let next = entry.with_extension("desktop.new");
    std::fs::write(&next, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o644))?;
    }
    std::fs::rename(&next, &entry)?;
    // Icon caches compare the theme directory's time with their own.
    let _ = std::fs::File::open(data.join("icons").join("hicolor"))
        .and_then(|theme| theme.set_modified(std::time::SystemTime::now()));
    Ok(true)
}

/// Copies every directory and regular file under `from` into `to`, over
/// what is there.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if kind.is_dir() {
            copy_tree(&from, &to)?;
        } else if kind.is_file() {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW,
    };

    /// `<AppId>_is1` (`packaging/windows/snob.iss`), in the person's own
    /// hive: the installer installs for them alone.
    const ENTRY: &str =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\dev.dennisgr7.snob_is1";
    const VALUE: &str = "DisplayVersion";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// Writes `version` where the installer wrote its own, when it did:
    /// setting the value would otherwise create the entry.
    pub(super) fn show_version(version: &str) -> std::io::Result<()> {
        let (key, value, data) = (wide(ENTRY), wide(VALUE), wide(version));
        let mut size = 0u32;
        // SAFETY: both names are NUL-terminated and outlive the call; with no
        // buffer given, the call writes only the value's size to `size`.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut size,
            )
        };
        if status != ERROR_SUCCESS {
            return Ok(());
        }
        let size = u32::try_from(data.len() * 2).map_err(std::io::Error::other)?;
        // SAFETY: the names and the data are NUL-terminated and outlive the
        // call; `size` is the data's length in bytes, its NUL included, as a
        // `REG_SZ` value is written.
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                value.as_ptr(),
                REG_SZ,
                data.as_ptr().cast(),
                size,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(status as i32));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An archive's `share/`: an entry whose look changed and one icon.
    fn share(root: &Path, name: &str, icon: &str) -> PathBuf {
        let share = root.join("share");
        std::fs::create_dir_all(share.join("applications")).unwrap();
        std::fs::create_dir_all(share.join("icons/hicolor/64x64/apps")).unwrap();
        std::fs::write(
            share.join("applications").join(ENTRY),
            format!("[Desktop Entry]\nName={name}\nExec=snob-desktop\nIcon=dev.dennisgr7.snob\n"),
        )
        .unwrap();
        std::fs::write(
            share.join("icons/hicolor/64x64/apps/dev.dennisgr7.snob.png"),
            icon,
        )
        .unwrap();
        share
    }

    /// The menu entry `install.sh` leaves for the app at `app`.
    fn installed(data: &Path, app: &Path) -> PathBuf {
        std::fs::create_dir_all(data.join("applications")).unwrap();
        let entry = data.join("applications").join(ENTRY);
        std::fs::write(
            &entry,
            format!(
                "[Desktop Entry]\nName=snob\nExec=\"{}\"\nIcon=dev.dennisgr7.snob\n",
                app.display()
            ),
        )
        .unwrap();
        entry
    }

    #[test]
    fn an_update_refreshes_the_menu_entry_and_icons_of_this_install() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("bin/snob-desktop");
        std::fs::create_dir_all(app.parent().unwrap()).unwrap();
        std::fs::write(&app, "app").unwrap();
        let data = tmp.path().join("data");
        let entry = installed(&data, &app);
        let share = share(tmp.path(), "snob 2", "new icon");

        assert!(menu(&share, &app, &data).unwrap());
        let text = std::fs::read_to_string(&entry).unwrap();
        assert!(text.contains("Name=snob 2\n"), "{text}");
        // Still this install's app, by its full path.
        assert!(
            text.contains(&format!("Exec=\"{}\"\n", app.display())),
            "{text}"
        );
        assert_eq!(
            std::fs::read_to_string(data.join("icons/hicolor/64x64/apps/dev.dennisgr7.snob.png"))
                .unwrap(),
            "new icon"
        );
    }

    #[test]
    fn another_installs_menu_entry_or_none_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("bin/snob-desktop");
        let other = tmp.path().join("other/snob-desktop");
        for app in [&app, &other] {
            std::fs::create_dir_all(app.parent().unwrap()).unwrap();
            std::fs::write(app, "app").unwrap();
        }
        let share = share(tmp.path(), "snob 2", "new icon");

        let data = tmp.path().join("data");
        assert!(!menu(&share, &app, &data).unwrap());
        assert!(!data.join("icons").exists());

        let entry = installed(&data, &other);
        let before = std::fs::read_to_string(&entry).unwrap();
        assert!(!menu(&share, &app, &data).unwrap());
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), before);
        assert!(!data.join("icons").exists());
    }

    #[test]
    fn only_the_desktop_editions_share_is_staged() {
        let tmp = tempfile::tempdir().unwrap();
        let held = tmp.path().join("x");
        share(&held, "snob", "icon");
        let dir = tmp.path().join("staged");
        std::fs::create_dir_all(&dir).unwrap();

        assert_eq!(stage_share(&held, &dir, Edition::Cli).unwrap(), None);
        let kept = stage_share(&held, &dir, Edition::Desktop).unwrap().unwrap();
        assert_eq!(kept, dir.join("share"));
        assert!(kept.join("applications").join(ENTRY).is_file());
        // An archive without one, as on Windows.
        assert_eq!(stage_share(&held, &dir, Edition::Desktop).unwrap(), None);
    }
}
