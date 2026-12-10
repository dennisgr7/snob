//! The tests of `rate_budget`.

use super::*;

/// **The numbers that decide how fast this program talks to Instagram.**
///
/// Written out rather than derived, because a test written in terms of the
/// constant it is checking passes whatever that constant becomes. Every
/// database test here is relative: it counts reservations against a burst
/// expressed in emissions, and because `PACE_BURST_MS` is
/// `PACE_EMISSION_MS * 20` the whole suite is scale-invariant — ten requests
/// a second, or a write every seventy seconds, would leave every other test
/// green. Nothing else in the workspace looks at these values.
///
/// Where 3,830 comes from, and how it relates to `Pace::default`, is on
/// `PACE_EMISSION_MS`. This pins the number and cannot see `pace.rs`, so a
/// change there must update both, and the simulation below.
#[test]
fn the_budget_numbers_are_the_documented_ones() {
    assert_eq!(PACE_EMISSION_MS, 3_830, "one request every 3.83 s");
    assert_eq!(PACE_BURST_MS, 76_600, "twenty requests of tolerance");
    assert_eq!(DAILY_EMISSION_MS, 43_200, "2000 requests a day");
    assert_eq!(DAILY_BURST_MS, 86_400_000, "a day of them");
    assert_eq!(
        WRITE_EMISSION_MS, 900_000,
        "one write every fifteen minutes"
    );
    assert_eq!(
        WRITE_BURST_MS, 1_800_000,
        "two emissions of tolerance, which lets three writes through and not four"
    );
    assert_eq!(
        WRITES_IN_A_DAY, 99,
        "at most 99 follows and unfollows in 24 hours"
    );
}

/// How many requests sent `step_ms` apart from rest go through the pace
/// bucket before the first one waits.
fn sent_before_a_wait(step_ms: i64, requests: usize) -> usize {
    let start = EpochMs::new(1_000_000);
    let mut tat = start;
    for k in 0..requests {
        let now = start + Duration::from_millis(k as u64 * step_ms as u64);
        let (next, wait) = decide(tat, now, PACE_EMISSION_MS, PACE_BURST_MS);
        if wait > 0 {
            return k;
        }
        tat = next;
    }
    requests
}

/// The pace bucket and the walker's sitting, checked together: a sitting
/// at the walker's mean step goes through without the bucket pacing it,
/// and a run of the shortest steps is paced, after twenty-eight. Both
/// edges are pinned from both sides: the simulation is exact, so a looser
/// bound would let these numbers and the constants' docs drift apart.
///
/// The steps are written out rather than read from `pace.rs`, which this
/// crate cannot see: two seconds is the middle of `STEP_MS` and one its
/// shortest, and a change to either belongs here too.
#[test]
fn a_sitting_at_two_seconds_a_step_fits_the_pace_bucket() {
    assert_eq!(
        sent_before_a_wait(2_000, 43),
        42,
        "forty-two requests two seconds apart do not wait, and the forty-third does"
    );
    assert_eq!(
        sent_before_a_wait(1_000, 40),
        28,
        "at one second apart the bucket starts pacing after twenty-eight"
    );
}

const T: i64 = 2_400;
const TAU: i64 = 48_000; // twenty requests

/// A tolerance of twenty intervals lets twenty-one requests through before
/// throttling: the twenty that fit ahead plus the one emitted on pace.
const FIT_IN_A_ROW: usize = (TAU / T) as usize + 1;

#[test]
fn the_first_request_from_cold_does_not_wait() {
    let (tat, wait) = decide(EpochMs::new(0), EpochMs::new(1_000_000), T, TAU);
    assert_eq!(wait, 0);
    assert_eq!(tat, EpochMs::new(1_000_000 + T));
}

#[test]
fn nothing_waits_within_the_burst() {
    let now = EpochMs::new(1_000_000);
    let mut tat = now;
    for i in 0..FIT_IN_A_ROW {
        let (next, wait) = decide(tat, now, T, TAU);
        assert_eq!(wait, 0, "request {i} should not wait");
        tat = next;
    }
}

#[test]
fn once_the_burst_is_spent_waiting_begins() {
    let now = EpochMs::new(1_000_000);
    let mut tat = now;
    for _ in 0..FIT_IN_A_ROW {
        tat = decide(tat, now, T, TAU).0;
    }
    let (_, wait) = decide(tat, now, T, TAU);
    assert_eq!(wait, T, "past the burst you pay the full interval");
}

#[test]
fn the_budget_refills_over_time() {
    let now = EpochMs::new(1_000_000);
    let mut tat = now;
    for _ in 0..25 {
        tat = decide(tat, now, T, TAU).0;
    }
    // An hour later it is fully refilled.
    let (_, wait) = decide(tat, now + Duration::from_millis(3_600_000), T, TAU);
    assert_eq!(wait, 0);
}

#[test]
fn an_instant_in_the_past_does_not_grant_unlimited_budget() {
    // The old tat is clamped to "now": idleness does not accrue credit.
    let (tat, wait) = decide(EpochMs::new(1), EpochMs::new(1_000_000), T, TAU);
    assert_eq!(wait, 0);
    assert_eq!(tat, EpochMs::new(1_000_000 + T));
}

/// Built through the real constructor, not through `over`. The claim above
/// `open` is that what runs is what gets tested, and a helper that skipped
/// the configuration would have made that false for every test in here.
fn temp_budget() -> (tempfile::TempDir, SqliteRateBudget) {
    let tmp = tempfile::tempdir().unwrap();
    let paths =
        crate::store::paths::AppPaths::rooted_at(tmp.path()).account(snob_core::Pk::new(42));
    // The store creates the schema; the budget hooks in afterwards.
    let _db = super::super::Store::open(&paths).unwrap();
    (tmp, SqliteRateBudget::open(&paths).unwrap())
}

/// Three accounts' budgets under one data directory.
fn three_accounts() -> (tempfile::TempDir, [SqliteRateBudget; 3]) {
    let tmp = tempfile::tempdir().unwrap();
    let app = crate::store::paths::AppPaths::rooted_at(tmp.path());
    let budgets = [1, 2, 3].map(|pk| {
        let paths = app.account(Pk::new(pk));
        let _db = super::super::Store::open(&paths).unwrap();
        SqliteRateBudget::open(&paths).unwrap()
    });
    (tmp, budgets)
}

#[test]
fn a_push_back_on_one_account_leaves_the_others_free() {
    let (_tmp, [a, b, c]) = three_accounts();
    a.start_cooldown("429", Duration::from_secs(3600)).unwrap();
    a.start_cooldown("429", Duration::from_secs(3600)).unwrap();
    assert_eq!(b.cooldown().unwrap(), None);
    assert_eq!(c.brake().unwrap(), None);
}

/// Two accounts pushed back on within the hour: the one with the shorter
/// cooldown waits for the longer, and so does the account nobody pushed
/// back on.
#[test]
fn two_accounts_pushed_back_on_stop_every_account_until_the_longer_end() {
    let (_tmp, [a, b, c]) = three_accounts();
    let short = a.start_cooldown("429", Duration::from_secs(3600)).unwrap();
    let long = b
        .start_cooldown("feedback_required", Duration::from_secs(12 * 3600))
        .unwrap();
    assert!(long > short);

    for budget in [&a, &b, &c] {
        assert_eq!(budget.cooldown().unwrap(), Some(long));
    }
    assert_eq!(
        c.brake().unwrap(),
        Some(Brake {
            until: long,
            accounts: vec![Pk::new(1), Pk::new(2)],
        })
    );
}

/// A `shared.db` from a newer snob costs the brake, never the account's
/// own cooldown: an owner of an older build still records the push-back
/// it heard.
#[test]
fn a_newer_shared_db_still_records_the_accounts_own_cooldown() {
    let tmp = tempfile::tempdir().unwrap();
    let app = crate::store::paths::AppPaths::rooted_at(tmp.path());
    drop(Shared::open(&app).unwrap());
    Connection::open(app.shared_db_file())
        .unwrap()
        .pragma_update(None, "user_version", 99)
        .unwrap();

    let paths = app.account(Pk::new(1));
    let _db = super::super::Store::open(&paths).unwrap();
    let budget = SqliteRateBudget::open(&paths).unwrap();
    let until = budget
        .start_cooldown("429", Duration::from_secs(3600))
        .unwrap();
    assert_eq!(budget.cooldown().unwrap(), Some(until));
}

#[test]
fn the_first_reservations_do_not_throttle() {
    let (_tmp, b) = temp_budget();
    for _ in 0..10 {
        assert_eq!(b.reserve().unwrap(), Duration::ZERO);
    }
}

/// Far enough past the burst that the disk cannot decide the answer.
///
/// The bucket refills in real time, so every millisecond these reservations
/// take is a millisecond of throttling they undo. Twenty-one of them leave a
/// margin of one emission for twenty-one committed transactions, and this
/// connection runs with `synchronous = FULL`, so each one waits for the
/// platform to flush: a slow Windows runner can spend that margin and fail
/// on a correct budget.
///
/// Thirty is the same assertion with ten emissions of slack: past the
/// burst is past the burst, and a machine slow enough to break this one is
/// slow enough that it was never going to outrun the pace anyway.
#[test]
fn the_budget_runs_out_and_starts_throttling() {
    let (_tmp, b) = temp_budget();
    for _ in 0..30 {
        b.reserve().unwrap();
    }
    assert!(
        b.reserve().unwrap() > Duration::ZERO,
        "past the burst it should throttle"
    );
}

/// Three writes fit, and the fourth waits. The tolerance is what decides
/// that, and it is deliberately much tighter than the one reads get.
#[test]
fn three_writes_fit_in_a_row_and_the_fourth_waits() {
    let (_tmp, b) = temp_budget();
    for i in 0..3 {
        assert_eq!(
            b.reserve_write().unwrap(),
            Duration::ZERO,
            "write {i} should not have waited"
        );
    }
    assert!(
        b.reserve_write().unwrap() > Duration::from_secs(60),
        "the fourth write should be held back by minutes, not milliseconds"
    );
}

/// The wait a write would be handed is asked without spending: from
/// rest it is none, and three writes still go in a row after asking;
/// then it is the fourth's, and the fourth is handed no more.
#[test]
fn a_writes_wait_is_asked_without_spending() {
    let (_tmp, b) = temp_budget();
    for _ in 0..5 {
        assert_eq!(b.write_wait().unwrap(), Duration::ZERO);
    }
    for i in 0..3 {
        assert_eq!(
            b.reserve_write().unwrap(),
            Duration::ZERO,
            "write {i} should not have waited"
        );
    }
    let asked = b.write_wait().unwrap();
    assert!(asked > Duration::from_secs(60), "{asked:?}");
    assert!(b.write_wait().unwrap() <= asked, "asking spent nothing");
    let handed = b.reserve_write().unwrap();
    assert!(
        handed <= asked && handed + Duration::from_secs(5) >= asked,
        "{handed:?} against {asked:?}"
    );
}

/// A write pays the read buckets too, so its wait counts them: a pace
/// burst spent by reads is a wait for the next write as well.
#[test]
fn a_writes_wait_counts_the_read_buckets() {
    let (_tmp, b) = temp_budget();
    while b.reserve().unwrap().is_zero() {}
    assert!(b.write_wait().unwrap() > Duration::ZERO);
}

/// **The buckets do not leak into each other.** A write spends the read
/// budgets too — it is a request — but an exhausted write bucket must not
/// stop a walk, which is the failure this would have if the write cost were
/// expressed as a smaller emission on the pace bucket instead of as a
/// bucket of its own.
#[test]
fn a_spent_write_budget_does_not_hold_up_a_read() {
    let (_tmp, b) = temp_budget();
    for _ in 0..4 {
        b.reserve_write().unwrap();
    }
    assert!(
        b.reserve_write().unwrap() > Duration::ZERO,
        "the write bucket should be spent by now"
    );
    assert_eq!(
        b.reserve().unwrap(),
        Duration::ZERO,
        "a read must not pay for the writes"
    );
}

/// A write is a request, so the pace bucket sees it. Without this the write
/// path would be a way of reaching Instagram that the request count does not
/// know about, and `Pacer::spent` would stop meaning what it says.
#[test]
fn a_write_spends_the_read_budget_as_well() {
    let (_tmp, b) = temp_budget();
    // Three writes are all the write bucket allows in a row, so the rest of
    // the pace bucket has to be spent by reads for the assertion to be
    // about the writes having spent theirs.
    for _ in 0..3 {
        b.reserve_write().unwrap();
    }
    for _ in 0..27 {
        b.reserve().unwrap();
    }
    assert!(
        b.reserve().unwrap() > Duration::ZERO,
        "thirty requests, three of which were writes, should have spent the pace burst"
    );
}

/// The connection that writes most often gets everything the store sets on
/// itself. A second connection to one file, configured differently, is the
/// same as not configuring the file.
#[test]
fn the_budget_connection_is_protected_like_the_store() {
    let (_tmp, budget) = temp_budget();
    let conn = budget.conn();
    let pragma = |name: &str| -> i64 {
        conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
            .unwrap()
    };

    assert_eq!(
        pragma("trusted_schema"),
        0,
        "the schema is executable content"
    );
    assert_eq!(pragma("secure_delete"), 1);
    assert_eq!(pragma("journal_size_limit"), 4 * 1024 * 1024);

    // FULL, not the store's NORMAL: losing the last commit here would bring
    // an account out of a cooldown early.
    assert_eq!(pragma("synchronous"), 2, "cooldown writes must be fsynced");
}

#[test]
fn with_no_cooldown_there_is_no_cooldown() {
    let (_tmp, b) = temp_budget();
    assert_eq!(b.cooldown().unwrap(), None);
}

#[test]
fn a_cooldown_blocks_and_reoffending_lengthens_it() {
    let (_tmp, b) = temp_budget();

    let first = b.start_cooldown("429", Duration::from_secs(3600)).unwrap();
    let active = b.cooldown().unwrap().unwrap();
    assert_eq!(active, first);

    let second = b.start_cooldown("429", Duration::from_secs(3600)).unwrap();
    assert!(
        second - now_ms() > first - now_ms(),
        "reoffending should lengthen the cooldown"
    );
}

/// The one direction this table must never be wrong in: a twelve-hour
/// action block, followed ten minutes later by a two-hour throttle, must not
/// end at the two-hour mark.
#[test]
fn a_shorter_cause_never_cuts_a_standing_cooldown_short() {
    let (_tmp, b) = temp_budget();

    let long = b
        .start_cooldown("feedback_required", Duration::from_secs(12 * 3600))
        .unwrap();
    let after_short = b
        .start_cooldown("rate_limit", Duration::from_secs(2 * 3600))
        .unwrap();

    assert!(
        after_short >= long,
        "the cooldown was cut from {long} to {after_short}"
    );
    assert_eq!(b.cooldown().unwrap().unwrap(), after_short);
}

/// The switch that turns off the protection the whole project is built
/// around takes a yes, not merely a value. Setting it to `0` and getting
/// "cooldowns ignored" is a surprise that only surfaces later, as an
/// account in trouble.
#[test]
fn the_escape_hatch_needs_an_affirmative_value() {
    for yes in ["1", "true", "TRUE", " yes ", "on"] {
        assert!(is_affirmative(yes), "{yes:?}");
    }
    for no in ["0", "false", "no", "off", "", "  ", "maybe"] {
        assert!(!is_affirmative(no), "{no:?}");
    }
}

#[test]
fn the_cooldown_has_a_ceiling() {
    let (_tmp, b) = temp_budget();
    for _ in 0..10 {
        b.start_cooldown("429", Duration::from_secs(12 * 3600))
            .unwrap();
    }
    let until = b.cooldown().unwrap().unwrap();
    assert!(until - now_ms() <= MAX_COOLDOWN_MS);
}

/// Writes a read `ago` in the past, which is the only way to put a day
/// into a test that takes milliseconds.
fn read_at(b: &SqliteRateBudget, ago: Duration, accounts: u32) {
    b.conn()
        .execute(
            "INSERT INTO account_reads (at_ms, accounts) VALUES (?1, ?2)",
            params![now_ms().get() - ago.as_millis() as i64, accounts],
        )
        .unwrap();
}

/// A day's accounts go through without waiting, and the next ones wait
/// until the oldest reads fall out of the day: never more than the
/// ceiling in any 24 hours, which a bucket with a day of burst allowed
/// twice over.
#[test]
fn the_account_budget_holds_a_day_and_then_waits_for_it_to_pass() {
    let (_tmp, b) = temp_budget();
    assert_eq!(b.accounts_left().unwrap(), 2_000);
    assert_eq!(b.accounts_wait(25).unwrap(), Duration::ZERO);

    let started = std::time::Instant::now();
    for _ in 0..79 {
        b.spend_accounts(25).unwrap();
    }
    assert_eq!(b.accounts_left().unwrap(), 25);
    assert_eq!(b.accounts_wait(25).unwrap(), Duration::ZERO);
    b.spend_accounts(25).unwrap();

    assert_eq!(b.accounts_left().unwrap(), 0);
    let wait = b.accounts_wait(25).unwrap();
    // All of it was read just now, so the room comes back a day from the
    // first read. How long ago that was is measured, not assumed: on a
    // loaded windows-latest runner the 80 writes took more than the 10 s
    // this test once allowed (86388.282 s left, 2026-10-31). The second
    // of slack covers the store's milliseconds against the monotonic
    // clock.
    let earliest = Duration::from_secs(86_400) - started.elapsed() - Duration::from_secs(1);
    assert!(
        wait >= earliest && wait <= Duration::from_secs(86_400),
        "{wait:?}, at least {earliest:?}"
    );
}

/// Room comes back as the oldest reads age out, and only as much as they
/// carried.
#[test]
fn room_comes_back_as_the_oldest_reads_leave_the_day() {
    let (_tmp, b) = temp_budget();
    read_at(&b, Duration::from_secs(23 * 3600), 1_000);
    read_at(&b, Duration::from_secs(3600), 1_000);
    read_at(&b, Duration::from_secs(25 * 3600), 1_000);

    assert_eq!(
        b.accounts_left().unwrap(),
        0,
        "a read older than a day is gone"
    );
    let wait = b.accounts_wait(500).unwrap();
    assert!(
        wait > Duration::from_secs(3590) && wait <= Duration::from_secs(3600),
        "the read of 23 hours ago leaves in an hour: {wait:?}"
    );
    let wait = b.accounts_wait(1_500).unwrap();
    assert!(
        wait > Duration::from_secs(23 * 3600 - 10),
        "fifteen hundred needs the read of an hour ago gone too: {wait:?}"
    );
    assert!(
        b.accounts_wait(5_000).unwrap() <= Duration::from_secs(23 * 3600),
        "more than a day holds waits for an empty day, not forever"
    );
}

/// Asking does not spend: the ration is only moved by what was read.
#[test]
fn asking_about_accounts_spends_none() {
    let (_tmp, b) = temp_budget();
    for _ in 0..10 {
        b.accounts_wait(2_000).unwrap();
    }
    assert_eq!(b.accounts_left().unwrap(), 2_000);
}

/// A push-back halves the day's ceiling, and what was already read counts
/// against the lower one as it is.
#[test]
fn a_push_back_halves_the_ceiling() {
    let (_tmp, b) = temp_budget();
    b.spend_accounts(500).unwrap();
    assert_eq!(b.accounts_left().unwrap(), 1_500);

    b.start_cooldown("feedback_required", Duration::from_secs(60))
        .unwrap();
    assert_eq!(b.accounts_left().unwrap(), 500);
}

/// A read stamped ahead of the clock is a clock that went backwards: not
/// counted, and removed at the next write.
#[test]
fn a_read_from_the_future_does_not_hold_the_day_shut() {
    let (_tmp, b) = temp_budget();
    b.conn()
        .execute(
            "INSERT INTO account_reads (at_ms, accounts) VALUES (?1, 2000)",
            params![now_ms().get() + 3_600_000],
        )
        .unwrap();
    assert_eq!(b.accounts_left().unwrap(), 2_000);
    b.spend_accounts(25).unwrap();
    let rows: i64 = b
        .conn()
        .query_row("SELECT count(*) FROM account_reads", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1);
}

/// Everything the state reads, as rows, to check that reading it wrote
/// nothing.
fn rows(b: &SqliteRateBudget) -> Vec<String> {
    let conn = b.conn();
    let mut all = Vec::new();
    for table in ["rate_budget", "cooldowns", "account_reads"] {
        let mut statement = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY 1"))
            .unwrap();
        let width = statement.column_count();
        let mut rows = statement.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let cells: Vec<String> = (0..width)
                .map(|i| format!("{:?}", row.get_ref(i).unwrap()))
                .collect();
            all.push(format!("{table}: {}", cells.join(", ")));
        }
    }
    all
}

/// From rest the buckets hold what their constants say: twenty-one, two
/// thousand and one, three. Each read is one less of the first two, a
/// write one less of all three, and none of this is a charge.
#[test]
fn the_state_counts_what_is_left_and_spends_nothing() {
    let (_tmp, b) = temp_budget();
    let now = now_ms();
    let fresh = state(&b.conn(), None, now).unwrap();
    assert_eq!((fresh.pace.left, fresh.pace.most), (21, 21));
    assert_eq!((fresh.daily.left, fresh.daily.most), (2_001, 2_001));
    assert_eq!((fresh.writes.left, fresh.writes.most), (3, 3));
    assert_eq!(fresh.pace.free_at, now);
    assert_eq!(fresh.next_write_at, now);
    assert_eq!((fresh.accounts_read, fresh.accounts_ceiling), (0, 2_000));
    assert_eq!(fresh.last_cooldown, None);
    assert_eq!(fresh.held_until(now), None);

    for _ in 0..5 {
        b.reserve().unwrap();
    }
    b.reserve_write().unwrap();
    b.spend_accounts(36).unwrap();
    let before = rows(&b);
    let now = now_ms();
    let spent = state(&b.conn(), None, now).unwrap();
    assert_eq!(rows(&b), before, "reading the state wrote something");

    // The bucket refills in real time, so a slow machine may have earned
    // one back in between: the count is at most what was left, and no
    // more than one emission's worth above it.
    assert!((15..=16).contains(&spent.pace.left), "{:?}", spent.pace);
    assert!(
        (1_995..=1_996).contains(&spent.daily.left),
        "{:?}",
        spent.daily
    );
    assert_eq!(spent.writes.left, 2);
    assert_eq!((spent.accounts_read, spent.accounts_left()), (36, 1_964));
}

/// Past the tolerance nothing is left, and the next one is free one wait
/// from now: the wait `reserve` would hand back.
#[test]
fn a_spent_bucket_says_when_it_frees_up() {
    let (_tmp, b) = temp_budget();
    for _ in 0..3 {
        b.reserve_write().unwrap();
    }
    let now = now_ms();
    let spent = state(&b.conn(), None, now).unwrap();
    assert_eq!(spent.writes.left, 0);
    let wait = spent.writes.free_at - now;
    assert!(wait > 800_000 && wait <= 900_000, "{wait}");
    assert_eq!(spent.next_write_at, spent.writes.free_at);
    assert!(spent.pace.left > 0, "reads are not held up by writes");
}

/// A bucket written by a clock that has since gone backwards reads as
/// rest, as the next charge would treat it.
#[test]
fn a_bucket_from_the_future_reads_as_rest() {
    let (_tmp, b) = temp_budget();
    let ahead = now_ms().get() + 3_600_000;
    b.conn()
        .execute(
            "INSERT INTO rate_budget (bucket, tat_ms, emission_ms, burst_ms, updated_at_ms)
                 VALUES ('pace', ?1, 3830, 76600, ?1)",
            params![ahead + 10_000_000],
        )
        .unwrap();
    assert_eq!(state(&b.conn(), None, now_ms()).unwrap().pace.left, 21);
}

/// The reason and the strikes are read back, and a cooldown that has
/// ended is still reported as the last one, without holding anything.
#[test]
fn the_last_cooldown_is_read_back_with_its_reason_and_strikes() {
    let (_tmp, b) = temp_budget();
    b.start_cooldown("429", Duration::from_secs(3600)).unwrap();
    let until = b
        .start_cooldown("feedback_required", Duration::from_secs(3600))
        .unwrap();
    let now = now_ms();
    let held = state(&b.conn(), None, now).unwrap();
    let last = held.last_cooldown.clone().unwrap();
    assert_eq!(
        (last.reason.as_str(), last.strikes),
        ("feedback_required", 2)
    );
    assert_eq!(held.held_until(now), Some(until));
    assert_eq!(held.accounts_ceiling, 1_000, "a push-back halves the day");

    let later = until + Duration::from_secs(1);
    let ended = state(&b.conn(), None, later).unwrap();
    assert_eq!(ended.held_until(later), None);
    assert_eq!(ended.last_cooldown, Some(last));
}

/// The brake on every account is read from `shared.db`, and holds an
/// account that was never pushed back on.
#[test]
fn the_state_reports_the_brake_on_every_account() {
    let (tmp, [a, b, c]) = three_accounts();
    a.start_cooldown("429", Duration::from_secs(3600)).unwrap();
    let long = b.start_cooldown("429", Duration::from_secs(7200)).unwrap();
    let shared = Shared::read_existing(&crate::store::paths::AppPaths::rooted_at(tmp.path()))
        .unwrap()
        .unwrap();
    let now = now_ms();
    let held = state(&c.conn(), Some(&shared), now).unwrap();
    assert_eq!(held.last_cooldown, None);
    assert_eq!(held.held_until(now), Some(long));
    assert_eq!(held.brake.unwrap().accounts, vec![Pk::new(1), Pk::new(2)]);
}

/// Proves the budget really is shared between connections, which is what
/// keeps two snob processes from spending at once.
#[test]
fn two_connections_share_the_budget() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("shared.db");
    let _db = super::super::Store::open_at(&path).unwrap();

    let one = SqliteRateBudget::over(Connection::open(&path).unwrap());
    let two = SqliteRateBudget::over(Connection::open(&path).unwrap());

    for _ in 0..15 {
        one.reserve().unwrap();
    }
    for _ in 0..15 {
        two.reserve().unwrap();
    }

    // Thirty reservations comfortably exceed the burst of twenty, so the
    // next one has to throttle even on the first connection.
    assert!(
        one.reserve().unwrap() > Duration::ZERO,
        "both connections should share one budget"
    );
}

/// The pace's sitting, in small: two pages, a minute's rest, and the
/// fifteen minutes alone after which a sitting ends.
const SITTING: SittingRule = SittingRule {
    pages: 2,
    rest: Duration::from_secs(60),
    idle: Duration::from_secs(900),
};

/// Two budgets on one database are two processes walking one account:
/// the pages one walked count in the other's sitting, the rest the page
/// that filled it drew is owed to both, and paying it starts the sitting
/// again for both.
#[test]
fn a_sitting_carries_across_two_budgets_on_one_database() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = crate::store::paths::AppPaths::rooted_at(tmp.path()).account(Pk::new(42));
    let _db = super::super::Store::open(&paths).unwrap();
    let one = SqliteRateBudget::open(&paths).unwrap();
    let two = SqliteRateBudget::open(&paths).unwrap();
    assert!(one.keeps_sitting());
    let at = |ms: i64| EpochMs::new(1_800_000_000_000 + ms);

    assert_eq!(one.sitting_page(at(0), SITTING).unwrap().pages, 1);
    let full = two.sitting_page(at(1_000), SITTING).unwrap();
    assert_eq!(full.pages, 2, "the other process's page is in it");
    let until = at(1_000 + 60_000);
    assert_eq!(full.rest_until, Some(until));

    drop(two);
    let three = SqliteRateBudget::open(&paths).unwrap();
    assert_eq!(three.rest_owed(at(2_000)).unwrap(), Some(until));
    assert_eq!(one.rest_owed(at(2_000)).unwrap(), Some(until));
    assert_eq!(one.rest_owed(until).unwrap(), None, "over at its end");

    three.rest_paid(at(5)).unwrap();
    assert_eq!(
        one.rest_owed(at(2_000)).unwrap(),
        Some(until),
        "paying another rest pays nothing"
    );
    three.rest_paid(until).unwrap();
    assert_eq!(one.rest_owed(at(2_000)).unwrap(), None);
    assert_eq!(one.sitting_page(at(3_000), SITTING).unwrap().pages, 1);

    let read = state(&one.conn(), None, at(3_000)).unwrap();
    let sitting = read.sitting.expect("a page was walked");
    assert_eq!((sitting.pages, sitting.rest_until), (1, None));
}

/// A sitting that is not full and was left alone for longer than the
/// longest rest ends: the next page starts a new one, and owes nothing.
/// Left alone for less, the next page fills it.
#[test]
fn a_sitting_left_alone_for_the_longest_rest_starts_again() {
    let (_tmp, budget) = temp_budget();
    let at = |ms: i64| EpochMs::new(1_800_000_000_000 + ms);

    budget.sitting_page(at(0), SITTING).unwrap();
    let later = budget.sitting_page(at(900_001), SITTING).unwrap();
    assert_eq!((later.pages, later.rest_until), (1, None));

    let full = budget.sitting_page(at(1_800_000), SITTING).unwrap();
    assert_eq!(
        full.pages, 2,
        "a millisecond short of fifteen minutes counts on"
    );
    assert_eq!(full.rest_until, Some(at(1_800_000 + 60_000)));
}
