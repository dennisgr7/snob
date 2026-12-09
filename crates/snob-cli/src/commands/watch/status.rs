//! `snob watch status`: CLI presentation of what is configured and whether it
//! is working.

use anyhow::Result;
use snob_core::doc::Document;
use snob_core::model::printable;
use snob_core::outcome::Outcome;
use snob_engine::api::{self, Call, Failure, Who};
use snob_engine::automation::monitor::Watched;
use snob_engine::automation::monitor::status::{
    MarkOf, NextRun, PostsOf, Recorded, RunOf, timing_of,
};
use snob_engine::automation::monitor::watched::watched_from;
use snob_engine::automation::monitor::webhook;
use snob_engine::foundations::sentences;
use snob_engine::local::paths::AccountPaths;
use snob_engine::local::watch_config::WatchConfig;

use crate::cli::WatchStatusArgs;
use crate::report;

/// Reports what is configured and what has happened: the use case
/// `api::automations::WatchStatus`, as the account this command resolved,
/// when any, or as none.
pub async fn status(args: WatchStatusArgs, account: Option<&AccountPaths>) -> Result<Outcome> {
    let call = Call {
        who: account.map_or(Who::Nobody, |account| Who::Pk(account.pk())),
        front: crate::front::front(false),
        yes: None,
        by: crate::front::by(),
    };
    let snap = crate::front::engine()
        .run::<api::automations::WatchStatus>(call, api::automations::watch_status::Request {})
        .await
        .map_err(Failure::into_error)?;
    let owed = snap.recorded.owed;

    if args.output.json {
        crate::ui::say!("{}", serde_json::to_string_pretty(&snap.to_json())?);
        return Ok(snap.health.verdict.exit_code());
    }

    match &snap.config {
        Some(config) => {
            crate::ui::say!("Configured in {}", snap.config_path.display());
            for line in describe_config(config) {
                crate::ui::say!("  {line}");
            }
            if let Some(next) = snap.next {
                crate::ui::say!("  {}", next_line(next));
            }
        }
        None => crate::ui::say!(
            "Nothing is configured. Run \"snob watch setup\", or pass the schedule on the \
             command line."
        ),
    }

    for line in recorded_lines(&snap.recorded) {
        crate::ui::say!("{line}");
    }

    if owed.waiting > 0 || owed.elsewhere > 0 || owed.given_up > 0 {
        crate::ui::say!();
    }
    if owed.given_up > 0 {
        crate::ui::say!(
            "{}",
            snob_engine::automation::monitor::run::given_up_sentence(owed.given_up)
        );
    }
    if owed.waiting > 0 {
        let (subject, it) = if owed.waiting == 1 {
            ("report is", "it")
        } else {
            ("reports are", "them")
        };
        crate::ui::say!(
            "{} {subject} waiting to be delivered; the next run tries {it}.",
            owed.waiting
        );
    }
    if owed.elsewhere > 0 {
        let (subject, they, expire, their, it) = if owed.elsewhere == 1 {
            ("report is", "It", "expires", "its", "it")
        } else {
            ("reports are", "They", "expire", "their", "them")
        };
        crate::ui::say!(
            "{} {subject} addressed to a webhook this configuration does not send to, so \
             nothing here will try {it}. {they} {expire} on {their} own.",
            owed.elsewhere
        );
    }

    if !snap.health.notes.is_empty() {
        crate::ui::say!();
        crate::ui::say!("Health: {}", snap.health.verdict.as_str());
        for note in &snap.health.notes {
            crate::ui::say!("  {note}");
        }
    }

    Ok(snap.health.verdict.exit_code())
}

/// The runs and receipts, under the account each was read as.
fn recorded_lines(recorded: &Recorded) -> Vec<String> {
    if recorded.viewers.is_empty() {
        return vec![String::new(), "It has not run yet.".to_string()];
    }
    let mut lines = Vec::new();
    for viewer in &recorded.viewers {
        lines.push(String::new());
        lines.push(format!("As {}:", viewer.label()));
        let mut ran = false;
        for RunOf { run, who, .. } in recorded.runs.iter().filter(|of| of.viewer.pk == viewer.pk) {
            ran = true;
            let mut line = format!(
                "  {who} last ran on {}",
                sentences::stored_on(run.started_at)
            );
            if let Some(outcome) = &run.outcome
                && *outcome != Outcome::Ok
            {
                line.push_str(&format!(" and could not look ({outcome})"));
            } else if run.changes == 0 {
                line.push_str(" and found nothing");
            } else {
                line.push_str(&format!(
                    " and found {} change{}",
                    run.changes,
                    report::plural(run.changes as usize)
                ));
            }
            lines.push(format!("{line}."));
            if let Some(timing) = timing_of(run) {
                let late = timing
                    .late_by()
                    .filter(|_| timing.late())
                    .map(|late| {
                        format!(
                            ", {} late",
                            snob_core::duration::format(std::time::Duration::from_secs(
                                late.unsigned_abs()
                            ))
                        )
                    })
                    .unwrap_or_default();
                lines.push(format!(
                    "    It was due on {} and began on {}{late}.",
                    sentences::stored_on(run.due_at.unwrap_or_default()),
                    sentences::stored_on(timing.began_at),
                ));
            }
        }
        if !ran {
            lines.push("  It has not run yet.".to_string());
        }

        let mut reported = false;
        for MarkOf { mark, who, .. } in recorded.marks.iter().filter(|of| of.viewer.pk == viewer.pk)
        {
            reported = true;
            lines.push(format!(
                "  {who}: {} last reported on {}",
                mark.kind,
                sentences::stored_on(mark.compared_at)
            ));
        }
        for PostsOf {
            mark, who, owed, ..
        } in recorded.posts.iter().filter(|of| of.viewer.pk == viewer.pk)
        {
            reported = true;
            let last = match mark.reported_at {
                Some(at) => format!("a new one last reported on {}", sentences::stored_on(at)),
                None => "none new reported yet".to_string(),
            };
            let mut line = format!(
                "  {who}: posts seen since {}, last read on {}, {last}",
                sentences::stored_on(mark.baseline_at),
                sentences::stored_on(mark.read_at),
            );
            if *owed > 0 {
                line.push_str(&format!(
                    "; {owed} still owe{} a file, saved by a run that finds {} on its pages",
                    if *owed == 1 { "s" } else { "" },
                    if *owed == 1 { "it" } else { "them" }
                ));
            }
            lines.push(format!("{line}."));
        }
        if !reported {
            lines.push("  It has not reported on anything yet.".to_string());
        }
    }
    lines
}

fn next_line(next: NextRun) -> String {
    match next {
        NextRun::At(at) => format!("Next run: {}.", sentences::stored_on(at)),
        NextRun::Now => {
            "Next run: due now, at the next start of the monitor or of its timer.".to_string()
        }
        NextRun::AfterFirstStart(every) => format!(
            "Next run: {} after the monitor first starts.",
            snob_core::duration::format(every)
        ),
    }
}

/// The configuration in a few lines, for `status` and for the confirmation
/// `setup` shows before replacing a file.
pub(super) fn describe_config(config: &WatchConfig) -> Vec<String> {
    let mut lines = Vec::new();

    let when = report::schedule_clauses(&config.spec());
    lines.push(if when.is_empty() {
        "no schedule: it will not run until one is set".to_string()
    } else {
        format!("Runs {}", when.join(", "))
    });

    if let Some(jitter) = config.jitter
        && let Some(sentence) = report::jitter_sentence(jitter)
    {
        lines.push(sentence);
    }

    let address = config
        .webhook
        .as_ref()
        .map(|webhook| printable(&webhook::shown(&webhook.url)));

    match (&config.webhook, &address) {
        (Some(webhook), Some(address)) => {
            lines.push(format!("Reports to {address}"));
            if webhook.heartbeat {
                lines.push("Sends a report even when nothing changed".to_string());
            }
        }
        _ => lines.push(
            "No address here: the report goes to standard output unless a run is given \
             --webhook"
                .to_string(),
        ),
    }

    lines.push(watching_line(config));

    if let Some(address) = &address
        && config.accounts.iter().any(|a| !a.is_own())
    {
        lines.push(format!(
            "Their usernames and names go to {address} with every report"
        ));
    }

    lines
}

/// Who a run over this file would actually walk.
fn watching_line(config: &WatchConfig) -> String {
    let watched = watched_from(None, Some(config), None);
    let own = watched
        .iter()
        .filter(|w| w.name().is_none())
        .map(Watched::viewer)
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let others = watched.iter().filter(|w| w.name().is_some()).count();

    let yours = match own {
        0 => {
            return format!(
                "Watches {others} account{}, and not your own",
                report::plural(others)
            );
        }
        1 => "your account".to_string(),
        n => format!("{n} of your accounts"),
    };
    match others {
        0 => format!("Watches {yours}"),
        n => format!("Watches {yours} and {n} other{}", report::plural(n)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::watch::fixtures::{test_app, user, watch_toml};
    use snob_core::{Epoch, Pk};
    use snob_engine::automation::monitor::status::{health, recorded};
    use snob_engine::automation::monitor::{TickReport, WatchReport};
    use snob_engine::fixtures::{self, WatchRun};
    use snob_engine::local::paths::AppPaths;
    use snob_engine::session::app::Viewer;
    use std::time::Duration;

    const NOW: Epoch = Epoch::new(1_700_000_000);

    fn ran(outcome: Outcome) -> WatchRun {
        WatchRun {
            account_pk: Pk::new(42),
            started_at: NOW - Duration::from_secs(60),
            finished_at: Some(NOW - Duration::from_secs(60)),
            requests: 1,
            outcome: Some(outcome.into()),
            changes: 0,
            posts_skipped: None,
            due_at: None,
            began_at: None,
        }
    }

    fn of(run: &WatchRun) -> RunOf {
        RunOf {
            run: run.clone(),
            who: "@me".to_string(),
            watched: true,
            viewer: Viewer {
                pk: Pk::new(42),
                username: Some("me".into()),
            },
        }
    }

    #[test]
    fn a_password_in_the_address_is_hidden_from_every_line() {
        let lines = describe_config(&watch_toml(
            "schema = 1
every = \"6h\"

[webhook]
url = \"https://me:hunter2@n8n.local/hook\"

[[account]]
target = \"someone\"
",
        ));
        let text = lines.join("\n");
        assert!(text.contains("go to"), "{text}");
        assert!(!text.contains("hunter2"), "{text}");
        assert!(text.contains("n8n.local/hook"), "{text}");
    }

    #[test]
    fn it_describes_an_interval_and_a_webhook() {
        let lines = describe_config(&watch_toml(
            "schema = 1\nevery = \"6h\"\n\n[webhook]\nurl = \"https://n8n.local/hook\"\nheartbeat = true\n",
        ));
        let text = lines.join("\n");
        assert!(text.contains("every 6h"), "{text}");
        assert!(text.contains("https://n8n.local/hook"), "{text}");
        assert!(text.contains("even when nothing changed"), "{text}");
    }

    #[test]
    fn it_says_when_nothing_is_sent_anywhere() {
        let lines = describe_config(&watch_toml("schema = 1\nevery = \"6h\"\n"));
        assert!(lines.join("\n").contains("standard output"));
    }

    #[test]
    fn a_file_with_no_schedule_says_it_will_not_run() {
        let lines = describe_config(&watch_toml("schema = 1\n"));
        assert!(lines[0].contains("will not run"), "{lines:?}");
    }

    #[test]
    fn it_counts_the_other_accounts() {
        let lines = describe_config(&watch_toml(
            "schema = 1\nevery = \"6h\"\n\n[[account]]\ntarget = \"self\"\n\n\
             [[account]]\ntarget = \"someone\"\n[account.consent]\nagreed_at = 1\n",
        ));
        assert!(
            lines.join("\n").contains("your account and 1 other"),
            "{lines:?}"
        );
    }

    #[test]
    fn it_does_not_claim_your_account_when_the_file_does_not_list_it() {
        let lines = describe_config(&watch_toml(
            "schema = 1\nevery = \"6h\"\n\n[[account]]\ntarget = \"friend\"\n\
             [account.consent]\nagreed_at = 1\n",
        ));
        let text = lines.join("\n");

        assert!(!text.contains("your account"), "{text}");
        assert!(text.contains("1 account, and not your own"), "{text}");
    }

    #[test]
    fn the_line_names_the_accounts_a_run_would_actually_walk() {
        let friend = "[account.consent]\nagreed_at = 1\n";
        for (body, expected) in [
            (
                "schema = 1\nevery = \"6h\"\n".to_string(),
                "Watches your account",
            ),
            (
                "schema = 1\nevery = \"6h\"\n\n[[account]]\ntarget = \"self\"\n".to_string(),
                "Watches your account",
            ),
            (
                format!("schema = 1\nevery = \"6h\"\n\n[[account]]\ntarget = \"friend\"\n{friend}"),
                "Watches 1 account, and not your own",
            ),
            (
                format!(
                    "schema = 1\nevery = \"6h\"\n\n[[account]]\ntarget = \"self\"\n\n\
                     [[account]]\ntarget = \"friend\"\n{friend}"
                ),
                "Watches your account and 1 other",
            ),
            (
                format!(
                    "schema = 1\nevery = \"6h\"\n\n[[account]]\ntarget = \"@friend\"\n{friend}\n\
                     [[account]]\ntarget = \"other\"\n{friend}"
                ),
                "Watches 2 accounts, and not your own",
            ),
            (
                format!(
                    "schema = 2
every = \"6h\"

[[account]]
target = \"self\"
viewer = 1

                     [[account]]
target = \"self\"
viewer = 2

                     [[account]]
target = \"friend\"
viewer = 2
{friend}"
                ),
                "Watches 2 of your accounts and 1 other",
            ),
        ] {
            let file = watch_toml(&body);
            assert_eq!(watching_line(&file), expected, "for {body:?}");
        }
    }

    #[test]
    fn a_file_naming_nobody_watches_the_viewer() {
        let lines = describe_config(&watch_toml("schema = 1\nevery = \"6h\"\n"));
        assert!(
            lines.join("\n").contains("Watches your account"),
            "{lines:?}"
        );
    }

    #[test]
    fn a_configured_jitter_is_read_back() {
        let lines = describe_config(&watch_toml("schema = 1\nevery = \"6h\"\njitter = \"1h\"\n"));
        assert!(
            lines.join("\n").contains("pushed up to 1h later"),
            "{lines:?}"
        );

        let none = describe_config(&watch_toml("schema = 1\nevery = \"6h\"\njitter = \"0\"\n"));
        assert!(
            !none.join("\n").contains("pushed up to"),
            "a jitter that was turned off has nothing to say: {none:?}"
        );
    }

    #[test]
    fn both_probes_say_the_same_thing_about_an_unconfigured_machine() {
        let empty = tempfile::tempdir().unwrap();
        let empty_owed =
            snob_engine::automation::monitor::run::owed_all(&AppPaths::rooted_at(empty.path()), "");
        let ok = ran(Outcome::Ok);
        let status = health(None, &[of(&ok)], &[], empty_owed, NOW, None);
        assert_eq!(status.notes.len(), 1, "{:?}", status.notes);

        let check = snob_engine::automation::monitor::check::without_a_session(None, None, NOW);
        assert_eq!(check.checked.len(), 1, "{:?}", check.checked);

        assert_eq!(
            status.notes[0],
            super::super::say::problem_line(
                check.checked[0]
                    .problem
                    .as_ref()
                    .expect("the check has to say why nothing is configured")
            ),
            "two probes somebody runs one after the other, disagreeing about one machine"
        );
    }

    #[test]
    fn a_file_with_no_webhook_says_not_configured() {
        let from_the_flag = watch_toml("schema = 1\nevery = \"6h\"\n");
        assert!(
            !describe_config(&from_the_flag)
                .join("\n")
                .contains("Sends nothing"),
            "the file names no address; that is not the same as sending nothing"
        );
    }

    #[test]
    fn status_renders_each_account_under_its_viewer() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        for (pk, name) in [(1, "one"), (2, "two")] {
            let account = paths.account(Pk::new(pk));
            let mut app = test_app(&account, Pk::new(pk), name);
            fixtures::upsert_user(&app, &user(Pk::new(pk), name)).unwrap();
            fixtures::upsert_account(&app, Pk::new(pk), true).unwrap();
            let report = WatchReport {
                account_pk: Pk::new(pk),
                username: Some(name.into()),
                is_self: true,
                followers: None,
                following: None,
                renamed: Vec::new(),
                posts: None,
            };
            let tick = TickReport::for_test(report, 1, NOW - Duration::from_secs(60));
            snob_engine::automation::monitor::commit(&mut app, &tick, None).unwrap();
        }
        let file = watch_toml(
            "schema = 2\nevery = \"6h\"\n\n[[account]]\ntarget = \"self\"\nviewer = 1\n\n\
             [[account]]\ntarget = \"self\"\nviewer = 2\n",
        );

        let recorded = recorded(&paths, Some(&file), Some(Pk::new(1))).unwrap();
        let lines = recorded_lines(&recorded);
        let at = |line: &str| {
            lines
                .iter()
                .position(|l| l == line)
                .unwrap_or_else(|| panic!("no {line:?} in {lines:?}"))
        };
        assert!(at("As account 1:") < at("As account 2:"), "{lines:?}");
        assert!(lines[at("As account 1:") + 1].starts_with("  @one last ran"));
        assert!(lines[at("As account 2:") + 1].starts_with("  @two last ran"));
    }
}
