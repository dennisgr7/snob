//! `highlights <name> -d <selection>`: whole highlights saved from an account's
//! tray into a directory, told as one document (`doc::saved::SavedTray`),
//! **kept whatever became of the highlights** (`Carry::Partial`).
//!
//! **A step between two highlights**, as between the pages of a list: each is
//! one request, and a download of every highlight is one action. **A hard stop
//! on the first refusal** (`media::is_a_refusal` / `media::stopped_the_run`):
//! a failure worth retrying fails its highlight and the next one is read;
//! anything else ends the run and the highlights not tried are recorded in
//! `not_tried` with `stopped_by` carrying the refusal's exit code.

use std::path::PathBuf;

use serde::Serialize;
use snob_core::doc::media::HighlightRef;
use snob_core::doc::saved::{About, Report, SavedTray, SavedTrayHighlight, SavedTrayReport};
use snob_core::outcome::Outcome;

use crate::actions::highlights::{self, Fetched};
use crate::actions::media::{self, Bounds, SaveMode, Selection, Videos};
use crate::actions::whose::Whose;
use crate::api::{Ahead, Before, Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::foundations::exit::exit_code_for;

pub struct DownloadHighlightTray;

/// Whose tray, which whole highlights of it, and where they go.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// The highlights by their numbers in the tray, from 1.
    pub highlights: Selection,
    /// The directory the files go into, made when it is not there.
    pub into: PathBuf,
    pub mode: SaveMode,
    pub bounds: Bounds,
}

impl UseCase for DownloadHighlightTray {
    const SPEC: Spec = Spec {
        name: "download_highlight_tray",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(
                "an agent downloads one highlight's items at a time (snob_highlights_download), \
                 bounded by bytes and time",
            ),
            app: Offer::No("the app keeps a highlight's item from the view that shows it"),
        },
    };
    type Request = Request;
    type Out = SavedTray;

    fn ahead(_: &Before<'_>, request: &Request) -> Result<Ahead<SavedTray>, Failure> {
        if request.mode == SaveMode::Stdout {
            return Err(anyhow::anyhow!(
                "-o - writes one file to standard output, and a whole highlight may hold \
                 several; name one of its items, as in \"snob highlights someone 2 -d 1 -o -\""
            )
            .into());
        }
        Ok(Ahead::Go)
    }

    fn run(mut cx: Cx, request: Request) -> Run<SavedTray> {
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, request.target.as_deref()).await?;
            let tray =
                match highlights::tray(&app, &whose.typed, app.viewer().pk, whose.known).await? {
                    Fetched::Tray(tray) => tray,
                    hidden @ Fetched::Hidden { .. } => {
                        return Ok(SavedTray::NotShown(hidden.document()));
                    }
                };
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            // An empty tray is said as such, whatever numbers were asked for.
            let numbers = if tray.entries.is_empty() {
                Vec::new()
            } else {
                request.highlights.numbers(&tray.holder())?
            };
            let directory = std::path::absolute(&request.into)
                .unwrap_or_else(|_| request.into.clone())
                .to_string_lossy()
                .into_owned();
            let mut entries = Vec::new();
            let mut failed = Vec::new();
            let mut not_tried = Vec::new();
            let mut stopped_by: Option<Outcome> = None;
            let mut total_bytes: u64 = 0;

            for (at, &number) in numbers.iter().enumerate() {
                if app.cancel().is_canceled() {
                    return Err(Failure::interrupted());
                }
                if at > 0 && app.step_between().await {
                    return Err(Failure::interrupted());
                }
                let (_, entry) = tray.entry(number)?;
                let highlight_ref = HighlightRef {
                    number,
                    id: entry.id.clone(),
                    title: entry.title.clone(),
                };
                match highlights::items(&app, &tray, entry).await {
                    Ok(items) if items.is_empty() => {
                        entries.push(SavedTrayHighlight {
                            highlight: highlight_ref,
                            empty: true,
                            report: Report {
                                directory: directory.clone(),
                                saved: Vec::new(),
                                failed: Vec::new(),
                                left: Vec::new(),
                                bytes: 0,
                            },
                        });
                    }
                    Ok(items) => {
                        let all: Vec<usize> = (1..=items.len()).collect();
                        let videos = Videos::Compat { say_how: false };
                        let files =
                            media::told_files(&tray.username, "highlight", &items, &all, &videos);
                        let about = About::Highlight {
                            username: tray.username.clone(),
                            highlight: highlight_ref.clone(),
                        };
                        match media::save_told(&app, about, files, &request.into, request.bounds)
                            .await
                        {
                            Ok(saved) => {
                                total_bytes = total_bytes.saturating_add(saved.report.bytes);
                                if let Some(why) = saved.report.not_downloaded("stories") {
                                    failed.push(format!("highlight {number}: {why}"));
                                }
                                entries.push(SavedTrayHighlight {
                                    highlight: highlight_ref,
                                    empty: false,
                                    report: saved.report,
                                });
                            }
                            Err(e) if media::was_canceled(&e) => {
                                return Err(Failure::interrupted());
                            }
                            Err(e) => {
                                failed.push(format!("highlight {number}: {e}"));
                                if media::is_a_refusal(&e) || media::stopped_the_run(&e) {
                                    stopped_by = Some(exit_code_for(&e));
                                    not_tried = numbers[at + 1..].to_vec();
                                    break;
                                }
                            }
                        }
                    }
                    Err(e) if media::was_canceled(&e) => {
                        return Err(Failure::interrupted());
                    }
                    Err(e) => {
                        failed.push(format!("highlight {number}: {e}"));
                        if media::is_a_refusal(&e) {
                            stopped_by = Some(exit_code_for(&e));
                            not_tried = numbers[at + 1..].to_vec();
                            break;
                        }
                    }
                }
            }

            Ok(SavedTray::Saved(SavedTrayReport {
                username: tray.username,
                directory,
                highlights: entries,
                failed,
                not_tried,
                asked: numbers.len(),
                bytes: total_bytes,
                stopped_by,
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    #[tokio::test]
    async fn whole_highlights_refuse_stdout_before_opening_an_account() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-dl-tray-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;

        let refused = engine
            .run::<DownloadHighlightTray>(
                Call::quiet(Who::Active),
                Request {
                    target: Some("someone".into()),
                    highlights: Selection::These(vec![1]),
                    into: PathBuf::new(),
                    mode: SaveMode::Stdout,
                    bounds: Bounds::default(),
                },
            )
            .await
            .unwrap_err();
        assert!(
            refused
                .doc
                .message
                .contains("whole highlight may hold several"),
            "{:?}",
            refused.doc
        );
    }
}
