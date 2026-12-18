//! The set of minutes a run is allowed to happen in: what both syntaxes are
//! read into, and what the schedule asks of it (whether a moment is allowed,
//! how close two allowed moments can be, how much of a day is left after the
//! last).

use jiff::civil::{Date, DateTime};

use super::parse::FieldSet;

const A_DAY_SECS: i64 = 24 * 3_600;

/// A field of a date or a time, none of them negative, as the calendar
/// counts it.
fn field(value: i8) -> u32 {
    u32::from(value.unsigned_abs())
}

/// Which minutes a run is allowed to happen in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Calendar {
    pub(super) times: Times,
    pub(super) days_of_month: FieldSet,
    pub(super) months: FieldSet,
    /// Sunday is 0, the way cron numbers them.
    pub(super) days_of_week: FieldSet,
    /// Weekdays of the month (`--days "first mon"`): bit `nth * 7 + weekday`,
    /// `nth` as [`Nth::number`](super::Nth) counts it. Empty for cron.
    pub(super) nth_weekdays: FieldSet,
}

/// Which times of day a calendar allows.
///
/// **Two readings, and they differ**: cron's hour and minute fields are
/// crossed (`0 9,21 * * *`), while `--at 09:00,21:30` names two moments, not
/// the four their product would give.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Times {
    /// The `(hour, minute)` pairs somebody named.
    Exact(Vec<(u32, u32)>),
    /// The two fields of a cron expression, to be crossed.
    Crossed { minutes: FieldSet, hours: FieldSet },
}

impl Times {
    fn allows(&self, hour: u32, minute: u32) -> bool {
        match self {
            Self::Exact(times) => times.contains(&(hour, minute)),
            Self::Crossed { minutes, hours } => hours.contains(hour) && minutes.contains(minute),
        }
    }

    /// Every allowed moment of the day, as seconds since midnight.
    fn moments(&self) -> Vec<i64> {
        let seconds = |hour: u32, minute: u32| i64::from(hour) * 3_600 + i64::from(minute) * 60;
        match self {
            Self::Exact(times) => times.iter().map(|&(h, m)| seconds(h, m)).collect(),
            Self::Crossed { minutes, hours } => (0..24u32)
                .filter(|&hour| hours.contains(hour))
                .flat_map(|hour| {
                    (0..60u32)
                        .filter(|&minute| minutes.contains(minute))
                        .map(move |minute| seconds(hour, minute))
                })
                .collect(),
        }
    }
}

impl Calendar {
    /// Whether this reading of the wall clock is one the calendar allows,
    /// including a reading the clocks jumped over, which no moment reads.
    pub(super) fn allows(&self, at: &DateTime) -> bool {
        self.times.allows(field(at.hour()), field(at.minute())) && self.allows_day(at.date())
    }

    /// Whether this is a day the calendar names, whatever the time.
    ///
    /// **The day rule is cron's**: when both day fields are restricted, a day
    /// matching **either** is allowed (`0 9 13 * 5` is the 13th and every
    /// Friday, not Friday the 13th); when one is `*`, the other decides. A
    /// weekday of the month counts as a day of the month, so dates and
    /// weekdays of the month combine with OR; the months always with AND.
    pub(super) fn allows_day(&self, day: Date) -> bool {
        if !self.months.contains(field(day.month())) {
            return false;
        }

        let dom = self.days_of_month.contains(field(day.day())) || self.nth_allows(day);
        let dow = self
            .days_of_week
            .contains(field(day.weekday().to_sunday_zero_offset()));

        match (self.dom_restricted(), self.dow_restricted()) {
            (true, true) => dom || dow,
            (true, false) => dom,
            (false, true) => dow,
            (false, false) => true,
        }
    }

    /// Whether this day is a weekday of the month the calendar names: the
    /// first Monday is the Monday among days 1 to 7, the last Friday the one
    /// with no Friday after it in its month.
    fn nth_allows(&self, day: Date) -> bool {
        if self.nth_weekdays.is_empty() {
            return false;
        }
        let weekday = field(day.weekday().to_sunday_zero_offset());
        let date = field(day.day());
        let nth = (date - 1) / 7;
        let numbered = nth < 4 && self.nth_weekdays.contains(nth * 7 + weekday);
        let last =
            date + 7 > field(day.days_in_month()) && self.nth_weekdays.contains(4 * 7 + weekday);
        numbered || last
    }

    fn dom_restricted(&self) -> bool {
        !self.days_of_month.is_all(1..=31)
    }

    fn dow_restricted(&self) -> bool {
        !self.days_of_week.is_all(0..=6)
    }

    /// The shortest gap between two moments this calendar allows, in seconds;
    /// `None` when it allows one minute a day.
    ///
    /// Only the minutes and hours are looked at: the day fields can only make
    /// a gap longer.
    pub(super) fn tightest_gap(&self) -> Option<i64> {
        let mut allowed = self.times.moments();
        allowed.sort_unstable();
        allowed.dedup();

        let (first, last) = (*allowed.first()?, *allowed.last()?);
        if allowed.len() < 2 {
            return None;
        }
        // 23:59 and 00:00 are a minute apart, but only when a named day can
        // follow another: `--on mon --at 00:00,23:55` has a week between them.
        let wrap = self
            .days_can_be_consecutive()
            .then(|| A_DAY_SECS - last + first);
        allowed
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .chain(wrap)
            .min()
    }

    /// Whether the day or month fields name a subset of the days. The jitter
    /// ceiling asks: a run pushed past midnight is harmless only when the
    /// next day is one the calendar allows too.
    pub(super) fn days_are_restricted(&self) -> bool {
        self.dom_restricted() || self.dow_restricted() || !self.months.is_all(1..=12)
    }

    /// How much of the day is left after its last moment, in seconds.
    pub(super) fn room_before_midnight(&self) -> i64 {
        let latest = self.times.moments().into_iter().max().unwrap_or(0);
        A_DAY_SECS - latest
    }

    /// Whether some day this calendar allows can be immediately followed by
    /// another.
    fn days_can_be_consecutive(&self) -> bool {
        match (self.dom_restricted(), self.dow_restricted()) {
            (false, false) => true,
            // The union of both (`allows_day`), taken as possible and not
            // worked out: the answer feeds a refusal and a jitter ceiling,
            // and both have to err towards the tighter number.
            (true, true) => true,
            // A weekday of the month is taken as possibly next to another
            // named day, for the same reason.
            (true, false) if !self.nth_weekdays.is_empty() => true,
            (true, false) => {
                (1..31).any(|d| self.days_of_month.contains(d) && self.days_of_month.contains(d + 1))
                    // A month's last day, whichever it is, followed by the
                    // first of the next.
                    || (self.days_of_month.contains(1)
                        && (28..=31).any(|d| self.days_of_month.contains(d)))
            }
            (false, true) => (0..7)
                .any(|d| self.days_of_week.contains(d) && self.days_of_week.contains((d + 1) % 7)),
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::Date;
    use jiff::tz::TimeZone;

    use super::super::parse::parse_cron;
    use super::super::tests::{at, hours, utc};
    use super::super::{Due, Schedule, ScheduleError, Spec, Weekday, due, next_after};
    use crate::Epoch;

    /// The midnight wrap is only a gap when there is a next day. Counted
    /// unconditionally, `--on mon --at 00:00,23:55` would be refused as "5m is
    /// too often" about two runs 23h55m apart.
    #[test]
    fn the_wrap_is_not_a_gap_when_the_days_are_not_consecutive() {
        assert!(
            Schedule::calendar(&[Weekday::Mon], &[(0, 0), (23, 55)]).is_ok(),
            "a whole week apart is not too often"
        );
        assert!(
            Schedule::cron("0,55 0,23 * * 1").is_ok(),
            "the same schedule written as cron"
        );

        // Consecutive days, and it is a gap again: Monday 23:55 to Tuesday
        // 00:00 is five minutes.
        assert!(matches!(
            Schedule::calendar(&[Weekday::Mon, Weekday::Tue], &[(0, 0), (23, 55)]),
            Err(ScheduleError::TooOften { .. })
        ));
        assert!(matches!(
            Schedule::calendar(&[], &[(0, 0), (23, 55)]),
            Err(ScheduleError::TooOften { .. })
        ));
    }

    /// The gap across midnight is a gap. `23:55` and `00:00` are five minutes
    /// apart, and measuring only the forward differences within a day would
    /// call them nearly twenty-four hours and let them through.
    #[test]
    fn the_wrap_around_midnight_counts_as_a_gap() {
        assert!(Schedule::calendar(&[], &[(23, 55), (0, 0)]).is_err());
    }

    /// The rule every reimplementation gets wrong. `0 9 13 * 5` is "the 13th,
    /// and every Friday" -- not "Friday the 13th".
    #[test]
    fn two_restricted_day_fields_combine_with_or() {
        let calendar = parse_cron("0 9 13 * 5").unwrap();
        let day = |at: Epoch| calendar.allows(&utc(at));
        let date = |at: Epoch| calendar.allows_day(utc(at).date());

        // Friday 2026-08-21 at 09:00 -- a Friday that is not the 13th.
        assert!(day(at(4 * hours(24) + hours(9))));
        // Monday 2026-08-17 at 09:00 -- neither.
        assert!(!day(at(hours(9))));

        // The day half on its own says the same about the days, at any time.
        assert!(date(at(4 * hours(24) + hours(15))));
        assert!(!date(at(hours(15))));
    }

    fn on_days(days: &[&str], months: &[&str]) -> Schedule {
        Spec {
            days: days.iter().map(|day| day.to_string()).collect(),
            months: months.iter().map(|month| month.to_string()).collect(),
            at: vec!["09:00".into()],
            ..Spec::default()
        }
        .build()
        .unwrap()
    }

    /// The days of a month a schedule allows.
    fn days_allowed(schedule: &Schedule, year: i16, month: i8) -> Vec<i8> {
        let calendar = schedule.calendar.as_ref().unwrap();
        (1..=31)
            .filter_map(|day| Date::new(year, month, day).ok())
            .filter(|date| calendar.allows_day(*date))
            .map(|date| date.day())
            .collect()
    }

    fn moment(year: i16, month: i8, day: i8, hour: i8) -> Epoch {
        let at = Date::new(year, month, day).unwrap().at(hour, 0, 0, 0);
        Epoch::new(TimeZone::UTC.to_timestamp(at).unwrap().as_second())
    }

    #[test]
    fn the_first_monday_is_the_monday_among_the_first_seven_days() {
        let schedule = on_days(&["first mon"], &[]);
        // 2026-08-01 is a Saturday, so the first Monday is the 3rd.
        assert_eq!(days_allowed(&schedule, 2026, 8), vec![3]);
        for year in 2026..=2029 {
            for month in 1..=12 {
                let days = days_allowed(&schedule, year, month);
                let [day] = days.as_slice() else {
                    panic!("{year}-{month}: {days:?}");
                };
                let date = Date::new(year, month, *day).unwrap();
                assert_eq!(date.weekday(), jiff::civil::Weekday::Monday, "{date}");
                assert!(*day <= 7, "{date}");
            }
        }
        // From the fixture Monday, the 17th, the next is 7 September.
        assert_eq!(
            next_after(&schedule, None, at(0), &TimeZone::UTC),
            Some(moment(2026, 9, 7, 9))
        );
    }

    #[test]
    fn the_last_friday_has_no_friday_after_it_in_its_month() {
        let schedule = on_days(&["last fri"], &[]);
        // February in a non-leap year and in a leap one, and every other
        // month around them.
        for year in 2026..=2029 {
            for month in 1..=12 {
                let days = days_allowed(&schedule, year, month);
                let [day] = days.as_slice() else {
                    panic!("{year}-{month}: {days:?}");
                };
                let date = Date::new(year, month, *day).unwrap();
                assert_eq!(date.weekday(), jiff::civil::Weekday::Friday, "{date}");
                assert!(
                    Date::new(year, month, day + 7).is_err(),
                    "{date} has a Friday after it"
                );
            }
        }
        // The last Friday of a 28-day February, and of a 29-day one whose
        // 29th is a Friday.
        assert_eq!(days_allowed(&schedule, 2027, 2), vec![26]);
        assert_eq!(days_allowed(&schedule, 2036, 2), vec![29]);
    }

    #[test]
    fn dates_and_weekdays_of_the_month_combine_with_or_and_months_with_and() {
        let schedule = on_days(&["15", "first mon"], &["jan", "jul"]);
        // 2026-07-01 is a Wednesday: the first Monday is the 6th.
        assert_eq!(days_allowed(&schedule, 2026, 7), vec![6, 15]);
        // 2027-01-01 is a Friday: the first Monday is the 4th.
        assert_eq!(days_allowed(&schedule, 2027, 1), vec![4, 15]);
        for month in [2, 3, 4, 5, 6, 8, 9, 10, 11, 12] {
            assert_eq!(days_allowed(&schedule, 2026, month), Vec::<i8>::new());
        }
    }

    #[test]
    fn a_day_some_months_lack_is_skipped_in_them() {
        let schedule = on_days(&["31"], &[]);
        assert_eq!(
            next_after(&schedule, None, moment(2026, 9, 1, 0), &TimeZone::UTC),
            Some(moment(2026, 10, 31, 9)),
            "September has no 31st"
        );
    }

    #[test]
    fn a_day_no_chosen_month_has_never_comes() {
        let schedule = on_days(&["30"], &["feb"]);
        assert_eq!(next_after(&schedule, None, at(0), &TimeZone::UTC), None);
        assert_eq!(due(&schedule, None, at(0), &TimeZone::UTC), Due::Never);
    }

    /// And when one of them is `*`, only the other decides. Read as OR, `*`
    /// would match every day and the weekday field would do nothing.
    #[test]
    fn one_unrestricted_day_field_leaves_the_other_in_charge() {
        let calendar = parse_cron("0 9 * * 1").unwrap();
        let day = |at: Epoch| calendar.allows(&utc(at));
        let date = |at: Epoch| calendar.allows_day(utc(at).date());

        assert!(day(at(hours(9))), "Monday");
        assert!(!day(at(hours(24) + hours(9))), "Tuesday");
        assert!(date(at(hours(15))), "Monday, whatever the hour");
        assert!(
            !date(at(hours(24) + hours(15))),
            "Tuesday, whatever the hour"
        );
    }
}
