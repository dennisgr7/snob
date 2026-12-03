//! The scheduled mode: `snob watch` with no subcommand.

use anyhow::Result;
use snob_core::Pk;
use snob_core::outcome::Outcome;
use snob_engine::automation::automations::claim::{already_running, claim};
use snob_engine::automation::automations::run::{Recorded, any_on_a_schedule};
use snob_engine::automation::monitor::RunTiming;
use snob_engine::automation::monitor::delivery::delivery_from;
use snob_engine::automation::monitor::posts::refuse_what_cannot_be_saved;
use snob_engine::automation::monitor::run::settle_all;
use snob_engine::automation::monitor::scheduled::{refuse_unattended, run_idle_loop, run_loop};
use snob_engine::automation::monitor::watched::{watched_from, watching_label};
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::local::watch_config;
use snob_engine::platform::system::interrupt;

use crate::cli::WatchRunArgs;
use crate::report;
use crate::ui;

use super::run::{Printing, run_due, run_viewers};
use super::schedule::{
    describe_schedule, names_no_schedule, schedule_from, typed_a_schedule, when_from,
};
use super::webhook_given;

/// Stays up and runs on a schedule until it is stopped.
pub(super) async fn scheduled(
    args: WatchRunArgs,
    secrets: SecretStore,
    paths: &AppPaths,
    in_use: Pk,
) -> Result<Outcome> {
    settle_all(paths);

    let configured = watch_config::load(paths)?;

    if !typed_a_schedule(&args)
        && args.target.is_none()
        && configured.as_ref().is_none_or(names_no_schedule)
        && any_on_a_schedule(paths)
    {
        ui::info(
            "Running the automations made in the app, each on its own schedule. Stop with Ctrl+C.",
        );
        let cancel = interrupt::install();
        let printing = Printing::unattended(args.output.json);
        let with_progress = !args.progress.no_progress;
        return run_idle_loop(&cancel, || async {
            run_the_due(&secrets, paths, printing, with_progress, in_use).await;
        })
        .await;
    }

    let schedule = schedule_from(&args, configured.as_ref())?;
    let watched = watched_from(args.target.clone(), configured.as_ref(), Some(in_use));
    let delivery = delivery_from(
        &webhook_given(&args.delivery),
        configured.as_ref(),
        &secrets,
    )?;
    refuse_what_cannot_be_saved(&watched)?;

    if let Some(unallowed) = watched.iter().find(|w| !w.may_run_unattended()) {
        return Err(refuse_unattended(unallowed.name().unwrap_or_default()));
    }

    ui::info(&format!(
        "Watching {}. {} Stop with Ctrl+C.",
        watching_label(&watched),
        describe_schedule(&when_from(&args, configured.as_ref()), &schedule, args.now),
    ));

    let cancel = interrupt::install();
    let printing = Printing::unattended(args.output.json);
    let with_progress = !args.progress.no_progress;
    let (held, entries, to) = (&secrets, &watched, delivery.as_ref());

    run_loop(
        paths,
        &secrets,
        &schedule,
        args.now,
        &cancel,
        |timing: RunTiming| async move {
            let _claim = match claim(paths, snob_core::automation::WATCH_TOML) {
                Ok(Some(claim)) => claim,
                Ok(None) => return ui::warn(&already_running("watch.toml")),
                Err(e) => return report::print_error(&e, printing.wording()),
            };
            let recorded =
                Recorded::start(paths, snob_core::automation::WATCH_TOML, timing.began_at);
            let summary =
                run_viewers(paths, held, entries, to, printing, with_progress, timing).await;
            if let Some(recorded) = recorded {
                recorded.finish_watch(&summary);
            }
            if let Err(e) = summary.into_result() {
                report::print_error(&e, printing.wording());
            }
        },
        || run_the_due(&secrets, paths, printing, with_progress, in_use),
    )
    .await
}

/// Runs the automations made in the app that are due, and says whether any
/// ran, which hands the browsers back to their owner.
async fn run_the_due(
    secrets: &SecretStore,
    paths: &AppPaths,
    printing: Printing,
    with_progress: bool,
    in_use: Pk,
) -> bool {
    let ran = run_due(paths, secrets, printing, with_progress, Some(in_use)).await;
    for summary in &ran {
        if let Some(e) = &summary.failed {
            report::print_error(e, printing.wording());
        }
    }
    if ran.is_empty() {
        return false;
    }
    snob_engine::browser::owner::finish(secrets, paths).await;
    true
}
