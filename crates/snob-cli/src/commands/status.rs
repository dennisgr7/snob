//! `snob status`: formats the account status snapshot from
//! [`snob_engine::status`] as text or JSON.

use anyhow::Result;
use serde_json::{Value, json};
use snob_core::EpochMs;
use snob_core::model::{ListKind, printable};
use snob_engine::exit::ExitCode;
use snob_engine::status::{Answered, Snapshot, Status};
use snob_store::paths::{AccountPaths, AppPaths};
use snob_store::secrets::SecretStore;
use snob_store::store::mcp_acts;
use snob_store::store::rate_budget::BucketState;

use crate::cli::StatusArgs;
use crate::report;

/// Reports on `account`, the account resolved for this run, and with `--json`
/// and no section named on the updater as well (`update::report`, read from its
/// file), `sandboxed` saying whether this run is a sandbox's.
pub fn run(
    args: StatusArgs,
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<AccountPaths>,
    sandboxed: bool,
) -> Result<ExitCode> {
    let viewer = crate::front::acting_as().map(|viewer| viewer.json());
    let status = snob_engine::status::read(
        secrets,
        paths,
        account.as_ref(),
        args.sections(),
        !args.names_a_section(),
        sandboxed,
    )?;

    let snapshot = match status {
        Status::NoSession { why, update } => {
            return no_session(&args, viewer, why, update);
        }
        Status::Ready(snapshot) => snapshot,
    };

    if args.output.json {
        let mut out = format_json(&snapshot);
        out["viewer"] = viewer.unwrap_or(Value::Null);
        if let Some(update) = snapshot.update {
            out["update"] = update;
        }
        crate::ui::say!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        crate::ui::say!("{}", format_text(&snapshot));
    }

    // The account's state, whatever sections were printed: a script asks
    // "may I send" with any of them.
    Ok(if snapshot.held.is_some() {
        ExitCode::RateLimited
    } else {
        ExitCode::Ok
    })
}

/// What is said with no session to report on, `why` being the reason: the
/// sentence on standard error with its advice, and with `--json` every
/// section asked for there and null, as `whoami` gives every field with no
/// session, beside the error.
fn no_session(
    args: &StatusArgs,
    viewer: Option<Value>,
    why: &str,
    update: Option<Value>,
) -> Result<ExitCode> {
    eprintln!("{}. Run \"snob login\".", report::opening(why));
    if args.output.json {
        let mut out = serde_json::Map::new();
        for key in args.sections().names() {
            out.insert(key.into(), Value::Null);
        }
        out.insert(
            "error".into(),
            json!({
                "code": ExitCode::NoSession.as_str(),
                "message": why,
            }),
        );
        out.insert("viewer".into(), viewer.unwrap_or(Value::Null));
        if let Some(update) = update {
            out.insert("update".into(), update);
        }
        crate::ui::say!("{}", serde_json::to_string_pretty(&Value::Object(out))?);
    }
    Ok(ExitCode::NoSession)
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
fn took(wait: std::time::Duration) -> String {
    let ms = wait.as_millis();
    if ms < 1_000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", wait.as_secs_f64())
    }
}

/// Every value a stable token or a number; moments in seconds, as `whoami`
/// gives them.
fn format_json(snapshot: &Snapshot) -> Value {
    let mut out = serde_json::Map::new();
    if snapshot.sections.session {
        out.insert(
            "session".into(),
            json!({
                "pk": snapshot.session.ds_user_id,
                "username": snapshot.session.username,
                "origin": snapshot.session.origin.as_str(),
                "storage": snapshot.storage,
                "created_at": snapshot.session.created_at,
                "validated_at": snapshot.session.validated_at,
            }),
        );
    }
    if snapshot.sections.budget {
        let b = &snapshot.budget;
        let bucket = |s: &BucketState| json!({ "left": s.left, "most": s.most, "free_at": s.free_at.to_epoch_not_before() });
        out.insert(
            "budget".into(),
            json!({
                "requests_now": b.requests_now(),
                "next_request_at": b.next_request_at().to_epoch_not_before(),
                "pace": bucket(&b.pace),
                "day": bucket(&b.daily),
                "writes": bucket(&b.writes),
                "next_write_at": b.next_write_at.to_epoch_not_before(),
                "accounts_read": b.accounts_read,
                "accounts_ceiling": b.accounts_ceiling,
                "accounts_left": b.accounts_left(),
            }),
        );
    }
    if snapshot.sections.answers {
        let day = &snapshot.answered.day;
        let ms = |wait: Option<std::time::Duration>| wait.map(|w| w.as_millis() as u64);
        out.insert(
            "answers".into(),
            json!({
                "count": day.answers,
                "refused": day.refused,
                "median_ms": ms(day.median),
                "p95_ms": ms(day.p95),
                "slowest_ms": ms(day.slowest),
                "via": day.via.map(snob_core::budget::Via::as_str),
                "load": day.load.as_ref().map(|(value, at)| json!({
                    "value": printable(value),
                    "at": at.to_epoch(),
                })),
                "slowing_ms": ms(snapshot.answered.slowing),
            }),
        );
    }
    if snapshot.sections.cooldown {
        let last = snapshot.budget.last_cooldown.as_ref().map(|c| {
            json!({
                "until": c.until.to_epoch_not_before(),
                "set_at": c.set_at.to_epoch(),
                "reason": c.reason,
                "strikes": c.strikes,
                "escalates_until": c.escalates_until().to_epoch_not_before(),
            })
        });
        let brake = snapshot
            .budget
            .brake
            .as_ref()
            .map(|b| json!({ "until": b.until.to_epoch_not_before(), "accounts": b.accounts }));
        out.insert(
            "cooldown".into(),
            json!({
                "active": snapshot.held.is_some(),
                "until": snapshot.held.map(EpochMs::to_epoch_not_before),
                "last": last,
                "brake": brake,
            }),
        );
    }
    if snapshot.sections.lists {
        let mut lists = serde_json::Map::new();
        for list in &snapshot.lists {
            lists.insert(
                list.kind.as_str().into(),
                json!({
                    "taken_at": list.latest.as_ref().and_then(|s| s.taken_at),
                    "members": list.latest.as_ref().map(|s| s.member_count),
                    "declared": list.latest.as_ref().and_then(|s| s.declared_count),
                    "resumable": list.resumable,
                    "counter": list.counter,
                    "polled_at": list.polled_at,
                }),
            );
        }
        out.insert("lists".into(), Value::Object(lists));
    }
    if snapshot.sections.watch {
        let runs: Vec<Value> = snapshot
            .runs
            .iter()
            .map(|(run, name)| {
                json!({
                    "pk": run.account_pk,
                    // Through `printable`, as every name somebody else
                    // chose is before it reaches a JSON reader.
                    "username": name.as_deref().map(printable),
                    "at": run.started_at,
                    "outcome": run.outcome.as_ref().map(|o| o.as_str()),
                    "requests": run.requests,
                    "changes": run.changes,
                })
            })
            .collect();
        out.insert("watch".into(), json!({ "last_runs": runs }));
    }
    if snapshot.sections.agents {
        // The name is the one the agent's call gave, as the server
        // checked it, and the client is the server's reduction of what
        // the client said; both through `printable` all the same.
        let acts: Vec<Value> = snapshot
            .acts
            .iter()
            .map(|act| {
                // A like names its reel by code, never an account.
                let code = reel_of(act);
                let username = match code {
                    Some(_) => None,
                    None => act.target_name.as_deref().map(printable),
                };
                json!({
                    "at": act.at.to_epoch(),
                    "action": act.action,
                    "write": act.is_write(),
                    "target": {
                        "pk": act.target_pk,
                        "username": username,
                    },
                    "reel": code.map(|code| json!({ "code": printable(code) })),
                    "via": act.via,
                    "client": act.client.as_deref().map(printable),
                })
            })
            .collect();
        out.insert(
            "agents".into(),
            json!({ "writes": snapshot.agent_writes(), "acts": acts }),
        );
    }
    if snapshot.sections.jobs {
        // What `snob jobs --json` says of each, narrowed to what a status
        // is asked for: what, since when, how far, and for whom.
        let running: Vec<Value> = snapshot
            .jobs
            .iter()
            .map(|seen| {
                let record = snob_engine::jobs::show::record(
                    seen,
                    snapshot.now.get(),
                    crate::jobs::argv::walk_of,
                );
                let mut kept = serde_json::Map::new();
                for key in [
                    "job_id",
                    "status",
                    "command",
                    "account",
                    "created_at",
                    "started_by",
                    "progress",
                    "eta_seconds",
                ] {
                    kept.insert(key.into(), record[key].clone());
                }
                Value::Object(kept)
            })
            .collect();
        out.insert("jobs".into(), json!({ "running": running }));
    }
    Value::Object(out)
}

fn format_text(snapshot: &Snapshot) -> String {
    let mut blocks: Vec<Vec<String>> = Vec::new();
    if snapshot.sections.session {
        let s = &snapshot.session;
        let who = match &s.username {
            Some(name) => format!("@{} ({})", printable(name), s.ds_user_id),
            None => s.ds_user_id.to_string(),
        };
        let checked = match s.validated_at {
            Some(at) => format!("last checked {}", snob_engine::sentences::stored_on(at)),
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
                    match snapshot.storage {
                        "keyring" => "the system keyring",
                        _ => "a file",
                    }
                ),
            ),
        ]);
    }
    if snapshot.sections.budget {
        let b = &snapshot.budget;
        blocks.push(vec![
            "Budget".to_string(),
            row(
                "Requests",
                &format!(
                    "{} now without a wait{}",
                    b.requests_now(),
                    if b.requests_now() == 0 {
                        format!(", the next {}", when(snapshot.now, b.next_request_at()))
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
                    free_again(snapshot.now, &b.pace)
                ),
            ),
            row(
                "Today",
                &format!(
                    "{} of {}{}",
                    b.daily.left,
                    b.daily.most,
                    free_again(snapshot.now, &b.daily)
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
                    if b.next_write_at > snapshot.now {
                        format!("; the next {}", when(snapshot.now, b.next_write_at))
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
    if snapshot.sections.answers {
        blocks.push(answers_text(&snapshot.answered));
    }
    if snapshot.sections.cooldown {
        let mut lines = vec!["Cooldown".to_string()];
        match snapshot.held {
            Some(until) => {
                let said = snob_engine::sentences::held_until(&snob_engine::app::Held {
                    until_ms: until,
                    braked: snapshot.braked.clone(),
                });
                lines.push(format!("  {}", report::opening(&said)));
            }
            None => lines.push("  None; requests may go out".to_string()),
        }
        if let Some(last) = &snapshot.budget.last_cooldown {
            lines.push(row(
                "The last one",
                &format!(
                    "{} on {}, strike {}",
                    printable(&last.reason),
                    snob_engine::sentences::stored_on(last.set_at.to_epoch()),
                    last.strikes
                ),
            ));
            if snapshot.now < last.escalates_until() {
                lines.push(format!(
                    "  Another push-back before {} would be longer",
                    snob_engine::sentences::stored_on(last.escalates_until().to_epoch())
                ));
            }
        }
        blocks.push(lines);
    }
    if snapshot.sections.lists {
        let mut lines = vec!["Lists".to_string()];
        for list in &snapshot.lists {
            let name = match list.kind {
                ListKind::Followers => "Followers",
                ListKind::Following => "Following",
            };
            let stored = match &list.latest {
                Some(s) => format!(
                    "{} stored {}",
                    s.member_count,
                    s.taken_at
                        .map_or("earlier".to_string(), snob_engine::sentences::stored_on)
                ),
                None => "none stored".to_string(),
            };
            let counter = match (list.counter, list.polled_at) {
                (Some(n), Some(at)) => {
                    format!(
                        "; the counter said {n} {}",
                        snob_engine::sentences::stored_on(at)
                    )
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
    if snapshot.sections.watch {
        let mut lines = vec!["Monitor".to_string()];
        if snapshot.runs.is_empty() {
            lines.push("  It has not run from this account".to_string());
        }
        for (run, name) in &snapshot.runs {
            let outcome = run.outcome.as_ref().map_or("unfinished", |o| o.as_str());
            lines.push(format!(
                "  {}  {outcome} {}, {} requests, {} changes",
                snob_engine::sentences::label(run.account_pk, name.as_deref()),
                snob_engine::sentences::stored_on(run.started_at),
                run.requests,
                run.changes
            ));
        }
        blocks.push(lines);
    }
    if snapshot.sections.agents {
        let mut lines = vec!["Agents".to_string()];
        if snapshot.acts.is_empty() {
            lines.push("  Told yes to nothing through snob mcp in the last 24 hours".to_string());
        } else {
            lines.push(row(
                "Writes",
                &format!("{} in the last 24 hours", snapshot.agent_writes()),
            ));
        }
        for act in &snapshot.acts {
            lines.push(format!(
                "  {}  {}",
                snob_engine::sentences::stored_on(act.at.to_epoch()),
                told_yes(act)
            ));
        }
        blocks.push(lines);
    }
    if snapshot.sections.jobs {
        let mut lines = vec!["Jobs".to_string()];
        if snapshot.jobs.is_empty() {
            lines.push("  No walk is running as a job".to_string());
        }
        for seen in &snapshot.jobs {
            lines.push(format!(
                "  {}",
                snob_engine::jobs::show::line(seen, snapshot.now.get(), crate::jobs::argv::walk_of)
            ));
        }
        blocks.push(lines);
    }
    blocks
        .iter()
        .map(|block| block.join("\n"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The answers of the day, as the text form says them.
fn answers_text(answered: &Answered) -> Vec<String> {
    let day = &answered.day;
    let mut lines = vec!["Answers".to_string()];
    if day.answers == 0 {
        lines.push("  None from Instagram in the last 24 hours".to_string());
        return lines;
    }
    let refused = match day.refused {
        0 => String::new(),
        n => format!(", {n} refused"),
    };
    lines.push(row(
        "Last 24 hours",
        &format!("{}{refused}", report::answers(day.answers)),
    ));
    if let (Some(median), Some(p95), Some(slowest)) = (day.median, day.p95, day.slowest) {
        lines.push(row(
            "Took",
            &format!(
                "{} at the median, {} or less for 95 in 100, {} the slowest",
                took(median),
                took(p95),
                took(slowest)
            ),
        ));
    }
    if let Some((load, at)) = &day.load {
        lines.push(row(
            "Load",
            &format!(
                "{} {}",
                printable(load),
                snob_engine::sentences::stored_on(at.to_epoch())
            ),
        ));
    }
    lines.push(row(
        "Pace",
        &match answered.slowing {
            Some(floor) => format!(
                "slowed: the latest answers were slow, so a step lasts at least {}",
                took(floor)
            ),
            None => "as usual: the latest answers were not slow".to_string(),
        },
    ));
    lines
}

/// When a spent bucket lets the next one through, said after its count.
fn free_again(now: EpochMs, bucket: &BucketState) -> String {
    if bucket.left > 0 {
        String::new()
    } else {
        format!("; the next {}", when(now, bucket.free_at))
    }
}

/// "now", or the moment, rounded up to its second as the JSON's is.
fn when(now: EpochMs, at: EpochMs) -> String {
    if at <= now {
        "now".to_string()
    } else {
        snob_engine::sentences::stored_on(at.to_epoch_not_before())
    }
}

/// One act an agent was told yes to, as a line: what, how the yes was
/// given, and through which client.
fn told_yes(act: &mcp_acts::Act) -> String {
    let who = act
        .target_name
        .as_deref()
        .map(|name| format!("@{}", printable(name)));
    let what = match (act.action.as_str(), &who, reel_of(act)) {
        (verb, _, Some(code)) => format!("{verb} the reel {}", printable(code)),
        (verb @ ("follow" | "unfollow"), Some(who), None) => format!("{verb} {who}"),
        (list, Some(who), None) => format!("read {who}'s {}", printable(list)),
        (list, None, None) => format!("read your {}", printable(list)),
    };
    use snob_store::store::mcp_acts::Via;
    let how = match Via::parse(&act.via) {
        Some(Via::Form | Via::Elicitation) => "yes given in a form".to_string(),
        Some(Via::Chat) => "yes given in the chat".to_string(),
        None => format!("yes given by {}", printable(&act.via)),
    };
    match &act.client {
        Some(client) => format!("{what}, {how}, through {}", printable(client)),
        None => format!("{what}, {how}"),
    }
}

/// The code of the reel an act liked or unliked, which `target_name` holds
/// for those acts alone.
fn reel_of(act: &mcp_acts::Act) -> Option<&str> {
    matches!(act.action.as_str(), "like" | "unlike")
        .then_some(act.target_name.as_deref())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::StatusSections;
    use snob_core::Epoch;
    use snob_engine::status::{StoredList, slowing};
    use snob_store::store::Store;
    use snob_store::store::answers::AnswersDay;
    use snob_store::store::rate_budget::{self, BudgetState};
    use snob_store::store::{snapshots, watch as watch_store};

    fn args(flags: &[&str]) -> StatusArgs {
        use clap::Parser;
        let mut argv = vec!["snob", "status"];
        argv.extend_from_slice(flags);
        match crate::cli::Cli::parse_from(argv).command {
            crate::cli::Command::Status(args) => args,
            other => panic!("{other:?}"),
        }
    }

    fn base_snapshot(sections: StatusSections, now: EpochMs) -> Snapshot {
        let session = snob_core::session::Session::from_sessionid(
            "42%3AAbCdEfGh%3A20",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let store = Store::in_memory().unwrap();
        let budget = rate_budget::state(store.conn(), None, now).unwrap();
        Snapshot {
            sections,
            session,
            storage: "file",
            budget,
            answered: Answered::default(),
            held: None,
            braked: Vec::new(),
            lists: Vec::new(),
            runs: Vec::new(),
            acts: Vec::new(),
            jobs: Vec::new(),
            now,
            update: None,
        }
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

    /// The JSON carries only what was asked for.
    #[test]
    fn the_json_carries_the_sections_asked_for() {
        let now = snob_core::clock::now_ms();
        let snapshot = base_snapshot(args(&["--budget"]).sections(), now);
        let out = format_json(&snapshot);
        let keys: Vec<&String> = out.as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["budget"]);
        assert_eq!(out["budget"]["day"]["left"], 2_001);
        assert_eq!(
            out["budget"]["requests_now"], 21,
            "the pace binds before the day does"
        );
        assert_eq!(out["budget"]["accounts_left"], 2_000);
        assert!(format_text(&snapshot).starts_with("Budget"));
    }

    #[test]
    fn what_an_agent_was_told_yes_to_is_said_in_a_line_and_in_the_json() {
        let now = snob_core::clock::now_ms();
        let act =
            |action: &str, target: Option<&str>, via: &str, client: Option<&str>| mcp_acts::Act {
                at: now,
                action: action.into(),
                target_pk: None,
                target_name: target.map(str::to_string),
                via: via.into(),
                client: client.map(str::to_string),
            };
        let acts = vec![
            act("unfollow", Some("someone"), "chat", Some("test 0")),
            act("followers", Some("other"), "form", None),
            act("fans", None, "elicitation", Some("x")),
            act("like", Some("DAbCdEfGhIj"), "form", None),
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

        let mut snapshot = base_snapshot(args(&["--agents"]).sections(), now);
        snapshot.acts = acts;
        let out = format_json(&snapshot);
        assert_eq!(out["agents"]["writes"], 2);
        assert_eq!(out["agents"]["acts"][0]["action"], "unfollow");
        assert_eq!(out["agents"]["acts"][0]["write"], true);
        assert_eq!(out["agents"]["acts"][0]["target"]["username"], "someone");
        assert_eq!(out["agents"]["acts"][0]["reel"], Value::Null);
        assert_eq!(out["agents"]["acts"][0]["via"], "chat");
        assert_eq!(out["agents"]["acts"][1]["client"], Value::Null);
        assert_eq!(out["agents"]["acts"][3]["write"], true);
        assert_eq!(out["agents"]["acts"][3]["target"]["username"], Value::Null);
        assert_eq!(out["agents"]["acts"][3]["reel"]["code"], "DAbCdEfGhIj");
        let text = format_text(&snapshot);
        assert!(text.starts_with("Agents\n"), "{text}");
        assert!(text.contains("2 in the last 24 hours"), "{text}");
    }

    /// The answers of the day, and the floor the latest of them put under
    /// a step, said in the JSON and in lines.
    #[test]
    fn the_answers_of_the_day_are_said_in_the_json_and_in_lines() {
        use snob_core::budget::Via;
        let now = snob_core::clock::now_ms();
        let day = AnswersDay {
            answers: 12,
            refused: 1,
            median: Some(std::time::Duration::from_millis(420)),
            p95: Some(std::time::Duration::from_millis(3_200)),
            slowest: Some(std::time::Duration::from_millis(3_400)),
            load: Some(("x-ig-capacity-level=3".to_string(), now)),
            via: Some(Via::Browser),
        };
        let mut snapshot = base_snapshot(args(&["--answers"]).sections(), now);
        snapshot.answered = Answered {
            day,
            slowing: slowing(Some(std::time::Duration::from_millis(6_400))),
        };
        let out = format_json(&snapshot);
        let keys: Vec<&String> = out.as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["answers"]);
        assert_eq!(out["answers"]["count"], 12);
        assert_eq!(out["answers"]["refused"], 1);
        assert_eq!(out["answers"]["median_ms"], 420);
        assert_eq!(out["answers"]["p95_ms"], 3_200);
        assert_eq!(out["answers"]["via"], "browser");
        assert_eq!(out["answers"]["load"]["value"], "x-ig-capacity-level=3");
        assert_eq!(out["answers"]["slowing_ms"], 6_400);
        let text = format_text(&snapshot);
        assert!(text.starts_with("Answers\n"), "{text}");
        assert!(text.contains("12 answers, 1 refused"), "{text}");
        assert!(
            text.contains("420 ms at the median, 3.2 s or less"),
            "{text}"
        );
        assert!(text.contains("at least 6.4 s"), "{text}");

        // An answer at no more than the shortest step slows nothing, and
        // a day with none says so.
        assert_eq!(slowing(Some(std::time::Duration::from_millis(900))), None);
        snapshot.answered = Answered::default();
        assert_eq!(format_json(&snapshot)["answers"]["slowing_ms"], Value::Null);
        assert!(
            format_text(&snapshot).contains("None from Instagram"),
            "{}",
            format_text(&snapshot)
        );
    }

    #[test]
    fn a_populated_status_serializes_to_the_contract_shape() {
        use snob_core::Pk;
        use snob_core::budget::{Brake, Via};
        use snob_core::watch::{RecordedOutcome, RunOutcome};
        use snob_engine::jobs::{Detached, Job, Seen, State, Status as JobStatus};
        use snob_store::paths::JobId;
        use snob_store::store::rate_budget::CooldownRecord;
        use std::time::Duration;

        let now = EpochMs::new(1_773_576_000_000);
        let mut session = snob_core::session::Session::from_sessionid(
            "42%3AAbCdEfGh%3A20",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        session.username = Some("me".into());
        session.created_at = Epoch::new(1_773_489_600);
        session.validated_at = Some(Epoch::new(1_773_570_000));

        let budget = BudgetState {
            pace: BucketState {
                left: 19,
                most: 20,
                free_at: now + Duration::from_secs(4),
            },
            daily: BucketState {
                left: 1_980,
                most: 2_000,
                free_at: now + Duration::from_secs(45),
            },
            writes: BucketState {
                left: 2,
                most: 3,
                free_at: now + Duration::from_secs(900),
            },
            next_write_at: now + Duration::from_secs(900),
            accounts_read: 120,
            accounts_ceiling: 1_000,
            last_cooldown: Some(CooldownRecord {
                until: now + Duration::from_secs(3_600),
                set_at: now - Duration::from_secs(3_600),
                reason: "rate_limit".into(),
                strikes: 1,
            }),
            brake: Some(Brake {
                until: now + Duration::from_secs(3_600),
                accounts: vec![Pk::new(42), Pk::new(99)],
            }),
            sitting: None,
        };
        let answered = Answered {
            day: AnswersDay {
                answers: 15,
                refused: 1,
                median: Some(Duration::from_millis(250)),
                p95: Some(Duration::from_millis(900)),
                slowest: Some(Duration::from_millis(1_400)),
                load: Some(("1/1".into(), now - Duration::from_secs(60))),
                via: Some(Via::Browser),
            },
            slowing: Some(Duration::from_millis(500)),
        };
        let lists = vec![StoredList {
            kind: ListKind::Followers,
            latest: Some(snapshots::Snapshot {
                id: 1,
                account_pk: Pk::new(42),
                kind: ListKind::Followers,
                started_at: Epoch::new(1_773_570_000),
                taken_at: Some(Epoch::new(1_773_570_120)),
                member_count: 244,
                declared_count: Some(245),
                next_cursor: None,
            }),
            resumable: true,
            counter: Some(245),
            polled_at: Some(Epoch::new(1_773_575_000)),
        }];
        let runs = vec![(
            watch_store::Run {
                account_pk: Pk::new(7),
                started_at: Epoch::new(1_773_572_000),
                finished_at: Some(Epoch::new(1_773_572_020)),
                requests: 4,
                outcome: Some(RecordedOutcome::Known(RunOutcome::Ok)),
                changes: 2,
                posts_skipped: None,
                due_at: Some(Epoch::new(1_773_571_900)),
                began_at: Some(Epoch::new(1_773_571_960)),
            },
            Some("someone".into()),
        )];
        let acts = vec![mcp_acts::Act {
            at: now - Duration::from_secs(300),
            action: "unfollow".into(),
            target_pk: Some(Pk::new(7)),
            target_name: Some("someone".into()),
            via: "form".into(),
            client: Some("claude".into()),
        }];

        let job_dir = tempfile::tempdir().unwrap();
        std::fs::write(
            job_dir.path().join("err.log"),
            concat!(
                r#"{"progress":{"event":"page","list":"followers","page":3,"accounts":36,"of":120,"sitting":3,"at":1773575990000}}"#,
                "\n"
            ),
        )
        .unwrap();
        let jobs = vec![Seen {
            id: JobId::parse("j0123456789ABCDEFGHJKMNPQRS").unwrap(),
            dir: job_dir.path().to_path_buf(),
            job: Some(Job {
                schema: 1,
                id: "j0123456789ABCDEFGHJKMNPQRS".into(),
                created_at: now.get() - 60_000,
                viewer_pk: Pk::new(42),
                tool: Some("snob_followers".into()),
                arguments: json!({ "account": "someone" }),
                argv: vec!["followers".into(), "someone".into()],
                globals: vec![],
                estimate: None,
                detached: Some(Detached::LeftJob),
                started_by: Some("claude".into()),
                max_wait_seconds: Some(3_600),
            }),
            state: Some(State {
                status: JobStatus::Running,
                started_at: now.get() - 55_000,
                updated_at: now.get() - 5_000,
                finished_at: None,
                exit_number: None,
                cancel: false,
                failure: None,
                supervisor_pid: Some(1234),
                child_pid: Some(5678),
            }),
            held: true,
            stop_asked: false,
            status: JobStatus::Running,
        }];

        let snapshot = Snapshot {
            sections: args(&[]).sections(),
            session,
            storage: "keyring",
            budget,
            answered,
            held: Some(now + Duration::from_secs(3_600)),
            braked: vec!["me".into(), "other".into()],
            lists,
            runs,
            acts,
            jobs,
            now,
            update: None,
        };
        insta::assert_snapshot!(serde_json::to_string_pretty(&format_json(&snapshot)).unwrap());
    }
}
