//! `snob watch automations` and `snob watch start`: CLI listing and launch
//! wrappers over `snob_engine::automation::automations::kept`.

use anyhow::Result;
use serde_json::json;
use snob_engine::automation::automations::Next;
use snob_engine::automation::automations::kept::{Listed, list, start_automation};
use snob_engine::runtime::exit::ExitCode;
use snob_engine::runtime::paths::{AccountPaths, AppPaths};
use snob_engine::runtime::sentences;

use crate::cli::{Cli, WatchAutomationsArgs, WatchStartArgs};
use crate::ui;

/// Lists every automation.
pub fn automations(args: WatchAutomationsArgs, paths: &AppPaths) -> Result<ExitCode> {
    let snap = list(paths, snob_core::clock::now())?;

    if args.output.json {
        ui::say!(
            "{}",
            super::wire::json_line(&json!({
                "automations": snap.automations.iter().map(Listed::json).collect::<Vec<_>>(),
                "unreadable": snap.unreadable,
            }))
        );
        return Ok(ExitCode::Ok);
    }
    if snap.automations.is_empty() {
        ui::info("There is no automation: \"snob watch setup\" writes watch.toml.");
    }
    for automation in &snap.automations {
        for line in lines(automation) {
            ui::say!("{line}");
        }
    }
    for sentence in &snap.unreadable {
        ui::warn(&format!("Could not read an automation: {sentence}"));
    }
    Ok(ExitCode::Ok)
}

/// Starts a run of the automation `args.id` now, as the account this command
/// resolved, when any.
pub fn start(
    cli: &Cli,
    args: &WatchStartArgs,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
) -> Result<ExitCode> {
    let mut globals = Vec::new();
    if let Some(account) = account {
        globals.extend(["--account".into(), account.pk().to_string().into()]);
    }
    globals.extend(crate::jobs::argv::settings(cli)?);
    let id = start_automation(paths, &args.id, &globals)?;

    if args.output.json {
        ui::say!("{}", super::wire::json_line(&json!({ "started": id })));
    }
    ui::info(&format!(
        "Started a run of \"{id}\". \"snob watch automations\" shows how it went once it ends."
    ));
    Ok(ExitCode::Ok)
}

fn lines(listed: &Listed) -> Vec<String> {
    let mut lines = vec![if listed.name.is_empty() {
        listed.id.clone()
    } else {
        format!("{}  {}", listed.id, listed.name)
    }];
    lines.extend(listed.schedules.iter().map(|when| {
        let clauses = crate::report::schedule_clauses(when);
        if clauses.is_empty() {
            "  Runs on no schedule yet.".to_string()
        } else {
            format!("  Runs {}.", clauses.join(", "))
        }
    }));
    lines.push(format!(
        "  Next run: {}.",
        match listed.next {
            Next::Now => "due now".to_string(),
            Next::At(at) => sentences::stored_on(at),
            Next::ByHand => "only when started by hand".to_string(),
            Next::Never => "never".to_string(),
        }
    ));
    lines.extend(
        listed
            .problems
            .iter()
            .map(|problem| format!("  Cannot run: {problem}.")),
    );
    if let Some(run) = listed.runs.first() {
        let how = match (run.running, run.outcome.as_deref()) {
            (true, _) => "still running".to_string(),
            (false, Some(outcome)) => snob_core::model::printable(outcome),
            (false, None) => "did not finish".to_string(),
        };
        lines.push(format!(
            "  Last run: {}, {how}.",
            sentences::stored_on(run.started_at),
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Epoch;
    use snob_core::watch::schedule::Spec;
    use snob_engine::automation::AutomationRun;

    fn listed(schedules: Vec<Spec>) -> Listed {
        Listed {
            id: "watch".into(),
            name: String::new(),
            schedules,
            problems: Vec::new(),
            next: Next::ByHand,
            runs: Vec::new(),
        }
    }

    fn run(running: bool, outcome: Option<&str>) -> AutomationRun {
        AutomationRun {
            id: 1,
            automation: "watch".into(),
            started_at: Epoch::new(1_000),
            ended_at: outcome.map(|_| Epoch::new(1_060)),
            outcome: outcome.map(str::to_string),
            requests: 3,
            summary: String::new(),
            running,
            found: None,
        }
    }

    #[test]
    fn a_run_that_went_quiet_is_listed_as_unfinished_not_running() {
        let last_run = |run| {
            let mut listed = listed(Vec::new());
            listed.runs = vec![run];
            lines(&listed).pop().unwrap()
        };
        assert!(last_run(run(true, None)).ends_with(", still running."));
        assert!(last_run(run(false, None)).ends_with(", did not finish."));
        assert!(last_run(run(false, Some("rate_limited"))).ends_with(", rate_limited."));
    }

    #[test]
    fn each_schedule_is_a_line_and_an_empty_one_says_so() {
        let out = lines(&listed(vec![
            Spec {
                days: vec!["1".into(), "first mon".into()],
                months: vec!["jan".into(), "jul".into()],
                at: vec!["09:00".into()],
                ..Spec::default()
            },
            Spec::default(),
        ]));
        assert_eq!(
            out[1],
            "  Runs on the 1, first mon of the month, in jan, jul, at 09:00."
        );
        assert_eq!(out[2], "  Runs on no schedule yet.");
    }
}
