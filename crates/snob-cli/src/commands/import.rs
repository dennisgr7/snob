//! `snob import dyi`: reads the archive Instagram hands over under "Download
//! your information" (the use case `api::lists::ImportDyi`) and prints the
//! same relationships the live commands do. **It stores nothing.**

use std::path::PathBuf;

use anyhow::Result;
use clap::Subcommand;
use snob_core::doc::Document as _;
use snob_core::doc::import::Imported;
use snob_core::outcome::Outcome;
use snob_engine::api;

use crate::cli::Format;
use crate::output::{self, Rendered};
use crate::ui;

/// `snob import`'s subcommands. Next to the one function that takes them.
#[derive(Subcommand, Debug)]
pub enum ImportCommand {
    /// Import Instagram's "Download your information" archive
    Dyi {
        /// The archive Instagram sent, or the folder it was extracted into
        path: PathBuf,
    },
}

pub async fn run(command: ImportCommand) -> Result<Outcome> {
    let ImportCommand::Dyi { path } = command;
    let imported =
        crate::case::run_quiet::<api::lists::ImportDyi>(api::lists::import_dyi::Request {
            path: path.clone(),
        })
        .await?;

    ui::info(&format!(
        "Read {} followers and {} following from the {} export at {}",
        imported.counts.followers,
        imported.counts.following,
        imported.form,
        path.display()
    ));
    ui::warn(
        "an export describes the moment Instagram built it, not this one; \
         anything that changed since is not in here",
    );

    let format = output::effective_format(None, None);
    output::write_rendered(&render(&imported, format)?, None)?;
    Ok(Outcome::Ok)
}

fn render(imported: &Imported, format: Format) -> Result<Rendered> {
    // Without `--format` or `-o` the choice is only ever a table on a terminal
    // or JSON down a pipe; the other formats cannot be reached from here.
    if format == Format::Table {
        let counts = &imported.counts;
        let mut out = String::new();
        for (label, count) in [
            ("Followers:", counts.followers),
            ("Following:", counts.following),
            ("Friends:", counts.friends),
            ("Fans:", counts.fans),
            ("Unfollowers:", counts.unfollowers),
        ] {
            out.push_str(&format!("{label:<14}{count}\n"));
        }
        if !imported.unfollowers.is_empty() {
            out.push('\n');
            for name in &imported.unfollowers {
                // Off a file somebody else could have written, and drawn on a
                // terminal: the same rule as every name off the wire.
                out.push_str(&snob_core::model::printable(name));
                out.push('\n');
            }
        }
        return Ok(Rendered::Text(out));
    }

    let mut text = serde_json::to_string_pretty(&imported.to_json())?;
    text.push('\n');
    Ok(Rendered::Text(text))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn rendered_text(imported: &Imported, format: Format) -> String {
        let Rendered::Text(text) = render(imported, format).unwrap() else {
            panic!("every import form is text");
        };
        text
    }

    #[test]
    fn the_json_output_names_where_it_came_from() {
        let value: Value = serde_json::from_str(&rendered_text(
            &snob_core::doc::import::imported(),
            Format::Json,
        ))
        .unwrap();
        assert_eq!(value["source"], "dyi");
        assert_eq!(value["counts"]["unfollowers"], 1);
        assert_eq!(value["unfollowers"][0], "dan");
        assert_eq!(value["fans"][0], "ann");
        assert_eq!(value["friends"][0], "bob");
    }

    #[test]
    fn the_table_lists_the_unfollowers_under_the_counts() {
        let table = rendered_text(&snob_core::doc::import::imported(), Format::Table);
        assert!(table.contains("Followers:    2\n"), "{table}");
        assert!(table.contains("Unfollowers:  1\n"), "{table}");
        assert!(table.ends_with("\ndan\n"), "{table}");
    }
}
