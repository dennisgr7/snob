//! Stories, highlights, profile pictures and files from the CDN, read and saved.

pub mod download_highlights;
pub mod download_post;
pub mod download_stories;
pub mod fetch;
pub mod highlights;
pub mod pfp;
pub mod stories;

pub use download_highlights::DownloadHighlights;
pub use download_post::DownloadPost;
pub use download_stories::DownloadStories;
pub use fetch::Fetch;
pub use highlights::Highlights;
pub use pfp::Pfp;
pub use stories::Stories;

use std::path::Path;

use snob_core::doc::saved::Saved;

use crate::actions::media;
use crate::api::{By, Failure};

/// A download saved into `dir`, as the caller is told it. **An agent is told
/// no path on this computer**: a failure's sentence and the error a download
/// ended with name a file by its name and `dir` as "the destination
/// directory" (`media::without_dir`); the document's `directory` is left out
/// where it leaves for an agent (`Saved::AGENT_DROPS`).
fn told_to(by: By, dir: &Path, saved: anyhow::Result<Saved>) -> Result<Saved, Failure> {
    if by != By::Agent {
        return Ok(saved?);
    }
    let mut saved = saved.map_err(|error| media::without_dir_error(error, dir))?;
    for failed in &mut saved.report.failed {
        failed.why = media::without_dir(&failed.why, dir);
    }
    Ok(saved)
}
