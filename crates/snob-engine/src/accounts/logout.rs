use std::path::PathBuf;

use crate::store::fs_security::{is_safe_to_remove, remove_tree_patiently};
use crate::store::paths::{AccountPaths, AppPaths};
use crate::store::registry::Registry;
use crate::store::secrets::{SecretStore, SecretsError};
use snob_core::Pk;
use snob_core::doc::sign_out::SignedOut;
use snob_core::model::printable;

use crate::browser::owner;
use crate::foundations::exit::ExitError;
use crate::foundations::facts::Viewer;
use crate::jobs::Stopping;
use crate::session::account::Unresolved;
use snob_core::outcome::Outcome;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Leaving {
    One(Option<String>),
    All,
}

impl Leaving {
    pub fn who(&self, paths: &AppPaths, acting: Option<&Viewer>) -> anyhow::Result<Who> {
        match self {
            Self::All => Ok(Who::of(paths, None, true)),
            Self::One(None) => Ok(Who::of(paths, acting.map(|viewer| viewer.pk), false)),
            Self::One(Some(name)) => {
                let who = Who::named(paths, name)?;
                match acting {
                    Some(viewer) if who.leaving == [viewer.pk] => Ok(who),
                    _ => Err(not_this_account()),
                }
            }
        }
    }
}

fn not_this_account() -> anyhow::Error {
    ExitError::new(
        Outcome::Error,
        "this acts as another account than the one it was asked to sign out, so nothing \
         was signed out",
    )
    .with_reason("not_this_account")
    .into()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub leaving: Vec<Pk>,
    pub sweep: bool,
}

impl Who {
    pub fn of(paths: &AppPaths, account: Option<Pk>, all: bool) -> Self {
        let everyone = Registry::known_accounts(paths);
        let all = all || account.is_none();
        let sweep = all || everyone.len() <= 1;
        let leaving = match account {
            Some(pk) if !all => vec![pk],
            _ => everyone,
        };
        Self { leaving, sweep }
    }

    pub fn one(paths: &AppPaths, pk: Pk) -> Self {
        Self::of(paths, Some(pk), false)
    }

    pub fn named(paths: &AppPaths, name: &str) -> anyhow::Result<Self> {
        let registry = Registry::load(paths)?;
        match crate::session::account::named(name, &registry) {
            Ok(viewer) => Ok(Self::one(paths, viewer.pk)),
            Err(Unresolved::Unknown(_) | Unresolved::NoAccount) => Err(nobody_named(name)),
            Err(other) => Err(other.into_error()),
        }
    }

    pub fn accounts(&self, paths: &AppPaths) -> Vec<AccountPaths> {
        self.leaving.iter().map(|pk| paths.account(*pk)).collect()
    }

    fn profiles(&self, paths: &AppPaths) -> Vec<PathBuf> {
        if self.sweep {
            crate::browser::headless::profile::every_profile(paths)
        } else {
            self.leaving
                .iter()
                .map(|pk| paths.browser_profile_for(*pk))
                .collect()
        }
    }
}

fn nobody_named(name: &str) -> anyhow::Error {
    ExitError::new(
        Outcome::Error,
        format!(
            "no account {} is signed in here, so nothing was signed out",
            printable(name.trim())
        ),
    )
    .with_reason("no_such_account")
    .with_hint("see \"snob account list\"")
    .into()
}

pub struct Stopped {
    held: Vec<Stopping>,
    pub jobs: usize,
    pub settled: bool,
}

impl Stopped {
    pub fn held(&self) -> &[Stopping] {
        &self.held
    }

    pub fn release(self) {
        drop(self.held);
    }
}

pub async fn stop_jobs(accounts: Vec<AccountPaths>) -> anyhow::Result<Stopped> {
    let (held, settled) = crate::jobs::stop_every_job(accounts).await?;
    if !settled {
        crate::foundations::host::warn("a job did not stop in time; what it holds may not all go");
    }
    Ok(Stopped {
        jobs: held.iter().map(|jobs| jobs.ids.len()).sum(),
        held,
        settled,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browsers {
    Of(Pk),
    Every,
    Quit,
}

pub async fn sign_out_everywhere(
    paths: &AppPaths,
    leaving: &[Pk],
    browsers: Browsers,
    profiles: &[PathBuf],
) {
    sign_out_everywhere_for(paths, leaving, browsers, profiles, false).await;
}

pub async fn sign_out_everywhere_for(
    paths: &AppPaths,
    leaving: &[Pk],
    browsers: Browsers,
    profiles: &[PathBuf],
    omit_paths: bool,
) {
    owner::sign_out_for(paths, leaving, omit_paths);
    match browsers {
        Browsers::Of(pk) => owner::release(paths, Some(pk)).await,
        Browsers::Every => owner::release(paths, None).await,
        Browsers::Quit => owner::quit(paths).await,
    }
    owner::let_go_of(profiles).await;
}

#[derive(Debug)]
pub struct Left {
    pub had_session: bool,
    pub sessions: Result<(), SecretsError>,
    pub profiles_deleted: bool,
    pub too_close: Vec<PathBuf>,
    pub profile_failure: Option<(PathBuf, std::io::Error)>,
}

pub async fn sign_out(
    secrets: &SecretStore,
    paths: &AppPaths,
    who: &Who,
    held: &[Stopping],
) -> Left {
    sign_out_for(secrets, paths, who, held, false).await
}

async fn sign_out_for(
    secrets: &SecretStore,
    paths: &AppPaths,
    who: &Who,
    _held: &[Stopping],
    omit_paths: bool,
) -> Left {
    let browsers = match who.leaving.as_slice() {
        [one] if !who.sweep => Browsers::Of(*one),
        _ => Browsers::Every,
    };
    let profiles = who.profiles(paths);
    sign_out_everywhere_for(paths, &who.leaving, browsers, &profiles, omit_paths).await;
    let stores: Vec<_> = who
        .leaving
        .iter()
        .map(|pk| secrets.session_of(&paths.account(*pk)))
        .collect();
    let had_session = stores.iter().any(|s| s.something_is_stored());
    let mut sessions = Ok(());
    for store in &stores {
        let deleted = store.delete();
        if sessions.is_ok() {
            sessions = deleted;
        }
    }
    for pk in &who.leaving {
        let account = paths.account(*pk);
        crate::store::viewer::Card::forget(&account);
        if let Err(e) = crate::store::cache::forget(&account) {
            tracing::debug!(error = %e, "an account's cache could not be removed");
        }
    }

    let mut profiles_deleted = false;
    let mut too_close = Vec::new();
    let mut profile_failure = None;
    for profile in profiles {
        if !profile.exists() {
            continue;
        }
        if !is_safe_to_remove(&profile) {
            too_close.push(profile);
            continue;
        }
        match remove_tree_patiently(&profile) {
            Ok(()) => profiles_deleted = true,
            Err(e) => {
                profile_failure.get_or_insert((profile, e));
            }
        }
    }

    Left {
        had_session,
        sessions,
        profiles_deleted,
        too_close,
        profile_failure,
    }
}

pub async fn leave(
    secrets: &SecretStore,
    paths: &AppPaths,
    who: &Who,
    omit_paths: bool,
) -> anyhow::Result<SignedOut> {
    let stopped = stop_jobs(who.accounts(paths)).await?;
    let Left {
        had_session,
        sessions,
        profiles_deleted,
        too_close,
        profile_failure,
    } = sign_out_for(secrets, paths, who, stopped.held(), omit_paths).await;
    let (jobs_stopped, jobs_settled) = (stopped.jobs, stopped.settled);
    stopped.release();

    for profile in too_close {
        if omit_paths {
            crate::foundations::host::warn(
                "a browser profile is too close to the root to remove; delete it by hand",
            );
        } else {
            crate::foundations::host::warn(&format!(
                "{} is too close to the root to remove; delete it by hand",
                profile.display()
            ));
        }
    }
    if sessions.is_err()
        && let Some((profile, io)) = &profile_failure
    {
        if omit_paths {
            crate::foundations::host::warn(&format!(
                "a browser profile could not be removed either: {io}"
            ));
        } else {
            crate::foundations::host::warn(&format!(
                "{} could not be removed either: {io}",
                profile.display()
            ));
        }
    }
    if let Err(e) = sessions {
        return Err(if omit_paths {
            anyhow::anyhow!("{}", e.without_paths())
        } else {
            e.into()
        });
    }
    if let Some((profile, e)) = profile_failure {
        let context = if omit_paths {
            "a browser profile could not be removed".to_string()
        } else {
            format!("{} could not be removed", profile.display())
        };
        return Err(anyhow::Error::new(e).context(context));
    }
    Ok(SignedOut {
        accounts: who.leaving.clone(),
        every_profile: who.sweep,
        had_session,
        profiles_deleted,
        jobs_stopped,
        jobs_settled,
        text: SignedOut::said(had_session, profiles_deleted, who.sweep),
        left_alone: Vec::new(),
    })
}
