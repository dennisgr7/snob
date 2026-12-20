use std::path::{Path, PathBuf};

use crate::store::db::shared::Shared;
use crate::store::fs_security::{is_safe_to_remove, remove_tree_patiently};
use crate::store::paths::{AccountPaths, AppPaths, JobId, app_dir_name};
use crate::store::registry::Registry;
use crate::store::secrets::{Kind, SecretStore};
use anyhow::Result;
use snob_core::Pk;
use snob_core::doc::ViewerRef;
use snob_core::doc::purge::Purged;

use crate::accounts::logout::{self, Browsers, Stopped};
use crate::session::app::Viewer;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub session: bool,
    pub accounts: Vec<Pk>,
    pub secrets: Vec<Kind>,
    pub directories: Vec<PathBuf>,
    pub only: Option<Viewer>,
    pub jobs: Vec<JobId>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        !self.session
            && self.secrets.is_empty()
            && self.directories.is_empty()
            && self.only.is_none()
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.session {
            lines.push("the stored session, from the system keyring and from disk".to_string());
        }
        if !self.secrets.is_empty() {
            let mut monitor = Vec::new();
            let mut mcp = false;
            for kind in &self.secrets {
                match kind {
                    Kind::WatchToken => monitor.push("webhook token"),
                    Kind::WatchSigningKey => monitor.push("signing key"),
                    Kind::McpKey => mcp = true,
                }
            }
            let mut named = Vec::new();
            if !monitor.is_empty() {
                named.push(format!("the monitor's {}", monitor.join(" and ")));
            }
            if mcp {
                named.push("the MCP key".to_string());
            }
            lines.push(format!(
                "stored secrets from the system keyring: {}",
                named.join(", ")
            ));
        }
        lines.extend(self.directories.iter().map(|d| d.display().to_string()));
        if !self.jobs.is_empty() {
            let ids: Vec<&str> = self.jobs.iter().map(JobId::as_str).collect();
            lines.push(format!(
                "the {} still running ({}), stopped first",
                if ids.len() == 1 { "job" } else { "jobs" },
                ids.join(", ")
            ));
        }
        if let Some(account) = &self.only {
            lines.push(format!(
                "{} from the accounts signed in here",
                account.label()
            ));
        }
        lines
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchReferences {
    pub count: usize,
    pub config_path: PathBuf,
}

pub fn watch_references(app_paths: &AppPaths, account: Pk) -> Option<WatchReferences> {
    let Ok(Some(watch)) = crate::store::config::load(app_paths) else {
        return None;
    };
    let count = watch
        .accounts
        .iter()
        .filter(|entry| entry.viewer == Some(account))
        .count();
    (count > 0).then(|| WatchReferences {
        count,
        config_path: crate::store::config::path(app_paths),
    })
}

pub fn survey(store: &SecretStore, app_paths: &AppPaths) -> Plan {
    let accounts = Registry::known_accounts(app_paths);
    Plan {
        session: store.sessions_stored(&accounts),
        accounts,
        secrets: store.secrets_stored(),
        directories: app_paths
            .owned_dirs()
            .into_iter()
            .filter(|dir| dir.exists())
            .filter(|dir| {
                let safe = is_safe_to_remove(dir);
                if !safe {
                    crate::foundations::host::warn(&format!(
                        "not removing {}: it is not where this tool's data belongs",
                        dir.display()
                    ));
                }
                safe
            })
            .collect(),
        only: None,
        jobs: app_paths
            .account_dirs()
            .into_iter()
            .flat_map(|pk| running_jobs(&app_paths.account(pk)))
            .collect(),
    }
}

fn running_jobs(account: &AccountPaths) -> Vec<JobId> {
    let now = snob_core::clock::now_ms().get();
    crate::jobs::all(account, now)
        .unwrap_or_default()
        .into_iter()
        .filter(|seen| !seen.status.is_over())
        .map(|seen| seen.id)
        .collect()
}

pub fn survey_account(store: &SecretStore, app_paths: &AppPaths, account: Viewer) -> Plan {
    let paths = app_paths.account(account.pk);
    Plan {
        session: store.session_of(&paths).something_is_stored(),
        accounts: Vec::new(),
        secrets: Vec::new(),
        directories: [paths.dir(), paths.browser_profile()]
            .into_iter()
            .filter(|dir| dir.exists() && is_safe_to_remove(dir))
            .collect(),
        jobs: running_jobs(&paths),
        only: Some(account),
    }
}

#[derive(Debug)]
pub struct Failure {
    pub what: String,
    pub why: String,
    pub why_without_paths: String,
    pub credential: bool,
}

#[derive(Debug)]
pub struct Outcome {
    pub jobs_stopped: usize,
    pub jobs_settled: bool,
    pub failures: Vec<Failure>,
}

async fn purge_account_for(
    plan: &Plan,
    store: &SecretStore,
    app_paths: &AppPaths,
    pk: Pk,
    omit_paths: bool,
) -> Result<Outcome> {
    let stopped = logout::stop_jobs(vec![app_paths.account(pk)]).await?;
    logout::sign_out_everywhere_for(
        app_paths,
        &[pk],
        Browsers::Of(pk),
        &[app_paths.browser_profile_for(pk)],
        omit_paths,
    )
    .await;
    Ok(executed(plan, store, app_paths, stopped))
}

pub async fn purge_everything(
    plan: &Plan,
    store: &SecretStore,
    app_paths: &AppPaths,
) -> Result<Outcome> {
    purge_everything_for(plan, store, app_paths, false).await
}

async fn purge_everything_for(
    plan: &Plan,
    store: &SecretStore,
    app_paths: &AppPaths,
    omit_paths: bool,
) -> Result<Outcome> {
    let pks = app_paths.account_dirs();
    let stopped = logout::stop_jobs(pks.iter().map(|pk| app_paths.account(*pk)).collect()).await?;
    logout::sign_out_everywhere_for(
        app_paths,
        &pks,
        Browsers::Quit,
        &crate::browser::headless::profile::every_profile(app_paths),
        omit_paths,
    )
    .await;
    Ok(executed(plan, store, app_paths, stopped))
}

fn executed(plan: &Plan, store: &SecretStore, app_paths: &AppPaths, stopped: Stopped) -> Outcome {
    let (jobs_stopped, jobs_settled) = (stopped.jobs, stopped.settled);
    let failures = execute(plan, store, app_paths, || stopped.release());
    Outcome {
        jobs_stopped,
        jobs_settled,
        failures,
    }
}

pub fn planned(
    store: &SecretStore,
    app_paths: &AppPaths,
    only: Option<Viewer>,
) -> (Plan, Option<WatchReferences>) {
    match only {
        Some(account) => {
            let watched = watch_references(app_paths, account.pk);
            (survey_account(store, app_paths, account), watched)
        }
        None => (survey(store, app_paths), None),
    }
}

pub async fn carry_out(
    plan: &Plan,
    watched: Option<&WatchReferences>,
    store: &SecretStore,
    app_paths: &AppPaths,
    omit_paths: bool,
) -> Result<Purged> {
    let outcome = match &plan.only {
        Some(account) => purge_account_for(plan, store, app_paths, account.pk, omit_paths).await?,
        None => purge_everything_for(plan, store, app_paths, omit_paths).await?,
    };
    for failure in &outcome.failures {
        if omit_paths {
            let what = if failure.credential {
                "the stored credentials"
            } else {
                "a stored directory"
            };
            crate::foundations::host::warn(&format!(
                "could not remove {what}: {}",
                failure.why_without_paths
            ));
        } else {
            crate::foundations::host::warn(&format!(
                "could not remove {}: {}",
                failure.what, failure.why
            ));
        }
    }
    Ok(document(plan, watched, Some(&outcome), Purged::DONE))
}

pub async fn carry_out_exposed(
    store: &SecretStore,
    app_paths: &AppPaths,
    exposed: &[Pk],
    left_alone: Vec<Pk>,
) -> Result<Purged> {
    let mut merged: Option<Purged> = None;
    for viewer in exposed_viewers(app_paths, exposed) {
        let (plan, watched) = planned(store, app_paths, Some(viewer));
        let one = carry_out(&plan, watched.as_ref(), store, app_paths, true).await?;
        merged = Some(match merged {
            None => one,
            Some(mut all) => {
                all.removes.extend(one.removes);
                all.removed |= one.removed;
                all.session |= one.session;
                all.jobs_stopped += one.jobs_stopped;
                all.jobs_settled &= one.jobs_settled;
                all.not_removed += one.not_removed;
                all.session_survived |= one.session_survived;
                all.watched_as_viewer += one.watched_as_viewer;
                all.text = one.text;
                all
            }
        });
    }
    let mut done = merged.unwrap_or_else(|| document(&Plan::default(), None, None, ""));
    done.account = None;
    done.watch_file = None;
    if exposed.is_empty() {
        done.text = Purged::NOTHING_ALLOWED.to_string();
    } else if done.not_removed > 0 {
        done.text = Purged::NOT_ALL.to_string();
    } else {
        done.text = Purged::DONE.to_string();
    }
    Ok(done.leaving_alone(left_alone))
}

pub fn exposed_viewers(app_paths: &AppPaths, exposed: &[Pk]) -> Vec<Viewer> {
    let registry = Registry::load(app_paths).unwrap_or_default();
    exposed
        .iter()
        .map(|pk| Viewer {
            pk: *pk,
            username: registry.get(*pk).map(|account| account.username.clone()),
        })
        .collect()
}

pub fn document(
    plan: &Plan,
    watched: Option<&WatchReferences>,
    outcome: Option<&Outcome>,
    text: &str,
) -> Purged {
    let not_removed = outcome.map_or(0, |outcome| outcome.failures.len());
    let session_survived =
        outcome.is_some_and(|outcome| outcome.failures.iter().any(|failure| failure.credential));
    let text = if plan.is_empty() {
        Purged::NOTHING_STORED
    } else if not_removed > 0 {
        Purged::NOT_ALL
    } else {
        text
    };
    Purged {
        account: plan.only.as_ref().map(|account| ViewerRef {
            pk: account.pk,
            username: account.safe_username(),
        }),
        removes: plan.lines(),
        removed: outcome.is_some(),
        session: plan.session,
        jobs_stopped: outcome.map_or(0, |outcome| outcome.jobs_stopped),
        jobs_settled: outcome.is_none_or(|outcome| outcome.jobs_settled),
        not_removed,
        session_survived,
        watched_as_viewer: watched.map_or(0, |watched| watched.count),
        watch_file: watched.map(|watched| watched.config_path.display().to_string()),
        text: text.to_string(),
        left_alone: Vec::new(),
    }
}

pub fn execute(
    plan: &Plan,
    store: &SecretStore,
    app_paths: &AppPaths,
    between: impl FnOnce(),
) -> Vec<Failure> {
    let mut failures = Vec::new();

    let credentials = match &plan.only {
        Some(account) => store.session_of(&app_paths.account(account.pk)).delete(),
        None => store.delete_all(&plan.accounts).and_then(|()| {
            let (kept, _) = crate::store::automations::list(app_paths);
            for automation in kept {
                let nodes = automation
                    .nodes
                    .iter()
                    .filter(|node| matches!(node.step, snob_core::automation::Step::Webhook(_)))
                    .map(|node| node.id);
                store.forget_webhook_secrets(&automation.id, nodes)?;
            }
            Ok(())
        }),
    };
    if let Err(e) = credentials {
        failures.push(Failure {
            what: "the stored credentials".to_string(),
            why: e.to_string(),
            why_without_paths: e.without_paths(),
            credential: true,
        });
    }
    between();

    if plan.only.is_none() {
        crate::telemetry::stop();
    }

    for dir in &plan.directories {
        if let Err(e) = remove_tree_patiently(dir) {
            let why = e.to_string();
            failures.push(Failure {
                what: dir.display().to_string(),
                why_without_paths: why.clone(),
                why,
                credential: false,
            });
        }
    }

    for dir in &plan.directories {
        remove_if_empty(dir.parent());
    }

    let left = match &plan.only {
        _ if failures.iter().all(|failure| failure.credential) => Vec::new(),
        Some(account) => vec![account.pk],
        None => app_paths.account_dirs(),
    };
    for pk in left {
        if let Err(e) = app_paths.account(pk).sign_out() {
            tracing::debug!(account = %pk, error = %e, "could not sign out again what was left");
        }
    }

    if let Some(account) = &plan.only
        && app_paths.shared_db_file().exists()
        && let Err(e) = Shared::open(app_paths).and_then(|shared| shared.forget(account.pk))
    {
        failures.push(Failure {
            what: format!(
                "the push-backs on {} that the other accounts read",
                account.label()
            ),
            why: e.to_string(),
            why_without_paths: "could not update the shared state".to_string(),
            credential: false,
        });
    }

    if let Some(account) = &plan.only
        && let Err(e) = Registry::update(app_paths, |registry| registry.remove(account.pk))
    {
        failures.push(Failure {
            what: format!("{} from the accounts signed in here", account.label()),
            why: e.to_string(),
            why_without_paths: "could not update the account list".to_string(),
            credential: false,
        });
    }

    failures
}

fn remove_if_empty(dir: Option<&Path>) {
    if let Some(dir) = dir
        && dir.file_name().is_some_and(|name| name == app_dir_name())
        && is_safe_to_remove(dir)
    {
        let _ = std::fs::remove_dir(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_plan_lists_nothing() {
        assert!(Plan::default().is_empty());
        assert!(Plan::default().lines().is_empty());
    }

    #[test]
    fn the_listing_covers_the_session_and_every_directory() {
        let plan = Plan {
            session: true,
            accounts: vec![],
            secrets: vec![],
            directories: vec![PathBuf::from("/tmp/one"), PathBuf::from("/tmp/two")],
            only: None,
            jobs: vec![],
        };
        let lines = plan.lines();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("session"));
        assert!(lines[1].contains("one"));
        assert!(lines[2].contains("two"));
    }

    #[test]
    fn the_listing_names_the_monitors_secrets_too() {
        let plan = Plan {
            session: false,
            accounts: vec![],
            secrets: vec![Kind::WatchToken, Kind::WatchSigningKey],
            directories: vec![],
            only: None,
            jobs: vec![],
        };
        assert!(!plan.is_empty(), "two live credentials are not nothing");

        let lines = plan.lines();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("webhook token"), "{lines:?}");
        assert!(lines[0].contains("signing key"), "{lines:?}");
        assert!(
            !lines[0].contains("session"),
            "there is no session here to claim: {lines:?}"
        );
    }

    #[test]
    fn the_listing_names_the_mcp_key_as_its_own() {
        let plan = |secrets: Vec<Kind>| Plan {
            secrets,
            ..Plan::default()
        };

        let lines = plan(vec![Kind::McpKey]).lines();
        assert_eq!(
            lines,
            vec!["stored secrets from the system keyring: the MCP key".to_string()]
        );
        assert!(!lines[0].contains("monitor"), "{lines:?}");

        let lines = plan(vec![Kind::WatchToken, Kind::WatchSigningKey, Kind::McpKey]).lines();
        assert_eq!(
            lines,
            vec![
                "stored secrets from the system keyring: the monitor's webhook token and \
                 signing key, the MCP key"
                    .to_string()
            ]
        );
    }

    #[test]
    fn a_plan_with_no_session_and_no_directories_removes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let store = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-purge-empty-{}", std::process::id()));

        let failures = execute(&Plan::default(), &store, &paths, || {});
        assert!(failures.is_empty());
    }

    #[test]
    fn watch_references_counts_matching_viewers() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        assert!(watch_references(&paths, Pk::new(42)).is_none());

        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(
            crate::store::config::path(&paths),
            r#"
[[account]]
target = "someone"
viewer = 42

[[account]]
target = "other"
viewer = 99
"#,
        )
        .unwrap();

        let refs = watch_references(&paths, Pk::new(42)).unwrap();
        assert_eq!(refs.count, 1);
        assert!(watch_references(&paths, Pk::new(7)).is_none());
    }
}
