//! CLI adapters and rendering for `snob watch check` and `setup` baseline.

use anyhow::Result;
use snob_core::model::printable;
use snob_engine::automation::monitor::check::{CheckReport, Verdict, What};
use snob_engine::automation::monitor::preflight::{self, PreflightOptions};
use snob_engine::foundations::sentences;
use snob_engine::local::paths::{AccountPaths, AppPaths};
use snob_engine::local::secrets::SecretStore;
use snob_engine::local::watch_config::WatchConfig;

use crate::cli::{SigningKey, WatchCheckArgs};

use super::run::{CliObserver, Printing};

/// The checks themselves, without the printing, so `setup` can run them too.
pub(super) async fn preflight(
    args: &WatchCheckArgs,
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
) -> Result<CheckReport> {
    let options = PreflightOptions {
        sign_with: args.sign_with.as_ref().and_then(SigningKey::secret),
        no_webhook: args.no_webhook,
    };
    let outcome = preflight::preflight(
        &options,
        secrets,
        paths,
        account,
        crate::front::open_config(),
        || crate::front::front(false),
    )
    .await?;
    if let Some(viewer) = outcome.viewer {
        crate::front::act_as(viewer);
    }
    Ok(outcome.report)
}

/// Walks the configured accounts once, so there is something to compare
/// against.
pub(super) async fn baseline_now(
    paths: &AppPaths,
    configured: Option<&WatchConfig>,
    secrets: &SecretStore,
    account: Option<&AccountPaths>,
) -> Result<()> {
    let mut observer = CliObserver::new(Printing::unattended(false));
    preflight::baseline_now(
        paths,
        configured,
        secrets,
        account,
        crate::front::open_config(),
        || crate::front::front(true),
        &mut observer,
    )
    .await
}

/// One line per check, in the order they were made.
pub(super) fn describe_check(report: &CheckReport) -> Vec<String> {
    let mut lines = Vec::new();
    for checked in &report.checked {
        let (label, detail) = match &checked.what {
            What::NotConfigured => ("config".to_string(), String::new()),
            What::Schedule { next } => (
                "schedule".to_string(),
                next.iter()
                    .map(|at| sentences::stored_on(*at))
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
                sentences::target_label(target.as_deref()),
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
                        format!("stored on {}", sentences::stored_on(*at))
                    }
                    None => "nothing stored yet".to_string(),
                },
            ),
            What::Posts {
                target,
                save_to,
                baseline_at,
            } => (
                format!("{} posts", sentences::target_label(target.as_deref())),
                [
                    baseline_at.map(|at| format!("seen since {}", sentences::stored_on(at))),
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
        let mut line = format!("{mark}  {label:<16}{detail}")
            .trim_end()
            .to_string();
        if let Some(problem) = &checked.problem {
            let problem = super::say::problem_line(problem);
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
    use snob_engine::automation::monitor::check::Problem;
    use snob_engine::automation::monitor::preflight::not_posted;

    #[test]
    fn not_posting_is_not_the_same_as_having_nowhere_to_post() {
        const WHERE_TO: &str = "https://n8n.local/webhook/snob";

        let checked =
            not_posted(Some((WHERE_TO, true)), true).expect("the address was checked and not used");
        assert!(
            super::super::say::problem_line(&Problem::NotPosted).contains("--no-webhook"),
            "which is the flag it has to name"
        );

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
        assert_eq!(report.verdict(), Verdict::Ok);
        assert!(matches!(report.checked[0].what, What::Webhook { .. }));
    }
}
