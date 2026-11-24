//! Home: the scans stored of the account in use, **its own first**, then
//! other accounts' in the engine's order (newest first), each with its
//! counts, what moved since the scan before and why it is not crossed, and
//! the one going said with how far it is. **What moved is between two scans**
//! (`backend::ScanRow::changes`), never a scan and a list read alone; the
//! counts are the engine's, never counted here.

use snob_core::Epoch;

use super::flow::Named;
use super::profile::Side;
use super::scan::{Phase, phase};
use crate::backend::{ScanProgress, ScanRow, Scanning, Tally};

/// One account's row on Home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub owner: Named,
    /// It is the account in use.
    pub own: bool,
    /// When its newer list was read; none for a first scan still going.
    pub when: Option<Epoch>,
    /// Its counts, only of a pair of one moment.
    pub counts: Option<Tally>,
    pub moved: Moved,
    pub note: Option<Note>,
    /// How far its scan is, while one goes.
    pub going: Option<Phase>,
}

/// What moved since the scan before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moved {
    /// There is no scan before to compare with.
    NoScanBefore,
    Same,
    /// Of each list that moved: how many came, then how many went.
    Changed(Vec<(Side, u64, u64)>),
}

/// Why a row's counts are not those of its latest scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    /// Its lists were read at different moments: no counts.
    Apart,
    /// This list of it was never read whole: no counts.
    Missing(Side),
    /// A read of its lists after its scan did not finish: the counts are
    /// of the whole scan before, when there is one.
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
        // Lists of different moments are never crossed, whatever was handed.
        counts: scan
            .counts
            .filter(|_| !scan.apart && scan.missing.is_none()),
        moved: moved(scan.changes),
        note,
        going: None,
    }
}

/// Home's rows of `scans`: the account in use's own, then the others in the
/// order given. The scan `going` is said on its account's row, a row of its
/// own at the top of its group when it is that account's first.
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

/// One part of a row's name, in the order it is said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Who(Named),
    When(Epoch),
    /// Its counts, said as the account in use's own or another's.
    Counts {
        tally: Tally,
        own: bool,
    },
    Moved(Moved),
    Note(Note),
    Going(Phase),
}

/// **A row's whole accessible name**, part by part: who, when, its counts,
/// what moved, its note and how far its scan is. A part that says nothing
/// is left out; what moved is said only beside counts.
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

        // Its first scan: a row of its own, at the top of its group.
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
}
