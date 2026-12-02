//! Every command line the engine starts one of its own processes with
//! (`snob_engine::platform::system::exe::Work`) is one the command line
//! takes, and lands on the command it is for: built by the engine, parsed by
//! clap's grammar here, where the dependency points down.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use clap::Parser as _;
use snob_cli::cli::{Cli, Command, JobCommand, UpdaterCommand, WatchCommand};
use snob_engine::jobs::scan::ScanJob;
use snob_engine::platform::system::exe::Work;

/// What a process the engine starts may be handed ahead of its work: the
/// app's sandbox and the command line's own settings, as each passes them.
fn globals() -> Vec<Vec<OsString>> {
    let mut sets: Vec<Vec<&str>> = vec![
        vec![],
        vec!["--verbose"],
        vec!["--account", "42", "--no-keyring", "--strict-roots"],
    ];
    if cfg!(feature = "testing") {
        sets.push(vec!["--sandbox-root", "/srv/test root", "--verbose"]);
        sets.push(vec![
            "--account",
            "42",
            "--sandbox-root",
            "/srv/test root",
            "--ig-base-url",
            "http://127.0.0.1:9",
        ]);
    }
    sets.into_iter()
        .map(|set| set.into_iter().map(OsString::from).collect())
        .collect()
}

fn parsed(line: &[OsString]) -> Cli {
    Cli::try_parse_from(std::iter::once(OsString::from("snob")).chain(line.iter().cloned()))
        .unwrap_or_else(|e| panic!("{line:?} is no command snob takes: {e}"))
}

#[test]
fn every_worker_line_the_engine_writes_is_a_command_snob_takes() {
    let job_id = snob_engine::jobs::id::new(1_700_000_000_000)
        .unwrap()
        .to_string();
    let own_scan = ScanJob { target: None }.command();
    let their_scan = ScanJob {
        target: Some("someone".into()),
    }
    .command();
    let walk: Vec<String> = [
        "followers",
        "someone",
        "-y",
        "--format",
        "json",
        "--max-pages",
        "2",
    ]
    .map(String::from)
    .to_vec();
    let exe = Path::new("/opt/snob/bin/snob");

    let works = [
        Work::BrowserOwner,
        Work::JobStart {
            account: snob_core::Pk::new(42),
            started_by: "snob app",
            command: &own_scan,
        },
        Work::JobStart {
            account: snob_core::Pk::new(42),
            started_by: "snob app",
            command: &their_scan,
        },
        Work::JobRun { id: &job_id },
        Work::Walk {
            max_wait: None,
            command: &walk,
        },
        Work::Walk {
            max_wait: Some(Duration::from_secs(90)),
            command: &own_scan,
        },
        Work::AutomationRun { id: "a1" },
        Work::WhenDue,
        Work::UpdateFetch,
        Work::UpdateApply { exe },
    ];
    for globals in globals() {
        for work in works {
            // A job's start names the account itself, after the engine's
            // globals (`exe::globals`), which never carry one.
            if matches!(work, Work::JobStart { .. }) && globals.iter().any(|arg| arg == "--account")
            {
                continue;
            }
            let line = work.argv(globals.iter().cloned());
            assert!(line.starts_with(&globals), "{line:?}");
            let cli = parsed(&line);
            match (work, &cli.command) {
                (Work::BrowserOwner, Command::BrowserOwner) => {}
                (Work::JobStart { command, .. }, Command::Job(JobCommand::Start(start))) => {
                    assert_eq!(start.command, command, "{line:?}");
                    assert_eq!(start.started_by.as_deref(), Some("snob app"));
                    assert_eq!(cli.account.as_deref(), Some("42"));
                    assert!(cli.stop_when_stdin_closes);
                    // And the walk it starts is one a job may run.
                    snob_cli::jobs::argv::check(command).unwrap();
                }
                (Work::JobRun { id }, Command::Job(JobCommand::Run(run))) => {
                    assert_eq!(run.id, id);
                }
                (Work::Walk { max_wait, command }, walked) => {
                    assert!(
                        matches!(walked, Command::Followers(_) | Command::Scan(_)),
                        "{line:?}"
                    );
                    snob_cli::jobs::argv::check(command).unwrap();
                    assert!(cli.spend_alone && cli.stop_when_stdin_closes);
                    assert_eq!(cli.max_wait, max_wait, "{line:?}");
                }
                (Work::AutomationRun { id }, Command::Watch(watch)) => {
                    let Some(WatchCommand::Once(once)) = &watch.command else {
                        panic!("{line:?} is not watch once");
                    };
                    assert_eq!(once.automation.as_deref(), Some(id));
                }
                (Work::WhenDue, Command::Watch(watch)) => {
                    let Some(WatchCommand::Once(once)) = &watch.command else {
                        panic!("{line:?} is not watch once");
                    };
                    assert!(once.when_due && once.automation.is_none(), "{line:?}");
                }
                (Work::UpdateFetch, Command::Updater(UpdaterCommand::Fetch)) => {}
                (Work::UpdateApply { exe }, Command::Updater(UpdaterCommand::Apply(apply))) => {
                    assert_eq!(apply.exe, exe);
                }
                (work, command) => panic!("{work:?} landed on {command:?}"),
            }
        }
    }
}
