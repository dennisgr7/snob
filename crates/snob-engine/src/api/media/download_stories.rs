use std::path::PathBuf;

use serde::Serialize;
use snob_core::doc::saved::{About, Saved};

use crate::actions::media::{self, Bounds, SaveMode, Selection, VideosAsked};
use crate::actions::stories;
use crate::actions::whose::Whose;
use crate::api::{Ahead, Before, Cx, Failure, Fronts, Run, Sends, Spec, UseCase, WhenHeld};

pub struct DownloadStories;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub target: Option<String>,
    pub items: Selection,
    pub videos: VideosAsked,
    pub into: PathBuf,
    pub bounds: Bounds,
    pub mode: SaveMode,
}

impl UseCase for DownloadStories {
    const SPEC: Spec = Spec {
        name: "download_stories",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts::ALL,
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
