use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use snob_engine::actions::posts::{Opened, Post, fetched_item};
use snob_engine::session::app::Acting;

pub async fn open_item(
    app: &Acting,
    post: &Post,
    index: usize,
    scratch: &Path,
    opened: &mut Opened,
) -> Result<PathBuf> {
    let path = fetched_item(app, post, index, scratch, opened).await?;
    opener::open(&path).map_err(|e| anyhow!("the system viewer would not start: {e}"))?;
    Ok(path)
}
