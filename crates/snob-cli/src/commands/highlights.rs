use std::path::Path;

use anyhow::{Result, anyhow};
use comfy_table::Cell;
use snob_core::doc::saved::{SavedHighlight, SavedTray, SavedTrayReport};
use snob_core::model::printable;
use snob_core::outcome::Outcome;
use snob_engine::actions::highlights::{self, Fetched, Listed, Tray};
use snob_engine::actions::lists::target;
use snob_engine::actions::media::{self, SaveMode, Story};
use snob_engine::api;
use snob_engine::foundations::exit::ExitError;
use snob_engine::foundations::sentences;
use snob_engine::local::paths::AccountPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::app::{Acting, Viewer};

use crate::cli::{Format, HighlightsArgs, StoryFormat};
use crate::commands::common::{self, Switched};
use crate::output::Presentation;
use crate::output::media::empty_document;
use crate::ui;

pub async fn run(
    args: HighlightsArgs,
    store: SecretStore,
    paths: &AccountPaths,
) -> Result<Outcome> {
    args.action.refuse_stdout_download_early()?;
    if args.tell.json {
        common::refuse_json_to_stdout(args.action.output.as_deref())?;
        if args.highlight.is_none() {
            return Err(ExitError::new(
                Outcome::Error,
                "--json tells what is saved of the items of one highlight: give its number, \
                 as in \"snob highlights someone 2 -d all --json -o <directory>\"",
            )
            .into());
        }
    }
    if let (None, Some(selection)) = (args.highlight, args.action.selection()) {
        let destination = args.action.output.as_deref();
        let (into, mode) = crate::output::media::save_target(destination, false);
        let request = api::media::download_highlight_tray::Request {
            target: args.target.clone(),
            highlights: crate::output::media::chosen(selection),
            into,
            mode,
            bounds: args.tell.bounds(),
        };
        return match crate::case::run::<api::media::DownloadHighlightTray>(request, None).await? {
            SavedTray::NotShown(tray) => not_shown(&tray.username, &args),
            SavedTray::Saved(report) => said_saved(&report, destination),
        };
    }
    let browses = args.action.browses(
        args.list.format.is_some(),
        ui::a_human_would_watch_the_listing_scroll_by(),
    );
    if let (Some(number), Some(selection)) = (args.highlight, args.action.selection()) {
        let destination = args.action.output.as_deref();
        let (into, mode) = crate::output::media::save_target(destination, args.tell.json);
        let request = api::media::download_highlights::Request {
            target: args.target.clone(),
            highlight: number as usize,
            items: crate::output::media::chosen(selection),
            into,
            bounds: args.tell.bounds(),
            mode,
        };
        return match crate::case::run::<api::media::DownloadHighlights>(request, None).await? {
            SavedHighlight::Saved(saved) if args.tell.json => crate::output::media::told(&saved),
            SavedHighlight::Saved(saved) => {
                if saved.report.saved.is_empty()
                    && saved.report.failed.is_empty()
                    && saved.report.left.is_empty()
                    && let snob_core::doc::saved::About::Highlight {
                        username,
                        highlight,
                    } = &saved.about
                {
                    let title = if highlight.title.is_empty() {
                        String::new()
                    } else {
                        format!("(\"{}\") ", highlight.title)
                    };
                    ui::info(&format!(
                        "highlight {} of @{} {title}is empty.",
                        highlight.number,
                        printable(username)
                    ));
                    return Ok(Outcome::Ok);
                }
                crate::output::media::print_saved(&saved.report, destination, mode, "stories")
            }
            SavedHighlight::NotShown(tray) => not_shown(&tray.username, &args),
        };
    }
    if !browses {
        let request = api::media::highlights::Request {
            target: args.target.clone(),
            highlight: args.highlight.map(|number| number as usize),
            pictures: false,
        };
        let listed = crate::case::run::<api::media::Highlights>(request, None).await?;
        return match &listed {
            Listed::Tray {
                fetched: Fetched::Hidden { username },
                ..
            } => not_shown(username, &args),
            Listed::Tray {
                fetched: Fetched::Tray(tray),
                ..
            } if tray.entries.is_empty() => none_kept(tray, &args),
            Listed::Tray {
                fetched: Fetched::Tray(tray),
                ..
            } => list_tray(tray, args.list.format, args.action.output.as_deref()),
            Listed::Items {
                tray,
                number,
                items,
                ..
            } if items.is_empty() => nothing_inside(tray, *number, items, &args),
            Listed::Items {
                tray,
                number,
                items,
                ..
            } => list_items(
                tray,
                *number,
                items,
                args.list.format,
                args.action.output.as_deref(),
            ),
        };
    }

    let app = common::reader(&store, paths, args.action.interactive, false)?;
    let typed = common::target_or_own(&app, args.target.as_deref()).await?;

    let known = target::known_pk_of(&app, args.target.as_deref(), &typed)?;
    let tray = match highlights::tray(&app, &typed, app.viewer().pk, known).await? {
        Fetched::Tray(tray) => tray,
        Fetched::Hidden { username } => return not_shown(&username, &args),
    };

    if app.cancel().is_canceled() {
        return Ok(Outcome::Interrupted);
    }

    if tray.entries.is_empty() {
        return none_kept(&tray, &args);
    }

    if let Some(number) = args.highlight
        && number as usize > tray.entries.len()
    {
        return Err(tray.holder().no_such(number as usize));
    }

    let start = args.highlight.map(|number| number as usize - 1);
    browse(app, tray, start, &store, paths).await
}

fn said_saved(report: &SavedTrayReport, destination: Option<&Path>) -> Result<Outcome> {
    if report.asked == 0 {
        ui::info(&format!(
            "@{} has no highlights.",
            printable(&report.username)
        ));
        return Ok(Outcome::Ok);
    }
    for entry in &report.highlights {
        let number = entry.highlight.number;
        let title = if entry.highlight.title.is_empty() {
            String::new()
        } else {
            format!("(\"{}\") ", entry.highlight.title)
        };
        if entry.empty {
            ui::info(&format!(
                "highlight {number} of @{} {title}is empty.",
                printable(&report.username)
            ));
            continue;
        }
        let items = match entry.report.asked() {
            1 => "1 item".to_string(),
            n => format!("{n} items"),
        };
        ui::info(&format!("Highlight {number} {title}- {items}"));
        crate::output::media::say_saved(&entry.report, destination, SaveMode::Directory, true);
    }
    match report.not_all_saved() {
        Some(why) => Err(ExitError::new(report.stopped_by.unwrap_or(Outcome::Error), why).into()),
        None => Ok(Outcome::Ok),
    }
}

async fn browse(
    app: Box<Acting>,
    tray: Tray,
    start: Option<usize>,
    store: &SecretStore,
    paths: &AccountPaths,
) -> Result<Outcome> {
    struct Session {
        app: Box<Acting>,
        tray: Tray,
        start: Option<usize>,
    }
    common::switching(
        Session { app, tray, start },
        async |s: &mut Session, note: String| {
            let start = s.start.take();
            crate::ui::highlights::browse(&s.app, &s.tray, start, paths, store, note).await
        },
        async |s: &Session, to: Viewer| {
            let name = s.tray.username.clone();
            let from = s.app.viewer();
            let switched =
                common::switch(store, paths, from, &to, false, async |app: &mut Acting| {
                    let known = target::known_pk(app, &name)?;
                    match highlights::tray(app, &name, app.viewer().pk, known).await? {
                        Fetched::Tray(tray) if !tray.entries.is_empty() => Ok(tray),
                        Fetched::Tray(tray) => {
                            Err(anyhow!("@{} has no highlights", printable(&tray.username)))
                        }
                        Fetched::Hidden { username } => Err(anyhow!(
                            "@{} is private and {} does not follow it",
                            printable(&username),
                            to.label()
                        )),
                    }
                })
                .await?;
            Ok(match switched {
                Switched::To((app, tray)) => Switched::To(Session {
                    app,
                    tray,
                    start: None,
                }),
                Switched::Refused(note) => Switched::Refused(note),
            })
        },
        |_: &Session, _: bool| {},
    )
    .await
}

fn not_shown(username: &str, args: &HighlightsArgs) -> Result<Outcome> {
    ui::info(&format!(
        "the highlights of @{} are not visible: the account is private and you do not \
         follow it",
        printable(username)
    ));
    let hidden = || -> Result<String> {
        use snob_engine::api::Document as _;
        let document = Fetched::Hidden {
            username: username.to_string(),
        }
        .document();
        Ok(serde_json::to_string_pretty(&document.to_json())?)
    };
    if args.tell.json {
        crate::ui::say!("{}", hidden()?);
    } else if args.action.selection().is_none() && !args.action.interactive {
        let destination = args.action.output.as_deref();
        let format = common::checked_format(args.list.format, destination, "a highlight listing")?;
        empty_document(format, destination, hidden)?;
    }
    Ok(Outcome::Ok)
}

fn none_kept(tray: &Tray, args: &HighlightsArgs) -> Result<Outcome> {
    ui::info(&format!(
        "@{} has no highlights.",
        printable(&tray.username)
    ));
    if args.action.selection().is_none() && !args.action.interactive {
        let destination = args.action.output.as_deref();
        let format = common::checked_format(args.list.format, destination, "a highlight listing")?;
        empty_document(format, destination, || tray_json(tray, format))?;
    }
    Ok(Outcome::Ok)
}

fn nothing_inside(
    tray: &Tray,
    number: usize,
    items: &[Story],
    args: &HighlightsArgs,
) -> Result<Outcome> {
    ui::info(&highlights::empty_highlight(tray, number));
    if args.action.selection().is_none() {
        let destination = args.action.output.as_deref();
        let format =
            common::checked_format(args.list.format, destination, "a highlight's listing")?;
        empty_document(format, destination, || {
            items_json(tray, number, items, format)
        })?;
    }
    Ok(Outcome::Ok)
}

pub(crate) fn stem_of(tray: &Tray, number: usize) -> String {
    highlights::stem_of(tray, number)
}

fn list_tray(
    tray: &Tray,
    format: Option<StoryFormat>,
    destination: Option<&Path>,
) -> Result<Outcome> {
    let format = common::checked_format(format, destination, "a highlight listing")?;
    let text = match format {
        Format::Json | Format::Ndjson => tray_json(tray, format)?,
        _ => tray_table(tray, Presentation::detect(destination)),
    };
    let hint = format!(
        "snob highlights {} <number> to look inside one, -d <number> to save one whole, or -i \
         to browse",
        printable(&tray.username)
    );
    crate::output::media::print_listing(text, destination, &hint)
}

fn list_items(
    tray: &Tray,
    number: usize,
    items: &[Story],
    format: Option<StoryFormat>,
    destination: Option<&Path>,
) -> Result<Outcome> {
    let format = common::checked_format(format, destination, "a highlight's listing")?;
    let text = match format {
        Format::Json | Format::Ndjson => items_json(tray, number, items, format)?,
        _ => items_table(items, Presentation::detect(destination)),
    };
    crate::output::media::print_listing(
        text,
        destination,
        "--download <number> to save one, or --interactive to move through them",
    )
}

fn tray_table(tray: &Tray, presentation: Presentation) -> String {
    let mut table =
        crate::output::media::listing_table(&["#", "Title", "Items", "Updated"], presentation);

    for (index, entry) in tray.entries.iter().enumerate() {
        table.add_row([
            Cell::new(index + 1),
            Cell::new(if entry.title.is_empty() {
                "-"
            } else {
                &entry.title
            }),
            Cell::new(
                entry
                    .declared_items
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "-".into()),
            ),
            Cell::new(
                entry
                    .updated_at
                    .map(sentences::dated)
                    .unwrap_or_else(|| "-".into()),
            ),
        ]);
    }
    table.to_string()
}

fn items_table(items: &[Story], presentation: Presentation) -> String {
    let mut table =
        crate::output::media::listing_table(&["#", "Kind", "Posted", "Mentions"], presentation);

    for (index, story) in items.iter().enumerate() {
        table.add_row([
            Cell::new(index + 1),
            Cell::new(story.kind.label()),
            Cell::new(sentences::dated(story.taken_at)),
            Cell::new(media::mentions_of(story)),
        ]);
    }
    table.to_string()
}

fn tray_json(tray: &Tray, format: Format) -> Result<String> {
    use snob_engine::api::Document as _;
    let document = tray.document().to_json();
    let rows = document["highlights"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    crate::output::media::rows_or_envelope(rows, format, |_| document)
}

fn items_json(tray: &Tray, number: usize, items: &[Story], format: Format) -> Result<String> {
    use snob_engine::api::Document as _;
    let document = tray
        .items_document(number, &tray.entries[number - 1], items)
        .to_json();
    let rows = document["items"].as_array().cloned().unwrap_or_default();
    crate::output::media::rows_or_envelope(rows, format, |_| document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Epoch;
    use snob_engine::actions::highlights::Highlight;
    use snob_engine::actions::media::Kind;

    fn plain() -> Presentation {
        Presentation {
            interactive: false,
            hyperlinks: false,
            color: false,
            width: Some(120),
        }
    }

    fn tray() -> Tray {
        Tray {
            username: "someone".into(),
            entries: vec![
                Highlight {
                    id: "highlight:1".into(),
                    title: "Trip".into(),
                    declared_items: Some(2),
                    created_at: Some(Epoch::new(1_700_000_000)),
                    updated_at: Some(Epoch::new(1_773_576_000)),
                    cover: None,
                },
                Highlight {
                    id: "highlight:2".into(),
                    title: String::new(),
                    declared_items: None,
                    created_at: None,
                    updated_at: None,
                    cover: None,
                },
            ],
        }
    }

    fn items() -> Vec<Story> {
        let story = |kind, mentions: &[&str]| Story {
            pk: format!("30{}", mentions.len()),
            kind,
            taken_at: Epoch::new(1_773_576_000),
            expiring_at: None,
            url: Some(format!("https://cdn.example/{}", mentions.len())),
            mentions: mentions.iter().map(ToString::to_string).collect(),
            thumb: None,
            best: None,
            viewed: Default::default(),
        };
        vec![story(Kind::Photo, &["a", "b"]), story(Kind::Video, &[])]
    }

    #[test]
    fn the_tray_table_marks_what_it_does_not_know_with_a_dash() {
        let updated = sentences::dated(Epoch::new(1_773_576_000));
        assert_eq!(
            tray_table(&tray(), plain()),
            [
                "┌───┬───────┬───────┬──────────────┐".to_string(),
                "│ # ┆ Title ┆ Items ┆ Updated      │".to_string(),
                "╞═══╪═══════╪═══════╪══════════════╡".to_string(),
                format!("│ 1 ┆ Trip  ┆ 2     ┆ {updated} │"),
                "│ 2 ┆ -     ┆ -     ┆ -            │".to_string(),
                "└───┴───────┴───────┴──────────────┘".to_string(),
            ]
            .join("\n")
        );
    }

    #[test]
    fn the_items_table_dates_with_the_year_and_has_no_countdown() {
        let posted = sentences::dated(Epoch::new(1_773_576_000));
        assert_eq!(
            items_table(&items(), plain()),
            [
                "┌───┬───────┬──────────────┬──────────┐".to_string(),
                "│ # ┆ Kind  ┆ Posted       ┆ Mentions │".to_string(),
                "╞═══╪═══════╪══════════════╪══════════╡".to_string(),
                format!("│ 1 ┆ photo ┆ {posted} ┆ @a @b    │"),
                format!("│ 2 ┆ video ┆ {posted} ┆          │"),
                "└───┴───────┴──────────────┴──────────┘".to_string(),
            ]
            .join("\n")
        );
    }

    #[test]
    fn the_json_is_the_rows_or_the_rows_inside_what_they_belong_to() {
        let tray = tray();
        let entries = [
            serde_json::json!({"number": 1, "id": "highlight:1", "title": "Trip", "items": 2,
                "created_at": 1_700_000_000, "updated_at": 1_773_576_000}),
            serde_json::json!({"number": 2, "id": "highlight:2", "title": "", "items": null,
                "created_at": null, "updated_at": null}),
        ];
        let lines = |text: String| -> Vec<serde_json::Value> {
            text.lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        };
        assert_eq!(lines(tray_json(&tray, Format::Ndjson).unwrap()), entries);
        let document: serde_json::Value =
            serde_json::from_str(&tray_json(&tray, Format::Json).unwrap()).unwrap();
        assert_eq!(
            document,
            serde_json::json!({"username": "someone", "highlights": entries})
        );

        let rows = [
            serde_json::json!({"number": 1, "pk": "302", "kind": "photo", "taken_at": 1_773_576_000,
                "mentions": ["a", "b"], "url": "https://cdn.example/2"}),
            serde_json::json!({"number": 2, "pk": "300", "kind": "video", "taken_at": 1_773_576_000,
                "mentions": [], "url": "https://cdn.example/0"}),
        ];
        let items = items();
        assert_eq!(
            lines(items_json(&tray, 1, &items, Format::Ndjson).unwrap()),
            rows
        );
        let document: serde_json::Value =
            serde_json::from_str(&items_json(&tray, 1, &items, Format::Json).unwrap()).unwrap();
        assert_eq!(
            document,
            serde_json::json!({
                "username": "someone",
                "highlight": {"number": 1, "id": "highlight:1", "title": "Trip"},
                "items": rows,
            })
        );
    }
}
