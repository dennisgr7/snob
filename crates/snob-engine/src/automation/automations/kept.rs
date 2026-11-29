//! Listing stored automations and starting one on demand: **one that cannot
//! run is refused before anything is started** ([`ready`]), whichever front
//! asks.

use std::ffi::OsString;

use crate::store::db::shared::AutomationRun;
use crate::store::paths::AppPaths;
use anyhow::Result;
use serde_json::Value;
use snob_core::automation::{Automation, Problem};
use snob_core::doc::automations as doc;
use snob_core::model::printable;
use snob_core::watch::schedule::Spec;
use snob_core::{Epoch, Pk};

use super::run::{named, no_such};
use super::{Next, all, next_run, problems, problems_among, run_now, runs, said};
use crate::runtime::exit::{ExitCode, ExitError};

/// How many of each automation's newest runs are listed.
pub const NEWEST_RUNS: usize = 5;

/// Every stored automation together with any unreadable entries.
pub struct AutomationsSnapshot {
    pub automations: Vec<Listed>,
    pub unreadable: Vec<String>,
}

/// One automation as listed.
pub struct Listed {
    pub id: String,
    pub name: String,
    /// Its enabled triggers' schedules, as written.
    pub schedules: Vec<Spec>,
    pub problems: Vec<String>,
    pub next: Next,
    pub runs: Vec<AutomationRun>,
}

/// Reads every stored automation, its next due time, problems, and newest runs.
pub fn list(paths: &AppPaths, now: Epoch) -> Result<AutomationsSnapshot> {
    let kept = all(paths);
    let mut automations = Vec::with_capacity(kept.automations.len());
    for automation in &kept.automations {
        automations.push(Listed::of(paths, automation, now)?);
    }
    let unreadable = kept.unreadable.iter().map(|e| printable(e)).collect();
    Ok(AutomationsSnapshot {
        automations,
        unreadable,
    })
}

impl AutomationsSnapshot {
    /// The listing as every front prints, answers or draws it.
    pub fn document(&self) -> doc::Automations {
        doc::Automations {
            automations: self.automations.iter().map(Listed::document).collect(),
            unreadable: self.unreadable.clone(),
        }
    }
}

/// The automation `id`, when it can run now: refused with what keeps it
/// from running, or that there is none, **from files alone**. Where the
/// caller reads the refusal, rather than in the run's log.
pub fn ready(paths: &AppPaths, id: &str) -> Result<Automation> {
    let automation = named(paths, id)?;
    if let Some(problem) = problems(paths, &automation).first() {
        return Err(ExitError::new(ExitCode::Error, cannot_run(&automation, problem)).into());
    }
    Ok(automation)
}

/// What a person is asked before an agent starts a run of `id`.
pub fn question(id: &str) -> String {
    format!(
        "Run the automation \"{}\" now? It reads from Instagram with the consent you gave in \
         it and sends its report to its webhook.",
        printable(id)
    )
}

/// Starts a run of `id` now, out of this process, once [`ready`] has it:
/// as `account` when the call acts as one, with `flags` (the front's own
/// settings, after the engine's) ahead of it.
pub fn start(
    paths: &AppPaths,
    id: &str,
    account: Option<Pk>,
    flags: &[OsString],
) -> Result<doc::Started> {
    let automation = ready(paths, id)?;
    let mut globals: Vec<OsString> = Vec::new();
    if let Some(pk) = account {
        globals.extend(["--account".into(), pk.to_string().into()]);
    }
    globals.extend(flags.iter().cloned());
    run_now(paths, &automation.id, &globals)?;
    Ok(doc::Started {
        started: printable(&automation.id),
    })
}

/// Validates and starts an out-of-process run of `id` now, returning its
/// sanitized id.
pub fn start_automation(paths: &AppPaths, id: &str, globals: &[OsString]) -> Result<String> {
    let automation = ready(paths, id)?;
    run_now(paths, &automation.id, globals)?;
    Ok(printable(&automation.id))
}

/// Why [`start_automation`] would refuse a run of `id` among `kept`, the
/// automations a front holds, **in its words**: none when it is kept and
/// finished. Reads nothing and starts nothing.
pub fn refusal(id: &str, kept: &[Automation]) -> Option<String> {
    let Some(automation) = kept.iter().find(|automation| automation.id == id) else {
        return Some(no_such(id));
    };
    let problem = problems_among(automation, kept).into_iter().next()?;
    Some(cannot_run(automation, &problem))
}

fn cannot_run(automation: &Automation, problem: &Problem) -> String {
    format!(
        "\"{}\" cannot run: {}",
        printable(&automation.id),
        printable(&problem.to_string())
    )
}

impl Listed {
    pub fn of(paths: &AppPaths, automation: &Automation, now: Epoch) -> Result<Self> {
        let problems = problems(paths, automation)
            .iter()
            .map(|problem| printable(&problem.to_string()))
            .collect();
        let (next, _) = next_run(paths, automation, now)?;
        Ok(Self {
            id: printable(&automation.id),
            name: printable(&automation.name),
            schedules: automation.schedules().into_iter().map(shown).collect(),
            problems,
            next,
            runs: runs(paths, &automation.id, NEWEST_RUNS, now)?,
        })
    }

    /// The automation as it is listed.
    pub fn document(&self) -> doc::Listed {
        let (when, at) = match self.next {
            Next::Now => (doc::When::Now, None),
            Next::At(at) => (doc::When::At, Some(at)),
            Next::ByHand => (doc::When::ByHand, None),
            Next::Never => (doc::When::Never, None),
        };
        doc::Listed {
            id: self.id.clone(),
            name: self.name.clone(),
            schedules: self.schedules.clone(),
            problems: self.problems.clone(),
            next: doc::Next { when, at },
            runs: self
                .runs
                .iter()
                .map(|run| doc::Run {
                    started_at: run.started_at,
                    ended_at: run.ended_at,
                    outcome: run.outcome.as_deref().map(printable),
                    requests: run.requests,
                    summary: printable(&run.summary),
                    running: run.running,
                    found: run
                        .found
                        .as_deref()
                        .and_then(said::read)
                        .map(|found| snob_core::doc::json(&found)),
                })
                .collect(),
        }
    }

    pub fn json(&self) -> Value {
        snob_core::doc::json(&self.document())
    }
}

/// A schedule as written by a person, each word made printable.
pub fn shown(when: &Spec) -> Spec {
    let all = |words: &[String]| words.iter().map(|word| printable(word)).collect();
    Spec {
        on: all(&when.on),
        at: all(&when.at),
        months: all(&when.months),
        days: all(&when.days),
        cron: when.cron.as_deref().map(printable),
        ..when.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_refusal_is_said_in_the_words_a_start_refuses_with_and_reads_nothing() {
        let empty = Automation::new("empty", "Empty");
        let kept = [empty.clone()];
        assert_eq!(
            refusal("gone", &kept).as_deref(),
            Some("there is no automation \"gone\"")
        );
        let problem = problems_among(&empty, &kept)
            .into_iter()
            .next()
            .expect("an automation with no step is not finished");
        assert_eq!(
            refusal("empty", &kept),
            Some(format!("\"empty\" cannot run: {problem}"))
        );
    }

    #[test]
    fn a_run_that_went_quiet_is_listed_as_unfinished_in_json() {
        let mut listed = listed(Vec::new());
        listed.runs = vec![run(false, None)];
        let json = listed.json();
        assert_eq!(json["runs"][0]["running"], false);
        assert!(json["runs"][0]["found"].is_null());
    }

    #[test]
    fn what_a_run_found_is_listed_as_data_and_a_kind_unknown_as_null() {
        let found = |found: &str| {
            let mut listed = listed(Vec::new());
            let mut run = run(false, Some("ok"));
            run.found = Some(found.to_string());
            listed.runs = vec![run];
            listed.json()["runs"][0]["found"].clone()
        };
        let known = found(r#"[{"kind":"cannot_run"},{"kind":"failed","code":"error"}]"#);
        assert_eq!(known[0]["kind"], "cannot_run");
        assert_eq!(known[1]["kind"], "failed");
        assert_eq!(known[1]["code"], "error");
        assert!(found(r#"[{"kind":"from_a_newer_snob"}]"#).is_null());
    }
}
