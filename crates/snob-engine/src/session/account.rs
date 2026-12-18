//! Which account a command acts as.
//!
//! **Everything that acts as an account is handed one resolved here**, and the
//! order is fixed: `--account`, then `SNOB_ACCOUNT`, then the active account,
//! then the only one there is.

use crate::store::paths::AppPaths;
pub use crate::store::registry::{Registered, Registry, RegistryError};
use crate::store::secrets::SecretStore;
use snob_core::model::printable;
use snob_core::{Epoch, Pk};

use crate::foundations::exit::ExitError;
use crate::session::app::Viewer;
use snob_core::doc::ViewerRef;
use snob_core::doc::accounts::{Access, AccountRow as AccountRowDoc, Accounts, Kept, Used};
use snob_core::outcome::Outcome;

/// The username `pk` last signed in with, if it is registered and had one.
pub fn username(registry: &Registry, pk: Pk) -> Option<&str> {
    registry
        .get(pk)
        .map(|account| account.username.as_str())
        .filter(|name| !name.is_empty())
}

/// The account as a run acting as it is reported, with the username it had when
/// it last signed in.
impl From<&Registered> for Viewer {
    fn from(account: &Registered) -> Self {
        Self {
            pk: account.pk,
            username: Some(account.username.clone()).filter(|name| !name.is_empty()),
        }
    }
}

/// Why no account could be chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unresolved {
    /// No account is signed in here.
    NoAccount,
    /// The name given is no account signed in here.
    Unknown(String),
    /// The name given is the username of more than one account.
    Ambiguous(String),
    /// Several accounts are signed in, none is active and none was named.
    NoneChosen,
}

impl Unresolved {
    /// The refusal, with the exit code it carries: no account at all is the
    /// missing session every command already reports; the rest are mistakes
    /// in what was asked.
    pub fn into_error(self) -> anyhow::Error {
        match self {
            Self::NoAccount => crate::foundations::sentences::no_session(),
            Self::Unknown(name) => ExitError::new(
                Outcome::Error,
                format!("no account {} is signed in here", shown(&name)),
            )
            .with_reason("no_such_account")
            .with_hint("see \"snob account list\", or sign in as it with \"snob login --add\"")
            .into(),
            Self::Ambiguous(name) => ExitError::new(
                Outcome::Error,
                format!("more than one account here is {}", shown(&name)),
            )
            .with_hint("name it by its id")
            .into(),
            Self::NoneChosen => ExitError::new(
                Outcome::Error,
                "several accounts are signed in here and none is active",
            )
            .with_hint(
                "pick one with \"snob account use\", or name one with --account or SNOB_ACCOUNT",
            )
            .into(),
        }
    }
}

/// The account a command acts as, from what was typed, the environment and
/// the registry, in that order.
pub fn resolve(
    flag: Option<&str>,
    env: Option<&str>,
    registry: &Registry,
) -> Result<Viewer, Unresolved> {
    if registry.accounts.is_empty() {
        return Err(Unresolved::NoAccount);
    }
    if let Some(name) = given(flag, env) {
        return named(name, registry);
    }
    let active = registry.active_account();
    let only = match registry.accounts.as_slice() {
        [only] => Some(only),
        _ => None,
    };
    active
        .or(only)
        .map(Viewer::from)
        .ok_or(Unresolved::NoneChosen)
}

/// The name this run was given, by `--account` or else `SNOB_ACCOUNT`.
pub fn given<'a>(flag: Option<&'a str>, env: Option<&'a str>) -> Option<&'a str> {
    flag.or(env).map(str::trim).filter(|name| !name.is_empty())
}

/// [`resolve`] for a command that also has something to do with no account
/// signed in at all.
pub fn resolve_if_any(
    flag: Option<&str>,
    env: Option<&str>,
    registry: &Registry,
) -> anyhow::Result<Option<Viewer>> {
    match resolve(flag, env, registry) {
        Ok(resolved) => Ok(Some(resolved)),
        Err(Unresolved::NoAccount) => Ok(None),
        Err(other) => Err(other.into_error()),
    }
}

/// The account `name` names, by id or username, with no fallback to the
/// active one: an empty name is no account's.
pub fn named(name: &str, registry: &Registry) -> Result<Viewer, Unresolved> {
    if registry.accounts.is_empty() {
        return Err(Unresolved::NoAccount);
    }
    let name = name.trim();
    let name = name.strip_prefix('@').unwrap_or(name);
    if let Ok(pk) = name.parse::<Pk>()
        && let Some(account) = registry.get(pk)
    {
        return Ok(account.into());
    }
    let mut matching = registry
        .accounts
        .iter()
        .filter(|account| !name.is_empty() && account.username.eq_ignore_ascii_case(name));
    match (matching.next(), matching.next()) {
        (Some(account), None) => Ok(account.into()),
        (None, _) => Err(Unresolved::Unknown(name.to_string())),
        (Some(_), Some(_)) => Err(Unresolved::Ambiguous(name.to_string())),
    }
}

/// A name somebody typed, as a refusal repeats it.
fn shown(name: &str) -> String {
    format!("@{}", printable(name))
}

/// One account registered on this computer, with its stored session backend
/// and when its database last changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRow {
    pub pk: Pk,
    pub username: String,
    pub active: bool,
    /// Where its session is stored: `keyring`, `file`, `unreadable` when
    /// something is there that does not read as one, or nothing.
    pub session: Option<&'static str>,
    /// When its database last changed.
    pub last_used: Option<Epoch>,
}

/// The accounts signed in on this computer, the active one, and the one a
/// command with these overrides would act as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountList {
    pub active: Option<Pk>,
    pub viewer: Option<Viewer>,
    pub accounts: Vec<AccountRow>,
}

/// Lists the accounts registered under `paths`, inspecting each account's
/// stored session backend and database modification timestamp.
pub fn list_accounts(
    secrets: &SecretStore,
    paths: &AppPaths,
    flag: Option<&str>,
    env: Option<&str>,
) -> anyhow::Result<AccountList> {
    let registry = Registry::load(paths)?;
    // Several accounts and none chosen is what this command helps with, so
    // only a name that fits no account, or more than one, is refused.
    let viewer = match resolve(flag, env, &registry) {
        Ok(viewer) => Some(viewer),
        Err(Unresolved::NoAccount | Unresolved::NoneChosen) => None,
        Err(refused) => return Err(refused.into_error()),
    };
    Ok(listed_in(&registry, secrets, paths, viewer))
}

/// The accounts registered under `paths`, as [`list_accounts`] lists them,
/// for a run already resolved to `viewer` (`Who::ActiveIfChosen`).
pub fn listed(
    secrets: &SecretStore,
    paths: &AppPaths,
    viewer: Option<Viewer>,
) -> anyhow::Result<AccountList> {
    Ok(listed_in(&Registry::load(paths)?, secrets, paths, viewer))
}

fn listed_in(
    registry: &Registry,
    secrets: &SecretStore,
    paths: &AppPaths,
    viewer: Option<Viewer>,
) -> AccountList {
    let active = registry.active_account().map(|account| account.pk);
    let accounts = registry
        .accounts
        .iter()
        .map(|account| {
            let account_paths = paths.account(account.pk);
            let session = match secrets.session_of(&account_paths).load_located() {
                Ok(Some((_, backend))) => Some(backend.as_str()),
                Ok(None) => None,
                Err(_) => Some("unreadable"),
            };
            AccountRow {
                pk: account.pk,
                username: account.username.clone(),
                active: active == Some(account.pk),
                session,
                last_used: modified(&account_paths.db_file()),
            }
        })
        .collect();

    AccountList {
        active,
        viewer,
        accounts,
    }
}

impl AccountList {
    /// The list as every front answers it.
    pub fn document(&self) -> Accounts {
        Accounts {
            active: self.active,
            accounts: self
                .accounts
                .iter()
                .map(|row| AccountRowDoc {
                    pk: row.pk,
                    username: row.username.clone(),
                    active: row.active,
                    session: row.session.and_then(Kept::parse),
                    last_used: row.last_used,
                    access: Access::Allowed,
                    note: None,
                })
                .collect(),
            viewer: self.viewer.as_ref().map(reference),
        }
    }
}

/// The account as a document names it: by its pk and its name, printable.
fn reference(viewer: &Viewer) -> ViewerRef {
    ViewerRef {
        pk: viewer.pk,
        username: viewer.safe_username(),
    }
}

/// What switching the active account produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedAccount {
    pub chosen: Viewer,
    pub previous: Option<Viewer>,
    pub has_session: bool,
}

/// Makes the account named by `name` the active account under the registry
/// lock, returning the chosen account, the previous active one (if any), and
/// whether a session is stored for it.
pub fn use_account(
    name: &str,
    secrets: &SecretStore,
    paths: &AppPaths,
) -> anyhow::Result<UsedAccount> {
    made_active_as(|registry| named(name, registry), secrets, paths)
}

/// Makes the account `pk` the active account, as [`use_account`] does by a
/// name: an account resolved before is made active even if its name has
/// since come to mean another.
pub fn made_active(pk: Pk, secrets: &SecretStore, paths: &AppPaths) -> anyhow::Result<UsedAccount> {
    made_active_as(
        |registry| match registry.get(pk) {
            Some(account) => Ok(account.into()),
            None if registry.accounts.is_empty() => Err(Unresolved::NoAccount),
            None => Err(Unresolved::Unknown(pk.to_string())),
        },
        secrets,
        paths,
    )
}

fn made_active_as(
    pick: impl FnOnce(&Registry) -> Result<Viewer, Unresolved>,
    secrets: &SecretStore,
    paths: &AppPaths,
) -> anyhow::Result<UsedAccount> {
    // Looked up under the registry's lock, so the account made active is one
    // the file still lists when it is written.
    let mut outcome = Err(Unresolved::NoAccount);
    Registry::update(paths, |registry| {
        outcome = pick(registry).map(|chosen| {
            let previous = registry.active_account().map(Viewer::from);
            registry.active = Some(chosen.pk);
            (chosen, previous)
        });
    })?;
    let (chosen, previous) = outcome.map_err(Unresolved::into_error)?;
    let has_session = secrets
        .session_of(&paths.account(chosen.pk))
        .something_is_stored();

    Ok(UsedAccount {
        chosen,
        previous,
        has_session,
    })
}

impl UsedAccount {
    /// What a person is told it did: `Active account: @b (was @a)`.
    pub fn said(&self) -> String {
        let now = self.chosen.label();
        match self.previous() {
            Some(previous) => format!("Active account: {now} (was {})", previous.label()),
            None => format!("Active account: {now}"),
        }
    }

    /// What a person is warned of when no session is stored for it.
    pub fn without_a_session(&self) -> Option<String> {
        (!self.has_session).then(|| {
            format!(
                "{} has no session stored here; sign in as it with \"snob login --account {}\"",
                self.chosen.label(),
                self.chosen.pk
            )
        })
    }

    /// The one active before, when it was another.
    fn previous(&self) -> Option<&Viewer> {
        self.previous
            .as_ref()
            .filter(|previous| previous.pk != self.chosen.pk)
    }

    /// What it did as every front answers it, what a person is told of it
    /// as one text.
    pub fn document(&self) -> Used {
        let text = std::iter::once(self.said())
            .chain(self.without_a_session())
            .collect::<Vec<_>>()
            .join("\n");
        Used {
            active: reference(&self.chosen),
            previous: self.previous().map(reference),
            has_session: self.has_session,
            text,
        }
    }
}

/// When a file last changed, if it exists.
fn modified(file: &std::path::Path) -> Option<Epoch> {
    let at = std::fs::metadata(file)
        .and_then(|meta| meta.modified())
        .ok()?;
    let seconds = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    i64::try_from(seconds).ok().map(Epoch::new)
}

/// Loads the account registry under `paths` without modifying it.
pub fn load_registry(paths: &AppPaths) -> Result<Registry, RegistryError> {
    Registry::load(paths)
}

/// Switches the active account to `pk` if `pk` is present in the registry,
/// returning `Ok(Some(updated))` when found or `Ok(None)` otherwise.
pub fn set_active(paths: &AppPaths, pk: Pk) -> Result<Option<Registry>, RegistryError> {
    let mut found = false;
    let updated = Registry::update(paths, |registry| {
        if registry.get(pk).is_some() {
            registry.active = Some(pk);
            found = true;
        }
    })?;
    Ok(found.then_some(updated))
}

/// Lists the primary keys of every account registered under `paths`.
pub fn known_accounts(paths: &AppPaths) -> Vec<Pk> {
    Registry::load(paths)
        .map(|registry| registry.accounts.into_iter().map(|a| a.pk).collect())
        .unwrap_or_default()
}

/// Summary card of an account currently marked as signed in under `paths`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedInAccount {
    pub pk: Pk,
    pub username: Option<String>,
    pub full_name: Option<String>,
    pub biography: Option<String>,
    pub picture: Option<std::path::PathBuf>,
    pub picture_kept_at: Option<std::time::SystemTime>,
    pub active: bool,
}

/// Returns every account marked as signed in under `paths`, repairing the
/// active account pointer if it no longer points to a signed-in account,
/// ordered with the active account first.
pub fn signed_in_accounts(paths: &AppPaths) -> Vec<SignedInAccount> {
    let registry = match Registry::load(paths) {
        Ok(registry) => registry,
        Err(e) => {
            tracing::warn!(error = %e, "the list of accounts could not be read");
            return Vec::new();
        }
    };
    let here = |pk: Pk| paths.account(pk).anybody_signed_in();
    let active = registry
        .active
        .filter(|pk| here(*pk))
        .or_else(|| registry.accounts.iter().map(|a| a.pk).find(|pk| here(*pk)));
    if active != registry.active
        && let Some(pk) = active
        && let Err(e) = Registry::update(paths, |registry| registry.active = Some(pk))
    {
        tracing::warn!(error = %e, "the account in use could not be written down");
    }
    let said = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
    let mut accounts: Vec<SignedInAccount> = registry
        .accounts
        .iter()
        .filter(|account| here(account.pk))
        .map(|account| {
            let pk = account.pk;
            let username = (!account.username.is_empty())
                .then(|| printable(&account.username))
                .filter(|name| !name.is_empty());
            let shown = crate::session::cache::shown(paths, pk, pk).unwrap_or_default();
            let picture_path = paths.account(pk).viewer_picture();
            let picture_kept_at = std::fs::metadata(&picture_path)
                .and_then(|file| file.modified())
                .ok();
            SignedInAccount {
                pk,
                username,
                full_name: said(shown.full_name),
                biography: said(shown.biography),
                picture: picture_path.is_file().then_some(picture_path),
                picture_kept_at,
                active: Some(pk) == active,
            }
        })
        .collect();
    accounts.sort_by_key(|account| !account.active);
    accounts
}

/// Registers an account in the registry for integration tests without exposing
/// raw `Registry::update` callbacks publicly.
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn register_for_test(
    paths: &AppPaths,
    pk: Pk,
    username: &str,
    make_active: bool,
) -> Result<(), RegistryError> {
    Registry::update(paths, |registry| {
        registry.upsert(pk, username, snob_core::clock::now());
        if make_active {
            registry.active = Some(pk);
        }
    })?;
    Ok(())
}

/// Clears the active account pointer in the registry for integration tests.
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn clear_active_for_test(paths: &AppPaths) -> Result<(), RegistryError> {
    Registry::update(paths, |registry| {
        registry.active = None;
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Epoch;

    const A: Pk = Pk::new(11);
    const B: Pk = Pk::new(22);

    fn registry(accounts: &[(Pk, &str)], active: Option<Pk>) -> Registry {
        let mut registry = Registry::default();
        for (pk, username) in accounts {
            registry.upsert(*pk, username, Epoch::new(1_700_000_000));
        }
        registry.active = active;
        registry
    }

    fn pk(resolved: Result<Viewer, Unresolved>) -> Pk {
        resolved.expect("an account is resolved").pk
    }

    #[test]
    fn the_flag_beats_the_environment_which_beats_the_active_account() {
        let two = registry(&[(A, "alice"), (B, "bob")], Some(A));

        assert_eq!(pk(resolve(Some("bob"), Some("alice"), &two)), B);
        assert_eq!(pk(resolve(None, Some("bob"), &two)), B);
        assert_eq!(pk(resolve(None, None, &two)), A);
        // Set and empty is unset, as a shell leaves it after `SNOB_ACCOUNT=`.
        assert_eq!(pk(resolve(None, Some(" "), &two)), A);
    }

    #[test]
    fn the_only_account_needs_no_choosing_and_several_do() {
        assert_eq!(pk(resolve(None, None, &registry(&[(A, "alice")], None))), A);
        assert_eq!(
            resolve(None, None, &registry(&[(A, "alice"), (B, "bob")], None)),
            Err(Unresolved::NoneChosen)
        );
        // An active mark naming no account is no mark.
        assert_eq!(
            resolve(
                None,
                None,
                &registry(&[(A, "alice"), (B, "bob")], Some(Pk::new(9)))
            ),
            Err(Unresolved::NoneChosen)
        );
    }

    #[test]
    fn a_name_is_an_id_a_username_or_neither() {
        let two = registry(&[(A, "alice"), (B, "22bis")], None);

        assert_eq!(pk(resolve(Some("22"), None, &two)), B);
        assert_eq!(pk(resolve(Some("@ALICE"), None, &two)), A);
        assert_eq!(pk(resolve(Some("22bis"), None, &two)), B);
        assert_eq!(
            resolve(Some("carol"), None, &two),
            Err(Unresolved::Unknown("carol".into()))
        );
        // A number that is no account's id is looked up as a username.
        let numeric = registry(&[(A, "12345")], None);
        assert_eq!(pk(resolve(Some("12345"), None, &numeric)), A);
    }

    /// A name alone never falls back to the active account, whatever it is.
    #[test]
    fn a_name_alone_names_an_account_or_none() {
        let two = registry(&[(A, "alice"), (B, "")], Some(A));
        assert_eq!(
            named(" @bob ", &two),
            Err(Unresolved::Unknown("bob".into()))
        );
        assert_eq!(named(" ", &two), Err(Unresolved::Unknown(String::new())));
        assert_eq!(named("@", &two), Err(Unresolved::Unknown(String::new())));
        assert_eq!(named("22", &two).map(|found| found.pk), Ok(B));
        assert_eq!(
            named("alice", &Registry::default()),
            Err(Unresolved::NoAccount)
        );
    }

    /// An account registered with no username is named by its id, not by a
    /// bare at sign, and its JSON carries no name.
    #[test]
    fn an_account_with_an_empty_username_is_named_by_its_id() {
        let two = registry(&[(A, "alice"), (B, "")], None);

        let unnamed = named("22", &two).unwrap();
        assert_eq!(unnamed.username, None);
        assert_eq!(unnamed.label(), "account 22");
        assert_eq!(unnamed.json()["username"], serde_json::Value::Null);

        let alice = resolve(Some("alice"), None, &two).unwrap();
        assert_eq!(alice.username.as_deref(), Some("alice"));
    }

    #[test]
    fn a_username_two_accounts_share_is_refused() {
        let renamed = registry(&[(A, "same"), (B, "Same")], None);
        assert_eq!(
            resolve(Some("same"), None, &renamed),
            Err(Unresolved::Ambiguous("same".into()))
        );
    }

    #[test]
    fn nobody_signed_in_is_no_session_and_a_mistake_is_an_error() {
        let empty = Registry::default();
        assert_eq!(
            resolve(Some("alice"), None, &empty),
            Err(Unresolved::NoAccount)
        );
        assert_eq!(resolve_if_any(None, None, &empty).unwrap(), None);

        let code = |e: Unresolved| crate::foundations::exit::from_chain(&e.into_error());
        assert_eq!(code(Unresolved::NoAccount), Some(Outcome::NoSession));
        assert_eq!(code(Unresolved::Unknown("x".into())), Some(Outcome::Error));
        assert_eq!(
            code(Unresolved::Ambiguous("x".into())),
            Some(Outcome::Error)
        );
        assert_eq!(code(Unresolved::NoneChosen), Some(Outcome::Error));

        let one = registry(&[(A, "alice")], None);
        let refused = resolve_if_any(Some("carol"), None, &one).unwrap_err();
        assert!(refused.to_string().contains("@carol"), "{refused}");
    }

    #[test]
    fn list_and_use_inspect_sessions_and_switch_active_account() {
        use snob_core::session::{Session, SessionOrigin};

        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-account-{}", std::process::id()));

        Registry::update(&paths, |reg| {
            reg.upsert(A, "alice", Epoch::new(1_700_000_000));
            reg.upsert(B, "bob", Epoch::new(1_700_000_100));
            reg.active = Some(A);
        })
        .unwrap();

        let session =
            Session::from_sessionid("11%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        secrets
            .session_of(&paths.account(A))
            .save(&session)
            .unwrap();

        let listed = list_accounts(&secrets, &paths, None, None).unwrap();
        assert_eq!(listed.active, Some(A));
        assert_eq!(listed.viewer.as_ref().map(|v| v.pk), Some(A));
        assert_eq!(listed.accounts.len(), 2);
        let row_a = listed.accounts.iter().find(|r| r.pk == A).unwrap();
        let row_b = listed.accounts.iter().find(|r| r.pk == B).unwrap();
        assert_eq!(row_a.session, Some("file"));
        assert!(row_a.active);
        assert_eq!(row_b.session, None);
        assert!(!row_b.active);

        let used = use_account("bob", &secrets, &paths).unwrap();
        assert_eq!(used.chosen.pk, B);
        assert_eq!(used.previous.as_ref().map(|v| v.pk), Some(A));
        assert!(!used.has_session);

        let listed_after = list_accounts(&secrets, &paths, None, None).unwrap();
        assert_eq!(listed_after.active, Some(B));

        // By its pk, the account resolved before is the one made active,
        // though its name has since come to mean another.
        Registry::update(&paths, |reg| {
            reg.upsert(A, "bob", Epoch::new(1_700_000_200));
            reg.upsert(B, "carol", Epoch::new(1_700_000_300));
        })
        .unwrap();
        let again = made_active(A, &secrets, &paths).unwrap();
        assert_eq!(again.chosen.pk, A);
        assert_eq!(again.previous.as_ref().map(|v| v.pk), Some(B));
        let gone = made_active(Pk::new(99), &secrets, &paths).unwrap_err();
        assert!(gone.to_string().contains("no account @99"), "{gone}");
        assert_eq!(Registry::load(&paths).unwrap().active, Some(A));

        secrets.session_of(&paths.account(A)).delete().unwrap();
    }
}
