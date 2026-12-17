//! `snob app`: the desktop app's settings, shown or changed
//! (`api::app::Settings`). This file prints what came back.

use anyhow::Result;
use snob_core::doc::app::{AppSettings, Done};
use snob_core::outcome::Outcome;
use snob_core::telemetry::Depth;
use snob_engine::api;
use snob_engine::api::app::settings::{Change, Request};

use crate::cli::{AppArgs, OnOff};

pub async fn run(args: AppArgs) -> Result<Outcome> {
    let change = Change {
        theme: args.theme.map(Into::into),
        language: args.language.map(|language| language.0),
        keep_in_tray: args.keep_in_tray.map(OnOff::on),
        start_with_system: args.start_with_system.map(OnOff::on),
        diagnostics: args.diagnostics.map(Into::into),
        incognito: args.incognito.map(OnOff::on),
    };
    let request = if change.is_empty() {
        Request::Show
    } else {
        Request::Change(change)
    };
    let told = crate::case::run::<api::app::Settings>(request, None).await?;
    if args.output.json {
        crate::case::print_json(&told)?;
    } else {
        crate::ui::say!("{}", describe(&told));
        if told.done == Done::Changed {
            crate::ui::info(
                "The app follows these as it runs; the theme and the language from its next start.",
            );
        }
    }
    Ok(Outcome::Ok)
}

/// The settings, a line each, and whether the app is here.
fn describe(told: &AppSettings) -> String {
    let on = |yes: bool| if yes { "on" } else { "off" };
    let diagnostics = match told.diagnostics {
        Depth::Stats => "counts alone",
        Depth::Failures => "counts, and what led to each failure",
        Depth::Full => "every event",
    };
    let mut lines: Vec<String> = [
        ("Theme:", told.theme.as_str().to_string()),
        (
            "Language:",
            told.language
                .clone()
                .unwrap_or_else(|| "the system's".into()),
        ),
        (
            "Stays in the notification area:",
            on(told.keep_in_tray).to_string(),
        ),
        (
            "Starts with the system:",
            on(told.start_with_system).to_string(),
        ),
        ("Diagnostic data handed over:", diagnostics.to_string()),
        ("Incognito:", on(told.incognito).to_string()),
    ]
    .into_iter()
    .map(|(what, value)| format!("{what:<32} {value}"))
    .collect();
    if !told.installed {
        lines.push(String::new());
        lines.push(
            "The desktop app is not installed on this computer: these are kept for it, and none \
             can be changed."
                .into(),
        );
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_setting_is_a_line_and_no_app_is_said() {
        let changed = snob_core::doc::app::changed();
        let said = describe(&changed);
        assert!(said.contains("Theme:") && said.contains("dark"), "{said}");
        assert!(
            said.lines()
                .any(|line| line.starts_with("Starts with the system:") && line.ends_with(" on")),
            "{said}"
        );
        assert!(!said.contains("not installed"), "{said}");
        assert!(
            said.lines()
                .any(|line| line.starts_with("Incognito:") && line.ends_with(" off")),
            "{said}"
        );
        let none = describe(&AppSettings {
            installed: false,
            ..changed
        });
        assert!(none.contains("not installed"), "{none}");
    }
}
