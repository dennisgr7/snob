//! `stories -d`, `snob_stories_download`: the stories an account has
//! up saved into a directory, a named file, or standard output, and told as
//! one document (`doc::saved::Saved`), **kept whatever became of the files**
//! (`Carry::Partial`). Each file named after what it is
//! (`media::stable_stem`), so it keeps its name as the tray changes, never
//! over one there. **Saving a story does not mark it as seen.** An agent is
//! told the files' names and never where they are (`told_to`). Refused in a
//! cooldown before the account is opened.

use std::path::PathBuf;

use serde::Serialize;
use snob_core::doc::saved::{About, Saved};

use crate::actions::media::{self, Bounds, SaveMode, Selection, VideosAsked};
use crate::actions::stories;
use crate::actions::whose::Whose;
use crate::api::{Ahead, Before, Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct DownloadStories;

/// Whose stories, which of them, and where they go.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// The stories by their numbers as the listing gives them now.
    pub items: Selection,
    pub videos: VideosAsked,
    /// Where the files go (see `mode`).
    pub into: PathBuf,
    pub bounds: Bounds,
    /// How `into` is used: a directory, a file when one is saved, or standard
    /// output.
    pub mode: SaveMode,
}

impl UseCase for DownloadStories {
    const SPEC: Spec = Spec {
        name: "download_stories",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("the app keeps a story from the view that shows it"),
        },
    };
    type Request = Request;
    type Out = Saved;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Saved>, Failure> {
        super::check_mode(before.by(), request.mode, &request.items, &request.videos)?;
        Ok(Ahead::Go)
    }

    fn run(mut cx: Cx, request: Request) -> Run<Saved> {
        let by = cx.by();
        Box::pin(async move {
            let videos = request.mode.resolve_videos(&request.videos)?;
            let app = cx.account()?;
            let whose = Whose::of(&app, request.target.as_deref()).await?;
            let stories = stories::named(&app, &whose.typed, whose.known).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let numbers = request.items.numbers(&stories.holder())?;
            let files = media::told_files(
                &stories.username,
                "story",
                &stories.items,
                &numbers,
                &videos,
            );
            let about = About::Stories {
                username: stories.username.clone(),
            };
            let saved = media::save_told_with_mode(
                &app,
                about,
                files,
                &request.into,
                request.mode,
                request.bounds,
            )
            .await;
            super::told_to(by, &request.into, saved)
        })
    }
}
