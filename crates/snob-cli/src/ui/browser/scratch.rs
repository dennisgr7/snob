use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

pub struct Scratch(PathBuf);

impl Scratch {
    pub fn open(paths: &snob_engine::local::paths::AppPaths) -> Result<Self> {
        snob_engine::local::fs_security::sweep_old_scratch(
            &paths.stories_root(),
            snob_engine::platform::files::ABANDONED_AFTER,
        );
        Self::new(paths.story_scratch())
    }

    pub fn new(dir: PathBuf) -> Result<Self> {
        snob_engine::local::fs_security::create_fresh_scratch_dir(&dir)
            .with_context(|| format!("could not create {}", dir.display()))?;
        Ok(Self(dir))
    }

    pub fn dir(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
