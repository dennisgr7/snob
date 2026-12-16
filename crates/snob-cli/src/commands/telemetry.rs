//! `snob telemetry`: what snob records of its own use, seen, turned on or
//! off, or forgotten (`api::telemetry::Settings`), its newest events
//! (`api::telemetry::Recorded`), and written to a file
//! (`api::telemetry::Export`) or printed as it would be written
//! (`api::telemetry::Preview`). This file prints what came back.

use anyhow::Result;
use snob_core::doc::telemetry::{Done, OffSource, Recorded, Telemetry};
use snob_core::outcome::Outcome;
use snob_engine::api;
use snob_engine::api::telemetry::settings::Request;

use crate::cli::{StatusOutputArgs, TelemetryArgs, TelemetryCommand, TelemetryExportArgs};

pub async fn run(args: TelemetryArgs) -> Result<Outcome> {
    let (request, output) = match args.command {
        None => (Request::Show, args.output),
        Some(TelemetryCommand::Status(output)) => (Request::Show, output),
        Some(TelemetryCommand::On(output)) => (Request::TurnOn, output),
        Some(TelemetryCommand::Off(output)) => (Request::TurnOff, output),
        Some(TelemetryCommand::Forget(output)) => (Request::Forget, output),
        Some(TelemetryCommand::Show(show)) => {
            let told = crate::case::run::<api::telemetry::Recorded>(
                api::telemetry::recorded::Request { last: show.last },
                None,
            )
            .await?;
            if show.output.json {
                crate::case::print_json(&told)?;
            } else {
                crate::ui::say!("{}", lines(&told));
            }
            return Ok(Outcome::Ok);
        }
        Some(TelemetryCommand::Export(export)) => return run_export(export).await,
    };
    let told = crate::case::run::<api::telemetry::Settings>(request, None).await?;
    if told.done == Done::Forgotten {
        // The command that forgot leaves nothing of itself behind.
        snob_engine::telemetry::stop();
    }
    print(&told, output)?;
    Ok(Outcome::Ok)
}

/// Writes the file: where `-o` says, else into the current directory under
/// a name of snob's own. `--preview` or `-o -` prints it instead.
async fn run_export(args: TelemetryExportArgs) -> Result<Outcome> {
    use api::telemetry::export::{Place, Request};
    if args.preview || args.output.as_deref() == Some(std::path::Path::new("-")) {
        let export = crate::case::run::<api::telemetry::Preview>(
            api::telemetry::preview::Request {
                depth: args.depth.into(),
            },
            None,
        )
        .await?;
        let text = snob_core::doc::telemetry::as_file(&export)?;
        crate::ui::say!("{}", text.strip_suffix('\n').unwrap_or(&text));
        return Ok(Outcome::Ok);
    }
    let into = match args.output {
        Some(file) => Place::File(file),
        None => Place::Folder(std::env::current_dir()?),
    };
    let told = crate::case::run::<api::telemetry::Export>(
        Request {
            depth: args.depth.into(),
            into,
        },
        None,
    )
    .await?;
    if args.json.json {
        return crate::case::print_json(&told).map(|()| Outcome::Ok);
    }
    crate::ui::info(&format!(
        "Written to {}: {} events, at depth \"{}\", {}. Nothing in it names an account, a \
         person, an address or a file; read it before you hand it over.",
        told.file,
        told.events,
        told.depth.as_str(),
        size(told.bytes)
    ));
    Ok(Outcome::Ok)
}

fn print(told: &Telemetry, output: StatusOutputArgs) -> Result<()> {
    if output.json {
        return crate::case::print_json(told);
    }
    match told.done {
        Done::Shown => crate::ui::say!("{}", describe(told)),
        Done::TurnedOn if told.enabled => crate::ui::info("snob records how it runs again."),
        Done::TurnedOn => crate::ui::warn(&format!(
            "kept as on, but {} still keeps snob from recording here",
            told.off_source
                .and_then(variable)
                .unwrap_or("the environment")
        )),
        Done::TurnedOff => crate::ui::info(
            "snob records nothing more. What it kept stays until it is thirty days old, or \
             until \"snob telemetry forget\".",
        ),
        Done::Forgotten => crate::ui::info("Everything snob recorded here is removed."),
    }
    Ok(())
}

/// The variable that turned recording off, as a person sets it.
fn variable(source: OffSource) -> Option<&'static str> {
    match source {
        OffSource::Setting => None,
        OffSource::DoNotTrack => Some("DO_NOT_TRACK"),
        OffSource::SnobTelemetry => Some("SNOB_TELEMETRY"),
        OffSource::Ci => Some("CI"),
    }
}

/// Where things stand, a line each.
fn describe(told: &Telemetry) -> String {
    let recording = match told.off_source {
        None => "on".to_string(),
        Some(OffSource::Setting) => "off (\"snob telemetry on\" records again)".to_string(),
        Some(OffSource::Ci) => {
            "off by CI in the environment (SNOB_TELEMETRY=1 records here too)".to_string()
        }
        Some(source) => format!(
            "off by {} in the environment",
            variable(source).unwrap_or("a variable")
        ),
    };
    let kept = match (told.kept.oldest, told.kept.newest) {
        (Some(oldest), Some(newest)) if told.kept.events > 0 => format!(
            "{} events, {}, from {} to {}",
            told.kept.events,
            size(told.kept.bytes),
            day(oldest),
            day(newest)
        ),
        _ => "nothing".to_string(),
    };
    let mut lines = vec![
        ("Recording:", recording),
        ("Kept:", kept),
        (
            "Kept at most:",
            format!("{} days and {}", told.keeps.days, size(told.keeps.bytes)),
        ),
    ];
    if told.offer.is_some() {
        lines.push((
            "To hand over:",
            "what led to a failure; \"snob telemetry export\" writes it to a file".to_string(),
        ));
    }
    let mut text: Vec<String> = lines
        .iter()
        .map(|(label, value)| format!("{label:<15}{value}"))
        .collect();
    text.push("It stays on this computer and is never sent.".to_string());
    text.join("\n")
}

/// The events, one a line: when, which run and where in it, the kind, and
/// what it says.
fn lines(told: &Recorded) -> String {
    if told.events.is_empty() {
        return "Nothing is recorded here.".to_string();
    }
    told.events
        .iter()
        .map(|record| {
            let mut said = serde_json::to_value(&record.event).unwrap_or_default();
            let kind = said
                .as_object_mut()
                .and_then(|fields| fields.remove("kind"))
                .and_then(|kind| kind.as_str().map(str::to_string))
                .unwrap_or_default();
            format!(
                "{}  run {}  #{:<4} {kind:<12} {said}",
                moment(record.at),
                record.run,
                record.seq
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// "Dec 1, 2026", in the local zone.
fn day(at: snob_core::EpochMs) -> String {
    snob_engine::foundations::sentences::dated(at.to_epoch())
}

/// "Dec 1 10:22:03.123", in the local zone.
fn moment(at: snob_core::EpochMs) -> String {
    jiff::Timestamp::from_millisecond(at.get())
        .map(|at| {
            jiff::tz::TimeZone::system()
                .to_datetime(at)
                .strftime("%b %-d %H:%M:%S%.3f")
                .to_string()
        })
        .unwrap_or_else(|_| at.get().to_string())
}

/// "3.1 MB", "128 MiB" for the cap, "12 KB".
fn size(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB && bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else if bytes >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB as f64)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_reads_a_line_each() {
        let told = snob_core::doc::telemetry::shown();
        let said = describe(&told);
        assert!(said.contains("Recording:     on"), "{said}");
        assert!(said.contains("12480 events, 3.1 MB"), "{said}");
        assert!(said.contains("30 days and 128 MiB"), "{said}");
        assert!(said.contains("snob telemetry export"), "{said}");
        let off = describe(&snob_core::doc::telemetry::off());
        assert!(
            off.contains("off by CI in the environment (SNOB_TELEMETRY=1 records here too)")
                && off.contains("Kept:          nothing"),
            "{off}"
        );
        for (source, said) in [
            (
                OffSource::DoNotTrack,
                "off by DO_NOT_TRACK in the environment",
            ),
            (
                OffSource::SnobTelemetry,
                "off by SNOB_TELEMETRY in the environment",
            ),
            (
                OffSource::Setting,
                "off (\"snob telemetry on\" records again)",
            ),
        ] {
            let told = Telemetry {
                enabled: false,
                off_by: Some(source.off_by()),
                off_source: Some(source),
                ..snob_core::doc::telemetry::off()
            };
            assert!(describe(&told).contains(said), "{source:?}");
        }
    }

    #[test]
    fn an_event_reads_as_one_line_without_its_kind_twice() {
        let told = snob_core::doc::telemetry::recorded();
        let said = lines(&told);
        assert_eq!(said.lines().count(), told.events.len());
        let first = said.lines().next().unwrap();
        assert!(first.contains("run 1  #0    started"), "{first}");
        assert!(!first.contains("\"kind\""), "{first}");
    }
}
