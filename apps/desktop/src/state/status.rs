use snob_core::Epoch;

use super::profile::Side;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Offline,
    Paused {
        until: Epoch,
    },
    Resuming,
    Starting,
    Loading,
    LoadingReels,
    Downloading {
        percent: Option<u8>,
    },
    Scanning {
        side: Option<Side>,
        percent: Option<u8>,
        resting_until: Option<Epoch>,
        for_the_day: Option<Epoch>,
    },
    UpdateAvailable,
}

impl Status {
    fn rank(&self) -> u8 {
        match self {
            Self::Offline => 0,
            Self::Paused { .. } => 1,
            Self::Resuming => 2,
            Self::Starting => 3,
            Self::Loading => 4,
            Self::LoadingReels => 5,
            Self::Downloading { .. } => 6,
            Self::Scanning { .. } => 7,
            Self::UpdateAvailable => 8,
        }
    }

    fn same_kind(&self, other: &Self) -> bool {
        self.rank() == other.rank()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Band {
    on: Vec<Status>,
}

impl Band {
    pub fn set(&mut self, status: Status) {
        self.clear_kind(&status);
        self.on.push(status);
        self.on.sort_by_key(Status::rank);
    }

    pub fn holds(&self, status: &Status) -> bool {
        self.on.iter().any(|on| on.same_kind(status))
    }

    pub fn clear_kind(&mut self, status: &Status) {
        self.on.retain(|on| !on.same_kind(status));
    }

    pub fn clear_offline(&mut self) {
        self.clear_kind(&Status::Offline);
    }

    pub fn clear_pause(&mut self) {
        self.clear_kind(&Status::Paused {
            until: Epoch::new(0),
        });
    }

    pub fn clear_download(&mut self) {
        self.clear_kind(&Status::Downloading { percent: None });
    }

    pub fn clear_scan(&mut self) {
        self.clear_kind(&Status::Scanning {
            side: None,
            percent: None,
            resting_until: None,
            for_the_day: None,
        });
    }

    pub fn paused_until(&self) -> Option<Epoch> {
        self.on.iter().find_map(|on| match on {
            Status::Paused { until } => Some(*until),
            _ => None,
        })
    }

    pub fn offline(&self) -> bool {
        self.holds(&Status::Offline)
    }

    pub fn lift_pause_at(&mut self, now: Epoch) -> bool {
        let before = self.on.len();
        self.on
            .retain(|on| !matches!(on, Status::Paused { until } if until.get() <= now.get()));
        self.on.len() != before
    }

    pub fn shown(&self) -> Option<&Status> {
        self.on.first()
    }
}

pub const ANNOUNCE_EVERY: u8 = 25;

pub fn announced(before: Option<&Status>, now: Option<&Status>) -> bool {
    match (before, now) {
        (
            Some(Status::Scanning {
                side: was_side,
                percent: was,
                resting_until: was_resting,
                for_the_day: was_waiting,
            }),
            Some(Status::Scanning {
                side,
                percent,
                resting_until,
                for_the_day,
            }),
        ) => {
            let quarter = |percent: &Option<u8>| percent.map(|p| p / ANNOUNCE_EVERY);
            side != was_side
                || (resting_until.is_some() && resting_until != was_resting)
                || (for_the_day.is_some() && for_the_day != was_waiting)
                || (percent.is_some() && quarter(percent) > quarter(was))
        }
        (
            Some(Status::Downloading { percent: before }),
            Some(Status::Downloading { percent: now }),
        ) => match (before, now) {
            (Some(before), Some(now)) => {
                now / ANNOUNCE_EVERY > before / ANNOUNCE_EVERY || (*now == 100 && *before < 100)
            }
            (None, Some(_)) => true,
            _ => false,
        },
        (before, now) => before != now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paused(until: i64) -> Status {
        Status::Paused {
            until: Epoch::new(until),
        }
    }

    #[test]
    fn the_band_says_what_matters_most_of_what_is_true() {
        let mut band = Band::default();
        assert_eq!(band.shown(), None);

        band.set(Status::UpdateAvailable);
        band.set(Status::Downloading { percent: Some(10) });
        assert_eq!(
            band.shown(),
            Some(&Status::Downloading { percent: Some(10) })
        );

        band.set(paused(100));
        assert_eq!(band.shown(), Some(&paused(100)));

        band.set(Status::Offline);
        assert_eq!(band.shown(), Some(&Status::Offline));

        band.clear_offline();
        assert_eq!(band.shown(), Some(&paused(100)));
        band.clear_pause();
        assert_eq!(
            band.shown(),
            Some(&Status::Downloading { percent: Some(10) })
        );
        band.clear_download();
        assert_eq!(band.shown(), Some(&Status::UpdateAvailable));
    }

    #[test]
    fn the_engine_starting_says_more_than_a_profile_loading() {
        let mut band = Band::default();
        band.set(Status::Downloading { percent: None });
        band.set(Status::Loading);
        assert_eq!(band.shown(), Some(&Status::Loading));
        band.set(Status::Starting);
        assert_eq!(band.shown(), Some(&Status::Starting));
        band.clear_kind(&Status::Starting);
        assert_eq!(band.shown(), Some(&Status::Loading));
    }

    #[test]
    fn reels_loading_is_not_a_profile_loading() {
        let mut band = Band::default();
        band.set(Status::LoadingReels);
        assert!(!band.holds(&Status::Loading));
        band.clear_kind(&Status::Loading);
        assert_eq!(band.shown(), Some(&Status::LoadingReels));
    }

    #[test]
    fn a_status_set_again_replaces_its_numbers() {
        let mut band = Band::default();
        band.set(Status::Downloading { percent: Some(10) });
        band.set(Status::Downloading { percent: Some(63) });
        assert_eq!(
            band.shown(),
            Some(&Status::Downloading { percent: Some(63) })
        );
        band.clear_download();
        assert_eq!(band.shown(), None);
    }

    #[test]
    fn a_pause_is_lifted_when_it_is_over_and_not_before() {
        let mut band = Band::default();
        band.set(paused(100));
        assert!(!band.lift_pause_at(Epoch::new(99)));
        assert_eq!(band.shown(), Some(&paused(100)));
        assert!(band.lift_pause_at(Epoch::new(100)));
        assert_eq!(band.shown(), None);
    }

    #[test]
    fn a_download_is_announced_at_its_start_each_quarter_and_its_end() {
        let at = |percent: u8| Status::Downloading {
            percent: Some(percent),
        };
        let mut said = Vec::new();
        let mut before: Option<Status> = None;
        for percent in 0..=100u8 {
            let now = Some(at(percent));
            if announced(before.as_ref(), now.as_ref()) {
                said.push(percent);
            }
            before = now;
        }
        assert_eq!(said, [0, 25, 50, 75, 100]);
    }

    fn scanning(side: Side, percent: Option<u8>) -> Status {
        Status::Scanning {
            side: Some(side),
            percent,
            resting_until: None,
            for_the_day: None,
        }
    }

    #[test]
    fn a_scan_ranks_below_loading_and_a_pause() {
        let mut band = Band::default();
        band.set(Status::UpdateAvailable);
        band.set(scanning(Side::Followers, Some(10)));
        assert_eq!(band.shown(), Some(&scanning(Side::Followers, Some(10))));
        band.set(Status::Downloading { percent: None });
        assert_eq!(band.shown(), Some(&Status::Downloading { percent: None }));
        band.clear_download();
        band.set(Status::Loading);
        assert_eq!(band.shown(), Some(&Status::Loading));
        band.clear_kind(&Status::Loading);
        band.set(paused(100));
        assert_eq!(band.shown(), Some(&paused(100)));
        band.clear_pause();
        band.set(scanning(Side::Following, Some(50)));
        assert_eq!(
            band.shown(),
            Some(&scanning(Side::Following, Some(50))),
            "set again, its numbers replaced"
        );
        band.clear_scan();
        assert_eq!(band.shown(), Some(&Status::UpdateAvailable));
    }

    #[test]
    fn a_scan_is_announced_at_its_start_each_list_each_quarter_a_rest_and_its_end() {
        let mut said = Vec::new();
        let mut before: Option<Status> = None;
        let mut step = |now: Option<Status>, said: &mut Vec<Option<Status>>| {
            if announced(before.as_ref(), now.as_ref()) {
                said.push(now.clone());
            }
            before = now;
        };
        for percent in 0..=100u8 {
            step(Some(scanning(Side::Followers, Some(percent))), &mut said);
        }
        let resting = Status::Scanning {
            side: Some(Side::Following),
            percent: Some(3),
            resting_until: Some(Epoch::new(500)),
            for_the_day: None,
        };
        for percent in 0..4u8 {
            step(Some(scanning(Side::Following, Some(percent))), &mut said);
        }
        step(Some(resting.clone()), &mut said);
        step(Some(resting.clone()), &mut said);
        step(None, &mut said);
        let percents: Vec<Option<u8>> = said
            .iter()
            .map(|status| match status {
                Some(Status::Scanning { percent, .. }) => *percent,
                _ => None,
            })
            .collect();
        assert_eq!(
            percents,
            [
                Some(0),
                Some(25),
                Some(50),
                Some(75),
                Some(100),
                Some(0),
                Some(3),
                None
            ],
            "the start, each quarter, a new list, a rest and the end: {said:?}"
        );
        assert_eq!(said[6], Some(resting));
    }

    #[test]
    fn every_other_change_of_status_is_announced() {
        assert!(announced(None, Some(&Status::Offline)));
        assert!(announced(Some(&Status::Offline), None));
        assert!(announced(Some(&Status::Offline), Some(&paused(100))));
        assert!(announced(Some(&paused(100)), Some(&paused(200))));
        assert!(!announced(Some(&Status::Offline), Some(&Status::Offline)));
        assert!(!announced(None, None));
        assert!(!announced(
            Some(&Status::Downloading { percent: None }),
            Some(&Status::Downloading { percent: None })
        ));
    }
}
