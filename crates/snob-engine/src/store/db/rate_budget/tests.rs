use super::*;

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
const TAU: i64 = 48_000;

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
    let (_, wait) = decide(tat, now + Duration::from_millis(3_600_000), T, TAU);
    assert_eq!(wait, 0);
}

#[test]
fn an_instant_in_the_past_does_not_grant_unlimited_budget() {
    let (tat, wait) = decide(EpochMs::new(1), EpochMs::new(1_000_000), T, TAU);
    assert_eq!(wait, 0);
    assert_eq!(tat, EpochMs::new(1_000_000 + T));
}

fn temp_budget() -> (tempfile::TempDir, SqliteRateBudget) {
    let tmp = tempfile::tempdir().unwrap();
    let paths =
        crate::store::paths::AppPaths::rooted_at(tmp.path()).account(snob_core::Pk::new(42));
    let _db = super::super::Store::open(&paths).unwrap();
    (tmp, SqliteRateBudget::open(&paths).unwrap())
}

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

#[test]
fn a_writes_wait_counts_the_read_buckets() {
    let (_tmp, b) = temp_budget();
    while b.reserve().unwrap().is_zero() {}
    assert!(b.write_wait().unwrap() > Duration::ZERO);
}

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

#[test]
fn a_write_spends_the_read_budget_as_well() {
    let (_tmp, b) = temp_budget();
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

fn read_at(b: &SqliteRateBudget, ago: Duration, accounts: u32) {
    b.conn()
        .execute(
            "INSERT INTO account_reads (at_ms, accounts) VALUES (?1, ?2)",
            params![now_ms().get() - ago.as_millis() as i64, accounts],
        )
        .unwrap();
}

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
    let earliest = Duration::from_secs(86_400) - started.elapsed() - Duration::from_secs(1);
    assert!(
        wait >= earliest && wait <= Duration::from_secs(86_400),
        "{wait:?}, at least {earliest:?}"
    );
}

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

#[test]
fn asking_about_accounts_spends_none() {
    let (_tmp, b) = temp_budget();
    for _ in 0..10 {
        b.accounts_wait(2_000).unwrap();
    }
    assert_eq!(b.accounts_left().unwrap(), 2_000);
}

#[test]
fn a_push_back_halves_the_ceiling() {
    let (_tmp, b) = temp_budget();
    b.spend_accounts(500).unwrap();
    assert_eq!(b.accounts_left().unwrap(), 1_500);

    b.start_cooldown("feedback_required", Duration::from_secs(60))
        .unwrap();
    assert_eq!(b.accounts_left().unwrap(), 500);
}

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

    assert!((15..=16).contains(&spent.pace.left), "{:?}", spent.pace);
    assert!(
        (1_995..=1_996).contains(&spent.daily.left),
        "{:?}",
        spent.daily
    );
    assert_eq!(spent.writes.left, 2);
    assert_eq!((spent.accounts_read, spent.accounts_left()), (36, 1_964));
}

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

    assert!(
        one.reserve().unwrap() > Duration::ZERO,
        "both connections should share one budget"
    );
}

const SITTING: SittingRule = SittingRule {
    pages: 2,
    rest: Duration::from_secs(60),
    idle: Duration::from_secs(900),
};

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
