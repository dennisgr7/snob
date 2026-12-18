//! Stories, the home page's stories tray, highlights, profile pictures and
//! files from the CDN, read and saved.

pub mod download_highlight_tray;
pub mod download_highlights;
pub mod download_post;
pub mod download_posts;
pub mod download_stories;
pub mod fetch;
pub mod highlights;
pub mod keep_story;
pub mod pfp;
pub mod stories;
pub mod stories_tray;
pub mod story_viewer;

pub use download_highlight_tray::DownloadHighlightTray;
pub use download_highlights::DownloadHighlights;
pub use download_post::DownloadPost;
pub use download_posts::DownloadPosts;
pub use download_stories::DownloadStories;
pub use fetch::Fetch;
pub use highlights::Highlights;
pub use keep_story::KeepStory;
pub use pfp::Pfp;
pub use stories::Stories;
pub use stories_tray::StoriesTray;
pub use story_viewer::StoryViewer;

use std::path::Path;

use snob_core::doc::saved::Saved;

use crate::actions::media::{self, SaveMode, Selection, VideosAsked};
use crate::api::{By, Failure};

/// Refuses an agent that asked for anything but a directory, and checks a
/// stdout download before an account is opened.
pub(super) fn check_mode(
    by: By,
    mode: SaveMode,
    items: &Selection,
    videos: &VideosAsked,
) -> Result<(), Failure> {
    if by == By::Agent && mode != SaveMode::Directory {
        return Err(anyhow::anyhow!("an agent saves only into its downloads directory").into());
    }
    mode.check_ahead(items, videos)?;
    Ok(())
}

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
