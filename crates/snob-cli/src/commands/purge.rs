use anyhow::Result;
use snob_core::doc::purge::Purged;
use snob_core::outcome::Outcome;
use snob_engine::Engine;
use snob_engine::api::{self, Who, Yes};
use snob_engine::foundations::exit::ExitError;
use snob_engine::foundations::sentences;
use snob_engine::platform::system;

use crate::cli::PurgeArgs;
use crate::ui;

pub async fn run(args: PurgeArgs, only: Option<&str>) -> Result<Outcome> {
    run_on(crate::front::engine(), args, only, ui::can_be_asked()).await
}

#[doc(hidden)]
pub async fn run_on(
    engine: &Engine,
    args: PurgeArgs,
    only: Option<&str>,
    someone_is_there: bool,
) -> Result<Outcome> {
    let who = only.map_or(Who::Nobody, |name| Who::Named(name.to_string()));
    let request = |dry_run: bool| api::accounts::purge::Request {
        only: only.map(str::to_string),
        dry_run,
    };
    let surveyed = crate::case::run_on::<api::accounts::Purge>(
        engine,
        who.clone(),
        false,
        None,
        request(true),
    )
    .await?;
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
    let purged = crate::case::run_on::<api::accounts::Purge>(
        engine,
        who,
        false,
        Some(Yes::Person),
        request(false),
    )
    .await?;
    finish(&purged, args.output.json)
}

fn whose(purged: &Purged) -> String {
    purged.account.as_ref().map_or_else(
        || "snob".to_string(),
        |account| sentences::label(account.pk, account.username.as_deref()),
    )
}

fn ask(args: &PurgeArgs, surveyed: &Purged, someone_is_there: bool) -> Result<Option<Outcome>> {
    let json = args.output.json;
    if json && (surveyed.text == Purged::NOTHING_STORED || args.dry_run) {
        crate::case::print_json(surveyed)?;
        return Ok(Some(Outcome::Ok));
    }
    if surveyed.text == Purged::NOTHING_STORED {
        crate::ui::say!("{}", Purged::NOTHING_STORED);
        report_the_binary();
        return Ok(Some(Outcome::Ok));
    }

    if !json {
        crate::ui::say!("This will delete, from this computer:");
        for line in &surveyed.removes {
            crate::ui::say!("  {line}");
        }
    }

    if args.dry_run {
        crate::ui::say!("\n{}", Purged::DRY_RUN);
        return Ok(Some(Outcome::Ok));
    }

    if !args.consent.yes && !someone_is_there {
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

    if !args.consent.yes && json {
        for line in &surveyed.removes {
            ui::info(&format!("  {line}"));
        }
    }
    if !args.consent.yes && !ui::confirm("\nDelete all of it?", false)? {
        if json {
            return Err(ExitError::new(Outcome::Interrupted, "nothing was deleted").into());
        }
        crate::ui::say!("Nothing was deleted.");
        return Ok(Some(Outcome::Interrupted));
    }

    Ok(None)
}

fn finish(purged: &Purged, json: bool) -> Result<Outcome> {
    if json {
        if purged.not_removed > 0 {
            return Err(ExitError::new(Outcome::Error, "some of it could not be removed").into());
        }
        crate::case::print_json(purged)?;
        return Ok(Outcome::Ok);
    }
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
        ui::info(&format!(
            "{}'s files are gone from this computer. Whether the underlying bytes can \
             still\nbe recovered from the disk is not something any program can decide; \
             full-disk\nencryption is what makes a deletion final.",
            whose(purged)
        ));
    }

    if purged.session_survived {
        ui::warn(
            "the stored session is still on this computer. Removing it is what this command \
             exists for, so treat the rest of this run as not done.",
        );
    } else if purged.session {
        ui::info(
            "\nThe session is still active on Instagram. To really close it, use\n\
             \"Active sessions\" in the app's settings.",
        );
    }

    if purged.account.is_none() {
        report_the_binary();
    }

    if purged.not_removed == 0 {
        Ok(Outcome::Ok)
    } else {
        Err(ExitError::new(Outcome::Error, "some of it could not be removed").into())
    }
}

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
