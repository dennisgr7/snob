//! How a post's files are kept: a video at its best or as the app's own
//! file ([`Videos`]), one item for a view to open or to keep, and a run's
//! files told as one document ([`save_told`]).

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use serde_json::Value;
use snob_core::doc::Document as _;
use snob_core::doc::saved;

use super::{Post, post_document};
pub use crate::actions::media::Videos;
use crate::actions::media::{Bounds, Holder, Named, SaveMode, Saved, save_file_saying, save_named};
use crate::platform::files;
use crate::session::app::Acting;

/// Saves item `index` (zero-based) of `post` into `dir` under its own name,
/// as its progressive file: what the view hands the system viewer, which
/// starts at once and plays anywhere (QuickTime plays no VP9).
async fn save_item(app: &Acting, post: &Post, index: usize, dir: &Path) -> Result<Saved> {
    let file = post.file(index);
    save_named(
        app.client(),
        &file.stem,
        file.url.as_deref(),
        &file.what,
        file.cap,
        dir,
    )
    .await
}

/// Item `index` of `post` as the view keeps one: at its best when ffmpeg
/// is found ([`Videos::for_the_view`]).
fn kept_file(post: &Post, index: usize) -> Result<Named> {
    anyhow::ensure!(
        index < post.items.len(),
        "item {} is not in the post",
        index + 1
    );
    Videos::for_the_view()
        .prepare(vec![post.file(index)])
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("item {} is not in the post", index + 1))
}

/// Saves item `index` of `post` into `dir` as the view keeps one, with the
/// sentence to show when it was saved as the app's smaller file after all.
async fn keep_one(
    app: &Acting,
    post: &Post,
    index: usize,
    dir: &Path,
) -> Result<(Saved, Option<String>)> {
    save_file_saying(app, &kept_file(post, index)?, dir).await
}

/// What [`keep_item`] saved: where, and the sentence to show beside it
/// when the video was saved as the app's smaller file after all.
#[derive(Debug)]
pub struct Kept {
    pub path: PathBuf,
    pub said: Option<String>,
}

/// Saves `files`, items of `post`, into the directory `dir`, one after another,
/// and answers with what became of each as one JSON document, and with how many
/// failed:
///
/// - `post`: what tells the post from every other (`pk`, `code`, `url`,
///   `owner`, `kind`, `taken_at`);
/// - `directory`: where the files are, absolute;
/// - `saved`: each file there, by its item's number: its `file` name, its
///   `bytes`, its `kind` and the item's `pk`, `already` when an earlier run had
///   saved it and nothing was fetched, and a `note` when a video was saved as
///   the app's smaller file;
/// - `failed`: the items that could not be fetched, each with `why`;
/// - `left`: the items not started because a bound of `bounds` was reached,
///   each with `why` (`bytes` or `time`): asking again saves them, since those
///   already there are not fetched twice;
/// - `bytes`: what this run fetched.
///
/// **For a caller that reads the answer rather than a directory** (the
/// monitor's new posts; `post -d --json` and an agent's download read
/// [`save_told`]): `dir` is always a directory,
/// made when it is not there, so one file is never written over a name, and
/// nothing is, since every file goes in under a name of its own
/// (`media::save_named`).
pub async fn save_telling(
    app: &Acting,
    post: &Post,
    files: Vec<Named>,
    dir: &Path,
    bounds: Bounds,
) -> Result<(Value, usize)> {
    let told = save_told(app, post, files, dir, bounds).await?;
    let failures = told.report.failed.len();
    Ok((told.to_json(), failures))
}

/// [`save_telling`] as its document: **kept whatever became of the files**,
/// a file that failed making it an error that carries the document.
pub async fn save_told(
    app: &Acting,
    post: &Post,
    files: Vec<Named>,
    dir: &Path,
    bounds: Bounds,
) -> Result<saved::Saved> {
    save_told_with_mode(app, post, files, dir, SaveMode::Directory, bounds).await
}

/// [`save_told`], using `mode` for a single file to `-o FILE` or `-o -`.
pub async fn save_told_with_mode(
    app: &Acting,
    post: &Post,
    files: Vec<Named>,
    dir: &Path,
    mode: SaveMode,
    bounds: Bounds,
) -> Result<saved::Saved> {
    let files = files
        .into_iter()
        .map(|file| {
            let item = post.items.get(file.number.wrapping_sub(1));
            // What the best tracks weigh, when they are tried: fetched whether
            // or not they end as the file kept, so counted when they do not.
            crate::actions::media::Listed {
                tried: crate::actions::media::best_weight(&file),
                pk: item.and_then(|item| item.pk.clone()),
                kind: item.map(|item| item.kind.label().to_string()),
                noted: true,
                file,
            }
        })
        .collect();
    let report =
        crate::actions::media::keep_listed_with_mode(app, files, dir, mode, bounds).await?;
    Ok(saved::Saved {
        about: saved::About::Post {
            post: post_ref(post),
        },
        report,
    })
}

/// Saves every item of `posts` (from a grid or tab download) under `mode`.
pub async fn save_batch_with_mode(
    app: &Acting,
    username: &str,
    posts: &[&Post],
    files: Vec<Named>,
    dir: &Path,
    mode: SaveMode,
    bounds: Bounds,
) -> Result<saved::SavedPostsBatch> {
    let mut listed = Vec::with_capacity(files.len());
    let mut items = posts.iter().flat_map(|post| post.items.iter());
    for file in files {
        let item = items.next();
        listed.push(crate::actions::media::Listed {
            tried: crate::actions::media::best_weight(&file),
            pk: item.and_then(|item| item.pk.clone()),
            kind: item.map(|item| item.kind.label().to_string()),
            noted: true,
            file,
        });
    }
    let report =
        crate::actions::media::keep_listed_with_mode(app, listed, dir, mode, bounds).await?;
    Ok(saved::SavedPostsBatch {
        username: username.to_string(),
        posts: posts.iter().map(|post| post_ref(post)).collect(),
        report,
    })
}

fn post_ref(post: &Post) -> saved::PostRef {
    let about = post_document(post, None);
    saved::PostRef {
        pk: about.pk,
        code: about.code,
        url: about.url,
        owner: about.owner,
        kind: about.kind,
        taken_at: about.taken_at,
    }
}

impl Post {
    /// What a selection of this post's items numbers, and the sentence for
    /// one it does not hold.
    pub fn holder(&self) -> Holder<'_> {
        Holder::Post {
            code: &self.code,
            items: self.items.len(),
        }
    }
}

/// The files of every item of `posts`, in order.
pub fn files_of(posts: &[&Post]) -> Vec<Named> {
    let mut number = 0;
    let mut files = Vec::new();
    for post in posts {
        for index in 0..post.items.len() {
            number += 1;
            files.push(Named {
                number,
                ..post.file(index)
            });
        }
    }
    files
}

/// Where a post shown by a view was saved into the scratch directory to be
/// handed to the system viewer, per item, so opening one twice is one
/// download.
pub type Opened = Vec<Option<PathBuf>>;

/// Item `index` of `post`, fetched into `scratch` as the view opens one, the
/// app's own file, and not opened: once per item, so asking twice is one
/// download.
pub async fn fetched_item(
    app: &Acting,
    post: &Post,
    index: usize,
    scratch: &Path,
    opened: &mut Opened,
) -> Result<PathBuf> {
    if let Some(existing) = opened.get(index).cloned().flatten()
        && existing.is_file()
    {
        return Ok(existing);
    }
    let path = match save_item(app, post, index, scratch).await? {
        Saved::Now(path) | Saved::Already(path) => path,
    };
    if opened.len() < post.items.len() {
        opened.resize(post.items.len(), None);
    }
    if let Some(slot) = opened.get_mut(index) {
        *slot = Some(path.clone());
    }
    Ok(path)
}

/// What [`keep_post`] saved across a post's items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPost {
    pub code: String,
    pub total: usize,
    pub kept: usize,
    pub failed: usize,
    pub smaller: usize,
    pub canceled: bool,
}

/// Saves item `index` of `post` into `dir`: the copy already fetched to look
/// at, when there is one and it is what would be saved, and otherwise the CDN's.
pub async fn keep_item(
    app: &Acting,
    post: &Post,
    index: usize,
    opened: &Opened,
    dir: &Path,
) -> Result<Kept> {
    let at_its_best = kept_file(post, index)?.best.is_some();
    if !at_its_best
        && let Some(seen) = opened.get(index).cloned().flatten()
        && seen.is_file()
        && let Some(name) = seen.file_name()
    {
        let target = dir.join(name);
        let mut out = files::create_new(&target)?;
        let mut from = std::fs::File::open(&seen)?;
        std::io::copy(&mut from, &mut out)?;
        return Ok(Kept {
            path: target,
            said: None,
        });
    }
    match keep_one(app, post, index, dir).await? {
        (Saved::Now(path), said) => Ok(Kept { path, said }),
        (Saved::Already(path), _) => Err(anyhow!("{} is already here", path.display())),
    }
}

/// Saves every item of `post` into `dir`, one at a time, returning what was
/// saved.
pub async fn keep_post(app: &Acting, post: &Post, dir: &Path) -> KeptPost {
    let total = post.items.len();
    let (mut kept, mut failed, mut smaller) = (0usize, 0usize, 0usize);
    for index in 0..total {
        if app.cancel().is_canceled() {
            return KeptPost {
                code: post.code.clone(),
                total,
                kept,
                failed,
                smaller,
                canceled: true,
            };
        }
        match keep_one(app, post, index, dir).await {
            Ok((_, said)) => {
                kept += 1;
                smaller += usize::from(said.is_some());
            }
            Err(_) => failed += 1,
        }
    }
    KeptPost {
        code: post.code.clone(),
        total,
        kept,
        failed,
        smaller,
        canceled: false,
    }
}
