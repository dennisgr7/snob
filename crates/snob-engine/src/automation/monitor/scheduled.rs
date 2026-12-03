//! The scheduled loop, jitter, clock-jump handling, and interval seeds.

use std::future::Future;
use std::time::Duration;

use crate::store::config::WatchConfig;
use crate::store::db::shared::Shared;
use crate::store::paths::AppPaths;
use crate::store::secrets::SecretStore;
use anyhow::Result;
use snob_core::Epoch;
use snob_core::model::printable;
use snob_core::watch::schedule::{self, Due, Schedule};
use snob_ig::pace::CancelToken;

use super::RunTiming;
use super::run::{BATTERY_CRITICAL_HOLD, account_databases, power_is_back, waits_for_power};
use super::schedule::{names_no_schedule, schedule_from};
use crate::foundations::exit::ExitError;
use snob_core::outcome::Outcome;

/// The two nap ceilings [`nap_for`] chooses between.
pub const NAP_NEAR_SECS: i64 = 60;
pub const NAP_FAR_SECS: i64 = 5 * 60;

/// How far the clock may move between two turns of the loop and still be
/// ticking.
pub const CLOCK_JUMP_SECS: i64 = 2 * NAP_FAR_SECS;

// The two orderings the loop leans on, held where they cannot be argued
// with: the jump threshold sits clear above the longest nap (or every
// ordinary turn reads as a suspend), and no nap may cross the floor between
// runs (or the loop could sleep through one).
const _: () = assert!(CLOCK_JUMP_SECS > NAP_FAR_SECS);
const _: () = assert!(NAP_FAR_SECS < snob_core::watch::schedule::MIN_GAP_SECS);

/// Outcome of asking whether `watch.toml`'s schedule is due right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueCheck {
    Due { due_at: Option<Epoch> },
    NotDue { next_at: Epoch },
}

/// Checks whether the schedule in `watch.toml` says a run is owed at `now`,
/// recording the first look in `shared.db` so calendar schedules can measure
/// missed moments.
pub fn due_for(paths: &AppPaths, configured: Option<&WatchConfig>, now: Epoch) -> Result<DueCheck> {
    if configured.is_none_or(names_no_schedule) {
        return Err(anyhow::anyhow!(
            "how often should this run? --when-due takes the schedule from watch.toml, and it \
             names none.\nRun \"snob watch setup\", or write one in it, such as every = \"6h\"."
        ));
    }
    let schedule = schedule_from(&Default::default(), configured)?;
    let last_run = seed_for(paths, &schedule, now)?;
    let shared = Shared::open(paths)?;
    let asked_since = shared.ask_since(now)?;
    // The last run found no network (`automations::run::offline`): due again.
    if let Some(started) = shared.newest_run_offline(snob_core::automation::WATCH_TOML)?
        && last_run.is_none_or(|last| started >= last)
    {
        return Ok(DueCheck::Due {
            due_at: Some(started),
        });
    }
    let zone = jiff::tz::TimeZone::system();
    match schedule::due_asked_since(&schedule, last_run, asked_since, now, &zone) {
        Due::Now { .. } => Ok(DueCheck::Due {
            due_at: schedule::due_moment(&schedule, last_run, Some(asked_since), now, &zone),
        }),
        Due::At(at) => Ok(DueCheck::NotDue { next_at: at }),
        Due::Never => Err(anyhow::anyhow!(
            "this schedule can never come round: nothing matches it"
        )),
    }
}

/// Stays up and runs `run_tick` on `schedule` (and `run_due` between ticks)
/// until `cancel` stops it.
pub async fn run_loop<F, Fut, D, DFut>(
    paths: &AppPaths,
    secrets: &SecretStore,
    schedule: &Schedule,
    run_now: bool,
    cancel: &CancelToken,
    mut run_tick: F,
    mut run_due: D,
) -> Result<Outcome>
where
    F: FnMut(RunTiming) -> Fut,
    Fut: Future<Output = ()>,
    D: FnMut() -> DFut,
    DFut: Future<Output = bool>,
{
    let mut last_run = seed_for(paths, schedule, snob_core::clock::now())?;

    if run_now {
        let now = snob_core::clock::now();
        last_run = Some(now);
        run_tick(RunTiming::by_hand(now)).await;
    }

    // The moment being waited for, the number of runs it stands for, and the
    // due moment before jitter.
    let mut waiting_for: Option<(Epoch, u32, Option<Epoch>)> = None;
    // The previous time round's clock reading, which is how a clock that jumped
    // is told from one that ticked.
    let mut clock_was: Option<Epoch> = None;
    // Whether the run that is due is being held for a critical battery, so it
    // is said once rather than at every look.
    let mut waiting_for_power = false;

    loop {
        let now = snob_core::clock::now();

        // A clock that moved by more than a nap did not tick: it was corrected,
        // or the machine was suspended.
        if let Some(before) = clock_was
            && !(0..=CLOCK_JUMP_SECS).contains(&(now - before))
        {
            waiting_for = None;
        }
        clock_was = Some(now);

        let (wake_at, missed, due_at) = match waiting_for {
            Some(pending) => pending,
            None => {
                let zone = jiff::tz::TimeZone::system();
                let pending = match schedule::due(schedule, last_run, now, &zone) {
                    Due::Now { missed } => (
                        now,
                        missed,
                        schedule::due_moment(schedule, last_run, None, now, &zone),
                    ),
                    Due::Never => {
                        return Err(anyhow::anyhow!(
                            "this schedule can never come round: nothing matches it"
                        ));
                    }
                    Due::At(at) => (
                        schedule::wake_at(schedule, at, fastrand::f64(), &zone),
                        0,
                        Some(at),
                    ),
                };
                waiting_for = Some(pending);
                pending
            }
        };

        if now >= wake_at {
            if waits_for_power(paths, now) {
                if !waiting_for_power {
                    crate::foundations::host::warn(BATTERY_CRITICAL_HOLD);
                    waiting_for_power = true;
                }
                if cancel
                    .sleep_or_cancel(Duration::from_secs(NAP_NEAR_SECS.unsigned_abs()))
                    .await
                {
                    power_is_back(paths);
                    crate::foundations::host::info("Stopped.");
                    return Ok(Outcome::Interrupted);
                }
                continue;
            }
            if std::mem::take(&mut waiting_for_power) {
                power_is_back(paths);
            }
            if missed > 0 {
                crate::foundations::host::warn(&missed_warning(missed));
            }
            last_run = Some(now);
            waiting_for = None;
            let timing = RunTiming::due(due_at, now, schedule.jitter());

            run_tick(timing).await;
            crate::browser::owner::finish(secrets, paths).await;
            continue;
        }

        if run_due().await {
            continue;
        }

        let nap = nap_for(wake_at - now);
        if cancel.sleep_or_cancel(Duration::from_secs(nap)).await {
            crate::foundations::host::info("Stopped.");
            return Ok(Outcome::Interrupted);
        }
    }
}

/// Runs `run_due` every [`NAP_NEAR_SECS`] until `cancel` stops it (when
/// `watch.toml` names no schedule and only automations run on schedules).
pub async fn run_idle_loop<D, DFut>(cancel: &CancelToken, mut run_due: D) -> Result<Outcome>
where
    D: FnMut() -> DFut,
    DFut: Future<Output = ()>,
{
    loop {
        run_due().await;
        if cancel
            .sleep_or_cancel(Duration::from_secs(NAP_NEAR_SECS.unsigned_abs()))
            .await
        {
            crate::foundations::host::info("Stopped.");
            return Ok(Outcome::Interrupted);
        }
    }
}

/// The refusal a scheduled run raises for an account nobody confirmed.
pub fn refuse_unattended(name: &str) -> anyhow::Error {
    let shown = printable(name);
    ExitError::new(
        Outcome::Interrupted,
        format!(
            "reading @{shown}'s lists needs confirmation, and a scheduled run has nobody to \
             ask.\nRun \"snob watch setup\" to answer it once, or \"snob watch once {shown}\" \
             while you are here."
        ),
    )
    .into()
}

/// What the monitor says about the runs it was not running for.
pub fn missed_warning(missed: u32) -> String {
    if missed == 1 {
        "1 scheduled run was missed while this was not running. It is not replayed: there is \
         only one present state, so there is nothing to catch up on"
            .to_string()
    } else {
        format!(
            "{missed} scheduled runs were missed while this was not running. They are reported \
             as one: there is only one present state, so there is nothing to catch up on"
        )
    }
}

/// How long to sleep before looking at the clock again, given how far the next
/// run is.
pub fn nap_for(remaining: i64) -> u64 {
    const FAR: i64 = 10 * 60;
    let ceiling = if remaining > FAR {
        NAP_FAR_SECS
    } else {
        NAP_NEAR_SECS
    };
    remaining.clamp(1, ceiling) as u64
}

/// When the monitor last started a run, for any account: the latest across every
/// account's database, and the start every run writes in `shared.db` before its
/// work (`run::started`).
pub fn last_started(paths: &AppPaths) -> Result<Option<Epoch>> {
    let mut latest = Shared::read_existing(paths)?
        .map(|shared| shared.monitor_last_started())
        .transpose()?
        .flatten();
    for account in account_databases(paths) {
        let Some(store) = crate::store::db::Store::read_existing(&account)? else {
            continue;
        };
        latest = latest.max(crate::store::db::watch::last_started(store.conn())?);
    }
    Ok(latest)
}

/// The seed when the run log is empty: none on a calendar, `now` otherwise.
pub fn seed_last_run(schedule: &Schedule, now: Epoch) -> Option<Epoch> {
    (!schedule.is_on_a_calendar()).then_some(now)
}

/// What the loop starts its clock from, read-only.
pub fn seed_as_stored(paths: &AppPaths, schedule: &Schedule) -> Result<Option<Epoch>> {
    if let Some(recorded) = last_started(paths)? {
        return Ok(Some(recorded));
    }
    if schedule.is_on_a_calendar() {
        return Ok(None);
    }
    let shared = Shared::read_existing(paths)?;
    if let Some(seeded) = shared
        .as_ref()
        .map(|shared| shared.interval_seeded_at())
        .transpose()?
    {
        return Ok(seeded);
    }
    let mut kept_before = None;
    for account in account_databases(paths) {
        let Some(store) = crate::store::db::Store::read_existing(&account)? else {
            continue;
        };
        if let Some(at) = crate::store::db::watch::interval_seeded_at(store.conn())? {
            kept_before = Some(kept_before.map_or(at, |earliest: Epoch| earliest.min(at)));
        }
    }
    Ok(kept_before)
}

/// What the loop starts its clock from, persisting an interval seed on first
/// run so restarts do not reset the interval clock.
pub fn seed_for(paths: &AppPaths, schedule: &Schedule, now: Epoch) -> Result<Option<Epoch>> {
    if let Some(recorded) = last_started(paths)? {
        return Ok(Some(recorded));
    }
    let Some(invented) = seed_last_run(schedule, now) else {
        return Ok(None);
    };

    let shared = Shared::open(paths)?;
    if let Some(seeded) = shared.interval_seeded_at()? {
        return Ok(Some(seeded));
    }
    let mut kept_before = None;
    for account in account_databases(paths) {
        let Some(store) = crate::store::db::Store::open_existing(&account)? else {
            continue;
        };
        if let Some(at) = crate::store::db::watch::interval_seeded_at(store.conn())? {
            kept_before = Some(kept_before.map_or(at, |earliest: Epoch| earliest.min(at)));
        }
    }
    Ok(Some(shared.seed_interval(kept_before.unwrap_or(invented))?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::monitor::test_fixtures::known_account;
    use snob_core::Pk;

    #[test]
    fn the_nap_is_short_near_the_moment_and_long_far_from_it() {
        assert_eq!(nap_for(0), 1);
        assert_eq!(nap_for(-5), 1);
        assert_eq!(nap_for(30), 30);
        assert_eq!(nap_for(90), 60);
        assert_eq!(nap_for(10 * 60), 60);
        assert_eq!(nap_for(10 * 60 + 1), 5 * 60);
        assert_eq!(nap_for(6 * 3600), 5 * 60);
    }

    #[test]
    fn an_interval_measures_from_the_first_start_and_not_from_this_one() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let every = Schedule::every(Duration::from_secs(24 * 3_600)).unwrap();

        let first = seed_for(&paths, &every, Epoch::new(1_700_000_000)).unwrap();
        assert_eq!(first, Some(Epoch::new(1_700_000_000)));

        let second = seed_for(&paths, &every, Epoch::new(1_700_007_200)).unwrap();
        assert_eq!(second, first);
    }

    #[test]
    fn a_seed_an_account_kept_before_is_carried_over() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let every = Schedule::every(Duration::from_secs(24 * 3_600)).unwrap();
        for (pk, seeded) in [(42, 1_700_000_500), (43, 1_700_000_000)] {
            let store = crate::store::db::Store::open(&paths.account(Pk::new(pk))).unwrap();
            store
                .conn()
                .execute(
                    "INSERT INTO watch_state (key, value) VALUES ('interval_seeded_at', ?1)",
                    [seeded],
                )
                .unwrap();
        }

        assert_eq!(
            seed_for(&paths, &every, Epoch::new(1_700_007_200)).unwrap(),
            Some(Epoch::new(1_700_000_000))
        );
        assert_eq!(
            Shared::open(&paths).unwrap().interval_seeded_at().unwrap(),
            Some(Epoch::new(1_700_000_000))
        );
    }

    #[test]
    fn the_last_run_is_the_latest_across_every_account() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        for (pk, started) in [(42, 1_700_000_000), (43, 1_700_003_600)] {
            let pk = Pk::new(pk);
            let store = crate::store::db::Store::open(&paths.account(pk)).unwrap();
            known_account(&store, pk, "me", true);
            crate::store::db::watch::record_run(
                store.conn(),
                &crate::store::db::watch::Run {
                    account_pk: pk,
                    started_at: Epoch::new(started),
                    finished_at: Some(Epoch::new(started)),
                    requests: 0,
                    outcome: None,
                    changes: 0,
                    posts_skipped: None,
                    due_at: None,
                    began_at: None,
                },
            )
            .unwrap();
        }

        assert_eq!(
            last_started(&paths).unwrap(),
            Some(Epoch::new(1_700_003_600))
        );
    }

    #[test]
    fn a_run_that_recorded_nothing_still_moves_the_schedule_on() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let every = Schedule::every(Duration::from_secs(6 * 3_600)).unwrap();
        let started = Epoch::new(1_700_000_000);
        Shared::open(&paths)
            .unwrap()
            .monitor_started(started)
            .unwrap();

        assert_eq!(last_started(&paths).unwrap(), Some(started));
        let a_look_later = started + Duration::from_secs(15 * 60);
        let seed = seed_for(&paths, &every, a_look_later).unwrap();
        assert_eq!(seed, Some(started));
        assert!(matches!(
            schedule::due(&every, seed, a_look_later, &jiff::tz::TimeZone::UTC),
            schedule::Due::At(_)
        ));
    }

    /// A timer's run of `watch.toml` that found no network does not move the
    /// schedule on: the next look runs it again, and one that gets through
    /// moves it on as before.
    #[test]
    fn a_watch_toml_run_that_found_no_network_is_due_at_the_next_look() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let config = WatchConfig {
            schema: 1,
            every: Some(Duration::from_secs(6 * 3_600)),
            ..Default::default()
        };
        let started = Epoch::new(1_700_000_000);
        let shared = Shared::open(&paths).unwrap();
        shared.monitor_started(started).unwrap();
        let row = shared
            .record_automation_run(snob_core::automation::WATCH_TOML, started)
            .unwrap();
        let a_look_later = started + Duration::from_secs(15 * 60);
        assert!(matches!(
            due_for(&paths, Some(&config), a_look_later).unwrap(),
            DueCheck::NotDue { .. }
        ));
        shared.automation_run_offline(row).unwrap();
        assert_eq!(
            due_for(&paths, Some(&config), a_look_later).unwrap(),
            DueCheck::Due {
                due_at: Some(started)
            }
        );
        shared.monitor_started(a_look_later).unwrap();
        shared
            .record_automation_run(snob_core::automation::WATCH_TOML, a_look_later)
            .unwrap();
        assert!(matches!(
            due_for(
                &paths,
                Some(&config),
                a_look_later + Duration::from_secs(900)
            )
            .unwrap(),
            DueCheck::NotDue { .. }
        ));
    }

    #[test]
    fn a_recorded_run_wins_over_the_seed() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let pk = Pk::new(42);
        let store = crate::store::db::Store::open(&paths.account(pk)).unwrap();
        known_account(&store, pk, "me", true);
        crate::store::db::watch::record_run(
            store.conn(),
            &crate::store::db::watch::Run {
                account_pk: pk,
                started_at: Epoch::new(1_700_000_000),
                finished_at: Some(Epoch::new(1_700_000_000)),
                requests: 0,
                outcome: None,
                changes: 0,
                posts_skipped: None,
                due_at: None,
                began_at: None,
            },
        )
        .unwrap();

        let every = Schedule::every(Duration::from_secs(24 * 3_600)).unwrap();
        let at_nine = Schedule::calendar(&[], &[schedule::parse_time("09:00").unwrap()]).unwrap();
        for schedule in [every, at_nine] {
            assert_eq!(
                seed_for(&paths, &schedule, Epoch::new(1_700_007_200)).unwrap(),
                Some(Epoch::new(1_700_000_000)),
                "{schedule:?}"
            );
        }
    }

    #[test]
    fn a_calendar_is_not_seeded() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let at_nine = Schedule::calendar(&[], &[schedule::parse_time("09:00").unwrap()]).unwrap();

        assert_eq!(
            seed_for(&paths, &at_nine, Epoch::new(1_700_000_000)).unwrap(),
            None
        );
    }

    #[test]
    fn the_unattended_refusal_filters_the_name_in_both_slots() {
        let message = refuse_unattended("gh\u{1b}[2K\u{1b}[A").to_string();

        assert!(!message.chars().any(|c| c.is_control() && c != '\n'));
        assert_eq!(message.matches("gh[2K[A").count(), 2);
    }

    #[test]
    fn a_fresh_install_keeps_the_first_moment_its_calendar_names() {
        const MONDAY_0000: i64 = 1_786_924_800;
        let at = |secs: i64| Epoch::new(MONDAY_0000 + secs);

        let calendar = Schedule::cron("0 9 * * *").unwrap();
        let ten_to_nine = at(8 * 3600 + 50 * 60);

        assert_eq!(seed_last_run(&calendar, ten_to_nine), None);
        assert_eq!(
            schedule::due(&calendar, None, ten_to_nine, &jiff::tz::TimeZone::UTC),
            schedule::Due::At(at(9 * 3600))
        );

        let interval = Schedule::every(Duration::from_secs(6 * 3_600)).unwrap();
        assert_eq!(seed_last_run(&interval, ten_to_nine), Some(ten_to_nine));
    }

    #[test]
    fn the_missed_warning_reads_as_a_sentence_for_one() {
        let one = missed_warning(1);
        assert!(one.contains("1 scheduled run was missed"), "{one}");
        assert!(!one.contains("runs were"), "{one}");
        assert!(!one.contains("They are"), "{one}");

        let several = missed_warning(4);
        assert!(
            several.contains("4 scheduled runs were missed"),
            "{several}"
        );

        for text in [one, several] {
            assert!(text.contains("nothing to catch up on"), "{text}");
        }
    }
}
