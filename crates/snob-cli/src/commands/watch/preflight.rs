//! The checks behind `snob watch check`, and the baseline `setup` lays down.

use anyhow::Result;
use snob_core::Pk;
use snob_core::model::printable;
use snob_engine::app::App;
use snob_engine::watch::{Watched, group_by_viewer};
use snob_store::config::{self, WatchConfig};
use snob_store::paths::{AccountPaths, AppPaths};
use snob_store::registry::Registry;
use snob_store::secrets::SecretStore;

use crate::cli::{WatchCheckArgs, WatchRunArgs, WebhookArgs};

use super::delivery::{delivery_from, run_id};
use super::run::{Printing, run_viewers};
use super::schedule::schedule_from;
use super::watched::watched_from;
use super::wire::{PREFLIGHT_SUMMARY, outgoing, preflight_body};

/// The checks themselves, without the printing, so `setup` can run them too.
pub(super) async fn preflight(
    args: &WatchCheckArgs,
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
) -> Result<snob_engine::watch::check::CheckReport> {
    use snob_engine::watch::check::{self, Verdict};

    let configured = config::load(paths)?;
    let now = snob_core::clock::now();

    // Built the same way a run builds it, or this would be checking a schedule nobody
    // is on.
    //
    // **The error is kept**, not turned into `.ok()`: `without_a_session` pushes a
    // schedule line only for what it is given, and `CheckReport::verdict()` is
    // `max().unwrap_or(Ok)`, so a dropped error would let `check` exit 0 about a
    // monitor that dies at `schedule_from` on every invocation.
    let no_schedule = configured
        .as_ref()
        .is_some_and(super::schedule::names_no_schedule);
    let schedule = configured
        .as_ref()
        .filter(|_| !no_schedule)
        .map(|c| schedule_from(&WatchRunArgs::default(), Some(c)).map_err(|e| e.to_string()));
    let mut report = check::without_a_session(configured.as_ref(), schedule.as_ref(), now);
    if no_schedule {
        report.checked.push(check::Checked {
            what: check::What::Schedule { next: Vec::new() },
            verdict: check::Verdict::Warned,
            problem: Some(check::Problem::NoSchedule),
        });
    }

    // Before the session, like `once` does, so an address that could never work
    // is reported even on a machine that cannot log in.
    let webhook = WebhookArgs {
        sign_with: args.sign_with.clone(),
        ..WebhookArgs::default()
    };
    let delivery = match delivery_from(&webhook, configured.as_ref(), secrets) {
        Ok(delivery) => delivery,
        Err(e) => {
            report.checked.push(check::Checked {
                what: check::What::Webhook {
                    destination: String::new(),
                    status: None,
                    signed: false,
                },
                verdict: Verdict::Failed,
                problem: Some(check::Problem::Foreign(e.to_string())),
            });
            None
        }
    };

    // A missing session is one finding among several here, not a refusal,
    // and so is one this computer no longer sends as: the one refusal
    // `App::open` gives with the no-session code.
    let mut problem = check::Problem::NoSession;
    let opened = match account {
        Some(account) => match App::open_with(
            &secrets.session_of(account),
            account,
            || crate::front::front(false),
            crate::front::open_config(),
        ) {
            Err(e)
                if snob_engine::exit::from_chain(&e)
                    == Some(snob_engine::exit::ExitCode::NoSession) =>
            {
                problem = check::Problem::SignedOutHere;
                None
            }
            opened => opened?,
        },
        None => None,
    };
    if let Some(app) = &opened {
        crate::front::act_as(app.viewer().clone());
    }
    match opened {
        Some(app) => {
            // Only the entries read as this account: another account's would
            // be looked up with this one's session and budget, and checked
            // against this one's database.
            let (own, others): (Vec<_>, Vec<_>) =
                watched_from(None, configured.as_ref(), Some(app.viewer().pk))
                    .into_iter()
                    .partition(|entry| entry.viewer() == Some(app.viewer().pk));
            say_who_else_reads(paths, &others);
            check::with_a_session(&app, secrets, &own, &mut report).await;
        }
        None => report.checked.push(check::Checked {
            what: check::What::Session {
                viewer: None,
                backend: secrets.backend().as_str(),
            },
            verdict: Verdict::Failed,
            problem: Some(problem),
        }),
    }

    // The address as `check` may print it, with any path secret cut off.
    let shown = delivery
        .as_ref()
        .map(|d| (snob_engine::watch::webhook::shown(&d.destination), d.signed));

    if let Some(line) = not_posted(
        shown
            .as_ref()
            .map(|(destination, signed)| (destination.as_str(), *signed)),
        args.no_webhook,
    ) {
        // Not posted is not the same as nowhere to post, and with no line at
        // all the two would be the same report.
        report.checked.push(line);
    } else if let Some(delivery) = delivery.as_ref() {
        let id = run_id(now, Pk::new(0));
        // In the format a report would go in: a Slack address refuses snob's
        // JSON, so a check that posted it would fail where reports work.
        let made = outgoing(delivery.format, preflight_body(&id, now), PREFLIGHT_SUMMARY);
        report.checked.push(
            check::webhook_of(
                &delivery.client,
                snob_engine::watch::webhook::shown(&delivery.destination),
                delivery.signed,
                &id,
                &made.body,
                made.content_type,
            )
            .await,
        );
    }

    Ok(report)
}

/// A note for each other account the file reads entries as, since they were
/// not checked.
fn say_who_else_reads(paths: &AppPaths, others: &[Watched]) {
    if others.is_empty() {
        return;
    }
    let registry = Registry::load(paths).unwrap_or_default();
    for (viewer, entries) in group_by_viewer(others) {
        let Some(pk) = viewer else { continue };
        let name = snob_engine::account::username(&registry, pk);
        let named = name.map_or_else(|| pk.to_string(), printable);
        crate::ui::info(&format!(
            "{} entr{} read as {}; run with --account {named} to check {}.",
            entries.len(),
            if entries.len() == 1 {
                "y is"
            } else {
                "ies are"
            },
            snob_engine::sentences::label(pk, name),
            if entries.len() == 1 { "it" } else { "them" },
        ));
    }
}

/// The webhook line for a run that is deliberately not posting one.
fn not_posted(
    webhook: Option<(&str, bool)>,
    no_webhook: bool,
) -> Option<snob_engine::watch::check::Checked> {
    use snob_engine::watch::check::{Checked, Problem, Verdict, What};

    let (destination, signed) = webhook.filter(|_| no_webhook)?;
    Some(Checked {
        what: What::Webhook {
            destination: destination.to_string(),
            status: None,
            signed,
        },
        verdict: Verdict::Ok,
        problem: Some(Problem::NotPosted),
    })
}

/// Walks the configured accounts once, so there is something to compare
/// against.
pub(super) async fn baseline_now(
    paths: &AppPaths,
    configured: Option<&WatchConfig>,
    secrets: &SecretStore,
    account: Option<&AccountPaths>,
) -> Result<()> {
    let in_use = account.map(|a| a.pk());
    let mut watched = watched_from(None, configured, in_use);
    watched.retain(|entry| entry.viewer() == in_use);
    run_viewers(
        paths,
        secrets,
        &watched,
        None,
        Printing::unattended(false),
        true,
        // Asked for by hand, at the end of the wizard: due for nothing.
        snob_engine::watch::RunTiming::by_hand(snob_core::clock::now()),
    )
    .await
    .into_result()
}

/// One line per check, in the order they were made.
pub(super) fn describe_check(report: &snob_engine::watch::check::CheckReport) -> Vec<String> {
    use snob_engine::watch::check::{Verdict, What};

    let mut lines = Vec::new();
    for checked in &report.checked {
        let (label, detail) = match &checked.what {
            What::NotConfigured => ("config".to_string(), String::new()),
            What::Schedule { next } => (
                "schedule".to_string(),
                next.iter()
                    .map(|at| snob_engine::sentences::stored_on(*at))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            What::Session { viewer, backend } => (
                "session".to_string(),
                match viewer {
                    Some(name) => format!("@{} ({backend})", printable(name)),
                    None => format!("({backend})"),
                },
            ),
            What::Account {
                target,
                followers,
                following,
                ..
            } => (
                snob_engine::sentences::target_label(target.as_deref()),
                match (followers, following) {
                    (Some(a), Some(b)) => format!("{a} followers, {b} following"),
                    _ => String::new(),
                },
            ),
            What::Webhook {
                destination,
                status,
                signed,
            } => (
                "webhook".to_string(),
                match status {
                    Some(code) => format!(
                        "{destination} answered {code}{}",
                        if *signed { ", signed" } else { "" }
                    ),
                    None => destination.clone(),
                },
            ),
            What::Baseline { taken_at } => (
                "baseline".to_string(),
                match taken_at.first() {
                    Some((_, at)) => {
                        format!("stored on {}", snob_engine::sentences::stored_on(*at))
                    }
                    None => "nothing stored yet".to_string(),
                },
            ),
            What::Posts {
                target,
                save_to,
                baseline_at,
            } => (
                format!(
                    "{} posts",
                    snob_engine::sentences::target_label(target.as_deref())
                ),
                [
                    baseline_at
                        .map(|at| format!("seen since {}", snob_engine::sentences::stored_on(at))),
                    save_to
                        .as_deref()
                        .map(|dir| format!("saved to {}", printable(dir))),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(", "),
            ),
        };

        let mark = match checked.verdict {
            Verdict::Ok => "ok  ",
            Verdict::Warned => "note",
            Verdict::Failed => "FAIL",
        };
        // Trimmed, because a check with nothing to say in the detail column
        // would otherwise pad to it and leave the line ending in spaces.
        let mut line = format!("{mark}  {label:<16}{detail}")
            .trim_end()
            .to_string();
        if let Some(problem) = &checked.problem {
            // The sentence is `say`'s, and it is the same one `check --json`
            // carries: two renderings of one answer rather than one rendering
            // and a copy of it.
            let problem = super::say::problem_line(problem);
            // Under the detail column rather than at column zero, so a reason
            // reads as belonging to the line above it.
            const UNDER_THE_LABEL: &str = "            ";
            line.push('\n');
            line.push_str(UNDER_THE_LABEL);
            line.push_str(&printable(&problem));
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::watch::wire::check_json;

    /// Not posting is not the same as having nowhere to post.
    ///
    /// `--no-webhook` is the flag somebody uses to check everything else
    /// without disturbing a receiver, so it is exactly when the question "is a
    /// receiver configured?" is being asked.
    #[test]
    fn not_posting_is_not_the_same_as_having_nowhere_to_post() {
        use snob_engine::watch::check::{CheckReport, Verdict, What};

        const WHERE_TO: &str = "https://n8n.local/webhook/snob";

        let checked =
            not_posted(Some((WHERE_TO, true)), true).expect("the address was checked and not used");
        assert!(
            matches!(&checked.what, What::Webhook { destination, status: None, signed: true }
                if destination == WHERE_TO),
            "the address it did not post to is the answer: {:?}",
            checked.what
        );
        assert_eq!(checked.verdict, Verdict::Ok);
        assert_eq!(
            checked.problem,
            Some(snob_engine::watch::check::Problem::NotPosted),
            "and the line has to say why nothing was posted"
        );
        assert!(
            super::super::say::problem_line(&snob_engine::watch::check::Problem::NotPosted)
                .contains("--no-webhook"),
            "which is the flag it has to name"
        );

        // A run that is going to post reports what came back instead, and an
        // address nobody configured has nothing to say either way.
        assert!(not_posted(Some((WHERE_TO, true)), false).is_none());
        assert!(not_posted(None, true).is_none());

        // The whole point is that it reaches both readers.
        let report = CheckReport {
            checked: vec![checked],
        };
        assert!(
            describe_check(&report)
                .iter()
                .any(|l| l.contains("webhook")),
            "a probe cannot tell a receiver that was not posted to from no receiver"
        );
        assert_eq!(check_json(&report, None)["checks"][0]["what"], "webhook");
    }
}
