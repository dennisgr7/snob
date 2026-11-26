//! Removes everything the tool has stored on this computer, confirming first
//! and formatting the outcome from [`snob_engine::runtime::purge`].

use anyhow::Result;
use snob_engine::platform::system;
use snob_engine::runtime::account::{self, Registry, Unresolved};
use snob_engine::runtime::exit::{ExitCode, ExitError};
use snob_engine::runtime::paths::AppPaths;
use snob_engine::runtime::purge::{
    Outcome, Plan, execute, purge_account, purge_everything, survey, survey_account,
    watch_references,
};
use snob_engine::runtime::secrets::SecretStore;
use snob_engine::runtime::sentences;

use crate::cli::PurgeArgs;
use crate::ui;

pub fn run(args: PurgeArgs, store: SecretStore, app_paths: &AppPaths) -> Result<ExitCode> {
    run_with(args, store, app_paths, ui::can_be_asked())
}

/// Split from [`run`] so a test can say whether anybody is there.
///
/// **The fourth argument is for tests only.**
#[doc(hidden)]
pub fn run_with(
    args: PurgeArgs,
    store: SecretStore,
    app_paths: &AppPaths,
    someone_is_there: bool,
) -> Result<ExitCode> {
    carry_out(
        args,
        &survey(&store, app_paths),
        &store,
        app_paths,
        someone_is_there,
    )
}

/// `purge --account`: one account's session, data and browser profile.
pub async fn run_for_account(
    args: PurgeArgs,
    store: SecretStore,
    app_paths: &AppPaths,
    name: &str,
) -> Result<ExitCode> {
    let account =
        account::named(name, &Registry::load(app_paths)?).map_err(Unresolved::into_error)?;
    if let Some(refs) = watch_references(app_paths, account.pk) {
        ui::warn(&format!(
            "{} of the accounts watch.toml watches name {} as their viewer; give them \
             another, or remove them, in {}",
            refs.count,
            account.label(),
            refs.config_path.display()
        ));
    }
    let pk = account.pk;
    let plan = survey_account(&store, app_paths, account);
    if let Some(code) = ask(&args, &plan, ui::can_be_asked())? {
        return Ok(code);
    }
    let outcome = purge_account(&plan, &store, app_paths, pk).await?;
    finish_outcome(&plan, outcome)
}

/// `purge` of everything, from the command line: what [`run`] does, with
/// every account's jobs stopped and the owner of the browsers asked to leave
/// between the question and the removal.
pub async fn run_everything(
    args: PurgeArgs,
    store: SecretStore,
    app_paths: &AppPaths,
) -> Result<ExitCode> {
    let plan = survey(&store, app_paths);
    if let Some(code) = ask(&args, &plan, ui::can_be_asked())? {
        return Ok(code);
    }
    let outcome = purge_everything(&plan, &store, app_paths).await?;
    finish_outcome(&plan, outcome)
}

/// Shows the plan, asks, and removes it.
fn carry_out(
    args: PurgeArgs,
    plan: &Plan,
    store: &SecretStore,
    app_paths: &AppPaths,
    someone_is_there: bool,
) -> Result<ExitCode> {
    match ask(&args, plan, someone_is_there)? {
        Some(code) => Ok(code),
        None => finish_outcome(
            plan,
            Outcome {
                jobs_stopped: 0,
                jobs_settled: true,
                failures: execute(plan, store, app_paths, || {}),
            },
        ),
    }
}

/// Shows the plan and asks: `Some` with the exit code when nothing is to be
/// removed (nothing there, a dry run, or a no), `None` to go on.
fn ask(args: &PurgeArgs, plan: &Plan, someone_is_there: bool) -> Result<Option<ExitCode>> {
    if plan.is_empty() {
        crate::ui::say!("There is nothing of snob's stored on this computer.");
        report_the_binary();
        return Ok(Some(ExitCode::Ok));
    }

    crate::ui::say!("This will delete, from this computer:");
    for line in plan.lines() {
        crate::ui::say!("  {line}");
    }

    if args.dry_run {
        crate::ui::say!("\nNothing was deleted (--dry-run).");
        return Ok(Some(ExitCode::Ok));
    }

    // With no terminal, `confirm` keeps its default without asking anything — and
    // the default here is no.
    if !args.consent.yes && !someone_is_there {
        // The shared refusal, which is where the exit code and the "advice in
        // the message, never on a hint" rule live.
        return Err(sentences::refuse_unattended(
            "nothing was deleted: it needs confirmation".to_string(),
            match &plan.only {
                Some(account) => format!(
                    "To delete it unattended, run \"snob purge --account {} --yes\".",
                    account.pk
                ),
                None => "To delete it unattended, run \"snob purge --yes\".".to_string(),
            },
        ));
    }

    // 130, as the exit codes promise for a confirmation not given and as
    // `follow` answers it: a script that asked for a purge and got a "no" has
    // not had its purge, and 0 said it had.
    if !args.consent.yes && !ui::confirm("\nDelete all of it?", false)? {
        crate::ui::say!("Nothing was deleted.");
        return Ok(Some(ExitCode::Interrupted));
    }

    Ok(None)
}

/// Prints the purge outcome and exits non-zero if anything failed to go.
fn finish_outcome(plan: &Plan, outcome: Outcome) -> Result<ExitCode> {
    if outcome.jobs_stopped > 0 {
        crate::ui::say!(
            "Stopped {} {} first.",
            outcome.jobs_stopped,
            if outcome.jobs_stopped == 1 {
                "job"
            } else {
                "jobs"
            }
        );
    }
    if !outcome.jobs_settled {
        ui::warn("a job did not stop in time; what it holds may not all go");
    }

    let failures = outcome.failures;
    if failures.is_empty() {
        crate::ui::say!("Done.");
        // Said rather than implied.
        let whose = plan
            .only
            .as_ref()
            .map_or_else(|| "snob".to_string(), |account| account.label());
        ui::info(&format!(
            "{whose}'s files are gone from this computer. Whether the underlying bytes can \
             still\nbe recovered from the disk is not something any program can decide; \
             full-disk\nencryption is what makes a deletion final."
        ));
    }
    for failure in &failures {
        ui::warn(&format!(
            "could not remove {}: {}",
            failure.what, failure.why
        ));
    }

    // The credential is the point of this command, so a refusal there is not
    // one more line in the warning list.
    let session_survived = failures.iter().any(|f| f.credential);
    if session_survived {
        ui::warn(
            "the stored session is still on this computer. Removing it is what this command \
             exists for, so treat the rest of this run as not done.",
        );
    } else if plan.session {
        // What logout says, for the same reason: nothing was closed on
        // Instagram's side, because closing it would be a write.
        ui::info(
            "\nThe session is still active on Instagram. To really close it, use\n\
             \"Active sessions\" in the app's settings.",
        );
    }

    // Uninstalling is what a whole purge is for; one account's is not.
    if plan.only.is_none() {
        report_the_binary();
    }

    if failures.is_empty() {
        Ok(ExitCode::Ok)
    } else {
        // A non-zero exit matters more than the wording here: whoever scripted
        // an uninstall needs to find out that part of it did not happen.
        Err(ExitError::new(ExitCode::Error, "some of it could not be removed").into())
    }
}

/// Says where the executable is, since this command deliberately leaves it.
fn report_the_binary() {
    let location = match system::exe::program() {
        Ok(path) => format!(
            "\nThe binary itself is still installed, at {}.",
            path.display()
        ),
        Err(_) => "\nThe binary itself is still installed.".to_string(),
    };
    ui::info(&format!(
        "{location}\nRemove it with whatever installed it, or delete that file."
    ));
}
