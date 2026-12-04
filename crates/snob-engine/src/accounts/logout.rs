//! Signing out: the session and the browser profile of an account, or of
//! every one, removed from this computer.
//!
//! **The order is docs/engine.md's "Signing out"**, and it is the one a
//! purge starts with too: the jobs stopped and their lock held to the end
//! ([`stop_jobs`]), every other process signed out and the browsers let go
//! of ([`sign_out_everywhere`]), and only then the session and the profiles
//! removed. **Which accounts leave is [`Leaving`]'s**: a name is that
//! account or a refusal, never every one, and only the account a call acts
//! as.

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

/// Which accounts a sign-out is for, as a front asks for them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Leaving {
    /// One account: the one named, by username or pk, which must be the
    /// one the call acts as; with no name the one the call acts as, and
    /// when it acts as none, every account found (a list of accounts that
    /// is gone must not leave sessions behind). **No name is for a call
    /// as `Who::Active` alone** (`snob logout`): a front that knows the
    /// account, by pk or by name, names it, so a list that is gone is a
    /// refusal and never every account.
    One(Option<String>),
    /// Every account found here, and every browser profile.
    All,
}

impl Leaving {
    /// The accounts that leave, for a call acting as `acting`, from files
    /// only. **A name never widens**: one that is nobody's is
    /// `no_such_account`, and one that is not `acting`'s is
    /// `not_this_account`, nothing signed out either way.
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

/// The refusal of a sign-out of an account other than the one the call
/// acts as.
fn not_this_account() -> anyhow::Error {
    ExitError::new(
        Outcome::Error,
        "this acts as another account than the one it was asked to sign out, so nothing \
         was signed out",
    )
    .with_reason("not_this_account")
    .into()
}

/// Which accounts a sign-out is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub leaving: Vec<Pk>,
    /// Every profile there is goes, not only those of the accounts leaving:
    /// no other account's is to be kept.
    pub sweep: bool,
}

impl Who {
    /// `account` alone, or with `all` or no account every one found: a
    /// registry that is gone must not leave the sessions behind while the
    /// profiles are swept. **Never for an account that was named**: that is
    /// [`Who::named`]'s, which a name that is nobody's never turns into
    /// everybody.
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

    /// The one account `pk` is.
    pub fn one(paths: &AppPaths, pk: Pk) -> Self {
        Self::of(paths, Some(pk), false)
    }

    /// The account `name` names (`--account`, `SNOB_ACCOUNT`, an agent's
    /// call), by username or pk, **or a refusal**, `no_such_account`, with
    /// nothing signed out: with no account registered here a name is still
    /// nobody's, never every account found on disk.
    pub fn named(paths: &AppPaths, name: &str) -> anyhow::Result<Self> {
        let registry = Registry::load(paths)?;
        match crate::session::account::named(name, &registry) {
            Ok(viewer) => Ok(Self::one(paths, viewer.pk)),
            Err(Unresolved::Unknown(_) | Unresolved::NoAccount) => Err(nobody_named(name)),
            Err(other) => Err(other.into_error()),
        }
    }

    /// The accounts whose jobs are stopped first ([`crate::jobs::stop_every_job`]).
    pub fn accounts(&self, paths: &AppPaths) -> Vec<AccountPaths> {
        self.leaving.iter().map(|pk| paths.account(*pk)).collect()
    }

    /// The browser profiles that go with them.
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

/// The refusal of a sign-out of `name`, which is no account signed in here.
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

/// The jobs of the accounts leaving, stopped, **and their jobs locks held
/// while this lives**: a walk still running would go on with a session
/// being deleted, and a job started meanwhile would find it.
pub struct Stopped {
    held: Vec<Stopping>,
    /// How many were asked to stop.
    pub jobs: usize,
    /// Whether every one of them stopped in time.
    pub settled: bool,
}

impl Stopped {
    /// The jobs locks, for what removes the accounts' files while they are
    /// held.
    pub fn held(&self) -> &[Stopping] {
        &self.held
    }

    /// Lets go of the jobs locks.
    pub fn release(self) {
        drop(self.held);
    }
}

/// The first step of a sign-out and of a purge: every job of `accounts`
/// stopped, each one's lock held ([`Stopped`]), and said when one did not
/// stop in time; **what follows goes on either way**, so no session is
/// kept over its jobs.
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

/// Which browsers are let go of before an account's files go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browsers {
    /// The browser of one account; the owner and the others' stay.
    Of(Pk),
    /// Every account's browser; the owner stays.
    Every,
    /// The owner asked to leave, as the whole data directory goes with its
    /// log.
    Quit,
}

/// The second step: every other process still holding a session of
/// `leaving`'s (a walk typed in another terminal, the monitor's run, an
/// agent's call) is refused its next request, the browsers are let go of
/// (one running on a profile about to go would write into it as it went, or
/// keep Windows from removing it), and so are `profiles`: a walk running
/// its own browser (`SNOB_NO_OWNER`) closes it once it sees the account
/// signed out, and until then would make a removed profile again.
pub async fn sign_out_everywhere(
    paths: &AppPaths,
    leaving: &[Pk],
    browsers: Browsers,
    profiles: &[PathBuf],
) {
    sign_out_everywhere_for(paths, leaving, browsers, profiles, false).await;
}

/// [`sign_out_everywhere`], omitting paths on this computer from any warning
/// when `omit_paths` is set (AGENTS.md, rule 9).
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

/// What a sign-out removed, and what refused to go.
#[derive(Debug)]
pub struct Left {
    /// Whether any of the accounts had a session stored.
    pub had_session: bool,
    /// Whether every stored session went.
    pub sessions: Result<(), SecretsError>,
    /// Whether any profile was removed.
    pub profiles_deleted: bool,
    /// Profiles not removed for being too close to the root.
    pub too_close: Vec<PathBuf>,
    /// The first profile that could not be removed, and why.
    pub profile_failure: Option<(PathBuf, std::io::Error)>,
}

/// Signs `who` out for every process, then removes their sessions and
/// profiles. **`_held` is their jobs, stopped, and their jobs locks**, which
/// the caller keeps until this returns: a walk still running would go on with
/// the session being deleted, and start a browser again on a profile about to
/// go.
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
    // Read through the store, which owns what counts as a stored session: a
    // corrupt credential is still a credential.
    let had_session = stores.iter().any(|s| s.something_is_stored());
    // Every one is attempted, and the first refusal kept.
    let mut sessions = Ok(());
    for store in &stores {
        let deleted = store.delete();
        if sessions.is_ok() {
            sessions = deleted;
        }
    }
    // What each showed of itself goes with its session, and what each was
    // shown of others with it.
    for pk in &who.leaving {
        let account = paths.account(*pk);
        crate::store::viewer::Card::forget(&account);
        if let Err(e) = crate::store::cache::forget(&account) {
            tracing::debug!(error = %e, "an account's cache could not be removed");
        }
    }

    // **Always.** The browser profile is where every request is sent from
    // (`headless/`), so it holds the live session, kept current by the
    // browser, and a sign-out that left it would leave the session on the
    // machine while saying it had gone.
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
        // Collected, as the sessions' refusal is: one must not decide the
        // other.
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

/// **The whole sign-out**, in docs/engine.md's order: `who`'s jobs stopped
/// and their locks held to the end, then [`sign_out`]. What refused to go is
/// said as a warning and the first refusal is the error, the session's
/// before a profile's; otherwise what went. With `omit_paths`, no path on
/// this computer reaches a warning or an error (AGENTS.md, rule 9).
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
    // After the profiles, so that one refusal does not decide the other.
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
