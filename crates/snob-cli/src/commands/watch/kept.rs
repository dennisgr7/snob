//! `snob watch automations` and `snob watch start`: the use cases
//! `api::automations::AutomationsList` and `api::automations::AutomationStart`,
//! said for a person or printed as their documents.

use anyhow::Result;
use snob_core::doc::Document;
use snob_core::doc::automations::{Listed, When};
use snob_engine::api::{self, Call, Failure, UseCase, Who};
use snob_engine::foundations::exit::ExitCode;
use snob_engine::foundations::sentences;
use snob_engine::local::paths::{AccountPaths, AppPaths};

use crate::cli::{Cli, WatchAutomationsArgs, WatchStartArgs};
use crate::ui;

/// Runs `U` as `who`, drawing nothing.
async fn ran<U: UseCase>(who: Who, request: U::Request) -> Result<U::Out> {
    let call = Call {
        who,
        front: crate::front::front(false),
        yes: None,
        by: crate::front::by(),
    };
    crate::front::engine()
        .run::<U>(call, request)
        .await
        .map_err(Failure::into_error)
}

/// Lists every automation, as no account when none is chosen.
pub async fn automations(args: WatchAutomationsArgs, _paths: &AppPaths) -> Result<ExitCode> {
    let listed = ran::<api::automations::AutomationsList>(
        crate::front::who(),
        api::automations::list::Request {},
    )
    .await?;

    if args.output.json {
        ui::say!("{}", super::wire::json_line(&listed.to_json()));
        return Ok(ExitCode::Ok);
    }
    if listed.automations.is_empty() {
        ui::info("There is no automation: \"snob watch setup\" writes watch.toml.");
    }
    for automation in &listed.automations {
        for line in lines(automation) {
            ui::say!("{line}");
        }
    }
    for sentence in &listed.unreadable {
        ui::warn(&format!("Could not read an automation: {sentence}"));
    }
    Ok(ExitCode::Ok)
}

/// Starts a run of the automation `args.id` now, as the account this command
/// resolved, when any: **refused, with nothing started, when several are
/// signed in and none is chosen**, as the run itself would refuse.
pub async fn start(
    cli: &Cli,
    args: &WatchStartArgs,
    _paths: &AppPaths,
    account: Option<&AccountPaths>,
) -> Result<ExitCode> {
    let who = account.map_or_else(crate::front::who, |account| Who::Pk(account.pk()));
    let started = ran::<api::automations::AutomationStart>(
        who,
        api::automations::start::Request {
            id: args.id.clone(),
            // The engine was handed none of this run's settings.
            flags: crate::jobs::argv::settings(cli)?,
        },
    )
    .await?;

    if args.output.json {
        ui::say!("{}", super::wire::json_line(&started.to_json()));
    }
    ui::info(&format!(
        "Started a run of \"{}\". \"snob watch automations\" shows how it went once it ends.",
        started.started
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
        match (listed.next.when, listed.next.at) {
            (When::Now, _) => "due now".to_string(),
            (When::At, Some(at)) => sentences::stored_on(at),
            (When::ByHand, _) => "only when started by hand".to_string(),
            (When::Never | When::At, _) => "never".to_string(),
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
    use snob_core::doc::automations::{Next, Run};
    use snob_core::watch::schedule::Spec;

    fn listed(schedules: Vec<Spec>) -> Listed {
        Listed {
            id: "watch".into(),
            name: String::new(),
            schedules,
            problems: Vec::new(),
            next: Next {
                when: When::ByHand,
                at: None,
            },
            runs: Vec::new(),
        }
    }

    fn run(running: bool, outcome: Option<&str>) -> Run {
        Run {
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
        assert_eq!(out[3], "  Next run: only when started by hand.");
    }
}
