//! `snob scans`: every account whose lists are stored here, as a scan: the
//! newest pair of whole captures of one moment, its five counts with the
//! account's own writes standing, and what moved since the scan before.
//!
//! **Sends nothing and writes nothing** (`snob_engine::actions::history::scans`), so
//! it builds no `App` and answers in a cooldown too. What moved is between
//! two scans, never a scan and a list read alone.

use anyhow::Result;
use serde_json::Value as Json;
use snob_core::model::scans;
use snob_core::watch::ListDiff;
use snob_engine::actions::history::{self, Read, StoredScan};
use snob_engine::runtime::exit::ExitCode;
use snob_engine::runtime::paths::AccountPaths;

use crate::cli::{Format, ScansArgs};
use crate::output::grid::{Grid, Value};
use crate::output::{self, Presentation, Rendered};

pub fn run(args: ScansArgs, account: &AccountPaths) -> Result<ExitCode> {
    let destination = args.output.path.as_deref();
    let format = output::effective_format(args.output.format, destination);
    output::check_destination(format, destination)?;

    let scans = history::scans(account, account.pk())?;
    let rendered = match format {
        Format::Json => {
            let mut text = serde_json::to_string_pretty(&document(&scans))?;
            text.push('\n');
            Rendered::Text(text)
        }
        other => grid(&scans).render(other, Presentation::detect(destination))?,
    };
    output::write_rendered(&rendered, destination)?;
    crate::ui::info(&match scans.len() {
        0 => "No list of any account is stored here: \"snob scan\" reads yours.".to_string(),
        1 => "1 account's lists are stored here.".to_string(),
        n => format!("{n} accounts' lists are stored here."),
    });
    Ok(ExitCode::Ok)
}

/// The scans as JSON: one object each, the viewer's own first, in the shape
/// `snob_core::model::scans` holds.
fn document(scans: &[StoredScan]) -> Json {
    serde_json::to_value(scans.iter().map(listing).collect::<Vec<_>>())
        .unwrap_or(Json::Array(Vec::new()))
}

fn listing(scan: &StoredScan) -> scans::StoredScan {
    let read = |read: Option<Read>| {
        read.map(|read| scans::ListRead {
            taken_at: read.taken_at.get(),
            count: read.count,
        })
    };
    let moved = |diff: &ListDiff| scans::Moved {
        gained: diff.gained.len(),
        lost: diff.lost.len(),
    };
    scans::StoredScan {
        account: scans::ScannedAccount {
            pk: scan.pk,
            username: scan.username.clone(),
        },
        own: scan.own,
        followers: read(scan.followers),
        following: read(scan.following),
        one_moment: scan.one_moment,
        crossed_at: scan.crossed_at.map(|at| at.get()),
        counts: scan.counts.map(|counts| scans::ScanCounts {
            followers: counts.followers,
            following: counts.following,
            friends: counts.friends,
            fans: counts.fans,
            unfollowers: counts.unfollowers,
        }),
        changes: scan
            .changes
            .as_ref()
            .map(|[followers, following]| scans::ScanChanges {
                followers: moved(followers),
                following: moved(following),
            }),
        unfinished: scan
            .unfinished
            .iter()
            .map(|capture| scans::UnfinishedRead {
                list: capture.snapshot.kind.as_str().to_string(),
                taken_at: capture
                    .snapshot
                    .taken_at
                    .unwrap_or(capture.snapshot.started_at)
                    .get(),
                stopped_by: capture.stopped_by.clone(),
                limited: capture.limited,
            })
            .collect(),
    }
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
    use snob_core::model::{ListKind, User};
    use snob_core::{Epoch, Pk};
    use snob_engine::actions::history::{Listed, Snapshot};
    use snob_engine::actions::lists::cross::Counts;

    fn people(pks: &[u64]) -> Vec<User> {
        pks.iter()
            .map(|&pk| User::named(Pk::new(pk), format!("user{pk}")))
            .collect()
    }

    fn sample() -> Vec<StoredScan> {
        let read = |snapshot_id, taken_at, count| Read {
            snapshot_id,
            taken_at: Epoch::new(taken_at),
            count,
        };
        let own = StoredScan {
            pk: Pk::new(42),
            username: Some("me".into()),
            own: true,
            followers: Some(read(31, 1_773_576_000, 1_204)),
            following: Some(read(32, 1_773_576_300, 380)),
            one_moment: true,
            crossed_at: Some(Epoch::new(1_773_576_400)),
            counts: Some(Counts {
                followers: 1_204,
                following: 380,
                friends: 120,
                fans: 1_084,
                unfollowers: 260,
            }),
            changes: Some([
                ListDiff {
                    gained: people(&[1, 2]),
                    lost: people(&[3]),
                },
                ListDiff {
                    gained: people(&[4]),
                    lost: Vec::new(),
                },
            ]),
            unfinished: vec![Listed {
                snapshot: Snapshot {
                    id: 40,
                    account_pk: Pk::new(42),
                    kind: ListKind::Following,
                    started_at: Epoch::new(1_773_660_000),
                    taken_at: Some(Epoch::new(1_773_660_600)),
                    member_count: 150,
                    declared_count: Some(390),
                    next_cursor: None,
                },
                source: "live".into(),
                complete: false,
                stopped_by: Some("truncated".into()),
                limited: true,
            }],
        };
        let theirs = StoredScan {
            pk: Pk::new(9001),
            username: Some("someone".into()),
            own: false,
            followers: Some(read(12, 1_773_400_000, 9_870)),
            following: None,
            one_moment: false,
            crossed_at: None,
            counts: None,
            changes: None,
            unfinished: Vec::new(),
        };
        vec![own, theirs]
    }

    #[test]
    fn a_populated_scans_listing_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(serde_json::to_string_pretty(&document(&sample())).unwrap());
    }

    #[test]
    fn a_scan_of_lists_read_apart_or_missing_has_no_counts_in_any_format() {
        let scans = sample();
        let said = document(&scans);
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
