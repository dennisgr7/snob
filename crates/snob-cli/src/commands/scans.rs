//! `snob scans`: every account whose lists are stored here, as a scan: the
//! newest pair of whole captures of one moment, its five counts with the
//! account's own writes standing, and what moved since the scan before; the
//! use case `api::history::Scans`.
//!
//! **Sends nothing and writes nothing**, so it answers in a cooldown too.
//! What moved is between two scans, never a scan and a list read alone.

use anyhow::Result;
use snob_engine::actions::history::{Read, StoredScan};
use snob_engine::api::{self, Document as _};
use snob_engine::foundations::exit::ExitCode;

use crate::cli::{Format, ScansArgs};
use crate::output::grid::{Grid, Value};
use crate::output::{self, Presentation, Rendered};

pub async fn run(args: ScansArgs) -> Result<ExitCode> {
    let destination = args.output.path.as_deref();
    let format = output::effective_format(args.output.format, destination);
    output::check_destination(format, destination)?;

    let found =
        crate::case::run::<api::history::Scans>(api::history::scans::Request::default(), None)
            .await?;
    let scans = &found.scans;
    let rendered = match format {
        Format::Json => {
            let mut text = serde_json::to_string_pretty(&found.to_json())?;
            text.push('\n');
            Rendered::Text(text)
        }
        other => grid(scans).render(other, Presentation::detect(destination))?,
    };
    output::write_rendered(&rendered, destination)?;
    crate::ui::info(&match scans.len() {
        0 => "No list of any account is stored here: \"snob scan\" reads yours.".to_string(),
        1 => "1 account's lists are stored here.".to_string(),
        n => format!("{n} accounts' lists are stored here."),
    });
    Ok(ExitCode::Ok)
}

/// One row per account, as a table, csv, markdown or a workbook shows it.
fn grid(scans: &[StoredScan]) -> Grid {
    let number = |n: Option<usize>| n.map_or(Value::Empty, |n| Value::Number(n as u64));
    Grid {
        columns: vec![
            ("username", "Account"),
            ("pk", "Pk"),
            ("taken_at", "Read"),
            ("one_moment", "Crossed"),
            ("crossed_at", "As of"),
            ("followers", "Followers"),
            ("following", "Following"),
            ("friends", "Friends"),
            ("fans", "Fans"),
            ("unfollowers", "Not following back"),
            ("moved", "Since the scan before"),
            ("unfinished", "Latest not finished"),
        ],
        rows: scans
            .iter()
            .map(|scan| {
                let counts = scan.counts;
                let read =
                    |read: Option<Read>| read.map_or(Value::Empty, |r| Value::Number(r.count));
                vec![
                    Value::text(scan.username.as_deref()),
                    Value::Text(scan.pk.to_string()),
                    scan.taken_at().map_or(Value::Empty, Value::Moment),
                    Value::Flag(scan.one_moment),
                    scan.crossed_at.map_or(Value::Empty, Value::Moment),
                    read(scan.followers),
                    read(scan.following),
                    number(counts.map(|c| c.friends)),
                    number(counts.map(|c| c.fans)),
                    number(counts.map(|c| c.unfollowers)),
                    scan.changes
                        .as_ref()
                        .map_or(Value::Empty, |[followers, following]| {
                            Value::Text(format!(
                                "followers +{} -{}, following +{} -{}",
                                followers.gained.len(),
                                followers.lost.len(),
                                following.gained.len(),
                                following.lost.len()
                            ))
                        }),
                    scan.unfinished.first().map_or(Value::Empty, |capture| {
                        Value::Text(format!(
                            "{}: {}",
                            capture.snapshot.kind,
                            capture.stopped_by.as_deref().unwrap_or("stopped")
                        ))
                    }),
                ]
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value as Json;
    use snob_core::Epoch;
    use snob_engine::actions::history::{Scans, populated_scans};

    #[test]
    fn a_scan_of_lists_read_apart_or_missing_has_no_counts_in_any_format() {
        let scans = populated_scans();
        let said = Scans {
            scans: scans.clone(),
        }
        .to_json();
        assert_eq!(said[1]["counts"], Json::Null);
        assert_eq!(said[1]["following"], Json::Null);
        let grid = grid(&scans);
        assert_eq!(grid.rows[1][4], Value::Empty, "no moment of lists apart");
        assert_eq!(grid.rows[0][4], Value::Moment(Epoch::new(1_773_576_400)));
        assert_eq!(grid.rows[1][7], Value::Empty, "no friends of lists apart");
        assert_eq!(grid.rows[0][7], Value::Number(120));
        assert!(matches!(&grid.rows[0][10], Value::Text(moved) if moved.contains("+2 -1")));
    }
}
