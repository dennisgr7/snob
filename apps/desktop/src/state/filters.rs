//! The filters of a scan's results: the panel at the list's right, the
//! sets of the scan one at a time, and beneath the one chosen its
//! subfilters, one at a time or all. **Every count is the engine's**
//! (`backend::Scan::tallies`): a set's own unfiltered, its subfilters' the
//! chosen set's under each. **Whether the panel is open is remembered, and
//! a subfilter never is**: a list narrowed on the next run without saying so
//! would mislead.

use super::profile::Side;
use crate::backend::{Crossable, Mutuals, Narrow, Scan, ScanSet};

/// The set shown and its subfilter, none being all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chosen {
    pub set: ScanSet,
    pub narrow: Option<Narrow>,
}

/// The filters of a list of a scan's results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Panel {
    pub open: bool,
    pub chosen: Chosen,
}

/// The sets of the account in use's own scan, and those of another's, who
/// of its following follow it last.
const OWN: [ScanSet; 5] = [
    ScanSet::Followers,
    ScanSet::Following,
    ScanSet::Friends,
    ScanSet::Fans,
    ScanSet::Unfollowers,
];

/// The sets the panel lists: five of the account in use's own, six of
/// another's.
pub fn sets(own: bool) -> &'static [ScanSet] {
    if own { &OWN } else { &ScanSet::ALL }
}

/// The subfilters beneath a set, all of it first.
pub fn narrows() -> [Option<Narrow>; 6] {
    [
        None,
        Some(Narrow::Verified),
        Some(Narrow::NotVerified),
        Some(Narrow::Public),
        Some(Narrow::Private),
        Some(Narrow::NoPfp),
    ]
}

/// Whether a set of a stored scan is offered, with its count, or why not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offered {
    Count(u64),
    /// Its lists were read at different moments.
    Apart,
    /// This list was never read whole.
    Missing(Side),
    /// The account in use's following stored is older than a day.
    FollowedByStale,
    /// The account in use's following was never read whole.
    FollowedByNothing,
}

impl Offered {
    /// Whether the set can be chosen.
    pub fn can_be_chosen(self) -> bool {
        matches!(self, Self::Count(_))
    }
}

/// `set`'s count in `kept`, **unfiltered**, or why it is not offered. Every
/// set is a pair of one moment's, the two lists too, as the engine serves
/// its rows (`Backend::scan_set`); who follows the account only when the
/// account in use's following is recent.
pub fn offered(set: ScanSet, kept: &Scan) -> Offered {
    match kept.crossable {
        Crossable::Yes => {}
        Crossable::Apart => return Offered::Apart,
        Crossable::Missing(side) => return Offered::Missing(side),
    }
    let Some(all) = kept.tally(None) else {
        return Offered::Apart;
    };
    match set {
        ScanSet::Followers => Offered::Count(all.followers),
        ScanSet::Following => Offered::Count(all.following),
        ScanSet::Friends => Offered::Count(all.friends),
        ScanSet::Fans => Offered::Count(all.fans),
        ScanSet::Unfollowers => Offered::Count(all.unfollowers),
        ScanSet::FollowedBy => match (kept.followed_by, all.followed_by) {
            (Mutuals::Shown, Some(count)) => Offered::Count(count),
            (Mutuals::Stale, _) => Offered::FollowedByStale,
            _ => Offered::FollowedByNothing,
        },
    }
}

/// How many of `set` in `kept` are left under `narrow`, as the engine
/// counted them; 0 where it did not.
pub fn narrowed(set: ScanSet, kept: &Scan, narrow: Narrow) -> u64 {
    let Some(tally) = kept.tally(Some(narrow)) else {
        return 0;
    };
    match set {
        ScanSet::Followers => tally.followers,
        ScanSet::Following => tally.following,
        ScanSet::Friends => tally.friends,
        ScanSet::Fans => tally.fans,
        ScanSet::Unfollowers => tally.unfollowers,
        ScanSet::FollowedBy => tally.followed_by.unwrap_or(0),
    }
}

impl Panel {
    /// The filters of `set`'s results, open as was remembered, all of it
    /// shown.
    pub fn new(set: ScanSet, open: bool) -> Self {
        Self {
            open,
            chosen: Chosen { set, narrow: None },
        }
    }

    /// Chooses `set`, **keeping the subfilter**, when `kept` offers it;
    /// whether it was chosen.
    pub fn choose(&mut self, set: ScanSet, kept: &Scan) -> bool {
        if !offered(set, kept).can_be_chosen() {
            return false;
        }
        self.chosen.set = set;
        true
    }

    /// Chooses a subfilter of the set chosen, or with none all of it.
    pub fn narrow(&mut self, narrow: Option<Narrow>) {
        self.chosen.narrow = narrow;
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// The subfilters drawn beneath `set`: **only the chosen set's**.
    pub fn narrows_of(&self, set: ScanSet) -> Option<[Option<Narrow>; 6]> {
        (set == self.chosen.set).then(narrows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Tally;
    use snob_core::Epoch;

    fn tally(scale: u64, followed_by: Option<u64>) -> Tally {
        Tally {
            followers: 9_870 / scale,
            following: 310 / scale,
            friends: 44 / scale,
            fans: 9_826 / scale,
            unfollowers: 266 / scale,
            followed_by: followed_by.map(|n| n / scale),
        }
    }

    /// Another account's scan: its counts, and under each subfilter a
    /// share of them.
    fn kept(crossable: Crossable, followed_by: Mutuals) -> Scan {
        let shown = (followed_by == Mutuals::Shown).then_some(34);
        let mut tallies = vec![(None, tally(1, shown))];
        for (at, narrow) in Narrow::ALL.into_iter().enumerate() {
            tallies.push((Some(narrow), tally(at as u64 + 2, shown)));
        }
        Scan {
            taken_at: Epoch::new(1_790_000_000),
            read: (9_870, 310),
            tallies: if crossable == Crossable::Yes {
                tallies
            } else {
                Vec::new()
            },
            crossable,
            followed_by,
            unfinished: None,
        }
    }

    #[test]
    fn the_panel_lists_five_sets_for_the_own_account_and_six_for_another() {
        assert_eq!(sets(true).len(), 5);
        assert!(!sets(true).contains(&ScanSet::FollowedBy));
        assert_eq!(sets(false).len(), 6);
        assert_eq!(sets(false).last(), Some(&ScanSet::FollowedBy));
        assert_eq!(sets(false)[..5], *sets(true));
    }

    #[test]
    fn one_set_is_chosen_at_a_time_and_only_its_subfilters_are_shown() {
        let scan = kept(Crossable::Yes, Mutuals::Shown);
        let mut panel = Panel::new(ScanSet::Fans, false);
        let drawn: Vec<ScanSet> = sets(false)
            .iter()
            .copied()
            .filter(|set| panel.narrows_of(*set).is_some())
            .collect();
        assert_eq!(drawn, [ScanSet::Fans]);
        assert!(panel.choose(ScanSet::Friends, &scan));
        assert_eq!(panel.chosen.set, ScanSet::Friends);
        assert!(panel.narrows_of(ScanSet::Fans).is_none());
        assert!(panel.narrows_of(ScanSet::Friends).is_some());
        panel.toggle();
        assert!(panel.open);
        panel.toggle();
        assert!(!panel.open);
    }

    #[test]
    fn choosing_another_set_keeps_the_subfilter() {
        let scan = kept(Crossable::Yes, Mutuals::Shown);
        let mut panel = Panel::new(ScanSet::Fans, true);
        panel.narrow(Some(Narrow::Verified));
        assert!(panel.choose(ScanSet::Followers, &scan));
        assert_eq!(
            panel.chosen,
            Chosen {
                set: ScanSet::Followers,
                narrow: Some(Narrow::Verified)
            }
        );
    }

    #[test]
    fn the_subfilters_are_one_at_a_time_and_all_is_none() {
        let all = narrows();
        assert_eq!(all[0], None, "all of it first");
        assert_eq!(all[1..], Narrow::ALL.map(Some));
        let mut panel = Panel::new(ScanSet::Fans, true);
        panel.narrow(Some(Narrow::Private));
        panel.narrow(Some(Narrow::NoPfp));
        assert_eq!(panel.chosen.narrow, Some(Narrow::NoPfp), "one at a time");
        panel.narrow(None);
        assert_eq!(panel.chosen.narrow, None);
    }

    #[test]
    fn the_sets_counts_are_unfiltered_and_the_subfilters_counts_are_of_the_chosen_set() {
        let scan = kept(Crossable::Yes, Mutuals::Shown);
        assert_eq!(offered(ScanSet::Fans, &scan), Offered::Count(9_826));
        assert_eq!(offered(ScanSet::Followers, &scan), Offered::Count(9_870));
        assert_eq!(offered(ScanSet::FollowedBy, &scan), Offered::Count(34));
        // Verified is the first subfilter, counted as a half here.
        assert_eq!(narrowed(ScanSet::Fans, &scan, Narrow::Verified), 9_826 / 2);
        assert_eq!(narrowed(ScanSet::Friends, &scan, Narrow::Verified), 44 / 2);
        assert_eq!(narrowed(ScanSet::Fans, &scan, Narrow::NoPfp), 9_826 / 6);
    }

    #[test]
    fn a_crossing_is_not_offered_without_a_pair_of_one_moment() {
        let apart = kept(Crossable::Apart, Mutuals::Nothing);
        assert_eq!(offered(ScanSet::Fans, &apart), Offered::Apart);
        assert_eq!(offered(ScanSet::FollowedBy, &apart), Offered::Apart);
        assert_eq!(
            offered(ScanSet::Followers, &apart),
            Offered::Apart,
            "the lists too: a scan's are a pair's"
        );
        let mut panel = Panel::new(ScanSet::Fans, true);
        assert!(!panel.choose(ScanSet::Friends, &apart));
        assert_eq!(panel.chosen.set, ScanSet::Fans, "not chosen");
        assert_eq!(narrowed(ScanSet::Fans, &apart, Narrow::Verified), 0);

        let missing = kept(Crossable::Missing(Side::Following), Mutuals::Nothing);
        for set in ScanSet::ALL {
            assert_eq!(
                offered(set, &missing),
                Offered::Missing(Side::Following),
                "{set:?}"
            );
        }
    }

    #[test]
    fn followed_by_is_not_offered_when_the_own_following_is_stale_or_missing() {
        let stale = kept(Crossable::Yes, Mutuals::Stale);
        assert_eq!(
            offered(ScanSet::FollowedBy, &stale),
            Offered::FollowedByStale
        );
        let nothing = kept(Crossable::Yes, Mutuals::Nothing);
        assert_eq!(
            offered(ScanSet::FollowedBy, &nothing),
            Offered::FollowedByNothing
        );
        let mut panel = Panel::new(ScanSet::Fans, true);
        assert!(!panel.choose(ScanSet::FollowedBy, &stale));
        assert!(panel.choose(ScanSet::Fans, &stale), "the rest are");
    }

    #[test]
    fn whether_the_panel_is_open_is_remembered_and_the_subfilter_is_not() {
        use crate::state::prefs::Prefs;
        let root = tempfile::tempdir().unwrap();
        let paths = snob_engine::runtime::paths::AppPaths::rooted_at(root.path());
        paths.ensure_dirs().unwrap();
        let mut panel = Panel::new(ScanSet::Fans, Prefs::load(&paths).filters_open);
        assert!(!panel.open, "closed the first time");
        panel.toggle();
        panel.narrow(Some(Narrow::Verified));
        Prefs::change(&paths, |prefs| prefs.filters_open = panel.open);

        let next = Panel::new(ScanSet::Friends, Prefs::load(&paths).filters_open);
        assert!(next.open, "remembered");
        assert_eq!(next.chosen.narrow, None, "never narrowed without saying so");
        let text = std::fs::read_to_string(paths.data_dir().join("desktop.json")).unwrap();
        assert!(!text.contains("verified"), "{text}");
    }
}
