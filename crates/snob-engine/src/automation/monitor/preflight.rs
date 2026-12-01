//! The checks behind `snob watch check`, and the baseline `setup` lays down.

use crate::store::config::{self, WatchConfig};
use crate::store::paths::{AccountPaths, AppPaths};
use crate::store::registry::Registry;
use crate::store::secrets::SecretStore;
use anyhow::Result;
use snob_core::Pk;
use snob_core::model::printable;

use super::check::{self, CheckReport, Checked, Problem, Verdict, What};
use super::delivery::{delivery_from, run_id};
use super::payload::{PREFLIGHT_SUMMARY, outgoing, preflight_body};
use super::run::{RunObserver, run_viewers};
use super::schedule::{names_no_schedule, schedule_from};
use super::watched::watched_from;
use super::webhook::{Given, shown};
use super::{RunTiming, Watched, group_by_viewer};
use crate::foundations::exit::from_chain;
use crate::foundations::host::Front;
use crate::session::app::{Acting, OpenConfig, Viewer};
use snob_core::outcome::Outcome;

/// Options for [`preflight`].
#[derive(Debug, Clone, Default)]
pub struct PreflightOptions {
    pub sign_with: Option<String>,
    pub no_webhook: bool,
}

/// What [`preflight`] learned, together with the viewer opened (if any).
pub struct PreflightOutcome {
    pub report: CheckReport,
    pub viewer: Option<Viewer>,
}

/// The checks themselves, without printing, so both CLI and app fronts can run them.
pub async fn preflight(
    options: &PreflightOptions,
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
    open_config: OpenConfig,
    mut make_front: impl FnMut() -> Front,
) -> Result<PreflightOutcome> {
    let configured = config::load(paths)?;
    let now = snob_core::clock::now();

    let no_schedule = configured.as_ref().is_some_and(names_no_schedule);
    let schedule = configured
        .as_ref()
        .filter(|_| !no_schedule)
        .map(|c| schedule_from(&Default::default(), Some(c)).map_err(|e| e.to_string()));
    let mut report = check::without_a_session(configured.as_ref(), schedule.as_ref(), now);
    if no_schedule {
        report.checked.push(Checked {
            what: What::Schedule { next: Vec::new() },
            verdict: Verdict::Warned,
            problem: Some(Problem::NoSchedule),
        });
    }

    let webhook = Given {
        sign_with: options.sign_with.clone(),
        ..Given::default()
    };
    let delivery = match delivery_from(&webhook, configured.as_ref(), secrets) {
        Ok(delivery) => delivery,
        Err(e) => {
            report.checked.push(Checked {
                what: What::Webhook {
                    destination: String::new(),
                    status: None,
                    signed: false,
                },
                verdict: Verdict::Failed,
                problem: Some(Problem::Foreign(e.to_string())),
            });
            None
        }
    };

    let mut problem = Problem::NoSession;
    let opened = match account {
        Some(account) => {
            match Acting::open_with(
                &secrets.session_of(account),
                account,
                &mut make_front,
                open_config,
            ) {
                Err(e) if from_chain(&e) == Some(Outcome::NoSession) => {
                    problem = Problem::SignedOutHere;
                    None
                }
                opened => opened?,
            }
        }
        None => None,
    };
    let viewer = opened.as_ref().map(|app| app.viewer().clone());
    match opened {
        Some(app) => {
            let (own, others): (Vec<_>, Vec<_>) =
                watched_from(None, configured.as_ref(), Some(app.viewer().pk))
                    .into_iter()
                    .partition(|entry| entry.viewer() == Some(app.viewer().pk));
            say_who_else_reads(paths, &others);
            check::with_a_session(&app, secrets, &own, &mut report).await;
        }
        None => report.checked.push(Checked {
            what: What::Session {
                viewer: None,
                backend: secrets.backend().as_str(),
            },
            verdict: Verdict::Failed,
            problem: Some(problem),
        }),
    }

    let shown_dest = delivery.as_ref().map(|d| (shown(&d.destination), d.signed));

    if let Some(line) = not_posted(
        shown_dest
            .as_ref()
            .map(|(destination, signed)| (destination.as_str(), *signed)),
        options.no_webhook,
    ) {
        report.checked.push(line);
    } else if let Some(delivery) = delivery.as_ref() {
        let id = run_id(now, Pk::new(0));
        let made = outgoing(delivery.format, preflight_body(&id, now), PREFLIGHT_SUMMARY);
        report.checked.push(
            check::webhook_of(
                &delivery.client,
                shown(&delivery.destination),
                delivery.signed,
                &id,
                &made.body,
                made.content_type,
            )
            .await,
        );
    }

    Ok(PreflightOutcome { report, viewer })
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
        let name = crate::session::account::username(&registry, pk);
        let named = name.map_or_else(|| pk.to_string(), printable);
        crate::foundations::host::info(&format!(
            "{} entr{} read as {}; run with --account {named} to check {}.",
            entries.len(),
            if entries.len() == 1 {
                "y is"
            } else {
                "ies are"
            },
            crate::foundations::sentences::label(pk, name),
            if entries.len() == 1 { "it" } else { "them" },
        ));
    }
}

/// The webhook line for a run that is deliberately not posting one.
pub fn not_posted(webhook: Option<(&str, bool)>, no_webhook: bool) -> Option<Checked> {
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
pub async fn baseline_now(
    paths: &AppPaths,
    configured: Option<&WatchConfig>,
    secrets: &SecretStore,
    account: Option<&AccountPaths>,
    open_config: OpenConfig,
    make_front: impl FnMut() -> Front,
    observer: &mut dyn RunObserver,
) -> Result<()> {
    let in_use = account.map(|a| a.pk());
    let mut watched = watched_from(None, configured, in_use);
    watched.retain(|entry| entry.viewer() == in_use);
    run_viewers(
        paths,
        secrets,
        &watched,
        None,
        RunTiming::by_hand(snob_core::clock::now()),
        open_config,
        make_front,
        observer,
    )
    .await
    .into_result()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::monitor::payload::check_json;

    #[test]
    fn not_posting_is_not_the_same_as_having_nowhere_to_post() {
        const WHERE_TO: &str = "https://n8n.local/webhook/snob";

        let checked =
            not_posted(Some((WHERE_TO, true)), true).expect("the address was checked and not used");
        assert!(
            matches!(&checked.what, What::Webhook { destination, status: None, signed: true }
                if destination == WHERE_TO),
            "{:?}",
            checked.what
        );
        assert_eq!(checked.verdict, Verdict::Ok);
        assert_eq!(checked.problem, Some(Problem::NotPosted));

        assert!(not_posted(Some((WHERE_TO, true)), false).is_none());
        assert!(not_posted(None, true).is_none());

        let report = CheckReport {
            checked: vec![checked],
        };
        assert_eq!(
            check_json(&report, None, |_| String::new())["checks"][0]["what"],
            "webhook"
        );
    }
}
