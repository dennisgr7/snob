use std::time::Duration;

use snob_core::{Epoch, Pk};

use super::flow::Named;
use super::profile::Side;
use super::status::Status;
use crate::backend::{
    Cost, Crossable, Fate, Going, Profile, Scan, ScanEnd, ScanProgress, Scanning, Short, Unread,
};

pub const READ_EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Button {
    Scan,
    ScanAgain { at: Epoch },
    Counting,
    Going(Phase),
    Busy(Option<Named>),
    Held { until: Option<Epoch> },
    Offline,
    NoSnob,
    Private,
    Unnamed,
}

impl Button {
    pub fn starts(&self) -> bool {
        matches!(self, Self::Scan | Self::ScanAgain { .. })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub viewer: Pk,
    pub owner: &'a Named,
    pub profile: Option<&'a Profile>,
    pub kept: Option<&'a Scan>,
    pub going: Option<&'a Going>,
    pub progress: Option<&'a ScanProgress>,
    pub asking: bool,
    pub paused: Option<Epoch>,
    pub offline: bool,
    pub has_snob: bool,
}

pub fn button(facts: &Facts<'_>) -> Button {
    if facts.offline {
        return Button::Offline;
    }
    if let Some(until) = facts.paused {
        return Button::Held { until: Some(until) };
    }
    match facts.going {
        Some(Going::Scan(scanning)) if scanning.owner.pk == facts.owner.pk => {
            return Button::Going(facts.progress.map_or(Phase::Starting, phase));
        }
        Some(Going::Scan(scanning)) => return Button::Busy(Some(scanning.owner.clone())),
        Some(Going::Walk { .. }) => return Button::Busy(None),
        Some(Going::Nothing) | None => {}
    }
    if !facts.has_snob {
        return Button::NoSnob;
    }
    let own = facts.owner.pk == facts.viewer;
    if !own && facts.profile.and_then(|profile| profile.visible) != Some(true) {
        return Button::Private;
    }
    if !own && facts.owner.username.is_none() {
        return Button::Unnamed;
    }
    if facts.asking {
        return Button::Counting;
    }
    match facts.kept {
        Some(kept) if !matches!(kept.crossable, Crossable::Missing(_)) => {
            Button::ScanAgain { at: kept.taken_at }
        }
        _ => Button::Scan,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub owner: Named,
    pub viewer: Pk,
    pub own: bool,
    pub lines: Vec<Said>,
    pub can_go: bool,
}

impl Question {
    pub fn goes_unasked(&self, asks_before_own_scan: bool) -> bool {
        self.own
            && !asks_before_own_scan
            && self.can_go
            && !self.lines.iter().any(|said| {
                matches!(
                    said,
                    Said::TooLong(_)
                        | Said::Days(_)
                        | Said::Elsewhere(_)
                        | Said::ReadingHere(_)
                        | Said::Held(_)
                        | Said::CostUnknown
                )
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    Consent,
    TooLong(Side),
    Accounts(u64),
    Time(u64, u64),
    TimeIfMoved(u64, u64),
    SizeUnknown,
    Days(u64),
    Left(u64),
    ReadIfMoved(Side),
    Elsewhere(Side),
    ReadingHere(Side),
    Held(Option<Epoch>),
    CostUnknown,
    GoesOn,
}

pub fn question(
    owner: Named,
    viewer: Pk,
    cost: &Result<Cost, Unread>,
    reading_here: &[Side],
) -> Question {
    let own = owner.pk == viewer;
    let mut lines = Vec::new();
    if !own {
        lines.push(Said::Consent);
    }
    let can_go = match cost {
        Ok(cost) => {
            lines.extend(
                cost.lists
                    .iter()
                    .filter(|list| list.too_long)
                    .map(|list| Said::TooLong(list.side)),
            );
            if cost.accounts > 0 || !cost.unknown {
                lines.push(Said::Accounts(cost.accounts));
            }
            let only_if_moved = !cost.lists.is_empty()
                && cost.lists.iter().all(|list| list.fate == Fate::ReadIfMoved);
            lines.push(if only_if_moved {
                Said::TimeIfMoved(cost.seconds.0, cost.seconds.1)
            } else {
                Said::Time(cost.seconds.0, cost.seconds.1)
            });
            if cost.unknown {
                lines.push(Said::SizeUnknown);
            }
            if cost.day_waits > 0 {
                lines.push(Said::Days(cost.day_waits));
            }
            lines.push(Said::Left(cost.accounts_left));
            for list in &cost.lists {
                match list.fate {
                    Fate::ReadIfMoved if only_if_moved => {}
                    Fate::ReadIfMoved => lines.push(Said::ReadIfMoved(list.side)),
                    Fate::Elsewhere => lines.push(Said::Elsewhere(list.side)),
                    Fate::Read | Fate::SizeUnknown => {}
                }
            }
            lines.extend(reading_here.iter().map(|side| Said::ReadingHere(*side)));
            if cost.held_until.is_some() {
                lines.push(Said::Held(cost.held_until));
            }
            cost.held_until.is_none()
                && cost
                    .lists
                    .iter()
                    .all(|list| list.fate != Fate::Elsewhere && !list.too_long)
        }
        Err(why) => {
            lines.push(Said::CostUnknown);
            lines.extend(reading_here.iter().map(|side| Said::ReadingHere(*side)));
            if let Unread::Paused(until) = why {
                lines.push(Said::Held(*until));
            }
            false
        }
    };
    lines.push(Said::GoesOn);
    Question {
        owner,
        viewer,
        own,
        lines,
        can_go,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Starting,
    Reading {
        side: Side,
        read: u64,
        of: Option<u64>,
    },
    Resting {
        until: Epoch,
    },
    WaitingForTheDay {
        until: Epoch,
    },
}

impl Phase {
    pub fn turns(&self) -> bool {
        matches!(self, Self::Starting | Self::Reading { .. })
    }
}

pub fn phase(progress: &ScanProgress) -> Phase {
    if let Some(until) = progress.day_until {
        return Phase::WaitingForTheDay { until };
    }
    if let Some(until) = progress.resting_until {
        return Phase::Resting { until };
    }
    match progress.reading {
        Some(side) => Phase::Reading {
            side,
            read: progress.read,
            of: progress.of,
        },
        None => Phase::Starting,
    }
}

pub fn share(progress: &ScanProgress) -> Option<u8> {
    progress.reading?;
    let read = usize::try_from(progress.read).unwrap_or(usize::MAX);
    super::profile::share_read(read, progress.of).map(|share| (share * 100.0).round() as u8)
}

pub fn band(progress: &ScanProgress) -> Status {
    Status::Scanning {
        side: progress.reading,
        percent: share(progress),
        resting_until: progress.resting_until,
        for_the_day: progress.day_until,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    Whole,
    Unchanged,
    Stopped,
    Short(Side, Short),
    Apart,
    Failed(i32),
}

pub fn told(end: &ScanEnd) -> Told {
    match end {
        ScanEnd::Whole => Told::Whole,
        ScanEnd::Unchanged => Told::Unchanged,
        ScanEnd::Stopped => Told::Stopped,
        ScanEnd::Short { side, why } => Told::Short(*side, *why),
        ScanEnd::Apart => Told::Apart,
        ScanEnd::Failed(code) => Told::Failed(*code),
    }
}

pub fn crossings_shown(kept: Option<&Scan>) -> bool {
    kept.is_some_and(|kept| kept.crossable == Crossable::Yes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Nothing,
    Whole {
        at: Epoch,
        read: (u64, u64),
    },
    WholeBefore {
        at: Epoch,
        latest: (Side, Epoch, Short),
    },
    Apart,
    Missing(Side),
}

pub fn line(kept: Option<&Scan>) -> Line {
    let Some(kept) = kept else {
        return Line::Nothing;
    };
    match (kept.crossable, kept.unfinished) {
        (Crossable::Yes, Some(latest)) => Line::WholeBefore {
            at: kept.taken_at,
            latest,
        },
        (Crossable::Yes, None) => Line::Whole {
            at: kept.taken_at,
            read: kept.read,
        },
        (Crossable::Apart, _) => Line::Apart,
        (Crossable::Missing(side), _) => Line::Missing(side),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub scanning: Scanning,
    pub progress: Option<ScanProgress>,
}

impl Work {
    pub fn new(scanning: Scanning) -> Self {
        Self {
            scanning,
            progress: None,
        }
    }

    pub fn of(&self, viewer: Pk) -> bool {
        self.scanning.viewer == viewer
    }

    pub fn took(&mut self, now: Option<ScanProgress>) -> Option<Told> {
        let ended_before = self.ended();
        let Some(now) = now else {
            return (!ended_before).then_some(Told::Failed(1));
        };
        let end = now.ended.as_ref().map(told);
        self.progress = Some(now);
        if ended_before { None } else { end }
    }

    pub fn ended(&self) -> bool {
        self.progress
            .as_ref()
            .is_some_and(|progress| progress.ended.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{ListCost, Mutuals, Tally};

    const ME: Pk = Pk::new(42);

    fn me() -> Named {
        Named {
            pk: ME,
            username: Some("me".into()),
        }
    }

    fn someone() -> Named {
        Named {
            pk: Pk::new(9001),
            username: Some("someone".into()),
        }
    }

    fn profile(who: &Named, visible: Option<bool>) -> Profile {
        Profile {
            named: who.clone(),
            full_name: None,
            biography: None,
            external_url: None,
            category: None,
            is_private: visible == Some(false),
            is_verified: false,
            followers: Some(1_204),
            following: Some(380),
            posts: None,
            story_up: false,
            picture: None,
            highlights: Vec::new(),
            visible,
            you_follow: None,
            follows_you: None,
            you_requested: None,
            read: true,
        }
    }

    fn scan(crossable: Crossable, unfinished: Option<(Side, Epoch, Short)>) -> Scan {
        Scan {
            taken_at: Epoch::new(1_790_000_000),
            read: (1_198, 380),
            tallies: vec![(None, Tally::default())],
            crossable,
            followed_by: Mutuals::Own,
            unfinished,
        }
    }

    fn facts<'a>(owner: &'a Named, profile: Option<&'a Profile>) -> Facts<'a> {
        Facts {
            viewer: ME,
            owner,
            profile,
            kept: None,
            going: None,
            progress: None,
            asking: false,
            paused: None,
            offline: false,
            has_snob: true,
        }
    }

    fn cost() -> Cost {
        Cost {
            accounts: 1_592,
            seconds: (900, 1_800),
            accounts_left: 2_000,
            pauses: false,
            day_waits: 0,
            unknown: false,
            lists: vec![
                ListCost {
                    side: Side::Followers,
                    fate: Fate::Read,
                    size: Some(1_204),
                    too_long: false,
                },
                ListCost {
                    side: Side::Following,
                    fate: Fate::Read,
                    size: Some(380),
                    too_long: false,
                },
            ],
            held_until: None,
            rest_owed: 0,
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
    fn the_scan_button_is_disabled_with_its_reason_on_a_private_profile_or_one_without_a_name() {
        let theirs = someone();
        let private = profile(&theirs, Some(false));
        let shown = button(&facts(&theirs, Some(&private)));
        assert_eq!(shown, Button::Private);
        assert!(!shown.starts());
        assert_eq!(
            button(&facts(&theirs, None)),
            Button::Private,
            "not known to be visible"
        );
        let nameless = Named {
            pk: Pk::new(9002),
            username: None,
        };
        let open = profile(&nameless, Some(true));
        assert_eq!(button(&facts(&nameless, Some(&open))), Button::Unnamed);
        let mine = me();
        assert_eq!(button(&facts(&mine, None)), Button::Scan);
    }

    #[test]
    fn a_profile_never_scanned_offers_scan_and_one_scanned_offers_scan_again_with_when() {
        let mine = me();
        assert!(button(&facts(&mine, None)).starts());
        let kept = scan(Crossable::Yes, None);
        let mut scanned = facts(&mine, None);
        scanned.kept = Some(&kept);
        let shown = button(&scanned);
        assert_eq!(
            shown,
            Button::ScanAgain {
                at: Epoch::new(1_790_000_000)
            }
        );
        assert!(shown.starts());
        let one_list = scan(Crossable::Missing(Side::Following), None);
        let mut alone = facts(&mine, None);
        alone.kept = Some(&one_list);
        assert_eq!(button(&alone), Button::Scan, "one list read alone");
        scanned.asking = true;
        assert_eq!(button(&scanned), Button::Counting, "its cost is being read");
        assert!(!button(&scanned).starts());
    }

    #[test]
    fn while_a_scan_of_this_account_goes_its_button_says_how_far_and_starts_nothing() {
        let mine = me();
        let going = Going::Scan(scanning(me()));
        let mut now = facts(&mine, None);
        now.going = Some(&going);
        assert_eq!(button(&now), Button::Going(Phase::Starting));
        let progress = ScanProgress {
            reading: Some(Side::Following),
            read: 140,
            of: Some(380),
            ..ScanProgress::default()
        };
        now.progress = Some(&progress);
        let shown = button(&now);
        assert_eq!(
            shown,
            Button::Going(Phase::Reading {
                side: Side::Following,
                read: 140,
                of: Some(380)
            })
        );
        assert!(!shown.starts());
    }

    #[test]
    fn while_another_walk_of_the_account_goes_the_button_names_it_and_starts_nothing() {
        let mine = me();
        let theirs = Going::Scan(scanning(someone()));
        let mut now = facts(&mine, None);
        now.going = Some(&theirs);
        assert_eq!(button(&now), Button::Busy(Some(someone())));
        let walk = Going::Walk {
            owner_pk: Some(ME),
            sides: vec![Side::Followers],
        };
        now.going = Some(&walk);
        assert_eq!(button(&now), Button::Busy(None));
        assert!(!button(&now).starts());
        let nothing = Going::Nothing;
        now.going = Some(&nothing);
        assert_eq!(button(&now), Button::Scan);
        now.has_snob = false;
        assert_eq!(button(&now), Button::NoSnob);
    }

    #[test]
    fn in_a_pause_the_button_says_when_it_lifts() {
        let mine = me();
        let mut now = facts(&mine, None);
        now.paused = Some(Epoch::new(1_790_007_200));
        assert_eq!(
            button(&now),
            Button::Held {
                until: Some(Epoch::new(1_790_007_200))
            }
        );
        assert!(!button(&now).starts());
    }

    #[test]
    fn offline_the_scan_button_starts_nothing() {
        let mine = me();
        let going = Going::Scan(scanning(me()));
        let mut now = facts(&mine, None);
        now.offline = true;
        now.going = Some(&going);
        now.paused = Some(Epoch::new(1));
        assert_eq!(button(&now), Button::Offline, "first of all");
        assert!(!button(&now).starts());
    }

    #[test]
    fn the_question_names_the_accounts_the_time_and_what_is_left_of_the_day() {
        let asked = question(me(), ME, &Ok(cost()), &[]);
        assert!(asked.own && asked.can_go);
        assert_eq!(
            asked.lines,
            [
                Said::Accounts(1_592),
                Said::Time(900, 1_800),
                Said::Left(2_000),
                Said::GoesOn
            ]
        );
    }

    #[test]
    fn the_question_of_a_scan_past_the_day_says_how_many_days() {
        let past = Cost {
            accounts: 10_180,
            pauses: true,
            day_waits: 5,
            accounts_left: 1_612,
            ..cost()
        };
        let asked = question(me(), ME, &Ok(past), &[]);
        assert!(asked.can_go, "it waits, and goes on");
        let days = asked.lines.iter().position(|said| *said == Said::Days(5));
        let left = asked
            .lines
            .iter()
            .position(|said| *said == Said::Left(1_612));
        assert!(days.is_some() && days < left, "{:?}", asked.lines);
    }

    #[test]
    fn the_question_for_another_account_carries_the_consent_and_the_own_does_not() {
        let theirs = question(someone(), ME, &Ok(cost()), &[]);
        assert!(!theirs.own);
        assert_eq!(theirs.lines.first(), Some(&Said::Consent));
        let own = question(me(), ME, &Ok(cost()), &[]);
        assert!(!own.lines.contains(&Said::Consent));
        let unknown = question(someone(), ME, &Err(Unread::Failed("X".into())), &[]);
        assert_eq!(
            unknown.lines,
            [Said::Consent, Said::CostUnknown, Said::GoesOn]
        );
        assert!(!unknown.can_go);
    }

    #[test]
    fn only_the_own_account_goes_unasked_and_only_with_nothing_to_warn_of() {
        let own = question(me(), ME, &Ok(cost()), &[]);
        assert!(!own.goes_unasked(true), "it asks until told not to");
        assert!(own.goes_unasked(false));
        let theirs = question(someone(), ME, &Ok(cost()), &[]);
        assert!(!theirs.goes_unasked(false), "another account always asks");
        let days = Cost {
            day_waits: 2,
            ..cost()
        };
        assert!(!question(me(), ME, &Ok(days), &[]).goes_unasked(false));
        let here = question(me(), ME, &Ok(cost()), &[Side::Followers]);
        assert!(!here.goes_unasked(false), "a read here would be stopped");
        let unknown = question(me(), ME, &Err(Unread::Failed("X".into())), &[]);
        assert!(!unknown.goes_unasked(false));
    }

    #[test]
    fn the_question_offers_no_yes_in_a_cooldown_or_while_a_list_is_read_elsewhere() {
        let held = Cost {
            held_until: Some(Epoch::new(1_790_007_200)),
            ..cost()
        };
        let asked = question(me(), ME, &Ok(held), &[]);
        assert!(!asked.can_go);
        assert!(
            asked
                .lines
                .contains(&Said::Held(Some(Epoch::new(1_790_007_200))))
        );

        let mut elsewhere = cost();
        elsewhere.lists[1].fate = Fate::Elsewhere;
        let asked = question(me(), ME, &Ok(elsewhere), &[]);
        assert!(!asked.can_go);
        assert!(asked.lines.contains(&Said::Elsewhere(Side::Following)));

        let paused = question(me(), ME, &Err(Unread::Paused(Some(Epoch::new(5)))), &[]);
        assert!(!paused.can_go);
        assert!(paused.lines.contains(&Said::Held(Some(Epoch::new(5)))));
    }

    #[test]
    fn a_list_past_snob_s_page_cap_is_said_first_and_offers_no_yes() {
        let mut long = cost();
        long.lists[0].too_long = true;
        let asked = question(someone(), ME, &Ok(long), &[]);
        assert!(!asked.can_go);
        assert_eq!(
            asked.lines[..2],
            [Said::Consent, Said::TooLong(Side::Followers)]
        );
    }

    #[test]
    fn a_list_this_app_reads_is_said_to_stop_when_the_scan_starts() {
        let asked = question(me(), ME, &Ok(cost()), &[Side::Following]);
        assert!(
            asked.can_go,
            "the app's own read is stopped, not waited for"
        );
        let at = asked
            .lines
            .iter()
            .position(|said| *said == Said::ReadingHere(Side::Following));
        assert_eq!(at, Some(asked.lines.len() - 2), "before it goes on");
    }

    #[test]
    fn a_list_read_recently_is_said_to_be_read_again_only_if_it_moved() {
        let mut recent = cost();
        recent.lists[0].fate = Fate::ReadIfMoved;
        let asked = question(me(), ME, &Ok(recent), &[]);
        assert!(asked.can_go);
        assert!(asked.lines.contains(&Said::ReadIfMoved(Side::Followers)));
        assert!(!asked.lines.contains(&Said::ReadIfMoved(Side::Following)));
        assert!(
            asked
                .lines
                .iter()
                .any(|said| matches!(said, Said::Time(..)))
        );
    }

    #[test]
    fn a_scan_that_reads_only_what_moved_does_not_promise_a_read() {
        let mut recent = cost();
        for list in &mut recent.lists {
            list.fate = Fate::ReadIfMoved;
        }
        let seconds = recent.seconds;
        let asked = question(me(), ME, &Ok(recent), &[]);
        assert!(asked.can_go);
        assert!(
            asked
                .lines
                .contains(&Said::TimeIfMoved(seconds.0, seconds.1))
        );
        assert!(
            !asked
                .lines
                .iter()
                .any(|said| matches!(said, Said::Time(..) | Said::ReadIfMoved(_))),
            "{:?}",
            asked.lines
        );
    }

    #[test]
    fn a_list_of_unknown_size_says_its_time_counts_the_first_page_alone() {
        let unknown = Cost {
            unknown: true,
            ..cost()
        };
        let asked = question(me(), ME, &Ok(unknown), &[]);
        let none_known = Cost {
            accounts: 0,
            unknown: true,
            ..cost()
        };
        assert!(
            !question(me(), ME, &Ok(none_known), &[])
                .lines
                .iter()
                .any(|said| matches!(said, Said::Accounts(_))),
            "no account counted is not said as up to none"
        );
        let time = asked
            .lines
            .iter()
            .position(|said| matches!(said, Said::Time(..)));
        let size = asked
            .lines
            .iter()
            .position(|said| *said == Said::SizeUnknown);
        assert!(
            time.is_some() && size == time.map(|at| at + 1),
            "{:?}",
            asked.lines
        );
    }

    #[test]
    fn progress_names_the_list_read_and_how_far_it_is() {
        let progress = ScanProgress {
            reading: Some(Side::Followers),
            read: 370,
            of: Some(1_000),
            done: vec![],
            ..ScanProgress::default()
        };
        assert_eq!(
            phase(&progress),
            Phase::Reading {
                side: Side::Followers,
                read: 370,
                of: Some(1_000)
            }
        );
        assert_eq!(share(&progress), Some(37));
        assert_eq!(
            band(&progress),
            Status::Scanning {
                side: Some(Side::Followers),
                percent: Some(37),
                resting_until: None,
                for_the_day: None
            }
        );
        let unknown = ScanProgress {
            of: None,
            ..progress
        };
        assert_eq!(share(&unknown), None, "its size is not known");
        assert_eq!(phase(&ScanProgress::default()), Phase::Starting);
    }

    #[test]
    fn a_sitting_s_rest_and_the_day_s_wait_are_said_with_the_day_and_time_they_end() {
        let resting = ScanProgress {
            reading: Some(Side::Following),
            resting_until: Some(Epoch::new(1_790_000_600)),
            ..ScanProgress::default()
        };
        assert_eq!(
            phase(&resting),
            Phase::Resting {
                until: Epoch::new(1_790_000_600)
            }
        );
        let waiting = ScanProgress {
            day_until: Some(Epoch::new(1_790_050_000)),
            ..resting.clone()
        };
        assert_eq!(
            phase(&waiting),
            Phase::WaitingForTheDay {
                until: Epoch::new(1_790_050_000)
            },
            "the day's wait says more than a rest"
        );
        assert!(matches!(
            band(&waiting),
            Status::Scanning {
                for_the_day: Some(_),
                resting_until: Some(_),
                ..
            }
        ));
        assert!(!phase(&resting).turns() && !phase(&waiting).turns());
        assert!(Phase::Starting.turns());
        assert!(
            phase(&ScanProgress {
                reading: Some(Side::Following),
                ..ScanProgress::default()
            })
            .turns()
        );
    }

    #[test]
    fn a_scan_ended_short_says_which_list_and_why_and_shows_no_crossing_of_its_own() {
        let end = ScanEnd::Short {
            side: Side::Following,
            why: Short::Limited,
        };
        assert_eq!(told(&end), Told::Short(Side::Following, Short::Limited));
        let none_before = scan(Crossable::Missing(Side::Following), None);
        assert!(!crossings_shown(Some(&none_before)));
        assert_eq!(line(Some(&none_before)), Line::Missing(Side::Following));
        assert!(!crossings_shown(None));
        assert!(!crossings_shown(Some(&scan(Crossable::Apart, None))));
        assert_eq!(line(Some(&scan(Crossable::Apart, None))), Line::Apart);
        assert_eq!(told(&ScanEnd::Apart), Told::Apart);
    }

    #[test]
    fn a_scan_ended_by_another_walk_of_its_list_says_to_wait_for_it() {
        let until = Some(Epoch::new(1_790_002_700));
        let end = ScanEnd::Short {
            side: Side::Followers,
            why: Short::Elsewhere { until },
        };
        assert_eq!(
            told(&end),
            Told::Short(Side::Followers, Short::Elsewhere { until })
        );
        let mut work = Work::new(scanning(me()));
        let ended = ScanProgress {
            ended: Some(end),
            ..ScanProgress::default()
        };
        assert_eq!(
            work.took(Some(ended.clone())),
            Some(Told::Short(Side::Followers, Short::Elsewhere { until }))
        );
        assert_eq!(work.took(Some(ended)), None, "told once");
        assert!(work.ended());
    }

    #[test]
    fn an_earlier_whole_scan_is_shown_dated_beside_why_the_latest_did_not_finish() {
        let latest = (Side::Following, Epoch::new(1_790_090_000), Short::Truncated);
        let kept = scan(Crossable::Yes, Some(latest));
        assert!(crossings_shown(Some(&kept)), "the earlier pair's");
        assert_eq!(
            line(Some(&kept)),
            Line::WholeBefore {
                at: Epoch::new(1_790_000_000),
                latest
            }
        );
        assert_eq!(
            line(Some(&scan(Crossable::Yes, None))),
            Line::Whole {
                at: Epoch::new(1_790_000_000),
                read: (1_198, 380)
            }
        );
        assert_eq!(line(None), Line::Nothing);
    }

    #[test]
    fn a_stopped_scan_says_what_was_read_is_kept() {
        assert_eq!(told(&ScanEnd::Stopped), Told::Stopped);
        let mut work = Work::new(scanning(me()));
        assert!(work.of(ME) && !work.of(Pk::new(9001)));
        let going = ScanProgress {
            reading: Some(Side::Followers),
            read: 24,
            ..ScanProgress::default()
        };
        assert_eq!(work.took(Some(going)), None, "still going");
        assert!(!work.ended());
        let stopped = ScanProgress {
            ended: Some(ScanEnd::Stopped),
            ..ScanProgress::default()
        };
        assert_eq!(work.took(Some(stopped)), Some(Told::Stopped));
        assert_eq!(work.took(None), None, "its job gone after it ended");
        let mut lost = Work::new(scanning(me()));
        assert_eq!(lost.took(None), Some(Told::Failed(1)), "gone unsaid");
    }
}
