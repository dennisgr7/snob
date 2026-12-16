//! What the command line tells the recorder of itself (docs/engine.md,
//! "Telemetry"): which process this is, the command and the flags worth
//! counting, **never a value**, and which streams were terminals. The one
//! file of the command line that maps its words to `snob_core::telemetry`.

use std::io::IsTerminal;
use std::time::Duration;

use clap::ArgMatches;
use clap::parser::ValueSource;
use snob_core::outcome::Outcome;
use snob_core::telemetry::{CliCommand, CliFlag, Event, Front, OfferAfter, Process, Role, Tty};
use snob_engine::local::paths::AppPaths;
use snob_engine::telemetry::{notice, offer};

use crate::cli::{Cli, Command, JobCommand, UpdaterCommand, WatchCommand};
use crate::report::Wording;

/// The flags worth counting, by clap's id for each, and what each counts as.
/// `path` and `output` are both `-o`.
const FLAGS: [(&str, CliFlag); 16] = [
    ("json", CliFlag::Json),
    ("format", CliFlag::Format),
    ("output", CliFlag::Output),
    ("path", CliFlag::Output),
    ("offline", CliFlag::Offline),
    ("yes", CliFlag::Yes),
    ("limit", CliFlag::Limit),
    ("max_pages", CliFlag::MaxPages),
    ("account", CliFlag::Account),
    ("max_wait", CliFlag::MaxWait),
    ("no_keyring", CliFlag::NoKeyring),
    ("verbose", CliFlag::Verbose),
    ("no_interactive", CliFlag::NoInteractive),
    ("dry_run", CliFlag::DryRun),
    ("download", CliFlag::Download),
    ("preview", CliFlag::Preview),
];

/// What a command line was: its command, and the flags of [`FLAGS`] typed
/// on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    pub command: Option<CliCommand>,
    pub flags: Vec<CliFlag>,
}

impl Used {
    /// `snob` typed with no command.
    pub fn nothing() -> Self {
        Self {
            command: Some(CliCommand::NoCommand),
            flags: Vec::new(),
        }
    }

    /// What `matches` says was typed.
    pub fn of(matches: &ArgMatches) -> Self {
        let mut names = Vec::new();
        let mut flags = typed(matches);
        let mut at = matches;
        while let Some((name, inner)) = at.subcommand() {
            names.push(name);
            flags.extend(typed(inner));
            at = inner;
        }
        flags.sort_unstable();
        flags.dedup();
        Self {
            command: command_named(&names),
            flags,
        }
    }
}

/// The flags of [`FLAGS`] typed at one level of a command line.
fn typed(matches: &ArgMatches) -> Vec<CliFlag> {
    matches
        .ids()
        .filter_map(|id| {
            let (_, flag) = FLAGS.iter().find(|(name, _)| *name == id.as_str())?;
            (matches.value_source(id.as_str()) == Some(ValueSource::CommandLine)).then_some(*flag)
        })
        .collect()
}

/// The token of the command named by `names`, a command and its
/// subcommands as clap spells them: joined by `_`, a hidden command by
/// what it is rather than how it is spelled. `None` for one the vocabulary
/// lacks, which `every_command_has_its_telemetry_name` holds to never.
pub fn command_named(names: &[&str]) -> Option<CliCommand> {
    let Some((first, rest)) = names.split_first() else {
        return Some(CliCommand::NoCommand);
    };
    let first = match *first {
        snob_engine::browser::owner::COMMAND => "browser_owner",
        snob_engine::platform::update::COMMAND => "updater",
        snob_engine::jobs::COMMAND => "job",
        name => name,
    };
    let joined = std::iter::once(first)
        .chain(rest.iter().copied())
        .collect::<Vec<_>>()
        .join("_")
        .replace('-', "_");
    CliCommand::parse(&joined)
}

/// What this process is, as the recorder is begun with: the server an
/// agent's client starts, a process the engine or a timer starts, or a
/// command a person typed.
pub fn process(cli: &Cli) -> Process {
    let role = match &cli.command {
        #[cfg(feature = "mcp")]
        Command::Mcp(args) if args.command.is_none() => {
            #[cfg(feature = "mcp-http")]
            let role = if args.listen.is_some() {
                Role::McpHttp
            } else {
                Role::Mcp
            };
            #[cfg(not(feature = "mcp-http"))]
            let role = Role::Mcp;
            return Process {
                front: Front::Mcp,
                role,
            };
        }
        Command::BrowserOwner => Role::BrowserOwner,
        Command::Updater(UpdaterCommand::Fetch) => Role::UpdateFetch,
        Command::Updater(UpdaterCommand::Apply(_)) => Role::UpdateApply,
        Command::Job(JobCommand::Start(_)) => Role::JobStart,
        Command::Job(JobCommand::Run(_)) => Role::JobRun,
        Command::Watch(args) => match &args.command {
            None => Role::Watch,
            Some(WatchCommand::Once(once)) if once.automation.is_some() => Role::AutomationRun,
            Some(WatchCommand::Once(once)) if once.when_due => Role::WatchOnce,
            _ => Role::Command,
        },
        // A job's walk: its supervisor reads its progress back as JSON.
        _ if cli.progress_json => Role::Walk,
        _ => Role::Command,
    };
    Process {
        front: Front::Cli,
        role,
    }
}

/// Whether a person reads this process's standard error as it runs: a
/// command typed at a terminal, answering in prose. Nothing is added to a
/// JSON answer's standard error, nor to a process nobody watches.
fn somebody_reads(process: &Process, wording: Wording) -> bool {
    process.role == Role::Command && wording == Wording::Prose && std::io::stderr().is_terminal()
}

/// How an export is suggested: what was recorded, where, and how to hand
/// it over.
const HAND_OVER: &str = "snob recorded what led to it on this computer only; \"snob telemetry \
                         export\" writes it to a file you can hand over.";

/// What a command a person typed says before it starts: the notice, once,
/// and an export waiting after a failure nobody saw or a crash, once on the
/// command line. **A mention, not an answer**: the offer stays for the app
/// until the person exports or it leaves the file (`offer`).
pub fn at_start(paths: &AppPaths, process: &Process, wording: Wording) {
    if !somebody_reads(process, wording) {
        return;
    }
    if notice::due(paths, Front::Cli) {
        crate::ui::info(notice::TEXT);
        notice::shown(paths, Front::Cli);
    }
    let what = match offer::due(paths, Front::Cli) {
        Some(OfferAfter::Unattended) => "A snob process nobody was watching failed.",
        Some(OfferAfter::Crash) => "snob stopped unexpectedly.",
        // A failure a person saw was suggested as it ended.
        Some(OfferAfter::Failure) | None => return,
    };
    crate::ui::info(&format!("{what} {HAND_OVER}"));
    offer::shown(paths, Front::Cli);
}

/// What a command a person typed says after its error, when the error is
/// worth an export and none was suggested in the last day: one line, on
/// standard error, in prose only. The offer it raised counts as shown on
/// the command line.
pub fn after_failure(error: &anyhow::Error, process: &Process, wording: Wording) {
    if somebody_reads(process, wording) && offer::suggest_after(error, Front::Cli) {
        crate::ui::info(
            "snob recorded what led to this on this computer only; \"snob telemetry export\" \
             writes it to a file you can hand over.",
        );
    }
}

/// Records what was typed and how it ended, `took` after it started, then
/// the end of the process, and waits briefly for it to be written.
pub fn finish(used: Used, outcome: Outcome, took: Duration) {
    if let Some(command) = used.command {
        snob_engine::telemetry::record(Event::Cli {
            command,
            flags: used.flags,
            tty: tty(),
            outcome,
            ms: u32::try_from(took.as_millis()).unwrap_or(u32::MAX),
        });
    }
    snob_engine::telemetry::finish(outcome);
}

/// Which of the standard streams are terminals.
pub fn tty() -> Tty {
    Tty {
        stdin: std::io::stdin().is_terminal(),
        stdout: std::io::stdout().is_terminal(),
        stderr: std::io::stderr().is_terminal(),
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    /// Every command and subcommand there is, as clap spells the path to it.
    fn paths(command: &clap::Command, above: &mut Vec<String>, found: &mut Vec<Vec<String>>) {
        let inner: Vec<&clap::Command> = command.get_subcommands().collect();
        let optional = !command.is_subcommand_required_set();
        if inner.is_empty() || optional {
            found.push(above.clone());
        }
        for sub in inner {
            if sub.get_name() == "help" {
                continue;
            }
            above.push(sub.get_name().to_string());
            paths(sub, above, found);
            above.pop();
        }
    }

    #[test]
    fn every_command_has_its_telemetry_name() {
        let mut found = Vec::new();
        paths(&Cli::command(), &mut Vec::new(), &mut found);
        // `snob` alone, which clap refuses and `main::no_command` answers.
        found.push(Vec::new());
        let mut named = Vec::new();
        for path in found {
            let names: Vec<&str> = path.iter().map(String::as_str).collect();
            let command = command_named(&names)
                .unwrap_or_else(|| panic!("`snob {}` has no telemetry name", names.join(" ")));
            named.push(command);
        }
        named.sort_unstable();
        let shared: Vec<_> = named.windows(2).filter(|w| w[0] == w[1]).collect();
        assert!(shared.is_empty(), "two commands share a name: {shared:?}");
        // Each token names a command of this build: a build without the
        // server has none of its commands.
        #[cfg(all(feature = "mcp", feature = "mcp-http"))]
        for command in CliCommand::ALL {
            assert!(
                named.contains(command),
                "{} names no command",
                command.as_str()
            );
        }
    }

    #[test]
    fn the_flags_typed_are_counted_and_never_their_values() {
        let matches = Cli::command()
            .try_get_matches_from([
                "snob",
                "--account",
                "someone",
                "followers",
                "--limit",
                "5",
                "-o",
                "list.json",
                "--format",
                "json",
            ])
            .unwrap_or_else(|e| panic!("{e}"));
        let used = Used::of(&matches);
        assert_eq!(used.command, Some(CliCommand::Followers));
        assert_eq!(
            used.flags,
            [
                CliFlag::Output,
                CliFlag::Limit,
                CliFlag::Account,
                CliFlag::Format
            ]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
        );
        let hidden = Cli::command()
            .try_get_matches_from(["snob", snob_engine::jobs::COMMAND, "run", "j1"])
            .map(|matches| Used::of(&matches).command);
        if let Ok(command) = hidden {
            assert_eq!(command, Some(CliCommand::JobRun));
        }
        assert_eq!(Used::nothing().command, Some(CliCommand::NoCommand));
    }
}
