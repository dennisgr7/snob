use std::ops::Deref;
use std::sync::LazyLock;

use jiff::civil::date;

use super::super::tests::{MONDAY_0000, at, hours, secs, utc};
use super::super::{MAX_INTERVAL_SECS, MIN_GAP_SECS, Weekday};
use super::*;

fn one_transition(name: &str, at: i64, before: i32, after: i32) -> TimeZone {
    let mut tzif = b"TZif\0".to_vec();
    tzif.extend([0; 15]);
    for count in [0u32, 0, 0, 1, 2, 4] {
        tzif.extend(count.to_be_bytes());
    }
    tzif.extend(i32::try_from(at).unwrap().to_be_bytes());
    tzif.push(1);
    for offset in [before, after] {
        tzif.extend(offset.to_be_bytes());
        tzif.extend([0, 0]);
    }
    tzif.extend(b"FIX\0");
    TimeZone::tzif(name, &tzif).expect("a well-formed TZif file")
}

#[derive(Clone, Copy, Debug)]
struct FallsBack;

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

#[derive(Clone, Copy, Debug)]
struct SpringsForward;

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

fn east(hours: i8) -> TimeZone {
    TimeZone::fixed(Offset::constant(hours))
}

#[test]
fn an_interval_beside_a_calendar_keeps_its_hour_across_a_spring_forward() {
    let schedule = Schedule::calendar(&[], &[(9, 0)])
        .unwrap()
        .and_every(Duration::from_secs(24 * 3_600))
        .unwrap();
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
    let last = at(hours(9) + 13 * 60);
    assert_eq!(
        next_after(&schedule, Some(last), last + secs(60), &TimeZone::UTC),
        Some(last + secs(hours(6)))
    );
}

#[test]
fn an_interval_with_nothing_behind_it_is_due_at_once() {
    let schedule = Schedule::every(Duration::from_secs(hours(6) as u64)).unwrap();
    assert_eq!(
        due(&schedule, None, at(0), &TimeZone::UTC),
        Due::Now { missed: 0 }
    );
}

#[test]
fn a_run_is_never_due_inside_the_floor_nor_off_the_calendar() {
    let schedule = Schedule::cron("*/15 * * * *").unwrap();
    let start = at(0);
    let grid = 15 * 60;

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

    assert!(matches!(
        due(&schedule, Some(last), start + secs(grid), &TimeZone::UTC),
        Due::Now { .. }
    ));

    let slow = start + secs(grid - 1);
    assert!(matches!(
        due(&schedule, Some(slow), start + secs(grid), &TimeZone::UTC),
        Due::Now { .. }
    ));
}

#[test]
fn a_tight_grid_keeps_its_cadence_however_long_the_walk_takes() {
    for (expression, grid) in [("*/15 * * * *", 15 * 60), ("0,20,40 * * * *", 20 * 60)] {
        let schedule = Schedule::cron(expression).unwrap();

        for walk in [1, 60, grid / 2] {
            let start = at(hours(9));
            let mut served = start;

            for step in 1..=4 {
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

#[test]
fn jitter_cannot_reach_past_the_next_moment_on_a_short_day() {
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

#[test]
fn a_tight_grid_hits_every_moment_it_names_under_the_worst_roll() {
    for (expression, grid) in [("*/15 * * * *", 15 * 60), ("0,20,40 * * * *", 20 * 60)] {
        let schedule = Schedule::cron(expression).unwrap();
        let start = at(hours(9));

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

#[test]
fn the_repeated_hour_of_a_fall_back_does_not_run_twice() {
    let schedule = Schedule::cron("30 1 * * *").unwrap();

    let first = at(hours(5) + 1_800);
    let second = at(hours(6) + 1_800);
    assert_eq!(second - first, 3_600, "an hour apart, and the floor is 15m");

    let reading = reading(&FallsBack, first.get()).unwrap();
    assert!(
        matches!(
            FallsBack.to_ambiguous_timestamp(reading).offset(),
            AmbiguousOffset::Fold { .. }
        ),
        "the zone must actually repeat that hour"
    );

    assert_eq!(
        due(&schedule, Some(first), second, &FallsBack),
        Due::At(at(hours(30) + 1_800)),
        "one run a day means one run a day, including the day with 25 hours"
    );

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

#[test]
fn a_calendar_counts_the_runs_it_allows_and_not_the_hours() {
    let schedule = Schedule::calendar(&[Weekday::Mon], &[(9, 0)])
        .unwrap()
        .and_every(Duration::from_secs(hours(1) as u64))
        .unwrap();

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

#[test]
fn a_calendar_moment_that_went_by_is_due_at_any_second_of_the_clock() {
    let schedule = Schedule::cron("0 9 * * *").unwrap();
    let last = at(hours(9) - hours(24));

    let now = at(hours(9) + 5 * 60 + 37);
    assert!(
        matches!(
            due(&schedule, Some(last), now, &TimeZone::UTC),
            Due::Now { .. }
        ),
        "a run owed since 09:00 is still owed at 09:05:37"
    );

    let before = at(hours(8) + 55 * 60 + 37);
    assert_eq!(
        due(&schedule, Some(last), before, &TimeZone::UTC),
        Due::At(at(hours(9))),
        "the moment has not come yet"
    );
}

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

    assert_eq!(
        due(&schedule, None, at(hours(9) + 60), &TimeZone::UTC),
        Due::At(at(hours(9) + 7 * 24 * 3_600)),
        "09:01 on a Monday is not 09:00 on a Monday"
    );
}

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
    assert_eq!(
        due(&schedule, None, at(hours(9) + 7 * 60), &TimeZone::UTC),
        Due::At(at(hours(9) + 7 * 24 * 3_600)),
    );
}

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

#[test]
fn a_moment_between_the_last_run_and_the_floor_is_served_late() {
    let schedule = Schedule::cron("15 9 * * *").unwrap();

    let last = at(hours(9) + 7);
    let now = at(hours(9) + 20 * 60);

    match due(&schedule, Some(last), now, &TimeZone::UTC) {
        Due::Now { .. } => {}
        other => panic!("09:15 went by unrun and is owed: {other:?}"),
    }
}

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

#[test]
fn a_calendar_with_no_interval_counts_the_runs_it_missed() {
    let schedule = Schedule::cron("0 * * * *").unwrap();
    let last = at(hours(10));

    match due(&schedule, Some(last), at(hours(13)), &TimeZone::UTC) {
        Due::Now { missed } => assert_eq!(missed, 2, "eleven and twelve o'clock went by"),
        other => panic!("should be due: {other:?}"),
    }
}

#[test]
fn a_process_that_was_down_for_days_runs_once_and_says_how_many_it_missed() {
    let schedule = Schedule::every(Duration::from_secs(hours(6) as u64)).unwrap();
    let last = at(0);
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
    let sunday = at(-hours(4));
    assert_eq!(
        next_after(&schedule, None, sunday, &TimeZone::UTC),
        Some(at(hours(9)))
    );
}

#[test]
fn a_calendar_skips_the_days_it_was_not_given() {
    let schedule = Schedule::calendar(&[Weekday::Thu], &[(9, 0)]).unwrap();
    assert_eq!(
        next_after(&schedule, None, at(hours(10)), &TimeZone::UTC),
        Some(at(3 * hours(24) + hours(9)))
    );
}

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

#[test]
fn a_schedule_that_names_nothing_is_never_due_rather_than_due_at_the_end_of_time() {
    let a_century = at(0) + secs(100 * 366 * 24 * 3_600);
    for schedule in [
        Schedule::every(Duration::from_secs(hours(6) as u64)).unwrap(),
        Schedule::every(Duration::from_secs(MAX_INTERVAL_SECS as u64)).unwrap(),
        Schedule::cron("*/15 * * * *").unwrap(),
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

#[test]
fn the_calendar_matches_against_local_wall_clock_time() {
    let schedule = Schedule::calendar(&[], &[(2, 30)]).unwrap();
    let zone = east(1);
    let next = next_after(&schedule, None, at(0), &zone).unwrap();

    let local = reading(&zone, next.get()).unwrap();
    assert_eq!((local.hour(), local.minute()), (2, 30));
}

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

#[test]
fn a_roll_outside_its_range_cannot_push_a_run_anywhere() {
    let due_at = at(0);
    assert_eq!(
        jittered(due_at, Duration::from_secs(900), 5.0),
        due_at + secs(900)
    );
    assert_eq!(jittered(due_at, Duration::from_secs(900), -1.0), due_at);
}

#[test]
fn a_clock_that_went_backwards_costs_at_most_one_interval() {
    let every = Duration::from_secs(hours(6) as u64);
    let schedule = Schedule::every(every).unwrap();
    let now = at(0);

    let Due::At(next) = due(&schedule, Some(now + secs(hours(24))), now, &TimeZone::UTC) else {
        panic!("a run six hours out is not due yet");
    };
    assert_eq!(
        next,
        now + secs(hours(6)),
        "the skew is discarded rather than waited out"
    );
}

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

#[test]
fn a_time_the_clocks_skip_runs_at_the_minute_after_the_jump() {
    let schedule = Schedule::calendar(&[], &[(2, 30)]).unwrap();
    let sunday = at(-hours(24) + hours(7) + 1_800);
    let jump = at(hours(7));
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

#[test]
fn a_day_jump_does_not_overshoot_the_hour_a_spring_forward_takes() {
    let schedule = Schedule::calendar(&[Weekday::Tue], &[(0, 30)]).unwrap();
    assert_eq!(
        next_after(&schedule, None, at(hours(5)), &SpringsForward),
        Some(at(hours(28) + 30 * 60)),
        "Tuesday 00:30, not the Tuesday after"
    );
}

#[test]
fn the_moment_served_is_found_across_a_day_an_hour_short() {
    let schedule = Schedule::calendar(&[Weekday::Sun], &[(23, 30)]).unwrap();
    let late_monday = at(hours(27) + 59 * 60);
    assert_eq!(
        moment_served(calendar_of(&schedule), late_monday, &SpringsForward),
        at(hours(4) + 30 * 60),
        "the Sunday moment, not the one a week before it"
    );
}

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

#[test]
fn a_day_jump_lands_on_the_day_after_one_with_twenty_five_hours() {
    let tuesday = Schedule::calendar(&[Weekday::Tue], &[(0, 30)]).unwrap();
    assert_eq!(
        next_after(&tuesday, None, at(hours(4)), &FallsBack),
        Some(at(hours(29) + 30 * 60)),
        "Tuesday 00:30 at the post-transition offset"
    );

    let sunday = Schedule::calendar(&[Weekday::Sun], &[(23, 30)]).unwrap();
    let late_monday = at(hours(28) + 59 * 60);
    assert_eq!(
        moment_served(calendar_of(&sunday), late_monday, &FallsBack),
        at(hours(3) + 30 * 60),
        "Sunday 23:30 at the pre-transition offset"
    );
}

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

#[test]
fn a_leap_day_is_found_four_years_out() {
    let schedule = Schedule::cron("0 9 29 2 *").unwrap();
    assert_eq!(
        next_after(&schedule, None, at(0), &TimeZone::UTC),
        Some(Epoch::new(1_835_427_600)),
        "2028-02-29 09:00 UTC"
    );
}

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

    let forty_days = 40 * 24 * 60;
    sweep(&third_monday_and_last_friday(), &FallsBack, forty_days);
    sweep(&third_monday_and_last_friday(), &SpringsForward, forty_days);
}

fn third_monday_and_last_friday() -> Schedule {
    super::super::Spec {
        days: vec!["third mon".into(), "last fri".into()],
        at: vec!["00:30".into()],
        ..Default::default()
    }
    .build()
    .unwrap()
}
