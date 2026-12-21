use snob_core::Epoch;

use super::flow::Named;
use super::profile::Side;
use super::scan::{Phase, phase};
use crate::backend::feed::TrayEntry;
use crate::backend::{Moves, Next, Run, RunGoing, ScanProgress, ScanRow, Scanning, Tally};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub owner: Named,
    pub own: bool,
    pub when: Option<Epoch>,
    pub counts: Option<Tally>,
    pub moved: Moved,
    pub moves: Option<[Moves; 2]>,
    pub note: Option<Note>,
    pub going: Option<Phase>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moved {
    NoScanBefore,
    Same,
    Changed(Vec<(Side, u64, u64)>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    Apart,
    Missing(Side),
    Unfinished,
}

fn moved(changes: Option<Vec<(Side, u64, u64)>>) -> Moved {
    let Some(changes) = changes else {
        return Moved::NoScanBefore;
    };
    let changed: Vec<_> = changes
        .into_iter()
        .filter(|(_, gained, lost)| *gained > 0 || *lost > 0)
        .collect();
    if changed.is_empty() {
        Moved::Same
    } else {
        Moved::Changed(changed)
    }
}

fn row(scan: ScanRow) -> Row {
    let note = if scan.apart {
        Some(Note::Apart)
    } else if let Some(side) = scan.missing {
        Some(Note::Missing(side))
    } else if scan.unfinished {
        Some(Note::Unfinished)
    } else {
        None
    };
    Row {
        owner: scan.owner,
        own: scan.own,
        when: scan.taken_at,
        counts: scan
            .counts
            .filter(|_| !scan.apart && scan.missing.is_none()),
        moved: moved(scan.changes),
        moves: scan.moves,
        note,
        going: None,
    }
}

pub fn rows(
    scans: Vec<ScanRow>,
    going: Option<(&Scanning, Option<&ScanProgress>)>,
) -> (Option<Row>, Vec<Row>) {
    let mut own = None;
    let mut others = Vec::new();
    for scan in scans {
        if scan.own && own.is_none() {
            own = Some(row(scan));
        } else {
            others.push(row(scan));
        }
    }
    if let Some((scanning, progress)) = going {
        let at = progress.map_or(Phase::Starting, phase);
        let mine = scanning.owner.pk == scanning.viewer;
        let found = own
            .iter_mut()
            .chain(others.iter_mut())
            .find(|row| row.owner.pk == scanning.owner.pk);
        match found {
            Some(row) => row.going = Some(at),
            None => {
                let first = Row {
                    owner: scanning.owner.clone(),
                    own: mine,
                    when: None,
                    counts: None,
                    moved: Moved::NoScanBefore,
                    moves: None,
                    note: None,
                    going: Some(at),
                };
                if mine {
                    own = Some(first);
                } else {
                    others.insert(0, first);
                }
            }
        }
    }
    (own, others)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Who(Named),
    When(Epoch),
    Counts { tally: Tally, own: bool },
    Moved(Moved),
    Note(Note),
    Going(Phase),
}

pub fn label(row: &Row) -> Vec<Part> {
    let mut parts = vec![Part::Who(row.owner.clone())];
    if let Some(when) = row.when {
        parts.push(Part::When(when));
    }
    if let Some(tally) = row.counts {
        parts.push(Part::Counts {
            tally,
            own: row.own,
        });
        parts.push(Part::Moved(row.moved.clone()));
    }
    if let Some(note) = row.note {
        parts.push(Part::Note(note));
    }
    if let Some(going) = &row.going {
        parts.push(Part::Going(going.clone()));
    }
    parts
}

pub const FEED_WIDTH: f32 = 820.0;
pub const SUMMARY_WIDTH: f32 = 320.0;
pub const COLUMNS_GAP: f32 = 48.0;
pub const WIDEST: f32 = FEED_WIDTH + COLUMNS_GAP + SUMMARY_WIDTH;
const FEED_AT_LEAST: f32 = 420.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Columns {
    Beside,
    Stacked,
}

pub fn columns(room: f32, scale: f32) -> Columns {
    let scale = scale.max(1.0);
    if room >= (FEED_AT_LEAST + COLUMNS_GAP + SUMMARY_WIDTH) * scale {
        Columns::Beside
    } else {
        Columns::Stacked
    }
}

pub fn tray_order(mut entries: Vec<TrayEntry>) -> Vec<TrayEntry> {
    entries.sort_by_key(|entry| entry.seen);
    entries
}

pub fn card_shape(size: Option<(u32, u32)>) -> f32 {
    const TALLEST: f32 = 4.0 / 5.0;
    const WIDEST: f32 = 1.91;
    match size {
        Some((wide, tall)) if wide > 0 && tall > 0 => {
            (wide as f32 / tall as f32).clamp(TALLEST, WIDEST)
        }
        _ => TALLEST,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutomationSaid {
    Running { read: u64, of: Option<u64> },
    Next(Next),
    Failed(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationLine {
    pub id: String,
    pub name: String,
    pub said: AutomationSaid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationFacts {
    pub id: String,
    pub name: String,
    pub newest: Option<Run>,
    pub next: Next,
    pub going: Option<RunGoing>,
}

pub fn automation_lines(facts: &[AutomationFacts]) -> Vec<AutomationLine> {
    let mut lines: Vec<AutomationLine> = Vec::new();
    let taken = |lines: &[AutomationLine], id: &str| lines.iter().any(|line| line.id == id);
    if let Some(running) = facts
        .iter()
        .find(|one| one.newest.as_ref().is_some_and(|run| run.running))
    {
        let (read, of) = running
            .going
            .as_ref()
            .map_or((0, None), |going| (going.read, going.of));
        lines.push(AutomationLine {
            id: running.id.clone(),
            name: running.name.clone(),
            said: AutomationSaid::Running { read, of },
        });
    }
    let due = facts
        .iter()
        .filter(|one| !taken(&lines, &one.id))
        .filter_map(|one| match one.next {
            Next::Now => Some((i64::MIN, one)),
            Next::At(at) => Some((at.get(), one)),
            Next::ByHand | Next::Never => None,
        })
        .min_by_key(|(at, _)| *at);
    if let Some((_, one)) = due {
        lines.push(AutomationLine {
            id: one.id.clone(),
            name: one.name.clone(),
            said: AutomationSaid::Next(one.next),
        });
    }
    let failed = facts
        .iter()
        .filter(|one| !taken(&lines, &one.id))
        .find(|one| {
            one.newest
                .as_ref()
                .is_some_and(|run| !run.running && run.outcome.as_deref() != Some("ok"))
        });
    if let Some(one) = failed {
        lines.push(AutomationLine {
            id: one.id.clone(),
            name: one.name.clone(),
            said: AutomationSaid::Failed(one.newest.as_ref().and_then(|run| run.outcome.clone())),
        });
    }
    lines
}

pub fn run_share(read: u64, of: Option<u64>) -> Option<f32> {
    of.filter(|of| *of > 0)
        .map(|of| (read as f32 / of as f32).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Pk;

    const ME: Pk = Pk::new(42);

    fn named(pk: u64, name: &str) -> Named {
        Named {
            pk: Pk::new(pk),
            username: Some(name.into()),
        }
    }

    fn tally() -> Tally {
        Tally {
            followers: 1_204,
            following: 380,
            friends: 120,
            fans: 1_084,
            unfollowers: 260,
            followed_by: None,
        }
    }

    fn scan(owner: Named, at: i64) -> ScanRow {
        ScanRow {
            own: owner.pk == ME,
            owner,
            taken_at: Some(Epoch::new(at)),
            counts: Some(tally()),
            changes: None,
            moves: None,
            apart: false,
            missing: None,
            unfinished: false,
        }
    }

    fn scanning(owner: Named) -> Scanning {
        Scanning {
            id: "j00000000000000000000000001".into(),
            viewer: ME,
            owner,
            ends_with_the_app: false,
        }
    }

    #[test]
    fn the_own_account_comes_first_then_the_others_newest_first() {
        let (own, others) = rows(
            vec![
                scan(named(7, "newest"), 300),
                scan(named(42, "me"), 100),
                scan(named(8, "older"), 200),
            ],
            None,
        );
        assert_eq!(own.map(|row| row.owner.pk), Some(ME));
        let order: Vec<u64> = others.iter().map(|row| row.owner.pk.get()).collect();
        assert_eq!(order, [7, 8], "as the engine ordered them");
        let (own, others) = rows(vec![scan(named(7, "theirs"), 300)], None);
        assert!(own.is_none(), "never scanned its own");
        assert_eq!(others.len(), 1);
    }

    #[test]
    fn a_first_scan_says_there_is_none_before_and_one_after_says_what_moved_between_scans() {
        let (own, _) = rows(vec![scan(named(42, "me"), 100)], None);
        assert_eq!(own.unwrap().moved, Moved::NoScanBefore);

        let same = ScanRow {
            changes: Some(vec![(Side::Followers, 0, 0), (Side::Following, 0, 0)]),
            ..scan(named(42, "me"), 100)
        };
        assert_eq!(rows(vec![same], None).0.unwrap().moved, Moved::Same);

        let moved = ScanRow {
            changes: Some(vec![(Side::Followers, 12, 3), (Side::Following, 0, 0)]),
            ..scan(named(42, "me"), 100)
        };
        assert_eq!(
            rows(vec![moved], None).0.unwrap().moved,
            Moved::Changed(vec![(Side::Followers, 12, 3)]),
            "only the lists that moved"
        );
    }

    #[test]
    fn a_scan_of_different_moments_or_unfinished_shows_no_counts_of_crossings() {
        let apart = ScanRow {
            apart: true,
            ..scan(named(7, "apart"), 100)
        };
        let unfinished_alone = ScanRow {
            unfinished: true,
            counts: None,
            ..scan(named(8, "short"), 100)
        };
        let unfinished_after_one = ScanRow {
            unfinished: true,
            ..scan(named(9, "before"), 100)
        };
        let one_list = ScanRow {
            missing: Some(Side::Following),
            ..scan(named(10, "one"), 100)
        };
        let (_, others) = rows(
            vec![apart, unfinished_alone, unfinished_after_one, one_list],
            None,
        );
        assert_eq!(others[3].counts, None, "a list alone is never crossed");
        assert_eq!(others[3].note, Some(Note::Missing(Side::Following)));
        assert_eq!(others[0].counts, None, "never crossed apart");
        assert_eq!(others[0].note, Some(Note::Apart));
        assert_eq!(others[1].counts, None);
        assert_eq!(others[1].note, Some(Note::Unfinished));
        assert_eq!(
            others[2].counts,
            Some(tally()),
            "the whole scan before it, not its own"
        );
        assert_eq!(others[2].note, Some(Note::Unfinished));
        assert!(
            !label(&others[0])
                .iter()
                .any(|part| matches!(part, Part::Counts { .. } | Part::Moved(_)))
        );
    }

    #[test]
    fn a_row_s_name_holds_its_counts_and_what_moved() {
        let moved = ScanRow {
            changes: Some(vec![(Side::Following, 1, 0)]),
            ..scan(named(42, "me"), 100)
        };
        let (own, _) = rows(vec![moved], None);
        assert_eq!(
            label(&own.unwrap()),
            [
                Part::Who(named(42, "me")),
                Part::When(Epoch::new(100)),
                Part::Counts {
                    tally: tally(),
                    own: true
                },
                Part::Moved(Moved::Changed(vec![(Side::Following, 1, 0)])),
            ]
        );
    }

    #[test]
    fn the_row_of_the_account_being_scanned_says_how_far() {
        let theirs = named(7, "theirs");
        let progress = ScanProgress {
            reading: Some(Side::Followers),
            read: 140,
            of: Some(9_870),
            ..ScanProgress::default()
        };
        let job = scanning(theirs.clone());
        let (_, others) = rows(
            vec![scan(named(8, "older"), 200), scan(theirs.clone(), 100)],
            Some((&job, Some(&progress))),
        );
        let reading = Phase::Reading {
            side: Side::Followers,
            read: 140,
            of: Some(9_870),
        };
        assert_eq!(others[1].going, Some(reading.clone()));
        assert_eq!(others[0].going, None);
        assert_eq!(label(&others[1]).last(), Some(&Part::Going(reading)));

        let first = named(9, "first");
        let job = scanning(first.clone());
        let (own, others) = rows(vec![scan(named(8, "older"), 200)], Some((&job, None)));
        assert!(own.is_none());
        assert_eq!(others[0].owner, first);
        assert_eq!(others[0].going, Some(Phase::Starting));
        assert_eq!(
            label(&others[0]),
            [Part::Who(first), Part::Going(Phase::Starting)]
        );
    }

    #[test]
    fn the_summary_stands_beside_the_feed_only_where_both_fit_whole() {
        assert_eq!(columns(1100.0, 1.0), Columns::Beside);
        assert_eq!(columns(780.0, 1.0), Columns::Stacked);
        assert_eq!(columns(1100.0, 2.0), Columns::Stacked, "text at 200%");
        assert_eq!(columns(2200.0, 2.0), Columns::Beside);
    }

    #[test]
    fn the_tray_puts_the_stories_not_seen_first_and_keeps_instagrams_order_in_each() {
        let entry = |pk: u64, seen: bool| TrayEntry {
            owner: named(pk, "someone"),
            picture: None,
            picture_at: None,
            seen,
            latest_at: None,
        };
        let order: Vec<u64> = tray_order(vec![
            entry(1, true),
            entry(2, false),
            entry(3, true),
            entry(4, false),
        ])
        .iter()
        .map(|entry| entry.owner.pk.get())
        .collect();
        assert_eq!(order, [2, 4, 1, 3]);
    }

    #[test]
    fn a_card_takes_its_pictures_shape_within_instagrams_bounds() {
        assert!((card_shape(Some((1080, 1350))) - 0.8).abs() < 1e-6);
        assert!(
            (card_shape(Some((1080, 1920))) - 0.8).abs() < 1e-6,
            "a reel"
        );
        assert!((card_shape(Some((1080, 300))) - 1.91).abs() < 1e-6);
        assert!((card_shape(Some((1080, 1080))) - 1.0).abs() < 1e-6);
        assert!((card_shape(None) - 0.8).abs() < 1e-6);
        assert!((card_shape(Some((0, 0))) - 0.8).abs() < 1e-6);
    }

    fn run(running: bool, outcome: Option<&str>) -> Run {
        Run {
            id: 1,
            automation: String::new(),
            started_at: Epoch::new(100),
            ended_at: (!running).then(|| Epoch::new(200)),
            outcome: outcome.map(str::to_string),
            requests: 0,
            summary: String::new(),
            running,
            found: None,
        }
    }

    fn facts(id: &str, newest: Option<Run>, next: Next) -> AutomationFacts {
        AutomationFacts {
            id: id.to_string(),
            name: id.to_string(),
            newest,
            next,
            going: None,
        }
    }

    #[test]
    fn the_summary_names_a_run_going_the_next_due_and_a_failure_each_once() {
        let lines = automation_lines(&[
            facts(
                "later",
                Some(run(false, Some("ok"))),
                Next::At(Epoch::new(900)),
            ),
            facts("failed", Some(run(false, Some("error"))), Next::ByHand),
            AutomationFacts {
                going: Some(RunGoing {
                    subject: None,
                    list: None,
                    read: 42,
                    of: Some(100),
                }),
                ..facts("going", Some(run(true, None)), Next::At(Epoch::new(100)))
            },
            facts("soon", None, Next::At(Epoch::new(500))),
        ]);
        assert_eq!(
            lines
                .iter()
                .map(|line| (line.id.as_str(), line.said.clone()))
                .collect::<Vec<_>>(),
            [
                (
                    "going",
                    AutomationSaid::Running {
                        read: 42,
                        of: Some(100)
                    }
                ),
                ("soon", AutomationSaid::Next(Next::At(Epoch::new(500)))),
                ("failed", AutomationSaid::Failed(Some("error".to_string()))),
            ]
        );
        assert!(automation_lines(&[facts("idle", None, Next::Never)]).is_empty());
        assert_eq!(run_share(42, Some(100)), Some(0.42));
        assert_eq!(run_share(42, None), None);
        assert_eq!(run_share(42, Some(0)), None);
    }
}
