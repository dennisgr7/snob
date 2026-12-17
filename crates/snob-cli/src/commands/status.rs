//! `snob status`: what is kept of the account and where it stands, sending
//! nothing. **The engine's use case** (`api::accounts::Status`): this file
//! prints its document with `--json`, or says it as text.

use std::time::Duration;

use anyhow::Result;
use snob_core::doc::mcp::AgentKind;
use snob_core::doc::status::{Act, Answers, Bucket, Found, Report};
use snob_core::model::printable;
use snob_core::outcome::Outcome;
use snob_core::{Epoch, EpochMs};
use snob_engine::agents::mcp_acts::{self, Via};
use snob_engine::api;
use snob_engine::api::Document;
use snob_engine::foundations::sentences;

use crate::cli::StatusArgs;
use crate::report;

/// Reports on the account this run acts as, and with `--json` and no section
/// named on the updater as well (`update::report`, read from its file).
pub async fn run(args: StatusArgs) -> Result<Outcome> {
    let report = crate::case::run::<api::accounts::Status>(
        api::accounts::status::Request {
            sections: args.sections(),
            update: !args.names_a_section(),
        },
        None,
    )
    .await?;
    // With no session to report on: the sentence on standard error with its
    // advice, and with `--json` every section asked for null beside the
    // error, as `whoami` gives every field with no session.
    if let Some(error) = &report.doc.error {
        eprintln!("{}. Run \"snob login\".", report::opening(&error.message));
    }
    if args.output.json {
        crate::case::print_json(&report)?;
    } else if report.doc.error.is_none() {
        crate::ui::say!("{}", format_text(&report));
    }
    // The account's state, whatever sections were printed: a script asks
    // "may I send" with any of them.
    Ok(report.outcome())
}

/// A line of the text form: the label padded to a column, then the value.
fn field(label: &str, value: &str) -> String {
    format!("{label:<10} {value}")
}

/// A line inside a section, indented under its heading.
fn row(label: &str, value: &str) -> String {
    format!("  {label:<14} {value}")
}

/// A length of time as a line of `status` says it: milliseconds under a
/// second, tenths of a second above.
fn took(wait: Duration) -> String {
    let ms = wait.as_millis();
    if ms < 1_000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", wait.as_secs_f64())
    }
}

/// A section read, when it was asked for.
fn read<T>(section: &Option<Option<T>>) -> Option<&T> {
    section.as_ref().and_then(Option::as_ref)
}

fn format_text(report: &Report) -> String {
    let found: &Found = &report.doc.found;
    let now = report.now;
    let mut blocks: Vec<Vec<String>> = Vec::new();
    if let Some(s) = read(&found.session) {
        let who = match &s.username {
            Some(name) => format!("@{} ({})", printable(name), s.pk),
            None => s.pk.to_string(),
        };
        let checked = match s.validated_at {
            Some(at) => format!("last checked {}", sentences::stored_on(at)),
            None => "never checked".to_string(),
        };
        blocks.push(vec![
            field("Account", &who),
            field(
                "Session",
                &format!(
                    "{}, kept in {}; {checked}",
                    match s.origin {
                        snob_core::session::SessionOrigin::Browser => {
                            "signed in through the browser"
                        }
                        snob_core::session::SessionOrigin::Paste => "pasted by hand",
                    },
                    match s.storage.as_str() {
                        "keyring" => "the system keyring",
                        _ => "a file",
                    }
                ),
            ),
        ]);
    }
    if let Some(b) = read(&found.budget) {
        blocks.push(vec![
            "Budget".to_string(),
            row(
                "Requests",
                &format!(
                    "{} now without a wait{}",
                    b.requests_now,
                    if b.requests_now == 0 {
                        format!(", the next {}", when(now, b.next_request_at))
                    } else {
                        String::new()
                    }
                ),
            ),
            row(
                "In a row",
                &format!(
                    "{} of {}{}",
                    b.pace.left,
                    b.pace.most,
                    free_again(now, &b.pace)
                ),
            ),
            row(
                "Today",
                &format!(
                    "{} of {}{}",
                    b.day.left,
                    b.day.most,
                    free_again(now, &b.day)
                ),
            ),
            row(
                "Writes",
                &format!(
                    "{} of {} in a row{}",
                    b.writes.left,
                    b.writes.most,
                    // Said only when the next one waits: on the write
                    // bucket, or on the reads a write pays as well.
                    if after(now, b.next_write_at) {
                        format!("; the next {}", when(now, b.next_write_at))
                    } else {
                        String::new()
                    }
                ),
            ),
            row(
                "Accounts read",
                &format!(
                    "{} of {} in the last 24 hours",
                    b.accounts_read, b.accounts_ceiling
                ),
            ),
        ]);
    }
    if let Some(answers) = read(&found.answers) {
        blocks.push(answers_text(answers));
    }
    if let Some(cooldown) = read(&found.cooldown) {
        let mut lines = vec!["Cooldown".to_string()];
        match &report.held {
            Some(said) => lines.push(format!("  {}", report::opening(said))),
            None => lines.push("  None; requests may go out".to_string()),
        }
        if let Some(last) = &cooldown.last {
            lines.push(row(
                "The last one",
                &format!(
                    "{} on {}, strike {}",
                    printable(&last.reason),
                    sentences::stored_on(last.set_at),
                    last.strikes
                ),
            ));
            if after(now, last.escalates_until) {
                lines.push(format!(
                    "  Another push-back before {} would be longer",
                    sentences::stored_on(last.escalates_until)
                ));
            }
        }
        blocks.push(lines);
    }
    if let Some(lists) = read(&found.lists) {
        let mut lines = vec!["Lists".to_string()];
        for (kind, list) in lists {
            let name = match kind.as_str() {
                "followers" => "Followers",
                "following" => "Following",
                other => other,
            };
            let stored = match list.members {
                Some(members) => format!(
                    "{members} stored {}",
                    list.taken_at
                        .map_or("earlier".to_string(), sentences::stored_on)
                ),
                None => "none stored".to_string(),
            };
            let counter = match (list.counter, list.polled_at) {
                (Some(n), Some(at)) => {
                    format!("; the counter said {n} {}", sentences::stored_on(at))
                }
                _ => String::new(),
            };
            let resume = if list.resumable {
                "; a walk is left to resume"
            } else {
                ""
            };
            lines.push(row(name, &format!("{stored}{counter}{resume}")));
        }
        blocks.push(lines);
    }
    if let Some(watch) = read(&found.watch) {
        let mut lines = vec!["Monitor".to_string()];
        if watch.last_runs.is_empty() {
            lines.push("  It has not run from this account".to_string());
        }
        for run in &watch.last_runs {
            lines.push(format!(
                "  {}  {} {}, {} requests, {} changes",
                sentences::label(run.pk, run.username.as_deref()),
                run.outcome.as_deref().unwrap_or("unfinished"),
                sentences::stored_on(run.at),
                run.requests,
                run.changes
            ));
        }
        blocks.push(lines);
    }
    if let Some(agents) = read(&found.agents) {
        let mut lines = vec!["Agents".to_string()];
        if agents.acts.is_empty() {
            lines.push("  Told yes to nothing through snob mcp in the last 24 hours".to_string());
        } else {
            lines.push(row(
                "Writes",
                &format!("{} in the last 24 hours", agents.writes),
            ));
        }
        for act in &agents.acts {
            lines.push(format!(
                "  {}  {}",
                sentences::stored_on(act.at),
                told_yes(act)
            ));
        }
        blocks.push(lines);
    }
    if found.jobs.is_some() {
        let mut lines = vec!["Jobs".to_string()];
        if report.jobs.is_empty() {
            lines.push("  No walk is running as a job".to_string());
        }
        for line in &report.jobs {
            lines.push(format!("  {line}"));
        }
        blocks.push(lines);
    }
    if let Some(waiting) = report.doc.update.as_ref().and_then(update_waiting) {
        blocks.push(vec![field("Update", &waiting)]);
    }
    blocks
        .iter()
        .map(|block| block.join("\n"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The release waiting, in the words of `snob update --status`: `None` when
/// none is.
fn update_waiting(update: &serde_json::Value) -> Option<String> {
    let available = update["available"].as_str()?;
    let staged = update["staged"]["version"].as_str() == Some(available);
    Some(match (staged, update["by_hand"].as_str()) {
        (true, _) => format!("snob {available} is downloaded and waiting to be applied"),
        (false, Some(command)) => format!("snob {available} is out; update with: {command}"),
        (false, None) => format!("snob {available} is out"),
    })
}

/// The answers of the day, as the text form says them.
fn answers_text(day: &Answers) -> Vec<String> {
    let mut lines = vec!["Answers".to_string()];
    if day.count == 0 {
        lines.push("  None from Instagram in the last 24 hours".to_string());
        return lines;
    }
    let refused = match day.refused {
        0 => String::new(),
        n => format!(", {n} refused"),
    };
    lines.push(row(
        "Last 24 hours",
        &format!("{}{refused}", report::count(day.count, "answer")),
    ));
    if let (Some(median), Some(p95), Some(slowest)) = (day.median_ms, day.p95_ms, day.slowest_ms) {
        lines.push(row(
            "Took",
            &format!(
                "{} at the median, {} or less for 95 in 100, {} the slowest",
                took(Duration::from_millis(median)),
                took(Duration::from_millis(p95)),
                took(Duration::from_millis(slowest))
            ),
        ));
    }
    if let Some(load) = &day.load {
        lines.push(row(
            "Load",
            &format!(
                "{} {}",
                printable(&load.value),
                sentences::stored_on(load.at)
            ),
        ));
    }
    lines.push(row(
        "Pace",
        &match day.slowing_ms {
            Some(floor) => format!(
                "slowed: the latest answers were slow, so a step lasts at least {}",
                took(Duration::from_millis(floor))
            ),
            None => "as usual: the latest answers were not slow".to_string(),
        },
    ));
    lines
}

/// Whether the moment `at`, to the second, is still to come at `now`.
fn after(now: EpochMs, at: Epoch) -> bool {
    at.get().saturating_mul(1_000) > now.get()
}

/// When a spent bucket lets the next one through, said after its count.
fn free_again(now: EpochMs, bucket: &Bucket) -> String {
    if bucket.left > 0 {
        String::new()
    } else {
        format!("; the next {}", when(now, bucket.free_at))
    }
}

/// "now", or the moment, which the document rounds up to its second.
fn when(now: EpochMs, at: Epoch) -> String {
    if after(now, at) {
        sentences::stored_on(at)
    } else {
        "now".to_string()
    }
}

/// One act an agent was told yes to, as a line: what, how the yes was
/// given, and through which client. Its names are the document's, already
/// printable. **The agent an OAuth grant names comes first**, as it was
/// checked; the name a client gave itself follows it, or stands alone over
/// standard input and output or with the key, where no grant names one.
fn told_yes(act: &Act) -> String {
    let who = act
        .target
        .username
        .as_deref()
        .map(|name| format!("@{name}"));
    let code = act.reel.as_ref().map(|reel| reel.code.as_str());
    let what = match (act.action.as_str(), &who, code) {
        ("mcp_settings", _, _) => "change the MCP server's settings".to_string(),
        ("flag_change", _, _) => "change the development flags".to_string(),
        ("app_settings", _, _) => "change the desktop app's settings".to_string(),
        ("recording_on", _, _) => "turn on snob's record of its own use".to_string(),
        ("recording_off", _, _) => "turn off snob's record of its own use".to_string(),
        (mcp_acts::SIGN_IN, _, _) => "started a sign-in as this account".to_string(),
        (verb, _, Some(code)) => format!("{verb} the reel {code}"),
        (verb @ ("follow" | "unfollow"), Some(who), None) => format!("{verb} {who}"),
        (list, Some(who), None) => format!("read {who}'s {}", printable(list)),
        (list, None, None) => format!("read your {}", printable(list)),
    };
    let how = match Via::parse(&act.via) {
        Some(Via::Form | Via::Elicitation) => "yes given in a form".to_string(),
        Some(Via::Chat) => "yes given in the chat".to_string(),
        Some(Via::Card) => "yes given on a card".to_string(),
        Some(Via::Allowed) => "allowed in what agents may do, no yes asked".to_string(),
        None if act.via == mcp_acts::BY_THE_PERSON => "the person signed in".to_string(),
        None => format!("yes given by {}", printable(&act.via)),
    };
    let agent = act.agent.map(|agent| match agent {
        AgentKind::Agent => "an agent",
        named => named.name(),
    });
    match (agent, &act.client) {
        (Some(agent), Some(client)) => format!("{what}, {how}, through {agent} ({client})"),
        (Some(agent), None) => format!("{what}, {how}, through {agent}"),
        (None, Some(client)) => format!("{what}, {how}, through {client}"),
        (None, None) => format!("{what}, {how}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::doc::status::{self as doc, Agents, Load, Reel, Target};

    fn args(flags: &[&str]) -> StatusArgs {
        use clap::Parser;
        let mut argv = vec!["snob", "status"];
        argv.extend_from_slice(flags);
        match crate::cli::Cli::parse_from(argv).command {
            crate::cli::Command::Status(args) => args,
            other => panic!("{other:?}"),
        }
    }

    /// The populated report with only `found` in it.
    fn with(found: Found) -> Report {
        let mut report = doc::reported();
        report.doc.found = found;
        report
    }

    /// No section named is every section; one named is that one alone.
    #[test]
    fn the_sections_are_all_of_them_or_the_ones_named() {
        let all = args(&[]).sections();
        assert!(all.session && all.budget && all.cooldown && all.lists && all.watch && all.agents);
        assert!(all.jobs && all.answers);
        let some = args(&["--budget", "--cooldown"]).sections();
        assert!(some.budget && some.cooldown);
        assert!(!some.session && !some.lists && !some.watch && !some.agents && !some.jobs);
        assert!(!some.answers);
        assert_eq!(args(&["--jobs"]).sections().names(), ["jobs"]);
        assert_eq!(args(&["--answers"]).sections().names(), ["answers"]);
    }

    /// Every section, said in its block, in order.
    #[test]
    fn every_section_is_said_in_its_block() {
        let text = format_text(&doc::reported());
        let headings: Vec<&str> = text
            .split("\n\n")
            .map(|block| block.lines().next().unwrap())
            .collect();
        assert_eq!(
            headings,
            [
                "Account    @me (42)",
                "Budget",
                "Answers",
                "Cooldown",
                "Lists",
                "Monitor",
                "Agents",
                "Jobs",
                field("Update", "snob 0.9.1 is out; update with: snob update").as_str()
            ],
            "{text}"
        );
        assert!(
            text.contains("pasted by hand, kept in the system keyring"),
            "{text}"
        );
        assert!(
            text.contains("  The account is in cooldown until"),
            "{text}"
        );
        assert!(text.contains("rate_limit on "), "{text}");
        assert!(text.contains("244 stored "), "{text}");
        assert!(text.contains("; a walk is left to resume"), "{text}");
        assert!(text.contains("@someone  ok "), "{text}");
        assert!(text.contains("  j0123456789ABCDEFGHJKMNPQRS"), "{text}");
    }

    /// A release waiting is said once the updater was read, and nothing is
    /// said with none waiting.
    #[test]
    fn a_release_waiting_is_said_in_a_line() {
        let mut staged = doc::an_update();
        staged["staged"] = serde_json::json!({ "at": 1, "at_iso": null, "version": "0.9.1" });
        assert_eq!(
            update_waiting(&staged).as_deref(),
            Some("snob 0.9.1 is downloaded and waiting to be applied")
        );
        let mut by_itself = doc::an_update();
        by_itself["by_hand"] = serde_json::Value::Null;
        assert_eq!(
            update_waiting(&by_itself).as_deref(),
            Some("snob 0.9.1 is out")
        );
        let mut current = doc::an_update();
        current["available"] = serde_json::Value::Null;
        assert_eq!(update_waiting(&current), None);
        let mut report = with(Found::default());
        report.doc.update = Some(current);
        assert_eq!(format_text(&report), "");
    }

    /// The text says only what was asked for.
    #[test]
    fn the_text_says_the_sections_asked_for() {
        let budget = with(Found {
            budget: doc::populated_sections().budget,
            ..Found::default()
        });
        assert!(format_text(&budget).starts_with("Budget"));
        assert!(!format_text(&budget).contains("Cooldown"));
    }

    #[test]
    fn what_an_agent_was_told_yes_to_is_said_in_a_line() {
        let act = |action: &str,
                   target: Option<&str>,
                   reel: Option<&str>,
                   via: &str,
                   client: Option<&str>| Act {
            at: Epoch::new(1_773_575_700),
            action: action.into(),
            write: matches!(action, "follow" | "unfollow" | "like" | "unlike"),
            target: Target {
                pk: None,
                username: target.map(str::to_string),
            },
            reel: reel.map(|code| Reel { code: code.into() }),
            via: via.into(),
            client: client.map(str::to_string),
            agent: None,
        };
        let acts = vec![
            act("unfollow", Some("someone"), None, "chat", Some("test 0")),
            act("followers", Some("other"), None, "form", None),
            act("fans", None, None, "elicitation", Some("x")),
            act("like", None, Some("DAbCdEfGhIj"), "form", None),
        ];
        assert_eq!(
            told_yes(&acts[0]),
            "unfollow @someone, yes given in the chat, through test 0"
        );
        assert_eq!(
            told_yes(&acts[1]),
            "read @other's followers, yes given in a form"
        );
        assert_eq!(
            told_yes(&acts[2]),
            "read your fans, yes given in a form, through x"
        );
        assert_eq!(
            told_yes(&acts[3]),
            "like the reel DAbCdEfGhIj, yes given in a form"
        );
        assert_eq!(
            told_yes(&act("follow", Some("someone"), None, "card", None)),
            "follow @someone, yes given on a card"
        );
        assert_eq!(
            told_yes(&act("login", None, None, "person", Some("x"))),
            "started a sign-in as this account, the person signed in, through x"
        );
        assert_eq!(
            told_yes(&act("login", None, None, "form", None)),
            "started a sign-in as this account, yes given in a form"
        );
        let granted = |agent, client: Option<&str>| Act {
            agent: Some(agent),
            ..act("follow", Some("someone"), None, "chat", client)
        };
        assert_eq!(
            told_yes(&granted(AgentKind::Grok, Some("grok-bot 1.0"))),
            "follow @someone, yes given in the chat, through Grok (grok-bot 1.0)"
        );
        assert_eq!(
            told_yes(&granted(AgentKind::Chatgpt, None)),
            "follow @someone, yes given in the chat, through ChatGPT"
        );
        assert_eq!(
            told_yes(&granted(AgentKind::Agent, Some("Codex 1.0"))),
            "follow @someone, yes given in the chat, through an agent (Codex 1.0)"
        );
        let text = format_text(&with(Found {
            agents: Some(Some(Agents { writes: 2, acts })),
            ..Found::default()
        }));
        assert!(text.starts_with("Agents\n"), "{text}");
        assert!(text.contains("2 in the last 24 hours"), "{text}");
    }

    /// The answers of the day, and the floor the latest of them put under
    /// a step, said in lines.
    #[test]
    fn the_answers_of_the_day_are_said_in_lines() {
        let day = Answers {
            count: 12,
            refused: 1,
            median_ms: Some(420),
            p95_ms: Some(3_200),
            slowest_ms: Some(3_400),
            via: None,
            load: Some(Load {
                value: "x-ig-capacity-level=3".into(),
                at: Epoch::new(1_773_575_700),
            }),
            slowing_ms: Some(6_400),
        };
        let text = format_text(&with(Found {
            answers: Some(Some(day.clone())),
            ..Found::default()
        }));
        assert!(text.starts_with("Answers\n"), "{text}");
        assert!(text.contains("12 answers, 1 refused"), "{text}");
        assert!(
            text.contains("420 ms at the median, 3.2 s or less"),
            "{text}"
        );
        assert!(text.contains("at least 6.4 s"), "{text}");

        let none = Answers {
            count: 0,
            slowing_ms: None,
            ..day
        };
        let text = format_text(&with(Found {
            answers: Some(Some(none)),
            ..Found::default()
        }));
        assert!(text.contains("None from Instagram"), "{text}");
    }

    /// A moment is "now" once its second has come, and said otherwise.
    #[test]
    fn a_moment_is_now_once_its_second_has_come() {
        let now = EpochMs::new(1_773_576_000_000);
        assert_eq!(when(now, Epoch::new(1_773_576_000)), "now");
        assert_eq!(when(now, Epoch::new(1_773_575_000)), "now");
        assert_ne!(when(now, Epoch::new(1_773_576_001)), "now");
    }
}
