//! `snob watch unit`: what to give a scheduler, printed, or installed,
//! removed and asked after with `--install`, `--remove` and `--status`
//! (`snob_engine::platform::system::service`, where the units and their
//! installing live).
//!
//! **Every unit runs `snob watch once --when-due` every quarter of an hour**,
//! whatever the schedule is, and the run decides whether it is due
//! (`once::is_due`, the evaluator the scheduled mode sleeps on).

use anyhow::Result;
use snob_core::outcome::Outcome;
use snob_engine::automation::automations::scheduler_last_asked;
use snob_engine::foundations::sentences;
use snob_engine::local::paths::{AccountPaths, AppPaths};
use snob_engine::local::secrets::{Backend, SecretStore};
use snob_engine::local::watch_config;
use snob_engine::platform::system::exe;
use snob_engine::platform::system::service::{self, Kind, Logon, Place, System};

use crate::cli::{UnitKind, WatchUnitArgs};
use crate::ui;

impl From<UnitKind> for Kind {
    fn from(kind: UnitKind) -> Self {
        match kind {
            UnitKind::Systemd => Self::Systemd,
            UnitKind::Cron => Self::Cron,
            UnitKind::Launchd => Self::Launchd,
            UnitKind::Schtasks => Self::Schtasks,
        }
    }
}

pub(super) fn unit(
    args: WatchUnitArgs,
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
) -> Result<Outcome> {
    let kind = args.kind.map_or_else(Kind::of_this_platform, Kind::from);
    if args.install || args.remove || args.status {
        if kind != Kind::of_this_platform() {
            anyhow::bail!(
                "this system's scheduler is the one installed into; print the others' units \
                 without --install, --remove or --status"
            );
        }
        let place = Place::of_this_user(paths.data_dir())?;
        return if args.install {
            install(kind, &place, args.signed_out, secrets, paths, account)
        } else if args.remove {
            remove(kind, &place)
        } else {
            status(kind, &place, paths)
        };
    }
    let exe = exe_to_name("print the unit again after an upgrade")?;
    ui::say!("{}", service::render::printed(kind, &exe).trim_end());
    ui::info(
        "The schedule stays in watch.toml: each run asks whether it is due, and one that is \
         not sends nothing. Add --account <name> before \"watch\" if this computer signs in \
         more than one account.",
    );
    warn_of_no_webhook(paths);
    Ok(Outcome::Ok)
}

/// The path to snob a unit names, refused when no unit can carry it.
fn exe_to_name(again: &str) -> Result<String> {
    let exe = exe::to_print(&format!(
        "a scheduler started from it stops working once an upgrade removes that directory; \
         {again}"
    ))?;
    let exe = exe.to_string_lossy().into_owned();
    service::fits_a_unit(&exe)?;
    Ok(exe)
}

/// Warns when `watch.toml` names no webhook. A file that cannot be read is
/// `watch check`'s to explain.
fn warn_of_no_webhook(paths: &AppPaths) {
    let configured = watch_config::load(paths).ok().flatten();
    if configured.is_some_and(|config| config.webhook.is_none()) {
        ui::warn(NO_WEBHOOK);
    }
}

fn install(
    kind: Kind,
    place: &Place,
    signed_out: bool,
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
) -> Result<Outcome> {
    let exe = exe_to_name("install it again after an upgrade")?;
    let logon = if signed_out {
        Logon::SignedOut
    } else {
        Logon::SignedIn
    };
    let installed = service::install(kind, place, &exe, logon, &mut System)?;
    let what = match kind {
        Kind::Launchd => "The launch agent",
        Kind::Schtasks => "The scheduled task",
        _ => "The timer",
    };
    ui::say!(
        "{what} {} it runs \"snob watch once --when-due\" every {} minutes, as you.",
        match (installed.unchanged, installed.started) {
            (true, _) => "was installed already:",
            (false, true) => "is installed and started:",
            (false, false) => "is installed:",
        },
        service::ASK_EVERY_MINUTES,
    );
    for file in &installed.files {
        ui::info(&format!("Wrote {}.", file.display()));
    }
    for note in &installed.notes {
        ui::info(note);
    }
    // Logged out, Linux has no unlocked Secret Service: a session only the
    // keyring holds is out of the runs' reach.
    if kind == Kind::Systemd
        && let Some(account) = account
        && let Ok(Some((_, Backend::Keyring))) = secrets.session_of(account).load_located()
    {
        ui::warn(
            "your session is in the keyring, which a run started with nobody logged in cannot \
             open: sign in again with \"snob login --no-keyring\" if this computer runs it \
             logged out",
        );
    }
    if account.is_none() {
        ui::warn(
            "nobody is signed in yet: sign in with \"snob login\" as this same user, or every \
             run will find no session",
        );
    }
    warn_of_no_webhook(paths);
    Ok(Outcome::Ok)
}

fn remove(kind: Kind, place: &Place) -> Result<Outcome> {
    let removed = service::remove(kind, place, &mut System)?;
    if removed.removed.is_empty() && removed.left.is_empty() {
        ui::say!("Nothing to remove: no unit of snob's is installed.");
    }
    for gone in &removed.removed {
        ui::say!("Removed {gone}.");
    }
    for left in &removed.left {
        ui::warn(&format!(
            "left {left} as it is: snob did not install it; remove it yourself if you no \
             longer want it"
        ));
    }
    Ok(Outcome::Ok)
}

fn status(kind: Kind, place: &Place, paths: &AppPaths) -> Result<Outcome> {
    let state = service::status(kind, place, &mut System)?;
    if state.installed {
        let said = if state.said.is_empty() {
            String::new()
        } else {
            format!(" ({})", state.said.join(", "))
        };
        ui::say!("Installed{said}.");
    } else if state.foreign {
        ui::say!(
            "Not installed by snob: a unit of the same name is there that snob did not write."
        );
    } else {
        ui::say!("Not installed. \"snob watch unit --install\" installs it.");
    }
    match scheduler_last_asked(paths) {
        Some(at) => ui::say!(
            "A scheduler last asked whether a run is due on {}.",
            sentences::stored_on(at)
        ),
        None => ui::say!("No scheduler has asked whether a run is due yet."),
    }
    Ok(Outcome::Ok)
}

/// Said when `watch.toml` names no webhook.
const NO_WEBHOOK: &str = "watch.toml names no [webhook], so the reports these runs make are \
     printed where the scheduler keeps a run's output, if it keeps any, and \"snob watch diff\" \
     no longer shows them once a run has made them. Set one with \"snob watch setup\".";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_the_command_line_names_is_the_engine_s() {
        for (typed, kind) in [
            (UnitKind::Systemd, Kind::Systemd),
            (UnitKind::Cron, Kind::Cron),
            (UnitKind::Launchd, Kind::Launchd),
            (UnitKind::Schtasks, Kind::Schtasks),
        ] {
            assert_eq!(Kind::from(typed), kind);
        }
        assert!(NO_WEBHOOK.contains("[webhook]"));
    }
}
