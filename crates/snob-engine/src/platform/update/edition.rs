use std::path::{Path, PathBuf};

use super::version::Version;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edition {
    Desktop,
    Cli,
}

pub const APP: &str = if cfg!(windows) {
    "snob-desktop.exe"
} else {
    "snob-desktop"
};

pub const FFMPEG: &str = if cfg!(windows) {
    "ffmpeg.exe"
} else {
    "ffmpeg"
};

pub(crate) const APP_TARGET: Option<&str> = if cfg!(all(windows, target_arch = "x86_64")) {
    Some("x86_64-pc-windows-msvc")
} else if cfg!(all(windows, target_arch = "aarch64")) {
    Some("aarch64-pc-windows-msvc")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("x86_64-unknown-linux-gnu")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("aarch64-unknown-linux-gnu")
} else {
    None
};

impl Edition {
    pub fn of(exe: &Path) -> Self {
        let regular =
            std::fs::symlink_metadata(app_beside(exe)).is_ok_and(|meta| meta.file_type().is_file());
        if regular {
            Edition::Desktop
        } else {
            Edition::Cli
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Edition::Desktop => "desktop",
            Edition::Cli => "cli",
        }
    }

    pub(crate) fn archive(self, version: Version) -> anyhow::Result<(String, String)> {
        let top = match self {
            Edition::Cli => super::TARGET.map(|target| format!("snob-v{version}-{target}")),
            Edition::Desktop => {
                APP_TARGET.map(|target| format!("snob-desktop-v{version}-{target}"))
            }
        }
        .ok_or_else(|| match self {
            Edition::Cli => anyhow::anyhow!("snob has no release for this machine"),
            Edition::Desktop => anyhow::anyhow!("snob has no release of the app for this machine"),
        })?;
        let name = format!("{top}.{}", if cfg!(windows) { "zip" } else { "tar.gz" });
        Ok((top, name))
    }

    pub(crate) fn setup(self, version: Version) -> Option<String> {
        APP_TARGET
            .filter(|_| cfg!(windows) && self == Edition::Desktop)
            .map(|target| format!("snob-desktop-v{version}-{target}-setup.exe"))
    }
}

pub(crate) fn app_beside(exe: &Path) -> PathBuf {
    exe.with_file_name(APP)
}

pub(crate) fn ffmpeg_beside(exe: &Path) -> PathBuf {
    exe.with_file_name(FFMPEG)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_beside_the_binary_is_the_desktop_edition() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join(super::super::apply::EXE);
        std::fs::write(&exe, "snob").unwrap();
        assert_eq!(Edition::of(&exe), Edition::Cli);

        std::fs::create_dir(tmp.path().join(APP)).unwrap();
        assert_eq!(Edition::of(&exe), Edition::Cli);
        std::fs::remove_dir(tmp.path().join(APP)).unwrap();

        std::fs::write(tmp.path().join(APP), "app").unwrap();
        assert_eq!(Edition::of(&exe), Edition::Desktop);
    }

    #[test]
    fn each_edition_has_an_archive_of_its_own() {
        let version = Version::parse("9.9.9").unwrap();
        if let Ok((top, name)) = Edition::Cli.archive(version) {
            assert!(top.starts_with("snob-v9.9.9-"), "{top}");
            assert!(name.starts_with(&top), "{name}");
        }
        if let Ok((top, name)) = Edition::Desktop.archive(version) {
            assert!(top.starts_with("snob-desktop-v9.9.9-"), "{top}");
            assert!(!top.contains("musl"), "{top}");
            assert!(name.starts_with(&top), "{name}");
        }
    }

    #[test]
    fn only_the_desktop_edition_on_windows_updates_through_the_installer() {
        let version = Version::parse("9.9.9").unwrap();
        assert_eq!(Edition::Cli.setup(version), None);
        let named = Edition::Desktop.setup(version);
        assert_eq!(named.is_some(), cfg!(windows) && APP_TARGET.is_some());
        if let Some(name) = named {
            let (top, _) = Edition::Desktop.archive(version).unwrap();
            assert_eq!(name, format!("{top}-setup.exe"));
        }
    }
}
