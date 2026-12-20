use std::path::PathBuf;

use serde::Serialize;
use snob_core::doc::media::HighlightRef;
use snob_core::doc::saved::{About, SavedHighlight};

use crate::actions::highlights::{self, Fetched};
use crate::actions::media::{self, Bounds, SaveMode, Selection, Videos, VideosAsked};
use crate::actions::whose::Whose;
use crate::api::{Ahead, Before, Cx, Failure, Fronts, Run, Sends, Spec, UseCase, WhenHeld};

pub struct DownloadHighlights;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub target: Option<String>,
    pub highlight: usize,
    pub items: Selection,
    pub into: PathBuf,
    pub bounds: Bounds,
    pub mode: SaveMode,
}

impl UseCase for DownloadHighlights {
    const SPEC: Spec = Spec {
        name: "download_highlights",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = SavedHighlight;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<SavedHighlight>, Failure> {
        super::check_mode(
            before.by(),
            request.mode,
            &request.items,
            &VideosAsked::default(),
        )?;
        Ok(Ahead::Go)
    }

    fn run(mut cx: Cx, request: Request) -> Run<SavedHighlight> {
        let by = cx.by();
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, request.target.as_deref()).await?;
            let tray =
                match highlights::tray(&app, &whose.typed, app.viewer().pk, whose.known).await? {
                    Fetched::Tray(tray) => tray,
                    hidden @ Fetched::Hidden { .. } => {
                        return Ok(SavedHighlight::NotShown(hidden.document()));
                    }
                };
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let (number, entry) = tray.entry(request.highlight)?;
            let items = highlights::items(&app, &tray, entry).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let numbers = request.items.numbers(&tray.items_holder(number, &items))?;
            let videos = Videos::Compat { say_how: false };
            let files = media::told_files(&tray.username, "highlight", &items, &numbers, &videos);
            let about = About::Highlight {
                username: tray.username.clone(),
                highlight: HighlightRef {
                    number,
                    id: entry.id.clone(),
                    title: entry.title.clone(),
                },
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
            super::told_to(by, &request.into, saved).map(SavedHighlight::Saved)
        })
    }
}
