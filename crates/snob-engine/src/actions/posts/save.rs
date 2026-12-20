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

async fn keep_one(
    app: &Acting,
    post: &Post,
    index: usize,
    dir: &Path,
) -> Result<(Saved, Option<String>)> {
    save_file_saying(app, &kept_file(post, index)?, dir).await
}

#[derive(Debug)]
pub struct Kept {
    pub path: PathBuf,
    pub said: Option<String>,
}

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

pub async fn save_told(
    app: &Acting,
    post: &Post,
    files: Vec<Named>,
    dir: &Path,
    bounds: Bounds,
) -> Result<saved::Saved> {
    save_told_with_mode(app, post, files, dir, SaveMode::Directory, bounds).await
}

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
    pub fn holder(&self) -> Holder<'_> {
        Holder::Post {
            code: &self.code,
            items: self.items.len(),
        }
    }
}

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

pub type Opened = Vec<Option<PathBuf>>;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPost {
    pub code: String,
    pub total: usize,
    pub kept: usize,
    pub failed: usize,
    pub smaller: usize,
    pub canceled: bool,
}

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
