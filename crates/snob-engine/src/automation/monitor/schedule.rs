//! The schedule, from a given specification or from `watch.toml`.

use crate::store::config::WatchConfig;
use anyhow::Result;
pub use snob_core::watch::schedule::calendar_from;
use snob_core::watch::schedule::{Schedule, ScheduleError, Spec};

/// The schedule as written, before it is built: whichever of the two sources
/// won, in the words it was given in.
pub type When = Spec;

/// Resolves which source the schedule comes from.
///
/// **It chooses a source; it does not copy fields.**
pub fn when_from(given: &Spec, configured: Option<&WatchConfig>) -> When {
    let has_schedule = !given.names_none();

    // The schedule halves come as a set, so a flag does not merge into a
    // configured calendar — but the jitter is not one of those halves.
    let jitter = given.jitter.or_else(|| configured.and_then(|c| c.jitter));

    let mut when = match (has_schedule, configured) {
        (true, _) => given.clone(),
        (false, Some(config)) => config.spec(),
        (false, None) => When::default(),
    };
    when.jitter = jitter;
    when
}

/// Whether `config` names no schedule at all: no `every`, `at`, `on`,
/// `months`, `days` or `cron`.
pub fn names_no_schedule(config: &WatchConfig) -> bool {
    config.spec().names_none()
}

/// Builds the schedule from `given`, or the file, or explains what is
/// missing (`Spec::build`, the one place a schedule is built).
///
/// **A non-empty `given` replaces the configured schedule rather than merging
/// with it.**
pub fn schedule_from(given: &Spec, configured: Option<&WatchConfig>) -> Result<Schedule> {
    match when_from(given, configured).build() {
        Err(ScheduleError::Empty) => Err(anyhow::anyhow!(
            "how often should this run?\n\
             Run \"snob watch setup\" once, or say it here: \"--every 6h\", \
             \"--on mon,thu --at 09:00\", \"--days 1 --at 09:00\", or \
             \"--cron '0 9 * * 1,4'\"."
        )),
        built => Ok(built?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::monitor::test_fixtures::watch_toml;
    use snob_core::watch::schedule;
    use std::time::Duration;

    /// A typed jitter survives a schedule that came from the file.
    #[test]
    fn a_typed_jitter_survives_a_schedule_that_came_from_the_file() {
        let file = WatchConfig {
            schema: 1,
            at: vec!["09:00".to_string()],
            jitter: Some(Duration::from_secs(600)),
            ..Default::default()
        };

        let given = Spec {
            jitter: Some(Duration::ZERO),
            ..Default::default()
        };
        let when = when_from(&given, Some(&file));
        assert_eq!(
            when.jitter,
            Some(Duration::ZERO),
            "the flag is what the user just typed"
        );
        assert_eq!(
            when.at,
            vec!["09:00".to_string()],
            "and the schedule still comes from the file"
        );

        let bare = when_from(&Spec::default(), Some(&file));
        assert_eq!(bare.jitter, Some(Duration::from_secs(600)));
    }

    /// A jitter in the file survives a typed schedule.
    #[test]
    fn a_configured_jitter_survives_a_schedule_that_was_typed() {
        let file = WatchConfig {
            schema: 1,
            at: vec!["09:00".to_string()],
            jitter: Some(Duration::ZERO),
            ..Default::default()
        };

        let typed = Spec {
            every: Some(Duration::from_secs(7200)),
            ..Default::default()
        };
        let when = when_from(&typed, Some(&file));

        assert_eq!(
            when.jitter,
            Some(Duration::ZERO),
            "the file said to turn it off, and nothing here said otherwise"
        );
        assert_eq!(
            when.every,
            Some(Duration::from_secs(7200)),
            "and the schedule halves still come as a set"
        );
        assert!(when.at.is_empty(), "the file's calendar does not merge in");
    }

    /// `every = "2w"` with `on = ["mon"]` is a fortnightly Monday schedule.
    #[test]
    fn one_monday_in_every_two_is_what_the_readme_says_it_is() {
        const MONDAY_0000: i64 = 1_786_924_800;
        const A_FORTNIGHT: i64 = 14 * 24 * 3600;

        let typed = Spec {
            every: Some(Duration::from_secs(A_FORTNIGHT as u64)),
            on: vec!["mon".to_string()],
            ..Default::default()
        };
        let schedule = schedule_from(&typed, None).expect("the README prints this one");

        let ran_at = snob_core::Epoch::new(MONDAY_0000 + 9 * 3600);
        assert_eq!(
            schedule::next_after(
                &schedule,
                Some(ran_at),
                ran_at + Duration::from_secs(60),
                &jiff::tz::TimeZone::UTC
            ),
            Some(ran_at + Duration::from_secs(A_FORTNIGHT as u64)),
            "a weekly grid with a fortnightly floor is one Monday in every two"
        );

        let file = watch_toml("every = \"2w\"\non = [\"mon\"]\n");
        assert_eq!(
            schedule_from(&Spec::default(), Some(&file))
                .map(|s| format!("{s:?}"))
                .map_err(|e| e.to_string()),
            Ok(format!("{schedule:?}")),
            "typed and configured have to be the same schedule"
        );
    }

    /// Every schedule field either source has reaches the schedule that runs.
    #[test]
    fn no_schedule_field_is_lost_between_a_source_and_the_run() {
        let file = WatchConfig {
            schema: 1,
            every: Some(Duration::from_secs(3_600)),
            at: vec!["09:00".to_string()],
            on: vec!["mon".to_string()],
            months: vec!["jan".to_string()],
            days: vec!["15".to_string()],
            cron: Some("0 9 * * 1,4".to_string()),
            jitter: Some(Duration::from_secs(120)),
            webhook: None,
            accounts: vec![],
        };
        let from_file = when_from(&Spec::default(), Some(&file));
        assert_eq!(from_file.every, file.every);
        assert_eq!(from_file.at, file.at);
        assert_eq!(from_file.on, file.on);
        assert_eq!(from_file.months, file.months);
        assert_eq!(from_file.days, file.days);
        assert_eq!(from_file.cron, file.cron);
        assert_eq!(from_file.jitter, file.jitter);

        assert_eq!(when_from(&Spec::default(), None), When::default());
    }
}
