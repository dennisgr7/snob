//! `highlights <name> <number> -d`, `snob_highlights_download`: what
//! one highlight holds saved into a directory, a named file, or standard
//! output, and told as one document (`doc::saved::SavedHighlight`), **kept
//! whatever became of the files** (`Carry::Partial`); an account that keeps
//! its tray from the viewer is the tray's own answer, and no further
//! request. Each file named after what it is (`media::stable_stem`), never
//! over one there, a video as the app's file. **Saving a highlight does not
//! mark it as seen.** An agent is told the files' names and never where they
//! are (`told_to`). Refused in a cooldown before the account is opened.

use std::path::PathBuf;

use serde::Serialize;
use snob_core::doc::media::HighlightRef;
use snob_core::doc::saved::{About, SavedHighlight};

use crate::actions::highlights::{self, Fetched};
use crate::actions::media::{self, Bounds, SaveMode, Selection, Videos, VideosAsked};
use crate::actions::whose::Whose;
use crate::api::{Ahead, Before, Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct DownloadHighlights;

/// Whose highlight, which of its items, and where they go.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// The highlight by its number in the tray, from 1.
    pub highlight: usize,
    /// Its items by their numbers in it.
    pub items: Selection,
    /// Where the files go (see `mode`).
    pub into: PathBuf,
    pub bounds: Bounds,
    /// How `into` is used: a directory, a file when one is saved, or standard
    /// output.
    pub mode: SaveMode,
}

impl UseCase for DownloadHighlights {
    const SPEC: Spec = Spec {
        name: "download_highlights",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("the app keeps a highlight's item from the view that shows it"),
        },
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
