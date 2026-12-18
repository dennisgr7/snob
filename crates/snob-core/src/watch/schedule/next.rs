//! The evaluator: which moment comes next, and whether one is owed now.
//!
//! Nothing here reads a clock: `now` is an argument to all of it. Moments come
//! in and go out as [`Epoch`]; in between, the search counts in minute
//! indexes (seconds since the epoch over sixty).
//!
//! **Every search is bounded**: a walk of the calendar stops at
//! [`HORIZON_MINUTES`], a skipped stretch of the wall clock at
//! [`LONGEST_JUMP_MINUTES`], and the count of missed runs at
//! [`MAX_MISSED_COUNTED`].

use std::time::Duration;

use jiff::civil::{DateTime, Time};
use jiff::tz::{AmbiguousOffset, Offset, TimeZone};
use jiff::{SignedDuration, Timestamp};

use crate::Epoch;

use super::calendar::Calendar;
use super::{Due, MIN_GAP_SECS, Schedule};

/// How far a calendar is searched before it is called impossible: four years,
/// which covers a leap day, the longest anything expressible here can wait
/// for. Past that the expression matches nothing (`0 0 31 2 *`).
///
/// A span of time, not a number of steps: days the calendar does not name are
/// stepped over whole.
const HORIZON_MINUTES: i64 = 4 * 366 * 24 * 60;

/// Which way a search walks the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    Forward,
    Backward,
}

/// The minutes from `from`, in `direction`, that fall on a day the calendar
/// names, each with the local time it reads, out to the horizon.
///
/// A day the calendar does not name is stepped over whole (a timezone
/// conversion per minute would be 2.1 million for the answer "never"); a
/// named day is walked minute by minute.
///
/// **The neighboring day is asked of the zone, never reached by adding 24
/// hours**: the day a zone springs forward through is 23 hours long. Where
/// the zone has no such instant (a midnight it skips), or the landing would
/// not move the cursor the way it walks (a fall-back that straddles
/// midnight), the cursor steps one minute.
///
/// Accepted: where a fall-back crosses midnight, a forward jump to tomorrow
/// steps over the second showing of "yesterday 23:xx", which can lose a
/// first run landing in that hour, once a year.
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
            // Past what a count of seconds holds, there is no further moment.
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

/// What the wall clock of `zone` reads at the instant `seconds` names, when
/// there is such an instant.
///
/// **Every conversion goes through here**: past the range of a `Timestamp`
/// (the years -9999 to 9999) a count of seconds names no instant jiff can
/// hold, and there is nothing to read. That is asked of the range first, as
/// a search past it asks once a minute and jiff's refusal builds an error.
fn reading(zone: &TimeZone, seconds: i64) -> Option<DateTime> {
    if !(Timestamp::MIN.as_second()..=Timestamp::MAX.as_second()).contains(&seconds) {
        return None;
    }
    Timestamp::from_second(seconds)
        .ok()
        .map(|at| zone.to_datetime(at))
}

/// The instants at which the wall clock of `zone` reads `local`, earliest
/// first: the first alone where it reads it once, both where the clocks go
/// back over it, and neither where they jump over it.
fn showings(zone: &TimeZone, local: DateTime) -> (Option<Timestamp>, Option<Timestamp>) {
    let at = |offset: Offset| offset.to_timestamp(local).ok();
    match zone.to_ambiguous_timestamp(local).offset() {
        AmbiguousOffset::Unambiguous { offset } => (at(offset), None),
        // The offset before a fall-back is the larger, so it reads `local`
        // first.
        AmbiguousOffset::Fold { before, after } => (at(before), at(after)),
        AmbiguousOffset::Gap { .. } => (None, None),
    }
}

/// The first instant the wall clock reads `local`; `None` when it never does.
fn earliest(zone: &TimeZone, local: DateTime) -> Option<Timestamp> {
    showings(zone, local).0
}

/// The last instant the wall clock reads `local`; `None` when it never does.
fn latest(zone: &TimeZone, local: DateTime) -> Option<Timestamp> {
    let (first, second) = showings(zone, local);
    second.or(first)
}

/// The first whole minute at or after an instant.
fn minute_at_or_after(seconds: i64) -> i64 {
    seconds.div_euclid(60) + i64::from(seconds.rem_euclid(60) != 0)
}

/// The first instant of the local day after the one `at` falls in: the
/// earlier showing of an ambiguous midnight, and `None` when the zone skips
/// its own midnight.
fn first_instant_of_next_local_day(at: &DateTime, zone: &TimeZone) -> Option<Timestamp> {
    let tomorrow = at.date().tomorrow().ok()?.to_datetime(Time::midnight());
    earliest(zone, tomorrow)
}

/// The last minute of the local day before the one `at` falls in: the later
/// showing of an ambiguous 23:59, and `None` when the zone has no such
/// instant.
fn last_instant_of_previous_local_day(at: &DateTime, zone: &TimeZone) -> Option<Timestamp> {
    let yesterday = at.date().yesterday().ok()?.at(23, 59, 0, 0);
    latest(zone, yesterday)
}

/// The next moment this schedule is due after `now`; `now` itself when a run
/// is owed. `None` only when the calendar can never match.
///
/// The zone is what turns moments into wall-clock time, and is passed in so
/// a test can pick one. The preflight and the loop both ask this function.
pub fn next_after(
    schedule: &Schedule,
    last_run: Option<Epoch>,
    now: Epoch,
    zone: &TimeZone,
) -> Option<Epoch> {
    next_after_asked_since(schedule, last_run, None, now, zone)
}

/// [`next_after`], for a caller that has been asking since `asked_since`: the
/// look back of a calendar nothing has run on then starts at that minute, not
/// at the minute of `now`.
fn next_after_asked_since(
    schedule: &Schedule,
    last_run: Option<Epoch>,
    asked_since: Option<Epoch>,
    now: Epoch,
    zone: &TimeZone,
) -> Option<Epoch> {
    let Some(calendar) = &schedule.calendar else {
        // No grid: the interval counts from the run itself (`--every 6h`
        // started at 09:13 means 15:13), and with nothing run it is due now.
        let floor = last_run.map_or(now, |last| last + schedule.step());
        return Some(floor.max(now));
    };

    let behind = Behind::of(schedule, calendar, last_run, asked_since, now, zone);
    let floor = behind.floor.unwrap_or(now);

    // **A moment that has already gone by is still owed**, once, now: looking
    // only forward would answer the next minute's ceiling, and a machine
    // powered on at 09:05 with `--at 09:00` would wait a day.
    if floor <= now && latest_owed(calendar, behind.earliest, last_run, now, zone).is_some() {
        return Some(now);
    }

    // Forward, from the floor: **the answer is on the grid and past the
    // floor, both** (docs/engine.md, "The monitor"). A moment between the last run and the floor
    // is not served at its own time; the look back takes it once the floor
    // has passed.
    let first = minute_at_or_after(floor.max(now).get());
    minutes_on_named_days(calendar, zone, first, Direction::Forward)
        .find(|candidate| runs_at(calendar, candidate, last_run, zone))
        .map(|(minute, _)| Epoch::new(minute * 60))
}

/// What the run behind leaves a calendar's search.
struct Behind {
    /// The earliest the next run may start. `None` when nothing has run.
    floor: Option<Epoch>,
    /// The first minute of the look back for a moment gone by and still owed.
    earliest: i64,
}

impl Behind {
    /// **The floor counts from the moment the last run served, not from the
    /// row it wrote**, which is stamped after the walk: measured from the
    /// row, the floor would pass the next moment of `*/15`, whose gap is
    /// exactly the floor, and drop it. The interval is added on the wall
    /// clock ([`on_the_wall_clock`]); the floor is never less than
    /// `MIN_GAP_SECS` of real time past the moment, nor earlier than the row.
    ///
    /// **The look back starts the minute after the moment served**, not at
    /// the floor: everything after that moment is owed. With nothing run it
    /// is the minute `now` is in (a first run at 09:00:20 for `--at 09:00` is
    /// not a day late), or the minute a timer first asked
    /// ([`due_asked_since`]), never later than `now`.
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

/// The most recent moment from the minute `earliest` to `now` that a run is
/// owed for. Walked back from `now`, so a machine that was off for a month
/// stops at the latest one.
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

/// Whether a run happens at this minute: the calendar names it, or a time the
/// clocks jumped over to reach it, and it is not the second showing of a time
/// the last run already used. The calendar is asked first, so the conversion
/// back from a local time is paid only for a minute it names.
fn runs_at(
    calendar: &Calendar,
    (minute, at): &(i64, DateTime),
    last_run: Option<Epoch>,
    zone: &TimeZone,
) -> bool {
    reading_served(calendar, *minute, at, zone).is_some()
        && !already_run_at_this_wall_clock(zone, Epoch::new(minute * 60), at, last_run)
}

/// `moment` and `step` later on the wall clock of `zone`: the same local time
/// a day on for a day, whatever the zone did in between. In real time,
/// `--every 1w --on mon --at 09:00` served the Monday before a spring-forward
/// has its floor at 10:00 the Monday after, past 09:00.
///
/// Counted from `reading`, the time the moment served, where it has one (a
/// run at 03:00 for a skipped 02:30 counts from 02:30). Where the sum is a
/// local time that does not exist, the first minute after the jump; where it
/// does not fit, `step` of real time.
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

/// The moment on the grid that a run recorded at `last` was serving: the most
/// recent minute the calendar names at or before it. See [`served_at`].
#[cfg(test)]
fn moment_served(calendar: &Calendar, last: Epoch, zone: &TimeZone) -> Epoch {
    served_at(calendar, last, zone).0
}

/// The moment on the grid that a run recorded at `last` was serving (a run
/// wakes at its moment plus jitter and stamps its row after the walk), with
/// the reading of the wall clock it served ([`reading_served`]). `last`
/// itself, with no reading, when the calendar names nothing in the horizon.
///
/// The second showing of a repeated hour counts here: that refusal is for a
/// run that has not happened, and this one has.
fn served_at(calendar: &Calendar, last: Epoch, zone: &TimeZone) -> (Epoch, Option<DateTime>) {
    let from = last.get().div_euclid(60);
    minutes_on_named_days(calendar, zone, from, Direction::Backward)
        .find_map(|(minute, at)| {
            reading_served(calendar, minute, &at, zone)
                .map(|reading| (Epoch::new(minute * 60), Some(reading)))
        })
        .unwrap_or((last, None))
}

/// The longest stretch of the wall clock a zone has jumped over at once:
/// Samoa skipped the whole of 2011-12-30. It bounds how many skipped minutes
/// one minute after a jump asks about.
const LONGEST_JUMP_MINUTES: i64 = 24 * 60;

/// The reading of the wall clock a run at this minute serves: the minute's
/// own when the calendar names it, else the latest the clocks jumped over to
/// reach it that the calendar names, else none.
///
/// **A time a spring-forward skips runs at the first minute after the jump**,
/// as cron and systemd's timers run it: `--at 02:30` on the night the clocks
/// go from 02:00 to 03:00 runs at 03:00. A minute is the one after a jump
/// when the minute before it reads more than a minute earlier.
///
/// The reading is what an interval beside the calendar counts from
/// ([`on_the_wall_clock`]).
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

/// The instant the wall clock first reads `local` or a later time: `local`
/// itself when it exists (the first showing, where it shows twice), else the
/// first minute after the jump that skipped it.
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

/// Whether this instant is the **second** showing of a wall-clock time the
/// last run already used.
///
/// The hour a fall-back repeats happens twice, an hour apart, and the floor
/// (fifteen minutes) does not separate the two: without this, `--at 01:30`
/// would run twice that night. The later showing is refused only when the
/// earlier one is at or before the last run, so a machine switched off
/// through the first showing still runs.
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

/// Whether a run is owed right now.
///
/// Missed runs are **counted and folded into one**, never replayed: a burst
/// to catch up is what the pacing exists to avoid, and every one of them
/// would report the same present state.
pub fn due(schedule: &Schedule, last_run: Option<Epoch>, now: Epoch, zone: &TimeZone) -> Due {
    due_from(schedule, last_run, None, now, zone)
}

/// [`due`], asked by something that keeps nothing between two looks and has
/// been looking since `asked_since`: a system timer running `snob watch once
/// --when-due`.
///
/// **Only a calendar that has never run is answered differently.** [`due`]
/// counts its first run as owed only within the minute the calendar names,
/// which a timer looking at :07, :22, :37 and :52 never meets. Here every
/// minute it names from the minute of `asked_since` to now is owed, and none
/// before: a schedule written at 09:05 for 09:00 means tomorrow.
pub fn due_asked_since(
    schedule: &Schedule,
    last_run: Option<Epoch>,
    asked_since: Epoch,
    now: Epoch,
    zone: &TimeZone,
) -> Due {
    due_from(schedule, last_run, Some(asked_since), now, zone)
}

/// The moment a run that is due at `now` was due for: what a run records as
/// its `due_at`, so one that started late can be told from one on time.
///
/// On a calendar, the most recent moment it names that is owed, and never
/// before the floor, since no run could have started earlier; on an interval,
/// one interval after the last run. `None` when nothing is due at `now`, and
/// for an interval nothing has started.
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

/// The body of [`due`] and [`due_asked_since`].
fn due_from(
    schedule: &Schedule,
    last_run: Option<Epoch>,
    asked_since: Option<Epoch>,
    now: Epoch,
    zone: &TimeZone,
) -> Due {
    // A last run in the future is a clock that went backwards: the present
    // is trusted over it, as the budget does.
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

/// The largest number of skipped runs worth counting exactly: the answer is
/// only used to say "several", and each count is a search of its own.
const MAX_MISSED_COUNTED: u32 = 1_000;

/// How many scheduled runs went by unrun, not counting the one due now.
///
/// Counted against whatever decides the schedule: with
/// `--every 1h --on mon --at 09:00` a week of downtime is one missed run,
/// where dividing by the interval would say 167.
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

    // Every moment up to and including `now` is walked, each from the one
    // found, and **the last one is the run happening now**, so one comes off
    // the end. `next > at` keeps the walk's end a property of the loop.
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

/// `due_at` pushed later by `roll`, a number in `[0, 1)` the caller supplies,
/// of `jitter`. **Forward only**: earlier could put a run before the
/// `--every` floor. The bound on `jitter` is [`wake_at`]'s.
pub(super) fn jittered(due_at: Epoch, jitter: Duration, roll: f64) -> Epoch {
    let spread = jitter.as_secs() as f64 * roll.clamp(0.0, 1.0);
    due_at + Duration::from_secs(spread as u64)
}

/// The first instant of the local day after `at`; `None` when the zone skips
/// its own midnight.
pub(super) fn next_local_midnight(at: Epoch, zone: &TimeZone) -> Option<Epoch> {
    let local = reading(zone, at.get())?;
    first_instant_of_next_local_day(&local, zone).map(|midnight| Epoch::new(midnight.as_second()))
}

/// The moment to wake at for a run due at `due_at`: what the loop calls.
///
/// [`jittered`], with the jitter capped to the room this moment really has
/// in the zone ([`Schedule::room_at`]).
///
/// **Not closed by it**: `MIN_GAP_SECS` is real seconds and the grid is
/// local, so on the day a zone springs forward `--at 01:50,03:00` has 600
/// real seconds between its moments, and the floor after 01:50 drops 03:00.
pub fn wake_at(schedule: &Schedule, due_at: Epoch, roll: f64, zone: &TimeZone) -> Epoch {
    jittered(
        due_at,
        schedule.jitter().min(schedule.room_at(due_at, zone)),
        roll,
    )
}

#[cfg(test)]
mod tests;
