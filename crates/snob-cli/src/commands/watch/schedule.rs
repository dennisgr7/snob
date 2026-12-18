//! The schedule, from the flags or from `watch.toml`.

use anyhow::Result;
use snob_core::watch::schedule::{Schedule, Spec};
use snob_engine::local::watch_config::WatchConfig;

use crate::cli::WatchRunArgs;
use crate::report;

pub(super) use snob_engine::automation::monitor::schedule::{
    When, calendar_from, names_no_schedule, schedule_from as engine_schedule_from,
    when_from as engine_when_from,
};

/// Resolves which source the schedule comes from.
pub(super) fn when_from(args: &WatchRunArgs, configured: Option<&WatchConfig>) -> When {
    engine_when_from(&of_args(args), configured)
}

/// Whether the command line names any part of a schedule (the jitter is
/// not one).
pub(super) fn typed_a_schedule(args: &WatchRunArgs) -> bool {
    !of_args(args).names_none()
}

/// The schedule as the command line wrote it.
fn of_args(args: &WatchRunArgs) -> Spec {
    Spec {
        cron: args.cron.clone(),
        at: args.at.clone(),
        on: args.on.clone(),
        months: args.months.clone(),
        days: args.days.clone(),
        every: args.every,
        jitter: args.jitter,
    }
}

/// Builds the schedule from the flags, or the file, or explains what is
/// missing.
pub(super) fn schedule_from(
    args: &WatchRunArgs,
    configured: Option<&WatchConfig>,
) -> Result<Schedule> {
    engine_schedule_from(&of_args(args), configured)
}

/// The opening line, so somebody starting this can see it understood them.
pub(super) fn describe_schedule(when: &When, schedule: &Schedule, now: bool) -> String {
    let parts = report::schedule_clauses(when);

    let mut line = format!("Running {}.", parts.join(", "));

    if let Some(sentence) = report::jitter_sentence(schedule.jitter()) {
        line.push(' ');
        line.push_str(&sentence);
    }
    if now {
        line.push_str(" Starting with one now.");
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Every schedule field on `WatchRunArgs` reaches `Spec`.
    #[test]
    fn no_schedule_field_is_lost_between_the_cli_flags_and_spec() {
        let typed = WatchRunArgs {
            every: Some(Duration::from_secs(7_200)),
            at: vec!["21:30".to_string()],
            on: vec!["thu".to_string()],
            months: vec!["jul".to_string()],
            days: vec!["last fri".to_string()],
            cron: Some("0 21 * * 4".to_string()),
            jitter: Some(Duration::from_secs(300)),
            ..Default::default()
        };
        let from_flags = when_from(&typed, None);
        assert_eq!(from_flags.every, typed.every);
        assert_eq!(from_flags.at, typed.at);
        assert_eq!(from_flags.on, typed.on);
        assert_eq!(from_flags.months, typed.months);
        assert_eq!(from_flags.days, typed.days);
        assert_eq!(from_flags.cron, typed.cron);
        assert_eq!(from_flags.jitter, typed.jitter);
    }
}
