//! `snob purge`: everything snob keeps on this computer, or one account's,
//! removed by `api::accounts::Purge`: what goes is listed first, from the
//! use case's dry run, and the terminal asks before it goes.

use anyhow::Result;
use snob_core::doc::purge::Purged;
use snob_core::outcome::Outcome;
use snob_engine::Engine;
use snob_engine::api::{self, Call, Failure, Who, Yes};
use snob_engine::foundations::exit::ExitError;
use snob_engine::foundations::sentences;
use snob_engine::platform::system;

use crate::cli::PurgeArgs;
use crate::ui;

/// Purges `only`, the account `--account` names (never `SNOB_ACCOUNT`: a
/// purge is narrowed by a flag somebody typed), or everything.
pub async fn run(args: PurgeArgs, only: Option<&str>) -> Result<Outcome> {
    run_on(crate::front::engine(), args, only, ui::can_be_asked()).await
}

/// [`run`] on `engine`, with whether anybody is there to be asked.
///
/// **The last argument is for tests only.**
#[doc(hidden)]
pub async fn run_on(
    engine: &Engine,
    args: PurgeArgs,
    only: Option<&str>,
    someone_is_there: bool,
) -> Result<Outcome> {
    // With no account named it acts as none: a list of accounts that is
    // gone or damaged must not keep it from removing everything.
    let who = only.map_or(Who::Nobody, |name| Who::Named(name.to_string()));
    let call = |yes: Option<Yes>| Call {
        who: who.clone(),
        front: crate::front::front(false),
        yes,
        by: crate::front::by(),
    };
    let request = |dry_run: bool| api::accounts::purge::Request {
        only: only.map(str::to_string),
        dry_run,
    };
    let surveyed = engine
        .run::<api::accounts::Purge>(call(None), request(true))
        .await
        .map_err(Failure::into_error)?;
    if let (count @ 1.., Some(file)) = (surveyed.watched_as_viewer, &surveyed.watch_file) {
        ui::warn(&format!(
            "{count} of the accounts watch.toml watches name {} as their viewer; give them \
             another, or remove them, in {file}",
            whose(&surveyed),
        ));
    }
    if let Some(code) = ask(&args, &surveyed, someone_is_there)? {
        return Ok(code);
    }
    let purged = engine
        .run::<api::accounts::Purge>(call(Some(Yes::Person)), request(false))
        .await
        .map_err(Failure::into_error)?;
    finish(&purged)
}

/// How the account a purge is of is named to a person, or `snob` for
/// everything.
fn whose(purged: &Purged) -> String {
    purged.account.as_ref().map_or_else(
        || "snob".to_string(),
        |account| sentences::label(account.pk, account.username.as_deref()),
    )
}

/// Shows what goes and asks: `Some` with the exit code when nothing is to
/// be removed (nothing there, a dry run, or a no), `None` to go on.
fn ask(args: &PurgeArgs, surveyed: &Purged, someone_is_there: bool) -> Result<Option<Outcome>> {
    if surveyed.text == Purged::NOTHING_STORED {
        crate::ui::say!("{}", Purged::NOTHING_STORED);
        report_the_binary();
        return Ok(Some(Outcome::Ok));
    }

    crate::ui::say!("This will delete, from this computer:");
    for line in &surveyed.removes {
        crate::ui::say!("  {line}");
    }

    if args.dry_run {
        crate::ui::say!("\n{}", Purged::DRY_RUN);
        return Ok(Some(Outcome::Ok));
    }

    // With no terminal, `confirm` keeps its default without asking anything — and
    // the default here is no.
    if !args.consent.yes && !someone_is_there {
        // The shared refusal, which is where the exit code and the "advice in
        // the message, never on a hint" rule live.
        return Err(sentences::refuse_unattended(
            "nothing was deleted: it needs confirmation".to_string(),
            match &surveyed.account {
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
        return Ok(Some(Outcome::Interrupted));
    }

    Ok(None)
}

/// Prints how the purge went, what refused having been warned of as it
/// went, and exits non-zero if anything failed to go.
fn finish(purged: &Purged) -> Result<Outcome> {
    if purged.jobs_stopped > 0 {
        crate::ui::say!(
            "Stopped {} {} first.",
            purged.jobs_stopped,
            if purged.jobs_stopped == 1 {
                "job"
            } else {
                "jobs"
            }
        );
    }

    if purged.not_removed == 0 {
        crate::ui::say!("{}", purged.text);
        // Said rather than implied.
        ui::info(&format!(
            "{}'s files are gone from this computer. Whether the underlying bytes can \
             still\nbe recovered from the disk is not something any program can decide; \
             full-disk\nencryption is what makes a deletion final.",
            whose(purged)
        ));
    }

    // The credential is the point of this command, so a refusal there is not
    // one more line in the warning list.
    if purged.session_survived {
        ui::warn(
            "the stored session is still on this computer. Removing it is what this command \
             exists for, so treat the rest of this run as not done.",
        );
    } else if purged.session {
        // What logout says, for the same reason: nothing was closed on
        // Instagram's side, because closing it would be a write.
        ui::info(
            "\nThe session is still active on Instagram. To really close it, use\n\
             \"Active sessions\" in the app's settings.",
        );
    }

    // Uninstalling is what a whole purge is for; one account's is not.
    if purged.account.is_none() {
        report_the_binary();
    }

    if purged.not_removed == 0 {
        Ok(Outcome::Ok)
    } else {
        // A non-zero exit matters more than the wording here: whoever scripted
        // an uninstall needs to find out that part of it did not happen.
        Err(ExitError::new(Outcome::Error, "some of it could not be removed").into())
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
