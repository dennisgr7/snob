mod calendar;
mod next;
mod parse;
mod spec;

use std::time::Duration;

use jiff::tz::TimeZone;

use crate::Epoch;

use calendar::{Calendar, Times};
use next::next_local_midnight;
use parse::{FieldSet, parse_cron};

pub use next::{due, due_asked_since, due_moment, next_after, wake_at};
pub use parse::{MonthDay, Nth, Weekday, month_token, parse_month, parse_time};
pub use spec::{Spec, calendar_from};

#[derive(Debug, Clone, Copy, Default)]
pub struct Days<'a> {
    pub weekdays: &'a [Weekday],
    pub of_month: &'a [MonthDay],
    pub months: &'a [u32],
}

pub const MIN_GAP_SECS: i64 = 15 * 60;

pub const MAX_INTERVAL_SECS: i64 = 366 * 24 * 3_600;

fn default_jitter(every: Option<Duration>) -> Duration {
    let ceiling = Duration::from_secs(15 * 60);
    match every {
        Some(every) => (every / 10).clamp(Duration::from_secs(60), ceiling),
        None => ceiling,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    calendar: Option<Calendar>,
    every: Option<Duration>,
    jitter: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScheduleError {
    #[error("a schedule needs an interval or a calendar: try --every 6h, or --on mon --at 09:00")]
    Empty,
    #[error(
        "{interval} is too often. The monitor does not run twice inside {minutes} minutes: a \
         second run that close cannot see anything the first did not, and it spends requests to \
         find that out."
    )]
    TooOften { interval: String, minutes: i64 },
    #[error(
        "{interval} is longer than this can schedule. The longest interval is {days} days; past \
         that, use a calendar."
    )]
    TooRare { interval: String, days: i64 },
    #[error("{0}")]
    Unreadable(String),
}

impl Schedule {
    pub fn is_on_a_calendar(&self) -> bool {
        self.calendar.is_some()
    }

    pub fn every(interval: Duration) -> Result<Self, ScheduleError> {
        Self {
            calendar: None,
            every: Some(interval),
            jitter: default_jitter(Some(interval)),
        }
        .validated()
    }

    pub fn calendar(days: &[Weekday], times: &[(u32, u32)]) -> Result<Self, ScheduleError> {
        Self::on_days(
            Days {
                weekdays: days,
                of_month: &[],
                months: &[],
            },
            times,
        )
    }

    pub fn on_days(days: Days, times: &[(u32, u32)]) -> Result<Self, ScheduleError> {
        if times.is_empty() {
            let what = if days.of_month.is_empty() && days.months.is_empty() {
                "a calendar needs"
            } else {
                "days of the month and months need"
            };
            return Err(ScheduleError::Unreadable(format!(
                "{what} a time of day: try --at 09:00"
            )));
        }

        for &(hour, minute) in times {
            if hour > 23 || minute > 59 {
                return Err(ScheduleError::Unreadable(format!(
                    "{hour:02}:{minute:02} is not a time of day"
                )));
            }
        }

        if !days.weekdays.is_empty() && !days.of_month.is_empty() {
            return Err(ScheduleError::Unreadable(
                "days of the week and days of the month are two ways of choosing days; keep one"
                    .to_string(),
            ));
        }
        for &month in days.months {
            if !(1..=12).contains(&month) {
                return Err(ScheduleError::Unreadable(format!("{month} is not a month")));
            }
        }

        let days_of_week = if days.weekdays.is_empty() {
            FieldSet::all(0..=6)
        } else {
            FieldSet::weekdays(days.weekdays)
        };

        let (days_of_month, nth_weekdays) = if days.of_month.is_empty() {
            (FieldSet::all(1..=31), FieldSet(0))
        } else {
            let mut dates = Vec::new();
            let mut nths = Vec::new();
            for day in days.of_month {
                match *day {
                    MonthDay::Date(date) if (1..=31).contains(&date) => dates.push(date),
                    MonthDay::Date(date) => {
                        return Err(ScheduleError::Unreadable(format!(
                            "{date} is not a day of the month"
                        )));
                    }
                    MonthDay::Nth(nth, weekday) => nths.push(nth.number() * 7 + weekday.number()),
                }
            }
            (FieldSet::of(dates), FieldSet::of(nths))
        };

        let months = if days.months.is_empty() {
            FieldSet::all(1..=12)
        } else {
            FieldSet::of(days.months.iter().copied())
        };

        let mut exact: Vec<(u32, u32)> = times.to_vec();
        exact.sort_unstable();
        exact.dedup();

        Self {
            calendar: Some(Calendar {
                times: Times::Exact(exact),
                days_of_month,
                months,
                days_of_week,
                nth_weekdays,
            }),
            every: None,
            jitter: default_jitter(None),
        }
        .fitted()
        .validated()
    }

    pub fn days(days: &[Weekday], interval: Duration) -> Result<Self, ScheduleError> {
        if days.is_empty() {
            return Err(ScheduleError::Unreadable(
                "which days? try --on mon,thu, or --every 6h for no particular day".to_string(),
            ));
        }

        Self {
            calendar: Some(Calendar {
                times: Times::Crossed {
                    minutes: FieldSet::all(0..=59),
                    hours: FieldSet::all(0..=23),
                },
                days_of_month: FieldSet::all(1..=31),
                months: FieldSet::all(1..=12),
                days_of_week: FieldSet::weekdays(days),
                nth_weekdays: FieldSet(0),
            }),
            every: Some(interval),
            jitter: default_jitter(Some(interval)),
        }
        .fitted()
        .validated()
    }

    pub fn cron(expression: &str) -> Result<Self, ScheduleError> {
        Self {
            calendar: Some(parse_cron(expression)?),
            every: None,
            jitter: default_jitter(None),
        }
        .fitted()
        .validated()
    }

    fn fitted(self) -> Self {
        let jitter = self.jitter;
        self.with_jitter(jitter)
    }

    pub fn and_every(mut self, interval: Duration) -> Result<Self, ScheduleError> {
        self.every = Some(interval);
        if self.calendar.is_none() {
            self.jitter = default_jitter(Some(interval));
        }
        self.fitted().validated()
    }

    #[must_use]
    pub fn with_jitter(mut self, jitter: Duration) -> Self {
        self.jitter = jitter.min(self.room_for_jitter());
        self
    }

    fn room_for_jitter(&self) -> Duration {
        const A_DAY: i64 = 24 * 3_600;

        let step = self.step_secs();

        match &self.calendar {
            Some(calendar) => {
                let gap = calendar.tightest_gap().unwrap_or(A_DAY);
                let mut room = gap.saturating_sub(step).max(0);
                if calendar.days_are_restricted() {
                    room = room.min(calendar.room_before_midnight());
                }
                Duration::from_secs(room.unsigned_abs())
            }
            None => self.every.unwrap_or(Duration::from_secs(A_DAY as u64)),
        }
    }

    fn room_at(&self, due_at: Epoch, zone: &TimeZone) -> Duration {
        let Some(calendar) = &self.calendar else {
            return Duration::MAX;
        };

        let mut room = match next_after(self, Some(due_at), due_at, zone) {
            Some(next) => (next - due_at).saturating_sub(self.step_secs()).max(0),
            None => i64::MAX,
        };

        if calendar.days_are_restricted()
            && let Some(midnight) = next_local_midnight(due_at, zone)
        {
            room = room.min((midnight - due_at).max(0));
        }
        Duration::from_secs(room.unsigned_abs())
    }

    pub fn jitter(&self) -> Duration {
        self.jitter
    }

    fn step_secs(&self) -> i64 {
        self.every
            .map(|every| i64::try_from(every.as_secs()).unwrap_or(i64::MAX))
            .unwrap_or(0)
            .max(MIN_GAP_SECS)
    }

    fn step(&self) -> Duration {
        Duration::from_secs(self.step_secs().unsigned_abs())
    }

    fn validated(self) -> Result<Self, ScheduleError> {
        if self.calendar.is_none() && self.every.is_none() {
            return Err(ScheduleError::Empty);
        }
        if let Some(every) = self.every {
            if every.as_secs() < MIN_GAP_SECS as u64 {
                return Err(ScheduleError::TooOften {
                    interval: crate::duration::format(every),
                    minutes: MIN_GAP_SECS / 60,
                });
            }
            if every.as_secs() > MAX_INTERVAL_SECS as u64 {
                return Err(ScheduleError::TooRare {
                    interval: crate::duration::format(every),
                    days: MAX_INTERVAL_SECS / (24 * 3_600),
                });
            }
        }

        if self.every.is_none()
            && let Some(calendar) = &self.calendar
            && let Some(gap) = calendar.tightest_gap()
            && gap < MIN_GAP_SECS
        {
            return Err(ScheduleError::TooOften {
                interval: crate::duration::format(Duration::from_secs(gap.unsigned_abs())),
                minutes: MIN_GAP_SECS / 60,
            });
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    At(Epoch),
    Now { missed: u32 },
    Never,
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::Timestamp;
    use jiff::civil::DateTime;

    pub(super) const MONDAY_0000: i64 = 1_786_924_800;

    pub(super) fn utc(at: Epoch) -> DateTime {
        TimeZone::UTC.to_datetime(Timestamp::from_second(at.get()).unwrap())
    }

    #[test]
    fn the_fixture_really_is_a_monday() {
        let day = utc(Epoch::new(MONDAY_0000));
        assert_eq!(day.weekday(), jiff::civil::Weekday::Monday);
        assert_eq!((day.hour(), day.minute()), (0, 0));
    }

    pub(super) fn at(offset_secs: i64) -> Epoch {
        Epoch::new(MONDAY_0000 + offset_secs)
    }

    pub(super) fn hours(n: i64) -> i64 {
        n * 3_600
    }

    pub(super) fn secs(n: i64) -> Duration {
        Duration::from_secs(n.max(0) as u64)
    }

    #[test]
    fn jitter_is_bounded_by_what_the_schedule_can_absorb() {
        let every = Duration::from_secs(hours(6) as u64);
        let schedule = Schedule::every(every)
            .unwrap()
            .with_jitter(Duration::from_secs(30 * 24 * 3_600));
        assert_eq!(
            schedule.jitter(),
            every,
            "an interval has no grid to miss: what moves is the whole schedule"
        );

        let calendar = Schedule::calendar(&[], &[(9, 0), (21, 0)])
            .unwrap()
            .with_jitter(Duration::from_secs(30 * 24 * 3_600));
        assert_eq!(
            calendar.jitter(),
            Duration::from_secs((hours(12) - MIN_GAP_SECS) as u64),
            "a full twelve hours would put the nine o'clock run inside the floor \
             of the nine in the evening"
        );

        let both = Schedule::calendar(&[Weekday::Mon], &[(9, 0)])
            .unwrap()
            .and_every(Duration::from_secs(14 * 24 * 3_600))
            .unwrap()
            .with_jitter(Duration::from_secs(5 * 24 * 3_600));
        assert_eq!(both.jitter(), Duration::ZERO);
    }

    #[test]
    fn jitter_cannot_move_a_run_onto_a_day_the_calendar_forbids() {
        let schedule = Schedule::calendar(&[Weekday::Mon], &[(9, 0)])
            .unwrap()
            .with_jitter(Duration::from_secs(20 * 3_600));

        let due_at = at(hours(9));
        let woken = next::jittered(due_at, schedule.jitter(), 0.999_999);

        let landed = utc(woken);
        assert_eq!(
            landed.weekday(),
            jiff::civil::Weekday::Monday,
            "due Monday at nine, woke {landed} — a day this schedule does not name"
        );

        let daily = Schedule::calendar(&[], &[(9, 0)])
            .unwrap()
            .with_jitter(Duration::from_secs(20 * 3_600));
        assert_eq!(
            daily.jitter(),
            Duration::from_secs(20 * 3_600),
            "nothing to protect when tomorrow is allowed too"
        );
    }

    #[test]
    fn an_interval_too_long_to_add_up_is_refused_as_too_long() {
        for seconds in [u64::MAX, i64::MAX as u64, MAX_INTERVAL_SECS as u64 + 1] {
            let refused = Schedule::every(Duration::from_secs(seconds));
            assert!(
                matches!(refused, Err(ScheduleError::TooRare { .. })),
                "{seconds}s: {refused:?}"
            );
        }

        let schedule = Schedule::every(Duration::from_secs(MAX_INTERVAL_SECS as u64)).unwrap();
        assert_eq!(
            due(&schedule, Some(at(0)), at(1), &TimeZone::UTC),
            Due::At(at(MAX_INTERVAL_SECS))
        );
    }

    #[test]
    fn nothing_gets_past_the_minimum_gap() {
        for expression in ["* * * * *", "*/5 * * * *", "0,10 * * * *"] {
            assert!(
                Schedule::cron(expression).is_err(),
                "\"{expression}\" runs more often than the floor allows"
            );
        }
        assert!(Schedule::calendar(&[], &[(9, 0), (9, 5)]).is_err());
        assert!(Schedule::every(Duration::from_secs(300)).is_err());
    }

    #[test]
    fn an_ordinary_schedule_is_not_caught_by_the_floor() {
        for expression in ["0 9 * * *", "0 */6 * * *", "0 9 * * 1,4", "0,30 * * * *"] {
            assert!(
                Schedule::cron(expression).is_ok(),
                "\"{expression}\" should be allowed"
            );
        }
        assert!(Schedule::calendar(&[], &[(9, 0), (21, 30)]).is_ok());
        assert!(Schedule::every(Duration::from_secs(MIN_GAP_SECS as u64)).is_ok());
    }

    #[test]
    fn the_default_jitter_scales_with_the_interval_and_is_capped() {
        assert_eq!(
            default_jitter(Some(Duration::from_secs(hours(6) as u64))),
            Duration::from_secs(900),
            "a tenth of six hours is over the cap, so it is the cap"
        );
        assert_eq!(
            default_jitter(Some(Duration::from_secs(hours(1) as u64))),
            Duration::from_secs(360)
        );
        assert_eq!(
            default_jitter(Some(Duration::from_secs(MIN_GAP_SECS as u64))),
            Duration::from_secs(90)
        );
    }

    #[test]
    fn an_interval_below_the_minimum_gap_is_refused_with_a_reason() {
        let error = Schedule::every(Duration::from_secs(300)).unwrap_err();
        assert!(matches!(error, ScheduleError::TooOften { .. }));
        assert!(error.to_string().contains("15 minutes"), "{error}");
    }

    #[test]
    fn a_schedule_with_neither_half_is_refused() {
        assert_eq!(
            Schedule::calendar(&[Weekday::Mon], &[]).unwrap_err(),
            ScheduleError::Unreadable("a calendar needs a time of day: try --at 09:00".to_string())
        );
    }
}
