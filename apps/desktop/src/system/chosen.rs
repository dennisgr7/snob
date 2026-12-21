use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chosen {
    Folder(PathBuf),
    File(PathBuf),
}

pub struct Saving {
    folder: PathBuf,
    file: Option<PathBuf>,
}

impl Chosen {
    pub fn began(self) -> Option<Saving> {
        self.begin()
            .inspect_err(|e| tracing::warn!(error = %format!("{e:#}"), "nowhere to save a file"))
            .ok()
    }

    pub fn begin(self) -> Result<Saving> {
        match self {
            Self::Folder(folder) => Ok(Saving { folder, file: None }),
            Self::File(file) => Ok(Saving {
                folder: a_folder_apart()?,
                file: Some(file),
            }),
        }
    }
}

fn a_folder_apart() -> Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let folder =
        std::env::temp_dir().join(format!("snob-saving-{}-{since}-{n}", std::process::id()));
    std::fs::create_dir(&folder)
        .with_context(|| format!("could not create {}", folder.display()))?;
    Ok(folder)
}

impl Saving {
    pub fn folder(&self) -> PathBuf {
        self.folder.clone()
    }

    pub fn settled(self, name: &str) -> Option<String> {
        self.settle(name)
            .inspect_err(|e| {
                tracing::warn!(error = %format!("{e:#}"), "a file was not put where it was asked");
            })
            .ok()
    }

    pub fn settle(self, name: &str) -> Result<String> {
        let Some(chosen) = &self.file else {
            return Ok(name.to_string());
        };
        let saved = self.folder.join(name);
        let to = with_an_extension(chosen, &saved);
        if std::fs::rename(&saved, &to).is_err() {
            std::fs::copy(&saved, &to)
                .with_context(|| format!("could not write {}", to.display()))?;
        }
        Ok(to
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned())
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        if self.file.is_some() {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }
}

fn with_an_extension(chosen: &Path, saved: &Path) -> PathBuf {
    match (chosen.extension(), saved.extension()) {
        (None, Some(extension)) => {
            let named = chosen.with_extension(extension);
            if named.exists() {
                chosen.to_path_buf()
            } else {
                named
            }
        }
        _ => chosen.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_chosen_takes_its_name_and_leaves_nothing_apart() {
        let home = tempfile::tempdir().unwrap();
        let wanted = home.path().join("mine.jpg");
        std::fs::write(&wanted, "before").unwrap();
        let saving = Chosen::File(wanted.clone()).begin().unwrap();
        let apart = saving.folder();
        std::fs::write(apart.join("someone.jpg"), "picture").unwrap();
        assert_eq!(saving.settle("someone.jpg").unwrap(), "mine.jpg");
        assert_eq!(std::fs::read_to_string(&wanted).unwrap(), "picture");
        assert!(!apart.exists());
    }

    #[test]
    fn a_name_without_an_extension_takes_the_file_s() {
        let home = tempfile::tempdir().unwrap();
        let saving = Chosen::File(home.path().join("mine")).begin().unwrap();
        std::fs::write(saving.folder().join("a.mp4"), "video").unwrap();
        assert_eq!(saving.settle("a.mp4").unwrap(), "mine.mp4");
        assert!(home.path().join("mine.mp4").is_file());
    }

    #[test]
    fn a_save_given_up_leaves_nothing_apart_and_a_folder_is_never_removed() {
        let home = tempfile::tempdir().unwrap();
        let saving = Chosen::File(home.path().join("mine.jpg")).begin().unwrap();
        let apart = saving.folder();
        drop(saving);
        assert!(!apart.exists());
        let saving = Chosen::Folder(home.path().to_path_buf()).begin().unwrap();
        assert_eq!(saving.folder(), home.path());
        assert_eq!(saving.settle("a.jpg").unwrap(), "a.jpg");
        assert!(home.path().is_dir());
    }

    #[test]
    fn a_file_that_never_came_is_said() {
        let home = tempfile::tempdir().unwrap();
        let saving = Chosen::File(home.path().join("mine.jpg")).begin().unwrap();
        assert!(saving.settle("missing.jpg").is_err());
    }
}
