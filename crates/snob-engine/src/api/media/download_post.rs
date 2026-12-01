//! `post -d --json`, `snob_post_download`: a post's items saved into a
//! directory and told as one document (`doc::saved::Saved`), **kept whatever
//! became of the files** (`Carry::Partial`). Each file under
//! `<owner>-<code>[-<n>]`, never over one there (`media::save_named`), and a
//! bound of bytes or time leaves the rest for the next call. **An agent is
//! told the files' names and never where they are**: the document's
//! `directory` is left out for it, and no sentence names a path
//! (`told_to`). Refused in a cooldown before the account is opened.

use std::path::PathBuf;

use serde::Serialize;
use snob_core::doc::saved::Saved;

use crate::actions::media::{Bounds, Selection, VideosAsked};
use crate::actions::posts::{self, likers};
use crate::api::{
    Ahead, Before, Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld,
};

pub struct DownloadPost;

/// Which post, which of its items, and where they go.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The post's own address, or its code.
    pub link: String,
    /// Its items by their numbers in it.
    pub items: Selection,
    pub videos: VideosAsked,
    /// The directory the files go into, made when it is not there.
    pub into: PathBuf,
    pub bounds: Bounds,
}

impl UseCase for DownloadPost {
    const SPEC: Spec = Spec {
        name: "download_post",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("the app keeps a post's items from the view that shows them"),
        },
    };
    type Request = Request;
    type Out = Saved;

    fn ahead(_: &Before<'_>, request: &Request) -> Result<Ahead<Saved>, Failure> {
        likers::link(&request.link)?;
        Ok(Ahead::Go)
    }

    fn run(mut cx: Cx, request: Request) -> Run<Saved> {
        let by = cx.by();
        Box::pin(async move {
            let link = likers::link(&request.link)?;
            // Before the account is opened: a video at its best with no
            // ffmpeg costs nothing.
            let videos = request.videos.resolve()?;
            let app = cx.account()?;
            let (post, first) = posts::open_link(&app, &link).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            first?;
            let numbers = request.items.numbers(&post.holder())?;
            let files = videos.prepare(numbers.iter().map(|n| post.file(n - 1)).collect());
            let saved = posts::save_told(&app, &post, files, &request.into, request.bounds).await;
            super::told_to(by, &request.into, saved)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<DownloadPost>())
}
