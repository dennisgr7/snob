use std::path::{Path, PathBuf};

use anyhow::Result;
use comfy_table::{ContentArrangement, Table, presets};
use snob_core::doc::saved::{Report, Saved as Told};
use snob_core::outcome::Outcome;
use snob_engine::actions::media::{SaveMode, Selection, VideosAsked};
use snob_engine::foundations::exit::ExitError;
use snob_engine::platform::files;

use crate::cli::{DownloadSelection, Format, VideoArgs};
use crate::output::{self, Presentation, Rendered};
use crate::ui;

pub(crate) fn print_listing(
    mut text: String,
    destination: Option<&Path>,
    hint: &str,
) -> Result<Outcome> {
    text.push('\n');
    output::write_rendered(&Rendered::Text(text), destination)?;

    if destination.is_none() && Presentation::detect(None).interactive {
        ui::info(hint);
    }
    Ok(Outcome::Ok)
}

pub(crate) fn listing_table(headers: &[&str], presentation: Presentation) -> Table {
    let mut table = Table::new();
    table.load_style(presets::UTF8_FULL_CONDENSED);
    table.set_content_arrangement(ContentArrangement::Dynamic);
    if let Some(width) = presentation.width {
        table.set_width(width);
    }
    table.set_header(output::table::header_cells(headers, presentation));
    if presentation.color {
        table.enforce_styling();
    }
    table
}

pub(crate) fn rows_or_envelope(
    rows: Vec<serde_json::Value>,
    format: Format,
    envelope: impl FnOnce(Vec<serde_json::Value>) -> serde_json::Value,
) -> Result<String> {
    Ok(match format {
        Format::Ndjson => rows
            .iter()
            .map(serde_json::to_string)
            .collect::<Result<Vec<_>, _>>()?
            .join("\n"),
        _ => serde_json::to_string_pretty(&envelope(rows))?,
    })
}

pub(crate) fn empty_document(
    format: Format,
    destination: Option<&Path>,
    json: impl FnOnce() -> Result<String>,
) -> Result<()> {
    if format != Format::Json {
        return Ok(());
    }
    let mut text = json()?;
    text.push('\n');
    output::write_rendered(&Rendered::Text(text), destination)
}

pub(crate) fn chosen(selection: DownloadSelection) -> Selection {
    match selection {
        DownloadSelection::All => Selection::All,
        DownloadSelection::These(numbers) => Selection::These(numbers),
    }
}

pub(crate) fn videos_asked(video: &VideoArgs) -> VideosAsked {
    VideosAsked {
        quality: video.quality.map(Into::into),
        ffmpeg: video.ffmpeg.clone(),
    }
}

pub(crate) fn save_target(destination: Option<&Path>, json: bool) -> (PathBuf, SaveMode) {
    if json {
        return (
            destination.unwrap_or(Path::new(".")).to_path_buf(),
            SaveMode::Directory,
        );
    }
    match destination {
        Some(path) if files::is_stdout(path) => (PathBuf::new(), SaveMode::Stdout),
        Some(path) => (path.to_path_buf(), SaveMode::PathOrDir),
        None => (PathBuf::from("."), SaveMode::Directory),
    }
}

pub(crate) fn told(saved: &Told) -> Result<Outcome> {
    crate::case::print_json(saved)?;
    match saved.not_all_saved() {
        Some(why) => Err(ExitError::new(Outcome::Error, why)
            .with_reason("not_all_saved")
            .into()),
        None => Ok(Outcome::Ok),
    }
}

pub(crate) fn print_saved(
    report: &Report,
    destination: Option<&Path>,
    mode: SaveMode,
    noun: &str,
) -> Result<Outcome> {
    if mode == SaveMode::Stdout {
        return Ok(Outcome::Ok);
    }
    let total = report.asked();
    say_saved(report, destination, mode, total > 1);
    match report.not_downloaded(noun) {
        None => Ok(Outcome::Ok),
        Some(_) if total == 1 => {
            Err(ExitError::new(Outcome::Error, report.failed[0].why.clone()).into())
        }
        Some(why) => Err(ExitError::new(Outcome::Error, why).into()),
    }
}

pub(crate) fn say_saved(
    report: &Report,
    destination: Option<&Path>,
    mode: SaveMode,
    numbered: bool,
) {
    let total = report.asked();
    let single_named =
        mode == SaveMode::PathOrDir && total == 1 && destination.is_some_and(|path| !path.is_dir());
    let dir = destination.unwrap_or(Path::new("."));
    for row in &report.saved {
        if let Some(Some(note)) = &row.note {
            ui::warn(note);
        }
        let path = if single_named {
            destination
                .expect("checked single_named")
                .display()
                .to_string()
        } else {
            match &row.file {
                Some(name) => dir.join(name).display().to_string(),
                None => dir.display().to_string(),
            }
        };
        let verb = if row.already {
            "Already saved"
        } else {
            "Saved"
        };
        if numbered {
            ui::info(&format!("{verb} {}: {path}", row.item));
        } else {
            ui::info(&format!("{verb} {path}"));
        }
    }
}
