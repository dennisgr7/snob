//! `snob stories`: what an account has up right now, and how to keep a copy.
//!
//! **The listing is the use case `api::media::Stories`**; a download and
//! the view read through an account kept open for them
//! (`snob_engine::actions::stories`), with the rules it keeps.
//! **Downloading a story does not mark it as seen.**

use std::path::Path;

use anyhow::{Result, anyhow};
use comfy_table::Cell;
use snob_core::model::printable;
use snob_engine::actions::lists::target;
use snob_engine::actions::media::{self, Stories, left_of, posted_of};
use snob_engine::actions::stories;
use snob_engine::api;
use snob_engine::runtime::app::{App, Viewer};
use snob_engine::runtime::exit::ExitCode;
use snob_engine::runtime::paths::AccountPaths;
use snob_engine::runtime::secrets::SecretStore;

use crate::cli::{Format, StoriesArgs, StoryFormat};
use crate::commands::common;
use crate::output::Presentation;
use crate::output::media::empty_document;
use crate::ui;

pub async fn run(args: StoriesArgs, store: SecretStore, paths: &AccountPaths) -> Result<ExitCode> {
    args.action.refuse_stdout_download_early()?;
    if args.tell.json {
        common::refuse_json_to_stdout(args.action.output.as_deref())?;
    }
    let videos = crate::commands::posts::videos_of(&args.video, &args.action)?;

    // The browser is the default for a person at a terminal; every explicit
    // flag beats detection. `MediaActionArgs::browses` is the whole rule.
    let browses = args.action.browses(
        args.list.format.is_some(),
        ui::a_human_would_watch_the_listing_scroll_by(),
    );
    if !browses && args.action.selection().is_none() {
        let request = api::media::stories::Request {
            target: args.target.clone(),
            pictures: false,
        };
        let listed = crate::case::run::<api::media::Stories>(request, None).await?;
        if listed.stories.items.is_empty() {
            return none_up(&listed.stories, &args);
        }
        return list(
            &listed.stories,
            args.list.format,
            args.action.output.as_deref(),
        );
    }

    let app = common::reader(&store, paths, args.action.interactive, false)?;
    let typed = common::target_or_own(&app, args.target.as_deref()).await?;

    let known = target::known_pk_of(&app, args.target.as_deref(), &typed)?;
    let stories = stories::named(app.client(), &typed, known).await?;

    if app.cancel().is_canceled() {
        return Ok(ExitCode::Interrupted);
    }

    // `--json` requires `-d`, so a selection is there. Before the empty tray's
    // shortcut: a program asked for a document, and `-d all` of none is an
    // empty one.
    if args.tell.json
        && let Some(selection) = args.action.selection()
    {
        let about =
            serde_json::Map::from_iter([("username".to_string(), stories.username.clone().into())]);
        return crate::output::media::Telling {
            about,
            username: &stories.username,
            kind: "story",
            items: &stories.items,
            selection,
            destination: args.action.output.as_deref(),
            bounds: args.tell.bounds(),
            videos: &videos,
        }
        .run(app.client(), |number| no_such_story(&stories, number))
        .await;
    }

    if stories.items.is_empty() {
        return none_up(&stories, &args);
    }

    if browses {
        return browse(app, stories, &store, paths).await;
    }

    if let Some(selection) = args.action.selection() {
        return crate::output::media::download_selected(
            app.client_shared(),
            printable(&stories.username),
            &stories.items,
            selection,
            args.action.output.as_deref(),
            &videos,
            |number| no_such_story(&stories, number),
        )
        .await;
    }

    list(&stories, args.list.format, args.action.output.as_deref())
}

/// An account with nothing up: said, and for a run that prints a document
/// the listing's own, with nothing in it.
fn none_up(stories: &Stories, args: &StoriesArgs) -> Result<ExitCode> {
    ui::info(&format!(
        "@{} has no stories up right now.",
        printable(&stories.username)
    ));
    if args.action.selection().is_none() && !args.action.interactive {
        let destination = args.action.output.as_deref();
        let format = common::checked_format(args.list.format, destination, "a story listing")?;
        empty_document(format, destination, || as_json(stories, format))?;
    }
    Ok(ExitCode::Ok)
}

/// The list, as the account the command runs as and then as each account the
/// list switches to, fetched again as that one: an account's stories can be
/// hidden from one viewer and not another.
async fn browse(
    app: Box<App>,
    stories: Stories,
    store: &SecretStore,
    paths: &AccountPaths,
) -> Result<ExitCode> {
    common::switching(
        (app, stories),
        async |(app, stories): &mut (Box<App>, Stories), note: String| {
            crate::ui::stories::browse(app.client(), stories, app.viewer(), paths, store, note)
                .await
        },
        async |(app, stories): &(Box<App>, Stories), to: Viewer| {
            let name = stories.username.clone();
            common::switch(
                store,
                paths,
                app.viewer(),
                &to,
                false,
                async |app: &mut App| {
                    let known = target::known_pk(app, &name)?;
                    let stories = stories::named(app.client(), &name, known).await?;
                    if stories.items.is_empty() {
                        anyhow::bail!("@{} has no stories up for it", printable(&stories.username));
                    }
                    Ok(stories)
                },
            )
            .await
        },
        |_: &(Box<App>, Stories), _: bool| {},
    )
    .await
}

/// The sentence for a number the tray does not have.
fn no_such_story(stories: &Stories, number: usize) -> anyhow::Error {
    anyhow!(
        "there is no story {number}: @{} has {}",
        printable(&stories.username),
        match stories.items.len() {
            1 => "one".to_string(),
            n => format!("{n} stories"),
        }
    )
}

/// Prints the listing. The numbers here are what `--download` takes.
fn list(
    stories: &Stories,
    format: Option<StoryFormat>,
    destination: Option<&Path>,
) -> Result<ExitCode> {
    let format = common::checked_format(format, destination, "a story listing")?;
    let text = match format {
        Format::Json | Format::Ndjson => as_json(stories, format)?,
        _ => as_table(stories, Presentation::detect(destination)),
    };
    crate::output::media::print_listing(
        text,
        destination,
        "--download <number> to download one, or --interactive to move through them",
    )
}

fn as_table(stories: &Stories, presentation: Presentation) -> String {
    let mut table = crate::output::media::listing_table(
        &["#", "Kind", "Posted", "Gone in", "Mentions"],
        presentation,
    );

    for (index, story) in stories.items.iter().enumerate() {
        table.add_row([
            Cell::new(index + 1),
            Cell::new(story.kind.label()),
            Cell::new(posted_of(story)),
            Cell::new(left_of(story)),
            Cell::new(media::mentions_of(story)),
        ]);
    }
    table.to_string()
}

/// The listing's JSON, the engine's document (`snob_core::doc::media::Stories`):
/// NDJSON is its stories alone, one to a line. **A story's signed address is
/// in it**: it is what makes the JSON usable by anything else, and it
/// expires on its own.
fn as_json(stories: &Stories, format: Format) -> Result<String> {
    use snob_engine::api::Document as _;
    let document = stories.document().to_json();
    let rows = document["stories"].as_array().cloned().unwrap_or_default();
    crate::output::media::rows_or_envelope(rows, format, |_| document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Epoch;
    use snob_engine::actions::media::{Kind, Story};
    use snob_engine::runtime::sentences;

    fn plain() -> Presentation {
        Presentation {
            interactive: false,
            hyperlinks: false,
            color: false,
            width: Some(120),
        }
    }

    /// A photo tagging two accounts and a video tagging nobody, posted at
    /// midday UTC on the fifteenth, so the drawn date has one width in every
    /// zone.
    fn two_stories() -> Stories {
        let story = |kind, mentions: &[&str]| Story {
            pk: format!("30{}", mentions.len()),
            kind,
            taken_at: Epoch::new(1_773_576_000),
            expiring_at: None,
            url: Some(format!("https://cdn.example/{}", mentions.len())),
            mentions: mentions.iter().map(ToString::to_string).collect(),
            thumb: None,
            best: None,
        };
        Stories {
            username: "someone".into(),
            items: vec![story(Kind::Photo, &["a", "b"]), story(Kind::Video, &[])],
        }
    }

    #[test]
    fn the_table_draws_what_the_listing_numbers() {
        let posted = sentences::stored_on(Epoch::new(1_773_576_000));
        assert_eq!(
            as_table(&two_stories(), plain()),
            [
                "┌───┬───────┬─────────────────┬─────────┬──────────┐".to_string(),
                "│ # ┆ Kind  ┆ Posted          ┆ Gone in ┆ Mentions │".to_string(),
                "╞═══╪═══════╪═════════════════╪═════════╪══════════╡".to_string(),
                format!("│ 1 ┆ photo ┆ {posted} ┆ -       ┆ @a @b    │"),
                format!("│ 2 ┆ video ┆ {posted} ┆ -       ┆          │"),
                "└───┴───────┴─────────────────┴─────────┴──────────┘".to_string(),
            ]
            .join("\n")
        );
    }

    /// NDJSON is the rows alone, one to a line; JSON wraps them with the
    /// account they belong to.
    #[test]
    fn the_json_is_the_rows_or_the_rows_inside_their_account() {
        let stories = two_stories();
        let rows = [
            serde_json::json!({"number": 1, "pk": "302", "kind": "photo", "taken_at": 1_773_576_000,
                "expiring_at": null, "mentions": ["a", "b"], "url": "https://cdn.example/2"}),
            serde_json::json!({"number": 2, "pk": "300", "kind": "video", "taken_at": 1_773_576_000,
                "expiring_at": null, "mentions": [], "url": "https://cdn.example/0"}),
        ];
        let lines: Vec<serde_json::Value> = as_json(&stories, Format::Ndjson)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines, rows);
        let document: serde_json::Value =
            serde_json::from_str(&as_json(&stories, Format::Json).unwrap()).unwrap();
        assert_eq!(
            document,
            serde_json::json!({"username": "someone", "stories": rows})
        );
    }
}
