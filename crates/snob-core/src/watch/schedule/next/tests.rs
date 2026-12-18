//! The tests of `next`.

use std::ops::Deref;
use std::sync::LazyLock;

use jiff::civil::date;

use super::super::tests::{MONDAY_0000, at, hours, secs, utc};
use super::super::{MAX_INTERVAL_SECS, MIN_GAP_SECS, Weekday};
use super::*;

/// A zone with one transition, at `at`: `before` seconds east of UTC until
/// then, `after` from then on.
///
/// Written as the TZif file a zone is read from rather than depended on.
/// The IANA database has transitions, but a city's move with the next
/// release; the two rules under test are "an hour that repeats is not two
/// runs" and "one that never happened is not a run at all", and both need
/// a transition rather than a real city. A version 1 file, which says
/// nothing past its last transition: the offset after it holds for ever.
fn one_transition(name: &str, at: i64, before: i32, after: i32) -> TimeZone {
    let mut tzif = b"TZif\0".to_vec();
    tzif.extend([0; 15]);
    // isutcnt, isstdcnt, leapcnt, timecnt, typecnt, charcnt.
    for count in [0u32, 0, 0, 1, 2, 4] {
        tzif.extend(count.to_be_bytes());
    }
    tzif.extend(i32::try_from(at).unwrap().to_be_bytes());
    tzif.push(1);
    for offset in [before, after] {
        tzif.extend(offset.to_be_bytes());
        // Not daylight time, and the one designation.
        tzif.extend([0, 0]);
    }
    tzif.extend(b"FIX\0");
    TimeZone::tzif(name, &tzif).expect("a well-formed TZif file")
}

/// A zone whose clocks go back an hour, so one hour of the wall clock
/// happens twice.
///
/// A fixed offset cannot stand in for it — it has no transitions at all,
/// so a test written against one cannot see the double run.
///
/// Four hours behind UTC until [`FALL_BACK_AT`], five hours behind from then
/// on: local 02:00 becomes local 01:00, and 01:00 through 01:59 come round
/// twice.
#[derive(Clone, Copy, Debug)]
struct FallsBack;

/// Monday 06:00 UTC, which is 02:00 before the change and 01:00 after it.
const FALL_BACK_AT: i64 = MONDAY_0000 + 6 * 3_600;

const BEFORE: i32 = -4 * 3_600;

const AFTER: i32 = -5 * 3_600;

impl Deref for FallsBack {
    type Target = TimeZone;

    fn deref(&self) -> &TimeZone {
        static ZONE: LazyLock<TimeZone> =
            LazyLock::new(|| one_transition("FallsBack", FALL_BACK_AT, BEFORE, AFTER));
        &ZONE
    }
}

/// A zone whose clocks go forward an hour, so one hour of the wall clock
/// never happens.
///
/// The sibling of [`FallsBack`], and it exists for the other direction: a
/// day this zone springs forward through is 82800 seconds long, and every
/// bound on the jitter is written in seconds-of-day. A fixed offset cannot
/// stand in for it, for the same reason it could not stand in there.
///
/// Five hours behind UTC until [`SPRING_FORWARD_AT`], four hours behind from
/// then on: local 02:00 becomes local 03:00, and 02:00 through 02:59 never
/// come round at all.
#[derive(Clone, Copy, Debug)]
struct SpringsForward;

/// Monday 07:00 UTC, which is 02:00 before the change and 03:00 after it.
const SPRING_FORWARD_AT: i64 = MONDAY_0000 + 7 * 3_600;

const WINTER: i32 = -5 * 3_600;

const SUMMER: i32 = -4 * 3_600;

impl Deref for SpringsForward {
    type Target = TimeZone;

    fn deref(&self) -> &TimeZone {
        static ZONE: LazyLock<TimeZone> =
            LazyLock::new(|| one_transition("SpringsForward", SPRING_FORWARD_AT, WINTER, SUMMER));
        &ZONE
    }
}

/// A zone a fixed number of hours east of UTC.
fn east(hours: i8) -> TimeZone {
    TimeZone::fixed(Offset::constant(hours))
}

/// A weekly floor on a calendar holds the same local time across a
/// spring-forward: the run served on a Sunday at 09:00 is next due on the
/// Monday at 09:00 local, not at 10:00, past the moment, and a week late.
#[test]
fn an_interval_beside_a_calendar_keeps_its_hour_across_a_spring_forward() {
    let schedule = Schedule::calendar(&[], &[(9, 0)])
        .unwrap()
        .and_every(Duration::from_secs(24 * 3_600))
        .unwrap();
    // Sunday 09:00 local, five hours behind UTC; the clocks go forward
    // that night, so Monday 09:00 local is four hours behind.
    let sunday_nine = at(-hours(10));
    let monday_nine = at(hours(13));
    let last = sunday_nine + secs(30);
    assert_eq!(
        next_after(&schedule, Some(last), last + secs(60), &SpringsForward),
        Some(monday_nine),
        "the floor is Monday 09:00 on the wall clock, which the grid names"
    );
    assert!(
        matches!(
            due(
                &schedule,
                Some(last),
                monday_nine + secs(120),
                &SpringsForward
            ),
            Due::Now { missed: 0 }
        ),
        "and a timer looking at 09:02 runs it then"
    );
}

#[test]
fn an_interval_is_measured_from_the_previous_run() {
    let schedule = Schedule::every(Duration::from_secs(hours(6) as u64)).unwrap();
    // Started at 09:13, so the next one is 15:13 rather than 12:00.
    let last = at(hours(9) + 13 * 60);
    assert_eq!(
        next_after(&schedule, Some(last), last + secs(60), &TimeZone::UTC),
        Some(last + secs(hours(6)))
    );
}

/// There is no past to wait from, so the first run is now.
#[test]
fn an_interval_with_nothing_behind_it_is_due_at_once() {
    let schedule = Schedule::every(Duration::from_secs(hours(6) as u64)).unwrap();
    assert_eq!(
        due(&schedule, None, at(0), &TimeZone::UTC),
        Due::Now { missed: 0 }
    );
}

/// The floor holds against the **moments**, not against the rows, and what
/// it names is one the calendar allows.
///
/// `validated()` refuses a schedule whose grid is tighter than the floor,
/// but jitter moves each run off that grid, and `watch_runs.started_at` is
/// stamped after both lists are walked, so it trails the moment by the
/// whole length of the walk. `next_after` folds the floor into the start of
/// its search, so the answer is always a grid moment.
///
/// The floor counts from the moment served. **That is a deliberate
/// softening**: two runs can be closer together in wall clock than
/// `MIN_GAP_SECS` by however long the walk took, which the second half of
/// this test pins at its extreme. They still cannot overlap, and what the
/// floor is about — that a second run cannot see a state the first did not —
/// is a statement about the moments.
#[test]
fn a_run_is_never_due_inside_the_floor_nor_off_the_calendar() {
    let schedule = Schedule::cron("*/15 * * * *").unwrap();
    let start = at(0);
    let grid = 15 * 60;

    // A run that served `start` and wrote its row seven seconds later.
    // Whatever the current moment is before the next one comes round, `due`
    // names that next moment: on the quarter hour, and a full grid step from
    // the one that was served.
    let last = start + secs(7);
    for ahead in 0..(grid - 7) {
        match due(&schedule, Some(last), last + secs(ahead), &TimeZone::UTC) {
            Due::At(next) => {
                assert_eq!(
                    next - start,
                    grid,
                    "the moment served was {start}; the next one is a grid step away"
                );
                assert_eq!(
                    (next - start) % grid,
                    0,
                    "{next} is not a moment \"*/15\" names"
                );
            }
            other => panic!("declared due {ahead}s after the last run: {other:?}"),
        }
    }

    // And the moment itself is taken when it arrives, rather than pushed
    // past by the seven seconds the row trails.
    assert!(matches!(
        due(&schedule, Some(last), start + secs(grid), &TimeZone::UTC),
        Due::Now { .. }
    ));

    // The extreme of the softening, stated rather than left to be found: a
    // walk that took almost the whole gap leaves the next run one second
    // after the previous row. That is what a schedule asking for a run every
    // fifteen minutes, on an account that takes fifteen minutes to walk,
    // amounts to — and what bounds the requests there is the pacer's budget,
    // not this.
    let slow = start + secs(grid - 1);
    assert!(matches!(
        due(&schedule, Some(slow), start + secs(grid), &TimeZone::UTC),
        Due::Now { .. }
    ));
}

/// A tight grid keeps its cadence however long the walk takes.
///
/// `watch_runs.started_at` is stamped by `tick` *after* both lists have been
/// walked, so the row trails the moment by the whole length of the walk.
/// With the floor measured from the row, the next grid moment would be
/// dropped: `*/15` would run every thirty minutes for any walk at all,
/// `0,20,40` for a walk over five minutes.
///
/// Driven as the loop drives it: serve a moment, walk for `W`, record, ask
/// again. What is asserted is the moments, which is what the schedule names.
#[test]
fn a_tight_grid_keeps_its_cadence_however_long_the_walk_takes() {
    for (expression, grid) in [("*/15 * * * *", 15 * 60), ("0,20,40 * * * *", 20 * 60)] {
        let schedule = Schedule::cron(expression).unwrap();

        // A walk that takes most of the gap, which is the worst case that
        // still leaves the schedule meaningful.
        for walk in [1, 60, grid / 2] {
            let start = at(hours(9));
            let mut served = start;

            for step in 1..=4 {
                // The row is written when the walk finishes.
                let row = served + secs(walk);
                let expected = start + secs(step * grid);

                match due(&schedule, Some(row), expected, &TimeZone::UTC) {
                    Due::Now { .. } => {}
                    other => {
                        panic!("{expression} with a {walk}s walk skipped {expected}: {other:?}")
                    }
                }
                served = expected;
            }
        }
    }
}

/// Jitter cannot swallow the next moment on a day that is an hour short.
///
/// `room_for_jitter` measures the day in seconds-of-day: `A_DAY` is 86400,
/// so `--at 01:00` gets its whole gap whatever the calendar does that night.
/// On a spring-forward day the real gap between one moment and the next is
/// 82800, and a roll near the top woke the run *past* the following day's
/// own moment — which `moment_served` then snapped back onto, so the two
/// days ran once between them and nothing counted a missed run.
#[test]
fn jitter_cannot_reach_past_the_next_moment_on_a_short_day() {
    // The fixture has to be the thing it claims: an hour that never happens.
    let skipped = date(2026, 8, 17).at(2, 30, 0, 0);
    assert!(
        matches!(
            SpringsForward.to_ambiguous_timestamp(skipped).offset(),
            AmbiguousOffset::Gap { .. }
        ),
        "the zone has to actually skip that hour"
    );

    let schedule = Schedule::calendar(&[], &[(1, 0)])
        .unwrap()
        .with_jitter(Duration::from_secs(24 * 3_600));

    // Monday 01:00 local, and Tuesday 01:00 local, which is 23 hours later.
    let due_at = at(hours(6));
    let next = at(hours(29));
    assert_eq!(
        next - due_at,
        hours(23),
        "the fixture depends on the day being short"
    );

    let woken = wake_at(&schedule, due_at, 0.999, &SpringsForward);
    assert!(
        woken + secs(MIN_GAP_SECS) <= next,
        "woke at {woken}, which leaves no room before the next moment at {next}"
    );
}

/// And it cannot spill onto a forbidden day when the day is an hour short.
///
/// `room_before_midnight` is `86400 - latest`, so `--on mon --at 01:00`
/// keeps 82800 seconds of room. On the short day there are only 79200
/// between 01:00 and midnight, and a roll of 0.96 landed the run on the
/// Tuesday — the failure `with_jitter`'s own doc says the bound exists to
/// stop, arriving through the hour the arithmetic does not know about.
#[test]
fn jitter_cannot_spill_onto_the_next_day_when_the_day_is_short() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(1, 0)])
        .unwrap()
        .with_jitter(Duration::from_secs(23 * 3_600));

    let due_at = at(hours(6));
    let midnight = at(hours(28));
    assert_eq!(
        midnight - due_at,
        hours(22),
        "01:00 to midnight is 22 real hours on this day, not 23"
    );

    let woken = wake_at(&schedule, due_at, 0.96, &SpringsForward);
    let landed = reading(&SpringsForward, woken.get()).unwrap();
    assert_eq!(
        landed.weekday(),
        jiff::civil::Weekday::Monday,
        "due Monday at one, woke {landed} — a day this schedule does not name"
    );
}

/// Every moment a tight grid names is actually run, worst-case roll and all.
///
/// The default for a calendar is a flat fifteen minutes, which is exactly
/// `MIN_GAP_SECS`, and `Schedule::room_for_jitter` says why the floor comes
/// off the gap: without it, `*/15` would run every half hour.
#[test]
fn a_tight_grid_hits_every_moment_it_names_under_the_worst_roll() {
    for (expression, grid) in [("*/15 * * * *", 15 * 60), ("0,20,40 * * * *", 20 * 60)] {
        let schedule = Schedule::cron(expression).unwrap();
        let start = at(hours(9));

        // The worst case: pushed by the whole jitter, every time. Through
        // `wake_at`, which is what the loop calls — `jittered` alone is
        // half the bound, and this test is here to walk the real path.
        let mut last = wake_at(&schedule, start, 0.999_999, &TimeZone::UTC);
        for step in 1..=4 {
            let expected = start + secs(step * grid);
            match due(&schedule, Some(last), expected, &TimeZone::UTC) {
                Due::Now { .. } => {}
                other => panic!(
                    "{expression} should be due at its own moment {expected} \
                         after a run at {last}: {other:?}"
                ),
            }
            last = wake_at(&schedule, expected, 0.999_999, &TimeZone::UTC);
        }
    }
}

/// The hour a fall-back repeats does not turn one daily run into two.
///
/// `--at 01:30` in a zone that puts its clocks back names two instants an
/// hour apart on that date, and both satisfy the calendar. `MIN_GAP_SECS` is
/// fifteen minutes and they are sixty apart, so the floor does not separate
/// them; `already_run_at_this_wall_clock` does.
#[test]
fn the_repeated_hour_of_a_fall_back_does_not_run_twice() {
    let schedule = Schedule::cron("30 1 * * *").unwrap();

    // The same wall-clock 01:30, an hour apart in real time.
    let first = at(hours(5) + 1_800);
    let second = at(hours(6) + 1_800);
    assert_eq!(second - first, 3_600, "an hour apart, and the floor is 15m");

    // The fixture has to be the thing it claims: two instants for one
    // reading, or the test proves nothing about the guard.
    let reading = reading(&FallsBack, first.get()).unwrap();
    assert!(
        matches!(
            FallsBack.to_ambiguous_timestamp(reading).offset(),
            AmbiguousOffset::Fold { .. }
        ),
        "the zone must actually repeat that hour"
    );

    // Having run at the first showing, the second is not another run: the
    // next one is tomorrow.
    assert_eq!(
        due(&schedule, Some(first), second, &FallsBack),
        Due::At(at(hours(30) + 1_800)),
        "one run a day means one run a day, including the day with 25 hours"
    );

    // And the other half: a machine that was off through the first showing
    // still runs at the second. The rule is "not twice", not "not at all".
    assert!(
        matches!(
            due(
                &schedule,
                Some(first - secs(24 * 3_600)),
                second,
                &FallsBack
            ),
            Due::Now { .. }
        ),
        "a run that has not happened is still owed"
    );
}

/// The count is against what actually decides the schedule, not against the
/// interval alone. A week down on `--every 1h --on mon --at 09:00` is one
/// missed Monday; dividing the elapsed time by the hour said 167, and that
/// number is printed at the user.
#[test]
fn a_calendar_counts_the_runs_it_allows_and_not_the_hours() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(9, 0)])
        .unwrap()
        .and_every(Duration::from_secs(hours(1) as u64))
        .unwrap();

    // Last ran one Monday at nine; it is now the Monday a fortnight later.
    let last = at(hours(9));
    match due(
        &schedule,
        Some(last),
        last + secs(14 * hours(24)),
        &TimeZone::UTC,
    ) {
        Due::Now { missed } => assert_eq!(missed, 1, "one Monday went by unrun"),
        other => panic!("should be due: {other:?}"),
    }
}

/// A calendar moment that went by is due now, whatever second it is.
///
/// The search works in whole minutes and `clock::now()` gives an arbitrary
/// second, so a forward search alone would answer the *ceiling* minute of
/// `now`. An aligned timestamp would hide that, so this one is not aligned.
#[test]
fn a_calendar_moment_that_went_by_is_due_at_any_second_of_the_clock() {
    let schedule = Schedule::cron("0 9 * * *").unwrap();
    // Ran yesterday at nine.
    let last = at(hours(9) - hours(24));

    // Powered on at 09:05:37: nine o'clock has gone by unrun.
    let now = at(hours(9) + 5 * 60 + 37);
    assert!(
        matches!(
            due(&schedule, Some(last), now, &TimeZone::UTC),
            Due::Now { .. }
        ),
        "a run owed since 09:00 is still owed at 09:05:37"
    );

    // And 08:55:37 is before it, so it is not owed yet — the backward look
    // must not reach past the floor and find yesterday's moment again.
    let before = at(hours(8) + 55 * 60 + 37);
    assert_eq!(
        due(&schedule, Some(last), before, &TimeZone::UTC),
        Due::At(at(hours(9))),
        "the moment has not come yet"
    );
}

/// A first run does not depend on which second of the minute it started in.
///
/// With nothing ever run the window is the minute `now` is in, so the same
/// `snob watch --on mon --at 09:00` runs whether it started at 09:00:00 or
/// at 09:00:20, rather than waiting a week in the second case.
#[test]
fn a_first_run_does_not_depend_on_the_second_it_started_in() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(9, 0)]).unwrap();

    for second in [0, 20, 59] {
        assert!(
            matches!(
                due(&schedule, None, at(hours(9) + second), &TimeZone::UTC),
                Due::Now { .. }
            ),
            "started {second}s into the minute it names, and it is that minute"
        );
    }

    // And the minute after it is not that minute.
    assert_eq!(
        due(&schedule, None, at(hours(9) + 60), &TimeZone::UTC),
        Due::At(at(hours(9) + 7 * 24 * 3_600)),
        "09:01 on a Monday is not 09:00 on a Monday"
    );
}

/// A timer that first asked before a calendar's moment, and looks again
/// after it, runs at that look.
///
/// The case of a scheduled task created at a phase of its own: it asks at
/// 08:50 and at 09:07, never at 09:00, and a first run of `--at 09:00`
/// would otherwise never be in the minute a look falls in.
#[test]
fn a_timer_that_first_asked_before_the_moment_runs_at_its_next_look() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(9, 0)]).unwrap();
    let asked = at(hours(8) + 50 * 60);

    assert_eq!(
        due_asked_since(
            &schedule,
            None,
            asked,
            at(hours(9) + 7 * 60),
            &TimeZone::UTC
        ),
        Due::Now { missed: 0 },
        "09:00 went by between the first look and this one"
    );
    // And `due` alone, which is what the loop asks, still says next week.
    assert_eq!(
        due(&schedule, None, at(hours(9) + 7 * 60), &TimeZone::UTC),
        Due::At(at(hours(9) + 7 * 24 * 3_600)),
    );
}

/// The moment a due run was due for: the calendar's moment it is late
/// for, or the interval's floor; none for a run not due.
#[test]
fn a_due_run_knows_the_moment_it_was_due_for() {
    let calendar = Schedule::calendar(&[Weekday::Mon], &[(9, 0)]).unwrap();
    let asked = at(hours(8) + 50 * 60);
    assert_eq!(
        due_moment(&calendar, None, Some(asked), at(hours(11)), &TimeZone::UTC),
        Some(at(hours(9))),
        "two hours late for 09:00"
    );
    assert_eq!(
        due_moment(
            &calendar,
            None,
            Some(asked),
            at(hours(8) + 55 * 60),
            &TimeZone::UTC
        ),
        None,
        "not due yet"
    );

    let every = Schedule::every(Duration::from_secs(hours(6) as u64)).unwrap();
    let last = at(hours(1));
    assert_eq!(
        due_moment(&every, Some(last), None, at(hours(8)), &TimeZone::UTC),
        Some(at(hours(7))),
        "the floor, an interval after the last run"
    );
    assert_eq!(
        due_moment(&every, None, None, at(hours(8)), &TimeZone::UTC),
        None
    );
}

/// A timer that looks twice before the moment waits for it.
#[test]
fn a_timer_asking_before_the_moment_waits_for_it() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(9, 0)]).unwrap();
    let asked = at(hours(8) + 50 * 60);

    assert_eq!(
        due_asked_since(
            &schedule,
            None,
            asked,
            at(hours(8) + 52 * 60),
            &TimeZone::UTC
        ),
        Due::At(at(hours(9))),
    );
}

/// A moment that went by before the timer first asked is not owed: a
/// schedule written at 09:05 for 09:00 means the next 09:00, as it does
/// for the loop.
#[test]
fn a_moment_before_the_first_ask_is_not_owed() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(9, 0)]).unwrap();
    let asked = at(hours(9) + 5 * 60);

    assert_eq!(
        due_asked_since(
            &schedule,
            None,
            asked,
            at(hours(9) + 7 * 60),
            &TimeZone::UTC
        ),
        Due::At(at(hours(9) + 7 * 24 * 3_600)),
    );
}

/// With a run behind it, the first ask changes nothing: the window starts
/// at the moment the last run served.
#[test]
fn a_run_behind_the_timer_makes_the_first_ask_irrelevant() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(9, 0)]).unwrap();
    let last = at(hours(9) + 30);
    let now = at(hours(9) + 7 * 60);

    assert_eq!(
        due_asked_since(&schedule, Some(last), at(hours(8)), now, &TimeZone::UTC),
        due(&schedule, Some(last), now, &TimeZone::UTC),
    );
}

/// A moment that went by between the last run and the floor is owed, not
/// dropped.
///
/// The forward search starts at the floor, so only the look back can find
/// a moment in that gap. It is bounded by the last run rather than by the
/// floor, and still guarded by `floor <= now`, so what it produces is a run
/// at `now`, past the floor: served late rather than lost.
#[test]
fn a_moment_between_the_last_run_and_the_floor_is_served_late() {
    // One moment a day, so nothing later can stand in for it.
    let schedule = Schedule::cron("15 9 * * *").unwrap();

    // Ran at 09:00:07 — seven seconds past a moment of its own — which puts
    // the floor at 09:15:07, seven seconds past the next one.
    let last = at(hours(9) + 7);
    let now = at(hours(9) + 20 * 60);

    match due(&schedule, Some(last), now, &TimeZone::UTC) {
        Due::Now { .. } => {}
        other => panic!("09:15 went by unrun and is owed: {other:?}"),
    }
}

/// The same, for the shape a laptop is actually in: suspended across the
/// moment, woken minutes later, with `--on` and `--at` rather than cron.
#[test]
fn a_moment_slept_through_is_taken_on_waking() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(9, 0)]).unwrap();
    let last = at(hours(9) - 7 * hours(24));

    match due(
        &schedule,
        Some(last),
        at(hours(9) + 41 * 60 + 3),
        &TimeZone::UTC,
    ) {
        Due::Now { missed } => assert_eq!(
            missed, 0,
            "the one due now is not itself a missed run: {missed}"
        ),
        other => panic!("a Monday nine o'clock slept through is owed: {other:?}"),
    }
}

/// A calendar with no interval on it counts, rather than answering "1000".
///
/// A moment that answered with itself would stop the cursor and run the
/// count to `MAX_MISSED_COUNTED`. The number is printed at the user, so a
/// wrong one is a sentence that is simply false.
#[test]
fn a_calendar_with_no_interval_counts_the_runs_it_missed() {
    let schedule = Schedule::cron("0 * * * *").unwrap();
    let last = at(hours(10));

    match due(&schedule, Some(last), at(hours(13)), &TimeZone::UTC) {
        Due::Now { missed } => assert_eq!(missed, 2, "eleven and twelve o'clock went by"),
        other => panic!("should be due: {other:?}"),
    }
}

/// The rule that keeps an outage from becoming a burst.
#[test]
fn a_process_that_was_down_for_days_runs_once_and_says_how_many_it_missed() {
    let schedule = Schedule::every(Duration::from_secs(hours(6) as u64)).unwrap();
    let last = at(0);
    // Three days later: twelve intervals have gone by.
    match due(
        &schedule,
        Some(last),
        last + secs(hours(72)),
        &TimeZone::UTC,
    ) {
        Due::Now { missed } => assert_eq!(missed, 11, "eleven skipped, and this one now"),
        other => panic!("should be due: {other:?}"),
    }
}

#[test]
fn a_calendar_fires_on_the_named_day_at_the_named_time() {
    let schedule = Schedule::calendar(&[Weekday::Mon, Weekday::Thu], &[(9, 0)]).unwrap();
    // Sunday evening: the next one is Monday at nine.
    let sunday = at(-hours(4));
    assert_eq!(
        next_after(&schedule, None, sunday, &TimeZone::UTC),
        Some(at(hours(9)))
    );
}

/// Thursday is three days after Monday, and the search has to walk there
/// rather than stopping at the first day it does not match.
#[test]
fn a_calendar_skips_the_days_it_was_not_given() {
    let schedule = Schedule::calendar(&[Weekday::Thu], &[(9, 0)]).unwrap();
    assert_eq!(
        next_after(&schedule, None, at(hours(10)), &TimeZone::UTC),
        Some(at(3 * hours(24) + hours(9)))
    );
}

/// The conjunction. "Every two weeks on a Monday" is the interval cron
/// cannot express, and it is the one people ask for.
#[test]
fn an_interval_and_a_calendar_both_have_to_be_satisfied() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(9, 0)])
        .unwrap()
        .and_every(Duration::from_secs(14 * 24 * 3_600))
        .unwrap();

    let last = at(hours(9));
    let next = next_after(&schedule, Some(last), last + secs(60), &TimeZone::UTC).unwrap();

    assert_eq!(
        next,
        last + secs(14 * hours(24)),
        "the Monday a fortnight later, not the one a week later"
    );
}

/// The test that holds "one evaluator, two syntaxes" together. If these
/// ever disagree, the same schedule means two things.
///
/// Compared by the moments they fire at rather than by their fields. The
/// two representations are not identical and should not be: a calendar
/// built from `--at` carries the exact times, because `09:00,21:30`
/// means two moments while cron's `0,30 9,21` means four. What has to match
/// is the answer, and that is what this asks for.
#[test]
fn the_dsl_and_cron_agree_about_monday_at_nine() {
    let dsl = Schedule::calendar(&[Weekday::Mon], &[(9, 0)]).unwrap();
    let cron = Schedule::cron("0 9 * * 1").unwrap();

    let mut at = at(-hours(30));
    for _ in 0..5 {
        let from_dsl = next_after(&dsl, None, at, &TimeZone::UTC);
        assert_eq!(from_dsl, next_after(&cron, None, at, &TimeZone::UTC));
        at = from_dsl.expect("Monday comes round") + secs(60);
    }
}

/// `--at 09:00,21:30` is two moments a day, not the four that crossing the
/// hour and minute fields gives, which would double what anybody who named
/// two times was spending.
#[test]
fn two_times_of_day_are_two_moments_and_not_their_product() {
    let schedule = Schedule::calendar(&[], &[(9, 0), (21, 30)]).unwrap();

    let mut fired = Vec::new();
    let mut at = at(0);
    for _ in 0..4 {
        let next = next_after(&schedule, None, at, &TimeZone::UTC).unwrap();
        let local = utc(next);
        fired.push(format!("{:02}:{:02}", local.hour(), local.minute()));
        at = next + secs(60);
    }

    assert_eq!(fired, vec!["09:00", "21:30", "09:00", "21:30"]);
}

/// And cron keeps cron's reading, which is the product. `0,30 9,21 * * *`
/// really is four times a day, and somebody writing that expression means
/// exactly that.
#[test]
fn a_cron_expression_still_crosses_its_hour_and_minute_fields() {
    let schedule = Schedule::cron("0,30 9,21 * * *").unwrap();

    let mut fired = Vec::new();
    let mut at = at(0);
    for _ in 0..4 {
        let next = next_after(&schedule, None, at, &TimeZone::UTC).unwrap();
        let local = utc(next);
        fired.push(format!("{:02}:{:02}", local.hour(), local.minute()));
        at = next + secs(60);
    }

    assert_eq!(fired, vec!["09:00", "09:30", "21:00", "21:30"]);
}

/// "It never fires" is an answer, and it must not be an instant.
///
/// `Due`'s own doc says what a sentinel instant would cost. Two things are
/// pinned: that the impossible calendar answers its own variant, and that
/// nothing this module accepts ever hands the loop an instant anywhere near
/// the end of time.
#[test]
fn a_schedule_that_names_nothing_is_never_due_rather_than_due_at_the_end_of_time() {
    // A century out, which is past anything expressible here:
    // `MAX_INTERVAL_SECS` is a year and the search horizon is four years.
    let a_century = at(0) + secs(100 * 366 * 24 * 3_600);
    for schedule in [
        Schedule::every(Duration::from_secs(hours(6) as u64)).unwrap(),
        Schedule::every(Duration::from_secs(MAX_INTERVAL_SECS as u64)).unwrap(),
        Schedule::cron("*/15 * * * *").unwrap(),
        // A leap day: rare enough to look impossible, and it is not.
        Schedule::cron("0 9 29 2 *").unwrap(),
        Schedule::days(&[Weekday::Mon], Duration::from_secs(14 * 24 * 3_600)).unwrap(),
    ] {
        match due(&schedule, Some(at(0)), at(hours(1)), &TimeZone::UTC) {
            Due::At(next) => assert!(
                next < a_century,
                "{schedule:?} handed the loop {next} to sleep until"
            ),
            Due::Now { .. } => {}
            Due::Never => panic!("{schedule:?} names moments and one of them is next"),
        }
    }
}

/// An expression that matches nothing must answer rather than search
/// forever. There is no 31st of February.
#[test]
fn an_impossible_calendar_answers_none_instead_of_spinning() {
    let schedule = Schedule::cron("0 0 31 2 *").unwrap();
    assert_eq!(next_after(&schedule, None, at(0), &TimeZone::UTC), None);
    assert_eq!(
        due(&schedule, None, at(0), &TimeZone::UTC),
        Due::Never,
        "there is no 31st of February, and that is not a moment to sleep until"
    );
}

/// A last run no calendar can read, as a damaged row could hold, is
/// answered: the minute arithmetic used to overflow on it, and at the
/// edge of jiff's range the wall clock's next day does not exist.
#[test]
fn a_last_run_past_the_end_of_time_is_answered_and_not_a_panic() {
    let schedule = Schedule::calendar(&[], &[(9, 0)]).unwrap();
    for last in [i64::MAX, i64::MAX - 59, i64::MIN] {
        let _ = next_after(&schedule, Some(Epoch::new(last)), at(0), &TimeZone::UTC);
        let _ = next_after(&schedule, None, Epoch::new(last), &TimeZone::UTC);
    }

    let latest = Timestamp::MAX.as_second();
    let earliest = Timestamp::MIN.as_second();
    for (edge, zone) in [(latest, east(25)), (earliest, east(-25))] {
        let edge = Epoch::new(edge);
        let _ = next_after(&schedule, Some(edge), edge, &zone);
        let _ = next_after(&schedule, None, edge, &zone);
        let _ = due_moment(&schedule, Some(edge), None, edge, &zone);
        let _ = wake_at(&schedule, edge, 0.5, &zone);
    }
}

/// The search matches against local wall-clock time, which is what decides
/// what happens at a daylight-saving transition.
///
/// A fixed offset has no transitions, so this pins the matching alone: a
/// moment is chosen by what the wall clock reads, not by UTC.
///
/// What happens at a transition is a separate question and is asked
/// separately, by `the_repeated_hour_of_a_fall_back_does_not_run_twice`
/// against a zone written for it: `reading` goes from an instant to a
/// local time, a direction that is never ambiguous, and the two showings of
/// a repeated hour are sixty minutes apart while the floor is fifteen.
#[test]
fn the_calendar_matches_against_local_wall_clock_time() {
    let schedule = Schedule::calendar(&[], &[(2, 30)]).unwrap();
    let zone = east(1);
    let next = next_after(&schedule, None, at(0), &zone).unwrap();

    let local = reading(&zone, next.get()).unwrap();
    assert_eq!((local.hour(), local.minute()), (2, 30));
}

/// The calendar is read in the zone it is given, which is what makes "nine
/// in the morning" mean the user's morning rather than UTC's.
#[test]
fn the_time_of_day_is_local() {
    let schedule = Schedule::calendar(&[], &[(9, 0)]).unwrap();
    let next = next_after(&schedule, None, at(0), &east(2)).unwrap();

    assert_eq!(
        next,
        at(hours(7)),
        "09:00 two hours east of UTC is 07:00 UTC"
    );
}

#[test]
fn jitter_only_ever_moves_a_run_later() {
    let due_at = at(hours(9));
    for roll in [0.0, 0.5, 0.99] {
        let woken = jittered(due_at, Duration::from_secs(900), roll);
        assert!(woken >= due_at, "jitter must not pull a run earlier");
        assert!(woken <= due_at + secs(900));
    }
}

/// A roll outside its range is clamped rather than trusted: the caller
/// supplies it, and an out-of-range one would push a run arbitrarily far.
#[test]
fn a_roll_outside_its_range_cannot_push_a_run_anywhere() {
    let due_at = at(0);
    assert_eq!(
        jittered(due_at, Duration::from_secs(900), 5.0),
        due_at + secs(900)
    );
    assert_eq!(jittered(due_at, Duration::from_secs(900), -1.0), due_at);
}

/// A stored future is a clock that went backwards, and the monitor has to
/// keep working rather than wait the skew out on top of the interval.
///
/// The reading `rate_budget` takes for the same situation: the present wins
/// over a stored future. With a day of skew the wait is one interval, not a
/// day and an interval.
#[test]
fn a_clock_that_went_backwards_costs_at_most_one_interval() {
    let every = Duration::from_secs(hours(6) as u64);
    let schedule = Schedule::every(every).unwrap();
    let now = at(0);

    // The last run is recorded a day in the future.
    let Due::At(next) = due(&schedule, Some(now + secs(hours(24))), now, &TimeZone::UTC) else {
        panic!("a run six hours out is not due yet");
    };
    assert_eq!(
        next,
        now + secs(hours(6)),
        "the skew is discarded rather than waited out"
    );
}

// ----- The day jump, against the two zones with a transition in them -----

/// The search without the day jump, so the jumping one can be swept
/// against it: a minute at a time, a conversion per minute, out to
/// `horizon` minutes, with the horizon as a parameter so that "never" stays
/// cheap to ask about. It keeps its own copy of every step, so it stays an
/// independent oracle.
fn reference_next_after(
    schedule: &Schedule,
    last_run: Option<Epoch>,
    now: Epoch,
    zone: &TimeZone,
    horizon: i64,
) -> Option<Epoch> {
    let interval = schedule
        .every
        .map(|every| i64::try_from(every.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let calendar = calendar_of(schedule);
    let served = last_run.map(|last| reference_moment_served(calendar, last, zone, horizon));
    let floor = match (served, last_run) {
        (Some(moment), Some(last)) => {
            (moment + Duration::from_secs(interval.max(MIN_GAP_SECS) as u64)).max(last)
        }
        _ => now,
    };
    let allowed = |minute: &i64| {
        let seconds = minute * 60;
        let Ok(at) = Timestamp::from_second(seconds).map(|at| zone.to_datetime(at)) else {
            return false;
        };
        reference_names(calendar, *minute, zone)
            && !already_run_at_this_wall_clock(zone, Epoch::new(seconds), &at, last_run)
    };
    let earliest = match served {
        Some(moment) => moment.get().div_euclid(60) + 1,
        None => now.get().div_euclid(60),
    };
    if floor <= now {
        let latest = now.get().div_euclid(60);
        if (earliest..=latest)
            .rev()
            .take(horizon as usize)
            .any(|minute| allowed(&minute))
        {
            return Some(now);
        }
    }
    let start = floor.max(now).get();
    let first = start.div_euclid(60) + i64::from(start.rem_euclid(60) != 0);
    (first..)
        .take(horizon as usize)
        .find(allowed)
        .map(|minute| Epoch::new(minute * 60))
}

fn reference_moment_served(
    calendar: &Calendar,
    last: Epoch,
    zone: &TimeZone,
    horizon: i64,
) -> Epoch {
    let from = last.get().div_euclid(60);
    (0..)
        .take(horizon as usize)
        .map(|back| from - back)
        .find(|minute| reference_names(calendar, *minute, zone))
        .map_or(last, |minute| Epoch::new(minute * 60))
}

/// Whether the calendar names this minute, or a reading of the wall clock
/// between it and the minute before, which the clocks jumped over: its own
/// copy, a minute of the wall clock at a time.
fn reference_names(calendar: &Calendar, minute: i64, zone: &TimeZone) -> bool {
    let reads = |minute: i64| {
        Timestamp::from_second(minute * 60)
            .ok()
            .map(|at| zone.to_datetime(at))
    };
    let (Some(before), Some(now)) = (reads(minute - 1), reads(minute)) else {
        return false;
    };
    let a_minute = SignedDuration::from_mins(1);
    let mut reading = before + a_minute;
    loop {
        if calendar.allows(&reading) {
            return true;
        }
        if reading >= now {
            return false;
        }
        reading += a_minute;
    }
}

/// A time the clocks skip runs at the minute after the jump, that night:
/// `--at 02:30` on the night 02:00 becomes 03:00 runs at 03:00, and the
/// night after at 02:30 again. In `SpringsForward` the jump is at 07:00
/// UTC on Monday, `at(7h)`, which reads 03:00.
#[test]
fn a_time_the_clocks_skip_runs_at_the_minute_after_the_jump() {
    let schedule = Schedule::calendar(&[], &[(2, 30)]).unwrap();
    // Sunday 02:30 local, five hours behind UTC.
    let sunday = at(-hours(24) + hours(7) + 1_800);
    let jump = at(hours(7));
    // Tuesday 02:30 local, four hours behind UTC.
    let tuesday = at(hours(24) + hours(6) + 1_800);

    let last = sunday + secs(30);
    assert_eq!(
        next_after(&schedule, Some(last), last + secs(60), &SpringsForward),
        Some(jump),
        "Monday's run is at 03:00, the minute the clocks jumped to"
    );
    assert_eq!(
        due(&schedule, Some(last), jump + secs(7 * 60), &SpringsForward),
        Due::Now { missed: 0 },
        "a timer looking at 03:07 runs it then"
    );
    assert_eq!(
        due_moment(
            &schedule,
            Some(last),
            None,
            jump + secs(7 * 60),
            &SpringsForward
        ),
        Some(jump),
        "and it was due at 03:00, so it is not late"
    );

    let ran = jump + secs(30);
    assert_eq!(
        next_after(&schedule, Some(ran), ran + secs(60), &SpringsForward),
        Some(tuesday),
        "served once on Monday, next at 02:30 on Tuesday"
    );
    assert_eq!(
        due(&schedule, Some(ran), jump + secs(40 * 60), &SpringsForward),
        Due::At(tuesday),
        "and not again on Monday"
    );
    assert_eq!(
        due(&schedule, Some(last), tuesday + secs(60), &SpringsForward),
        Due::Now { missed: 1 },
        "a machine off through Monday counts Monday's run as missed"
    );
}

/// An interval beside the calendar counts from the 02:30 a run at 03:00
/// served, not from 03:00: a day on is 02:30 on Tuesday, not 03:00, half
/// an hour past it and a day late.
#[test]
fn an_interval_counts_from_the_skipped_time_a_run_served() {
    let schedule = Schedule::calendar(&[], &[(2, 30)])
        .unwrap()
        .and_every(Duration::from_secs(24 * 3_600))
        .unwrap();
    let sunday = at(-hours(24) + hours(7) + 1_800);
    let jump = at(hours(7));
    let tuesday = at(hours(24) + hours(6) + 1_800);

    let last = sunday + secs(30);
    assert_eq!(
        next_after(&schedule, Some(last), last + secs(60), &SpringsForward),
        Some(jump),
        "a day on from Sunday 02:30 is the jump, which serves Monday's"
    );
    let ran = jump + secs(30);
    assert_eq!(
        next_after(&schedule, Some(ran), ran + secs(60), &SpringsForward),
        Some(tuesday),
    );
}

fn calendar_of(schedule: &Schedule) -> &Calendar {
    schedule.calendar.as_ref().expect("a calendar")
}

/// Twenty-four hours from the midnight of a twenty-three-hour day is 01:00
/// of the day after, and a jump that landed there would step over
/// Tuesday's 00:30 and answer the Tuesday after. The jump asks the zone
/// instead.
///
/// The fixture: Monday is `[at(5h), at(28h))` in `SpringsForward`, and
/// Tuesday 00:30 local, at the post-transition offset, is `at(28h30m)`.
#[test]
fn a_day_jump_does_not_overshoot_the_hour_a_spring_forward_takes() {
    let schedule = Schedule::calendar(&[Weekday::Tue], &[(0, 30)]).unwrap();
    assert_eq!(
        next_after(&schedule, None, at(hours(5)), &SpringsForward),
        Some(at(hours(28) + 30 * 60)),
        "Tuesday 00:30, not the Tuesday after"
    );
}

/// Going back, twenty-four hours from the last minute of the short day is
/// 22:59 of the day before, and a jump that landed there would never look
/// at the hour that 23:30 sits in. Sunday 23:30 local, before the transition, is `at(4h30m)`.
#[test]
fn the_moment_served_is_found_across_a_day_an_hour_short() {
    let schedule = Schedule::calendar(&[Weekday::Sun], &[(23, 30)]).unwrap();
    // Monday 23:59 local, after the transition.
    let late_monday = at(hours(27) + 59 * 60);
    assert_eq!(
        moment_served(calendar_of(&schedule), late_monday, &SpringsForward),
        at(hours(4) + 30 * 60),
        "the Sunday moment, not the one a week before it"
    );
}

/// The look back jumps Tuesday to Monday to Sunday and still finds the
/// moment that went by; and the one being served is not counted as missed.
#[test]
fn a_moment_that_went_by_before_a_short_day_is_still_owed() {
    let schedule = Schedule::calendar(&[Weekday::Sun], &[(23, 30)]).unwrap();
    let sunday_moment = at(hours(4) + 30 * 60);
    let a_week_before = sunday_moment - secs(7 * 24 * 3_600);
    let tuesday_0010 = at(hours(28) + 10 * 60);
    assert_eq!(
        due(
            &schedule,
            Some(a_week_before),
            tuesday_0010,
            &SpringsForward
        ),
        Due::Now { missed: 0 }
    );
}

/// On the long day the arithmetic lands an hour short rather than an hour
/// far, which the re-check after landing absorbs; pinned so that the
/// twenty-five-hour path is driven too. Monday is `[at(4h), at(29h))` in
/// `FallsBack`.
#[test]
fn a_day_jump_lands_on_the_day_after_one_with_twenty_five_hours() {
    let tuesday = Schedule::calendar(&[Weekday::Tue], &[(0, 30)]).unwrap();
    assert_eq!(
        next_after(&tuesday, None, at(hours(4)), &FallsBack),
        Some(at(hours(29) + 30 * 60)),
        "Tuesday 00:30 at the post-transition offset"
    );

    let sunday = Schedule::calendar(&[Weekday::Sun], &[(23, 30)]).unwrap();
    // Monday 23:59 local, after the transition.
    let late_monday = at(hours(28) + 59 * 60);
    assert_eq!(
        moment_served(calendar_of(&sunday), late_monday, &FallsBack),
        at(hours(3) + 30 * 60),
        "Sunday 23:30 at the pre-transition offset"
    );
}

/// A jump back from Tuesday lands at the end of a Monday with a repeated
/// hour in it, and the walk through that hour still refuses the second
/// showing of a moment the first showing served.
#[test]
fn the_look_back_jumps_over_a_day_and_still_refuses_the_second_showing() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(1, 30)]).unwrap();
    let first_showing = at(hours(5) + 1_800);
    let tuesday_0010 = at(hours(29) + 10 * 60);
    assert_eq!(
        due(&schedule, Some(first_showing), tuesday_0010, &FallsBack),
        Due::At(at(7 * hours(24) + hours(6) + 1_800)),
        "next Monday 01:30, at the post-transition offset"
    );
}

/// The leap day is four years out and the jump has to get there, day by
/// day, rather than stop at a horizon measured in steps.
#[test]
fn a_leap_day_is_found_four_years_out() {
    let schedule = Schedule::cron("0 9 29 2 *").unwrap();
    assert_eq!(
        next_after(&schedule, None, at(0), &TimeZone::UTC),
        Some(Epoch::new(1_835_427_600)),
        "2028-02-29 09:00 UTC"
    );
}

/// The iterator, on its own: over a three-day window in each zone with a
/// transition, it yields exactly the minutes whose local day the calendar
/// names, in order, in both directions.
#[test]
fn the_day_iterator_names_exactly_the_minutes_the_calendar_does() {
    fn check(schedule: &Schedule, zone: &TimeZone, from: i64, to: i64) {
        let calendar = calendar_of(schedule);
        let named = |minute: &i64| {
            Timestamp::from_second(minute * 60)
                .is_ok_and(|at| calendar.allows_day(zone.to_datetime(at).date()))
        };
        let expected_forward: Vec<i64> = (from..=to).filter(named).collect();
        let forward: Vec<i64> = minutes_on_named_days(calendar, zone, from, Direction::Forward)
            .map(|(minute, _)| minute)
            .take_while(|minute| *minute <= to)
            .collect();
        assert_eq!(
            forward, expected_forward,
            "{schedule:?} forward in {zone:?}"
        );

        let expected_backward: Vec<i64> = (from..=to).rev().filter(named).collect();
        let backward: Vec<i64> = minutes_on_named_days(calendar, zone, to, Direction::Backward)
            .map(|(minute, _)| minute)
            .take_while(|minute| *minute >= from)
            .collect();
        assert_eq!(
            backward, expected_backward,
            "{schedule:?} backward in {zone:?}"
        );
    }

    let schedules = [
        Schedule::calendar(&[Weekday::Tue], &[(0, 30)]).unwrap(),
        Schedule::calendar(&[Weekday::Sun], &[(23, 30)]).unwrap(),
        Schedule::cron("0 9 13 * 5").unwrap(),
        third_monday_and_last_friday(),
    ];
    let from = at(-hours(24)).get().div_euclid(60);
    let to = at(hours(52)).get().div_euclid(60);
    for schedule in &schedules {
        check(schedule, &FallsBack, from, to);
        check(schedule, &SpringsForward, from, to);
        check(schedule, &TimeZone::UTC, from, to);
    }
}

/// The sweep: the jumping search and the minute-by-minute one answer the
/// same, across both transition fixtures, with and without a
/// last run, on calendars that name some days and calendars that name them
/// all. Every six hours over two days, and every half hour through the
/// hours around the transition, where the two could differ.
#[test]
fn the_jumping_search_agrees_with_the_minute_by_minute_one() {
    fn sweep(schedule: &Schedule, zone: &TimeZone, horizon: i64) {
        let coarse = (0..=8).map(|step| at(-hours(2) + step * hours(6)));
        let fine = (0..=9).map(|step| at(hours(4) + step * 30 * 60));
        for now in coarse.chain(fine) {
            for last_run in [
                None,
                Some(now - secs(3_600)),
                Some(now - secs(25 * 3_600)),
                Some(now - secs(2 * 24 * 3_600)),
            ] {
                assert_eq!(
                    next_after(schedule, last_run, now, zone),
                    reference_next_after(schedule, last_run, now, zone, horizon),
                    "{schedule:?} in {zone:?} at {now} after {last_run:?}"
                );
            }
        }
    }

    // Two or three days a week each, so the reference walk -- a minute at
    // a time -- stays short enough to run on
    // every build; the jumps over the unnamed days between are the point.
    let schedules = [
        Schedule::calendar(&[Weekday::Tue, Weekday::Fri], &[(0, 30)]).unwrap(),
        Schedule::calendar(&[Weekday::Sun, Weekday::Wed], &[(23, 30)]).unwrap(),
        Schedule::calendar(&[Weekday::Mon, Weekday::Thu], &[(1, 30)]).unwrap(),
        Schedule::cron("30 1 * * *").unwrap(),
        Schedule::cron("30 2 * * *").unwrap(),
        Schedule::calendar(&[Weekday::Mon, Weekday::Thu], &[(2, 15), (2, 45)]).unwrap(),
        Schedule::cron("0 9 13,17,19,21 * 5").unwrap(),
    ];
    let ten_days = 10 * 24 * 60;
    for schedule in &schedules {
        sweep(schedule, &FallsBack, ten_days);
        sweep(schedule, &SpringsForward, ten_days);
    }

    // Weekdays of the month are weeks apart, and the reference walk
    // has to reach the last Friday of July behind and of August ahead.
    let forty_days = 40 * 24 * 60;
    sweep(&third_monday_and_last_friday(), &FallsBack, forty_days);
    sweep(&third_monday_and_last_friday(), &SpringsForward, forty_days);
}

/// The fixture Monday, 2026-08-17, is a third Monday.
fn third_monday_and_last_friday() -> Schedule {
    super::super::Spec {
        days: vec!["third mon".into(), "last fri".into()],
        at: vec!["00:30".into()],
        ..Default::default()
    }
    .build()
    .unwrap()
}
