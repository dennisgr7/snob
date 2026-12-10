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
use super::{Next, all, found, next_run, problems, problems_among, run_now, runs};
use crate::foundations::exit::ExitError;
use snob_core::outcome::Outcome;

/// How many of each automation's newest runs are listed.
pub const NEWEST_RUNS: usize = 5;

/// Every stored automation together with any unreadable entries.
pub struct AutomationsSnapshot {
    pub automations: Vec<Listed>,
    /// The editable automations, in the same order as `automations`.
    pub kept: Vec<Automation>,
    pub unreadable: Vec<String>,
    /// The same sentences, each file named from snob's own directories on
    /// and never by where they are on this computer: what an agent is told.
    pub unreadable_unplaced: Vec<String>,
}

/// What `AutomationsList` answers: the listing document every front prints or
/// hands to an agent, and the editable automations beside it for the app.
#[derive(Debug, Clone)]
pub struct ListedAutomations {
    pub document: doc::Automations,
    pub kept: Vec<Automation>,
}

impl std::ops::Deref for ListedAutomations {
    type Target = doc::Automations;

    fn deref(&self) -> &Self::Target {
        &self.document
    }
}

impl snob_core::doc::Document for ListedAutomations {
    const NAME: &'static str = "automations";

    fn to_json(&self) -> Value {
        self.document.to_json()
    }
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
    /// Whether anything runs it on its schedules now
    /// (`automations::scheduler_alive`).
    pub scheduler_alive: bool,
}

/// Reads every stored automation, its next due time, problems, and newest runs.
pub fn list(paths: &AppPaths, now: Epoch) -> Result<AutomationsSnapshot> {
    let kept = all(paths);
    let mut automations = Vec::with_capacity(kept.automations.len());
    for automation in &kept.automations {
        automations.push(Listed::of_among(paths, automation, &kept.automations, now)?);
    }
    let unreadable = kept.unreadable.iter().map(|e| printable(e)).collect();
    let unreadable_unplaced = kept
        .unreadable
        .iter()
        .map(|e| printable(&unplaced(paths, e)))
        .collect();
    Ok(AutomationsSnapshot {
        automations,
        kept: kept.automations,
        unreadable,
        unreadable_unplaced,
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

    /// [`AutomationsSnapshot::document`] as an agent is handed it: **no
    /// path on this computer**, a file that could not be read named from
    /// the configuration directory on.
    pub fn document_for_an_agent(&self) -> doc::Automations {
        doc::Automations {
            unreadable: self.unreadable_unplaced.clone(),
            ..self.document()
        }
    }

    /// The listing and the editable automations beside it, for a person.
    pub fn listed(&self) -> ListedAutomations {
        ListedAutomations {
            document: self.document(),
            kept: self.kept.clone(),
        }
    }

    /// The listing for an agent: no path on this computer and no raw
    /// automation definitions carried beside it.
    pub fn listed_for_an_agent(&self) -> ListedAutomations {
        ListedAutomations {
            document: self.document_for_an_agent(),
            kept: Vec::new(),
        }
    }
}

/// `sentence` with snob's configuration and data directories left out of
/// every path it names: `automations/<id>.json`, `watch.toml`.
fn unplaced(paths: &AppPaths, sentence: &str) -> String {
    let mut out = sentence.to_string();
    let mut dirs = [paths.config_dir(), paths.data_dir()];
    // The longer first, should one hold the other.
    dirs.sort_by_key(|dir| std::cmp::Reverse(dir.as_os_str().len()));
    for dir in dirs {
        let dir = dir.display().to_string();
        if dir.is_empty() {
            continue;
        }
        for sep in ['/', '\\'] {
            out = out.replace(&format!("{dir}{sep}"), "");
        }
        out = out.replace(&dir, "snob's directory");
    }
    out
}

/// The automation `id`, when it can run now: refused with what keeps it
/// from running, or that there is none, **from files alone**. Where the
/// caller reads the refusal, rather than in the run's log.
pub fn ready(paths: &AppPaths, id: &str) -> Result<Automation> {
    let automation = named(paths, id)?;
    if let Some(problem) = problems(paths, &automation).first() {
        return Err(ExitError::new(Outcome::Error, cannot_run(&automation, problem)).into());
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
        let kept = all(paths).automations;
        Self::of_among(paths, automation, &kept, now)
    }

    fn of_among(
        paths: &AppPaths,
        automation: &Automation,
        kept: &[Automation],
        now: Epoch,
    ) -> Result<Self> {
        let problems = problems_among(automation, kept)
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
            scheduler_alive: super::scheduler_alive(paths, now),
        })
    }

    /// The automation as it is listed.
    pub fn document(&self) -> doc::Listed {
        doc::Listed {
            id: self.id.clone(),
            name: self.name.clone(),
            schedules: self.schedules.clone(),
            problems: self.problems.clone(),
            next: doc_next(self.next),
            scheduler_alive: self.scheduler_alive,
            runs: self.runs.iter().map(doc_run).collect(),
        }
    }

    pub fn json(&self) -> Value {
        snob_core::doc::json(&self.document())
    }
}

/// Converts a [`Next`] into its document shape.
pub(super) fn doc_next(next: Next) -> doc::Next {
    let (when, at) = match next {
        Next::Now => (doc::When::Now, None),
        Next::At(at) => (doc::When::At, Some(at)),
        Next::ByHand => (doc::When::ByHand, None),
        Next::Never => (doc::When::Never, None),
    };
    doc::Next { when, at }
}

/// Converts an [`AutomationRun`] into its document shape.
pub(super) fn doc_run(run: &AutomationRun) -> doc::Run {
    doc::Run {
        started_at: run.started_at,
        ended_at: run.ended_at,
        outcome: run.outcome.as_deref().map(printable),
        requests: run.requests,
        summary: printable(&run.summary),
        running: run.running,
        found: run
            .found
            .as_deref()
            .and_then(found::read)
            .map(|found| snob_core::doc::json(&found)),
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

/// Read by no code: it exists for the documents guard (`snob-core`'s
/// `tests/documents.rs`), which wants a sample beside every `impl Document`.
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    use snob_core::doc::Document as _;
    let listed = ListedAutomations {
        document: doc::listed(),
        kept: vec![Automation::new("abcd0000", "Nothing to do")],
    };
    vec![(ListedAutomations::NAME, listed.to_json())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::doc::Document as _;

    #[test]
    fn a_populated_automations_listing_serializes_to_the_contract_shape() {
        let listed = ListedAutomations {
            document: doc::listed(),
            kept: vec![Automation::new("abcd0000", "Nothing to do")],
        };
        assert_eq!(samples().len(), 1);
        assert_eq!(listed.to_json(), doc::listed().to_json());
        insta::assert_snapshot!(
            ListedAutomations::NAME,
            serde_json::to_string_pretty(&listed.to_json()).unwrap()
        );
    }

    fn listed(schedules: Vec<Spec>) -> Listed {
        Listed {
            id: "watch".into(),
            name: String::new(),
            schedules,
            problems: Vec::new(),
            next: Next::ByHand,
            runs: Vec::new(),
            scheduler_alive: false,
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

    /// **An agent is told of a file that could not be read with no path on
    /// this computer**; a person is told where it is.
    #[test]
    fn a_file_that_cannot_be_read_is_named_to_an_agent_with_no_path() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let dir = crate::store::automations::dir(&paths);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("abcd0000.json"), "not an automation").unwrap();
        std::fs::write(paths.config_dir().join("watch.toml"), "schema = \"two\"").unwrap();
        let listed = list(&paths, Epoch::new(1_000)).unwrap();
        assert_eq!(listed.unreadable.len(), 2, "{:?}", listed.unreadable);
        let root = tmp.path().display().to_string();
        assert!(
            listed
                .document()
                .unreadable
                .iter()
                .all(|said| said.contains(&root))
        );
        let told = listed.document_for_an_agent().unreadable;
        assert!(told.iter().all(|said| !said.contains(&root)), "{told:?}");
        assert!(
            told.iter().any(|said| said.starts_with("watch.toml")),
            "{told:?}"
        );
        assert!(
            told.iter().any(|said| said.contains("abcd0000.json")),
            "{told:?}"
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
