use crate::model::User;
use crate::sets;
use crate::{Epoch, Pk};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListDiff {
    pub gained: Vec<User>,
    pub lost: Vec<User>,
}

impl ListDiff {
    pub fn between(before: &[User], after: &[User]) -> Self {
        Self {
            gained: sets::difference(after, before),
            lost: sets::difference(before, after),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.gained.is_empty() && self.lost.is_empty()
    }

    pub fn len(&self) -> usize {
        self.gained.len() + self.lost.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    pub pk: Pk,
    pub history_id: i64,
    pub from: String,
    pub to: String,
    pub at: Epoch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Baseline { snapshot_id: i64 },
    Unchanged { snapshot_id: i64 },
    Compare { before: i64, after: i64 },
}

impl Basis {
    pub fn decide(mark: Option<i64>, latest: Option<i64>) -> Option<Self> {
        let latest = latest?;
        match mark {
            None => Some(Self::Baseline {
                snapshot_id: latest,
            }),
            Some(mark) if mark >= latest => Some(Self::Unchanged { snapshot_id: mark }),
            Some(mark) => Some(Self::Compare {
                before: mark,
                after: latest,
            }),
        }
    }

    pub fn mark_to(self) -> i64 {
        match self {
            Self::Baseline { snapshot_id } | Self::Unchanged { snapshot_id } => snapshot_id,
            Self::Compare { after, .. } => after,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn users(pks: &[u64]) -> Vec<User> {
        pks.iter()
            .map(|&pk| User::named(Pk::new(pk), format!("u{pk}")))
            .collect()
    }

    fn pks(us: &[User]) -> Vec<u64> {
        us.iter().map(|u| u.pk.get()).collect()
    }

    #[test]
    fn a_capture_older_than_the_mark_is_not_compared_backwards() {
        let basis = Basis::decide(Some(101), Some(100)).expect("something is stored");
        assert_eq!(
            basis,
            Basis::Unchanged { snapshot_id: 101 },
            "an older capture has nothing to add, and must not move the mark back"
        );
        assert_eq!(basis.mark_to(), 101, "the mark does not regress");

        assert_eq!(
            Basis::decide(Some(100), Some(101)),
            Some(Basis::Compare {
                before: 100,
                after: 101
            })
        );
    }

    #[test]
    fn an_arrival_is_gained_and_a_departure_is_lost() {
        let before = users(&[1, 2, 3]);
        let after = users(&[2, 3, 4]);
        let diff = ListDiff::between(&before, &after);

        assert_eq!(pks(&diff.gained), vec![4]);
        assert_eq!(pks(&diff.lost), vec![1]);
        assert_eq!(diff.len(), 2);
    }

    #[test]
    fn two_identical_captures_leave_nothing_to_report() {
        let list = users(&[1, 2, 3]);
        assert!(ListDiff::between(&list, &list).is_empty());
    }

    #[test]
    fn somebody_who_renamed_themselves_neither_arrived_nor_left() {
        let before = users(&[7]);
        let mut after = users(&[7]);
        after[0].username = "renamed_themselves".into();

        assert!(ListDiff::between(&before, &after).is_empty());
    }

    #[test]
    fn a_row_whose_standing_or_picture_flag_moved_is_neither_gained_nor_lost() {
        let mut before = users(&[7, 8]);
        before[0].you_follow = Some(false);
        before[0].you_requested = Some(true);
        let mut after = users(&[7, 8]);
        after[0].you_follow = Some(true);
        after[0].you_requested = Some(false);
        after[1].pfp_anonymous = Some(true);

        assert!(ListDiff::between(&before, &after).is_empty());
    }

    #[test]
    fn nothing_stored_is_nothing_to_compare() {
        assert_eq!(Basis::decide(None, None), None);
        assert_eq!(Basis::decide(Some(1), None), None);
    }

    #[test]
    fn a_first_run_is_a_baseline_and_still_moves_the_mark() {
        let basis = Basis::decide(None, Some(9)).unwrap();
        assert_eq!(basis, Basis::Baseline { snapshot_id: 9 });
        assert_eq!(basis.mark_to(), 9);
    }

    #[test]
    fn a_mark_on_the_newest_capture_is_unchanged() {
        assert_eq!(
            Basis::decide(Some(9), Some(9)),
            Some(Basis::Unchanged { snapshot_id: 9 })
        );
    }

    #[test]
    fn a_newer_capture_is_compared_against_the_mark_in_that_order() {
        let basis = Basis::decide(Some(4), Some(9)).unwrap();
        assert_eq!(
            basis,
            Basis::Compare {
                before: 4,
                after: 9
            }
        );
        assert_eq!(basis.mark_to(), 9);
    }
}
