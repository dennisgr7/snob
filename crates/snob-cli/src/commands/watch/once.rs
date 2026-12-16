//! `snob watch once`: one run of the monitor, by hand or on a timer.

use anyhow::Result;
use snob_core::Pk;
use snob_core::automation::{Started, WATCH_TOML};
use snob_core::outcome::Outcome;
use snob_engine::automation::automations::claim::{claim, claim_when_free};
use snob_engine::automation::automations::run::{Recorded, any_on_a_schedule, named};
use snob_engine::automation::monitor::RunTiming;
use snob_engine::automation::monitor::delivery::delivery_from;
use snob_engine::automation::monitor::posts::refuse_what_cannot_be_saved;
use snob_engine::automation::monitor::run::{power_is_back, settle_all, waits_for_power};
use snob_engine::automation::monitor::scheduled::{DueCheck, due_for as engine_due_for};
use snob_engine::automation::monitor::watched::watched_from;
use snob_engine::foundations::exit::ExitError;
use snob_engine::foundations::sentences;
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::local::watch_config::{self, WatchConfig};

use crate::cli::WatchOnceArgs;
use crate::report;
use crate::ui;

use super::run::{Printing, run_automation, run_due, run_viewers};
use super::schedule::names_no_schedule;
use super::webhook_given;

/// One run of the monitor: look, report, and remember having reported.
pub(super) async fn once(
    args: WatchOnceArgs,
    secrets: SecretStore,
    paths: &AppPaths,
    in_use: Option<Pk>,
) -> Result<Outcome> {
    settle_all(paths);
    if args.when_due {
        snob_engine::automation::automations::scheduler_asked(paths, snob_core::clock::now());
    }

    if let Some(id) = args.automation.clone().filter(|id| id != WATCH_TOML) {
        return by_id(args, &secrets, paths, in_use, &id).await;
    }

    let every_due = args.when_due && args.automation.is_none();
    // Held from before asking whether it is due until the run ends, so a
    // system timer and the app's own asking together run it once; a run by
    // hand waits for one going.
    let claimed = if args.when_due {
        claim(paths, WATCH_TOML)?
    } else {
        claim_when_free(paths, WATCH_TOML, "watch.toml").await?
    };
    let Some(_claim) = claimed else {
        if !args.when_due {
            return Ok(Outcome::Interrupted);
        }
        tracing::debug!("watch.toml's run is already going elsewhere");
        return if every_due {
            due_elsewhere(&args, &secrets, paths, in_use).await
        } else {
            Ok(Outcome::Ok)
        };
    };
    let configured = watch_config::load(paths)?;
    let began = snob_core::clock::now();
    let timing = if args.when_due {
        // A timer asks whether or not the monitor was ever set up: with no
        // schedule in `watch.toml` it has nothing due, and the automations
        // are still looked at. Only a run that named an account is told that
        // the schedule is missing.
        let monitor_has_no_schedule =
            every_due && args.target.is_none() && configured.as_ref().is_none_or(names_no_schedule);
        let due = if monitor_has_no_schedule {
            if !any_on_a_schedule(paths) {
                say_nothing_is_scheduled();
            }
            None
        } else {
            due_for(paths, configured.as_ref(), began)?
        };
        let Some(due_at) = due else {
            return if every_due {
                due_elsewhere(&args, &secrets, paths, in_use).await
            } else {
                Ok(Outcome::Ok)
            };
        };
        RunTiming::due(due_at, began, std::time::Duration::ZERO)
    } else {
        RunTiming::by_hand(began)
    };
    let delivery = delivery_from(
        &webhook_given(&args.delivery),
        configured.as_ref(),
        &secrets,
    )?;

    let watched = watched_from(args.target.clone(), configured.as_ref(), in_use);
    refuse_what_cannot_be_saved(&watched)?;

    if waits_for_power(paths, snob_core::clock::now()) {
        ui::warn(report::BATTERY_CRITICAL_HOLD);
        return Ok(Outcome::Interrupted);
    }
    power_is_back(paths);

    if let Some(delivery) = delivery.as_ref()
        && ui::can_be_asked()
    {
        for entry in watched
            .iter()
            .filter(|entry| entry.lists() && !entry.may_run_unattended())
        {
            if let Some(name) = entry.name() {
                ui::info(&report::sent_to(name, &delivery.destination));
            }
        }
    }

    let recorded = Recorded::start(paths, WATCH_TOML, began);
    let outcome = run_viewers(
        paths,
        &secrets,
        &watched,
        delivery.as_ref(),
        Printing::watched(args.output.json),
        !args.progress.no_progress,
        timing,
    )
    .await;
    if let Some(recorded) = recorded {
        recorded.finish_watch(&outcome);
    }
    let elsewhere = if every_due {
        due_elsewhere(&args, &secrets, paths, in_use).await
    } else {
        Ok(Outcome::Ok)
    };

    ui::info(&format!(
        "{} - {}",
        sentences::stored_on(snob_core::clock::now()),
        report::count(outcome.spent, "request")
    ));

    if let Some(e) = outcome.failed {
        return Err(e);
    }
    if outcome.code == Outcome::Ok && delivery.as_ref().is_some_and(|d| d.left_undelivered()) {
        return Err(ExitError::new(
            Outcome::Error,
            "the run went through, but a report did not reach the webhook; it stays queued \
             for the next run, unless it was given up on as said above",
        )
        .with_reason("not_delivered")
        .into());
    }

    let elsewhere = elsewhere?;
    Ok(if outcome.code == Outcome::Ok {
        elsewhere
    } else {
        outcome.code
    })
}

/// `--automation <id>`: one run of an automation made in the app, by hand,
/// or when `--when-due` finds it due.
async fn by_id(
    args: WatchOnceArgs,
    secrets: &SecretStore,
    paths: &AppPaths,
    in_use: Option<Pk>,
    id: &str,
) -> Result<Outcome> {
    use snob_engine::automation::automations::{Next, next_run};

    let automation = named(paths, id)?;
    let claimed = if args.when_due {
        claim(paths, id)?
    } else {
        claim_when_free(paths, id, &automation.name).await?
    };
    let Some(_claim) = claimed else {
        if args.when_due {
            tracing::debug!("already running elsewhere");
            return Ok(Outcome::Ok);
        }
        return Ok(Outcome::Interrupted);
    };
    if args.delivery.webhook.is_some()
        || !args.delivery.header.is_empty()
        || args
            .delivery
            .sign_with
            .as_ref()
            .is_some_and(|key| key.secret().is_some())
    {
        ui::warn(
            "an automation sends to its own webhook, so --webhook, --header and --sign-with do \
             nothing with --automation",
        );
    }
    let began = snob_core::clock::now();
    let timing = if args.when_due {
        match next_run(paths, &automation, began)? {
            (Next::Now, due_at) => RunTiming::due(due_at, began, std::time::Duration::ZERO),
            (Next::At(at), _) => {
                tracing::debug!(
                    "not due yet: the next run is on {}",
                    sentences::stored_on(at)
                );
                return Ok(Outcome::Ok);
            }
            (Next::ByHand, _) => {
                tracing::debug!("not due: it runs only when somebody runs it");
                return Ok(Outcome::Ok);
            }
            (Next::Never, _) => {
                return Err(anyhow::anyhow!(
                    "this automation never comes round: it is not finished, or nothing matches \
                     its schedules"
                ));
            }
        }
    } else {
        RunTiming::by_hand(began)
    };
    if waits_for_power(paths, snob_core::clock::now()) {
        ui::warn(report::BATTERY_CRITICAL_HOLD);
        return Ok(Outcome::Interrupted);
    }
    power_is_back(paths);
    let started = if args.when_due {
        Started::BySchedule
    } else {
        Started::ByHand
    };
    let summary = run_automation(
        paths,
        secrets,
        &automation,
        started,
        Printing::watched(args.output.json),
        !args.progress.no_progress,
        timing,
        in_use,
    )
    .await;
    ui::info(&format!(
        "{} - {}",
        sentences::stored_on(snob_core::clock::now()),
        report::count(summary.spent, "request")
    ));
    if let Some(e) = summary.failed {
        return Err(e);
    }
    Ok(summary.code)
}

async fn due_elsewhere(
    args: &WatchOnceArgs,
    secrets: &SecretStore,
    paths: &AppPaths,
    in_use: Option<Pk>,
) -> Result<Outcome> {
    let printing = Printing::watched(args.output.json);
    let ran = run_due(paths, secrets, printing, !args.progress.no_progress, in_use).await;
    let mut code = Outcome::Ok;
    let mut last: Option<anyhow::Error> = None;
    for summary in ran {
        if code == Outcome::Ok {
            code = summary.code;
        }
        if let Some(e) = summary.failed
            && let Some(earlier) = last.replace(e)
        {
            report::print_error(&earlier, printing.wording());
        }
    }
    match last {
        Some(e) => Err(e),
        None => Ok(code),
    }
}

/// What a person typing `--when-due` in a terminal is told when nothing is on
/// a schedule; a timer's journal is not told, it would get it 96 times a day.
fn say_nothing_is_scheduled() {
    use std::io::IsTerminal as _;
    let said = concat!(
        "Nothing is scheduled, so nothing is due. Run \"snob watch setup\", ",
        "or write a schedule in watch.toml, such as every = \"6h\"."
    );
    if std::io::stderr().is_terminal() {
        ui::info(said);
    } else {
        tracing::debug!("{said}");
    }
}

fn due_for(
    paths: &AppPaths,
    configured: Option<&WatchConfig>,
    now: snob_core::Epoch,
) -> Result<Option<Option<snob_core::Epoch>>> {
    match engine_due_for(paths, configured, now)? {
        DueCheck::Due { due_at } => Ok(Some(due_at)),
        DueCheck::NotDue { next_at } => {
            use std::io::IsTerminal as _;
            let said = format!(
                "Not due yet: the next run is on {}.",
                sentences::stored_on(next_at)
            );
            if std::io::stderr().is_terminal() {
                ui::info(&said);
            } else {
                tracing::debug!("{said}");
            }
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::watch::fixtures::{owed_long_ago, test_app};
    use snob_engine::fixtures;
    use snob_engine::local::watch_config::{AccountConfig, ConsentConfig};

    #[tokio::test]
    async fn a_webhook_the_run_refuses_still_lets_the_queue_settle() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let account = paths.account(snob_core::Pk::new(42));
        let now = snob_core::clock::now();
        let id = owed_long_ago(&account, now);

        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-refused-{}", std::process::id()));
        let args = WatchOnceArgs {
            delivery: crate::cli::WebhookArgs {
                webhook: Some("https://receiver.example/hook".to_string()),
                header: vec!["X-Snob-Source: homelab".to_string()],
                sign_with: None,
                heartbeat: false,
                webhook_format: None,
            },
            target: None,
            when_due: false,
            automation: None,
            output: crate::cli::StatusOutputArgs { json: false },
            progress: crate::cli::ProgressArgs { no_progress: true },
        };

        let refused = once(args, secrets, &paths, Some(account.pk())).await;
        assert!(refused.is_err());

        let app = test_app(&account, snob_core::Pk::new(42), "me");
        assert_eq!(
            fixtures::delivery_state(&app, id).unwrap().as_deref(),
            Some("expired")
        );
    }

    #[test]
    fn once_watches_the_accounts_the_file_lists() {
        let file = WatchConfig {
            schema: 1,
            every: Some(std::time::Duration::from_secs(6 * 3600)),
            accounts: vec![
                AccountConfig::lists_of("self".to_string(), None, None),
                AccountConfig::lists_of(
                    "friend".to_string(),
                    None,
                    Some(ConsentConfig {
                        agreed_at: snob_core::Epoch::new(1_700_000_000),
                    }),
                ),
            ],
            ..Default::default()
        };

        let watched = watched_from(None, Some(&file), None);
        let names: Vec<Option<&str>> = watched.iter().map(|w| w.name()).collect();
        assert_eq!(names, vec![None, Some("friend")]);
        assert!(watched.iter().all(|w| w.may_run_unattended()));

        let typed = watched_from(Some("friend".to_string()), Some(&file), None);
        assert_eq!(typed.len(), 1);
        assert!(typed[0].may_run_unattended());
    }
}
