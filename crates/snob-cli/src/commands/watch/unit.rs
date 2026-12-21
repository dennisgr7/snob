use anyhow::Result;
use snob_core::doc::watch_unit::{Scheduler, UnitAsked, WatchUnit};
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

fn scheduler(kind: Kind) -> Scheduler {
    match kind {
        Kind::Systemd => Scheduler::Systemd,
        Kind::Cron => Scheduler::Cron,
        Kind::Launchd => Scheduler::Launchd,
        Kind::Schtasks => Scheduler::Schtasks,
    }
}

struct Told {
    json: bool,
    doc: WatchUnit,
}

impl Told {
    fn say(&mut self, line: String) {
        if !self.json {
            ui::say!("{line}");
        }
    }

    fn info(&mut self, line: &str) {
        if !self.json {
            ui::info(line);
        }
    }

    fn warn(&mut self, line: &str) {
        if self.json {
            self.doc.warnings.push(line.to_string());
        } else {
            ui::warn(line);
        }
    }

    fn done(self) -> Result<Outcome> {
        if self.json {
            crate::case::print_json(&self.doc)?;
        }
        Ok(Outcome::Ok)
    }
}

pub(super) fn unit(
    args: WatchUnitArgs,
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
) -> Result<Outcome> {
    let kind = args.kind.map_or_else(Kind::of_this_platform, Kind::from);
    let asked = if args.install {
        UnitAsked::Install
    } else if args.remove {
        UnitAsked::Remove
    } else if args.status {
        UnitAsked::Status
    } else {
        UnitAsked::Print
    };
    let mut told = Told {
        json: args.output.json,
        doc: WatchUnit::asked(scheduler(kind), asked),
    };
    if asked != UnitAsked::Print {
        if kind != Kind::of_this_platform() {
            anyhow::bail!(
                "this system's scheduler is the one installed into; print the others' units \
                 without --install, --remove or --status"
            );
        }
        let place = Place::of_this_user(paths.data_dir())?;
        match asked {
            UnitAsked::Install => install(
                &mut told,
                kind,
                &place,
                args.signed_out,
                secrets,
                paths,
                account,
            )?,
            UnitAsked::Remove => remove(&mut told, kind, &place)?,
            _ => status(&mut told, kind, &place, paths)?,
        }
        return told.done();
    }
    let exe = exe_to_name("print the unit again after an upgrade")?;
    let printed = service::render::printed(kind, &exe).trim_end().to_string();
    told.say(printed.clone());
    told.doc.unit = Some(printed);
    told.info(
        "The schedule stays in watch.toml: each run asks whether it is due, and one that is \
         not sends nothing. Add --account <name> before \"watch\" if this computer signs in \
         more than one account.",
    );
    warn_of_no_webhook(&mut told, paths);
    told.done()
}

fn exe_to_name(again: &str) -> Result<String> {
    let exe = exe::to_print(&format!(
        "a scheduler started from it stops working once an upgrade removes that directory; \
         {again}"
    ))?;
    let exe = exe.to_string_lossy().into_owned();
    service::fits_a_unit(&exe)?;
    Ok(exe)
}

fn warn_of_no_webhook(told: &mut Told, paths: &AppPaths) {
    let configured = watch_config::load(paths).ok().flatten();
    if configured.is_some_and(|config| config.webhook.is_none()) {
        told.warn(NO_WEBHOOK);
    }
}

fn install(
    told: &mut Told,
    kind: Kind,
    place: &Place,
    signed_out: bool,
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
) -> Result<()> {
    let exe = exe_to_name("install it again after an upgrade")?;
    let logon = if signed_out {
        Logon::SignedOut
    } else {
        Logon::SignedIn
    };
    let installed = service::install(kind, place, &exe, logon, &mut System)?;
    told.doc.installed = Some(true);
    told.doc.unchanged = Some(installed.unchanged);
    told.doc.started = Some(installed.started);
    told.doc.files = installed
        .files
        .iter()
        .map(|file| file.display().to_string())
        .collect();
    told.doc.notes.clone_from(&installed.notes);
    let what = match kind {
        Kind::Launchd => "The launch agent",
        Kind::Schtasks => "The scheduled task",
        _ => "The timer",
    };
    told.say(format!(
        "{what} {} it runs \"snob watch once --when-due\" every {} minutes, as you.",
        match (installed.unchanged, installed.started) {
            (true, _) => "was installed already:",
            (false, true) => "is installed and started:",
            (false, false) => "is installed:",
        },
        service::ASK_EVERY_MINUTES,
    ));
    for file in &installed.files {
        told.info(&format!("Wrote {}.", file.display()));
    }
    for note in &installed.notes {
        told.info(note);
    }
    if kind == Kind::Systemd
        && let Some(account) = account
        && let Ok(Some((_, Backend::Keyring))) = secrets.session_of(account).load_located()
    {
        told.warn(
            "your session is in the keyring, which a run started with nobody logged in cannot \
             open: sign in again with \"snob login --no-keyring\" if this computer runs it \
             logged out",
        );
    }
    if account.is_none() {
        told.warn(
            "nobody is signed in yet: sign in with \"snob login\" as this same user, or every \
             run will find no session",
        );
    }
    warn_of_no_webhook(told, paths);
    Ok(())
}

fn remove(told: &mut Told, kind: Kind, place: &Place) -> Result<()> {
    let removed = service::remove(kind, place, &mut System)?;
    if removed.removed.is_empty() && removed.left.is_empty() {
        told.say("Nothing to remove: no unit of snob's is installed.".to_string());
    }
    for gone in &removed.removed {
        told.say(format!("Removed {gone}."));
    }
    for left in &removed.left {
        if !told.json {
            ui::warn(&format!(
                "left {left} as it is: snob did not install it; remove it yourself if you no \
                 longer want it"
            ));
        }
    }
    told.doc.removed = removed.removed;
    told.doc.left = removed.left;
    Ok(())
}

fn status(told: &mut Told, kind: Kind, place: &Place, paths: &AppPaths) -> Result<()> {
    let state = service::status(kind, place, &mut System)?;
    if state.installed {
        let said = if state.said.is_empty() {
            String::new()
        } else {
            format!(" ({})", state.said.join(", "))
        };
        told.say(format!("Installed{said}."));
    } else if state.foreign {
        told.say(
            "Not installed by snob: a unit of the same name is there that snob did not write."
                .to_string(),
        );
    } else {
        told.say("Not installed. \"snob watch unit --install\" installs it.".to_string());
    }
    let last_asked = scheduler_last_asked(paths);
    match last_asked {
        Some(at) => told.say(format!(
            "A scheduler last asked whether a run is due on {}.",
            sentences::stored_on(at)
        )),
        None => told.say("No scheduler has asked whether a run is due yet.".to_string()),
    }
    told.doc.installed = Some(state.installed);
    told.doc.foreign = Some(state.foreign);
    told.doc.said = state.said;
    told.doc.scheduler_last_asked = last_asked;
    Ok(())
}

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

    #[test]
    fn the_document_names_each_scheduler_as_the_command_line_does() {
        use clap::ValueEnum;
        for typed in UnitKind::value_variants() {
            let named = serde_json::to_value(scheduler(Kind::from(*typed))).unwrap();
            assert_eq!(named, typed.to_possible_value().unwrap().get_name());
        }
    }
}
