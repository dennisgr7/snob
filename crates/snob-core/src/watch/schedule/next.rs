use std::time::Duration;

use jiff::civil::{DateTime, Time};
use jiff::tz::{AmbiguousOffset, Offset, TimeZone};
use jiff::{SignedDuration, Timestamp};

use crate::Epoch;

use super::calendar::Calendar;
use super::{Due, MIN_GAP_SECS, Schedule};

const HORIZON_MINUTES: i64 = 4 * 366 * 24 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    Forward,
    Backward,
}

fn minutes_on_named_days<'a>(
    calendar: &'a Calendar,
    zone: &'a TimeZone,
    from: i64,
    direction: Direction,
) -> impl Iterator<Item = (i64, DateTime)> + 'a {
    let step = match direction {
        Direction::Forward => 1,
        Direction::Backward => -1,
    };
    let mut cursor = from;
    std::iter::from_fn(move || {
        loop {
            if (cursor - from).abs() >= HORIZON_MINUTES {
                return None;
            }
            let seconds = cursor.checked_mul(60)?;
            let Some(at) = reading(zone, seconds) else {
                cursor += step;
                continue;
            };
            if calendar.allows_day(at.date()) {
                let found = (cursor, at);
                cursor += step;
                return Some(found);
            }
            let landing = match direction {
                Direction::Forward => first_instant_of_next_local_day(&at, zone)
                    .map(|instant| minute_at_or_after(instant.as_second()))
                    .filter(|minute| *minute > cursor),
                Direction::Backward => last_instant_of_previous_local_day(&at, zone)
                    .map(|instant| instant.as_second().div_euclid(60))
                    .filter(|minute| *minute < cursor),
            };
            cursor = landing.unwrap_or(cursor + step);
        }
    })
}

fn reading(zone: &TimeZone, seconds: i64) -> Option<DateTime> {
    if !(Timestamp::MIN.as_second()..=Timestamp::MAX.as_second()).contains(&seconds) {
        return None;
    }
    Timestamp::from_second(seconds)
        .ok()
        .map(|at| zone.to_datetime(at))
}

fn showings(zone: &TimeZone, local: DateTime) -> (Option<Timestamp>, Option<Timestamp>) {
    let at = |offset: Offset| offset.to_timestamp(local).ok();
    match zone.to_ambiguous_timestamp(local).offset() {
        AmbiguousOffset::Unambiguous { offset } => (at(offset), None),
        AmbiguousOffset::Fold { before, after } => (at(before), at(after)),
        AmbiguousOffset::Gap { .. } => (None, None),
    }
}

fn earliest(zone: &TimeZone, local: DateTime) -> Option<Timestamp> {
    showings(zone, local).0
}

fn latest(zone: &TimeZone, local: DateTime) -> Option<Timestamp> {
    let (first, second) = showings(zone, local);
    second.or(first)
}

fn minute_at_or_after(seconds: i64) -> i64 {
    seconds.div_euclid(60) + i64::from(seconds.rem_euclid(60) != 0)
}

fn first_instant_of_next_local_day(at: &DateTime, zone: &TimeZone) -> Option<Timestamp> {
    let tomorrow = at.date().tomorrow().ok()?.to_datetime(Time::midnight());
    earliest(zone, tomorrow)
}

fn last_instant_of_previous_local_day(at: &DateTime, zone: &TimeZone) -> Option<Timestamp> {
    let yesterday = at.date().yesterday().ok()?.at(23, 59, 0, 0);
    latest(zone, yesterday)
}

pub fn next_after(
    schedule: &Schedule,
    last_run: Option<Epoch>,
    now: Epoch,
    zone: &TimeZone,
) -> Option<Epoch> {
    next_after_asked_since(schedule, last_run, None, now, zone)
}

fn next_after_asked_since(
    schedule: &Schedule,
    last_run: Option<Epoch>,
    asked_since: Option<Epoch>,
    now: Epoch,
    zone: &TimeZone,
) -> Option<Epoch> {
    let Some(calendar) = &schedule.calendar else {
        let floor = last_run.map_or(now, |last| last + schedule.step());
        return Some(floor.max(now));
    };

    let behind = Behind::of(schedule, calendar, last_run, asked_since, now, zone);
    let floor = behind.floor.unwrap_or(now);

    if floor <= now && latest_owed(calendar, behind.earliest, last_run, now, zone).is_some() {
        return Some(now);
    }

    let first = minute_at_or_after(floor.max(now).get());
    minutes_on_named_days(calendar, zone, first, Direction::Forward)
        .find(|candidate| runs_at(calendar, candidate, last_run, zone))
        .map(|(minute, _)| Epoch::new(minute * 60))
}

struct Behind {
    floor: Option<Epoch>,
    earliest: i64,
}

impl Behind {
    fn of(
        schedule: &Schedule,
        calendar: &Calendar,
        last_run: Option<Epoch>,
        asked_since: Option<Epoch>,
        now: Epoch,
        zone: &TimeZone,
    ) -> Self {
        let Some(last) = last_run else {
            let asked = asked_since.map_or(now, |asked| asked.min(now));
            return Self {
                floor: None,
                earliest: asked.get().div_euclid(60),
            };
        };
        let (moment, reading) = served_at(calendar, last, zone);
        let floor = on_the_wall_clock(moment, reading, schedule.step(), zone)
            .max(moment + Duration::from_secs(MIN_GAP_SECS.unsigned_abs()))
            .max(last);
        Self {
            floor: Some(floor),
            earliest: moment.get().div_euclid(60) + 1,
        }
    }
}

fn latest_owed(
    calendar: &Calendar,
    earliest: i64,
    last_run: Option<Epoch>,
    now: Epoch,
    zone: &TimeZone,
) -> Option<Epoch> {
    minutes_on_named_days(
        calendar,
        zone,
        now.get().div_euclid(60),
        Direction::Backward,
    )
    .take_while(|(minute, _)| *minute >= earliest)
    .find(|candidate| runs_at(calendar, candidate, last_run, zone))
    .map(|(minute, _)| Epoch::new(minute * 60))
}

fn runs_at(
    calendar: &Calendar,
    (minute, at): &(i64, DateTime),
    last_run: Option<Epoch>,
    zone: &TimeZone,
) -> bool {
    reading_served(calendar, *minute, at, zone).is_some()
        && !already_run_at_this_wall_clock(zone, Epoch::new(minute * 60), at, last_run)
}

fn on_the_wall_clock(
    moment: Epoch,
    reading: Option<DateTime>,
    step: Duration,
    zone: &TimeZone,
) -> Epoch {
    let real = moment + step;
    let Some(local) = reading.or_else(|| self::reading(zone, moment.get())) else {
        return real;
    };
    let Some(later) = i64::try_from(step.as_secs())
        .ok()
        .and_then(|seconds| local.checked_add(SignedDuration::from_secs(seconds)).ok())
    else {
        return real;
    };
    first_reading_at_or_after(later, zone).unwrap_or(real)
}

#[cfg(test)]
fn moment_served(calendar: &Calendar, last: Epoch, zone: &TimeZone) -> Epoch {
    served_at(calendar, last, zone).0
}

fn served_at(calendar: &Calendar, last: Epoch, zone: &TimeZone) -> (Epoch, Option<DateTime>) {
    let from = last.get().div_euclid(60);
    minutes_on_named_days(calendar, zone, from, Direction::Backward)
        .find_map(|(minute, at)| {
            reading_served(calendar, minute, &at, zone)
                .map(|reading| (Epoch::new(minute * 60), Some(reading)))
        })
        .unwrap_or((last, None))
}

const LONGEST_JUMP_MINUTES: i64 = 24 * 60;

fn reading_served(
    calendar: &Calendar,
    minute: i64,
    at: &DateTime,
    zone: &TimeZone,
) -> Option<DateTime> {
    let reads = *at;
    if calendar.allows(at) {
        return Some(reads);
    }
    let a_minute = SignedDuration::from_mins(1);
    let before = minute
        .checked_sub(1)
        .and_then(|earlier| earlier.checked_mul(60))
        .and_then(|seconds| reading(zone, seconds))?;
    let mut skipped = before.checked_add(a_minute).ok()?;
    let mut served = None;
    for _ in 0..LONGEST_JUMP_MINUTES {
        if skipped >= reads {
            break;
        }
        if calendar.allows(&skipped) {
            served = Some(skipped);
        }
        let Ok(next) = skipped.checked_add(a_minute) else {
            break;
        };
        skipped = next;
    }
    served
}

fn first_reading_at_or_after(local: DateTime, zone: &TimeZone) -> Option<Epoch> {
    let mut reading = local;
    for _ in 0..=LONGEST_JUMP_MINUTES {
        if let Some(at) = earliest(zone, reading) {
            return Some(Epoch::new(at.as_second()));
        }
        reading = reading.checked_add(SignedDuration::from_mins(1)).ok()?;
    }
    None
}

fn already_run_at_this_wall_clock(
    zone: &TimeZone,
    at: Epoch,
    local: &DateTime,
    last_run: Option<Epoch>,
) -> bool {
    let Some(last) = last_run else {
        return false;
    };
    match showings(zone, *local) {
        (Some(first), Some(second)) => {
            second.as_second() == at.get() && first.as_second() <= last.get()
        }
        _ => false,
    }
}

pub fn due(schedule: &Schedule, last_run: Option<Epoch>, now: Epoch, zone: &TimeZone) -> Due {
    due_from(schedule, last_run, None, now, zone)
}

pub fn due_asked_since(
    schedule: &Schedule,
    last_run: Option<Epoch>,
    asked_since: Epoch,
    now: Epoch,
    zone: &TimeZone,
) -> Due {
    due_from(schedule, last_run, Some(asked_since), now, zone)
}

pub fn due_moment(
    schedule: &Schedule,
    last_run: Option<Epoch>,
    asked_since: Option<Epoch>,
    now: Epoch,
    zone: &TimeZone,
) -> Option<Epoch> {
    let last_run = last_run.map(|last| last.min(now));
    if next_after_asked_since(schedule, last_run, asked_since, now, zone)? > now {
        return None;
    }
    let Some(calendar) = &schedule.calendar else {
        return last_run.map(|last| last + schedule.step());
    };
    let behind = Behind::of(schedule, calendar, last_run, asked_since, now, zone);
    latest_owed(calendar, behind.earliest, last_run, now, zone)
        .map(|moment| behind.floor.map_or(moment, |floor| moment.max(floor)))
}

fn due_from(
    schedule: &Schedule,
    last_run: Option<Epoch>,
    asked_since: Option<Epoch>,
    now: Epoch,
    zone: &TimeZone,
) -> Due {
    let last_run = last_run.map(|last| last.min(now));

    let Some(next) = next_after_asked_since(schedule, last_run, asked_since, now, zone) else {
        return Due::Never;
    };
    if next > now {
        return Due::At(next);
    }

    Due::Now {
        missed: missed_since(schedule, last_run, now, zone),
    }
}

const MAX_MISSED_COUNTED: u32 = 1_000;

fn missed_since(schedule: &Schedule, last_run: Option<Epoch>, now: Epoch, zone: &TimeZone) -> u32 {
    let Some(last) = last_run else {
        return 0;
    };

    if schedule.calendar.is_none() {
        let Some(every) = schedule.every else {
            return 0;
        };
        let interval = i64::try_from(every.as_secs()).unwrap_or(i64::MAX).max(1);
        let elapsed = ((now - last) / interval).clamp(1, i64::from(MAX_MISSED_COUNTED) + 1);
        return u32::try_from(elapsed - 1).unwrap_or(MAX_MISSED_COUNTED);
    }

    let mut counted = 0;
    let mut at = last;
    while counted <= MAX_MISSED_COUNTED {
        match next_after(schedule, Some(at), at, zone) {
            Some(next) if next <= now && next > at => {
                counted += 1;
                at = next;
            }
            _ => break,
        }
    }
    counted.saturating_sub(1)
}

pub(super) fn jittered(due_at: Epoch, jitter: Duration, roll: f64) -> Epoch {
    let spread = jitter.as_secs() as f64 * roll.clamp(0.0, 1.0);
    due_at + Duration::from_secs(spread as u64)
}

pub(super) fn next_local_midnight(at: Epoch, zone: &TimeZone) -> Option<Epoch> {
    let local = reading(zone, at.get())?;
    first_instant_of_next_local_day(&local, zone).map(|midnight| Epoch::new(midnight.as_second()))
}

pub fn wake_at(schedule: &Schedule, due_at: Epoch, roll: f64, zone: &TimeZone) -> Epoch {
    jittered(
        due_at,
        schedule.jitter().min(schedule.room_at(due_at, zone)),
        roll,
    )
}

#[cfg(test)]
mod tests;
