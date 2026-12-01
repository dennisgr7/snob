//! What every command hangs off.

use std::sync::Arc;

use crate::store::db::Store;
use crate::store::db::rate_budget::SqliteRateBudget;
use crate::store::paths::{AccountPaths, AppPaths};
use crate::store::registry::Registry;
use crate::store::secrets::SessionStore;
use anyhow::Result;
use snob_core::{EpochMs, Pk};
use snob_ig::client::IgClient;
use snob_ig::pace::{CancelToken, Pacer};

use crate::actions::lists::target;
use crate::foundations::host::{Front, Notices, Progress, Wait};
use crate::foundations::sentences::label;
use crate::platform::system::interrupt;

pub use crate::foundations::facts::{ConsentInAdvance, Held, Viewer};

impl Viewer {
    /// The name, filtered for anything that is going to draw it.
    pub fn safe_username(&self) -> Option<String> {
        self.username.as_deref().map(snob_core::model::printable)
    }

    /// How to name this account to a person: `@someone`, or the id when the
    /// name has not been learned yet.
    pub fn label(&self) -> String {
        label(self.pk, self.username.as_deref())
    }

    /// The `viewer` object a JSON answer names the account with.
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({ "pk": self.pk, "username": self.safe_username() })
    }
}

/// Process-independent settings for opening an account run or pacer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenConfig {
    /// Maximum wait allowed on the rate budget (`--max-wait`).
    pub max_wait: Option<std::time::Duration>,
    /// Whether this run must hold the account's `spend.lock` (`--spend-alone`).
    pub spend_alone: bool,
}

/// The one place a [`Pacer`] is assembled.
fn pacer(
    paths: &AccountPaths,
    max_wait: Option<std::time::Duration>,
    announce: Arc<dyn Fn(std::time::Duration) + Send + Sync>,
    cancel: CancelToken,
) -> Result<Pacer> {
    // The store goes first: it is what creates the schema, and the budget opens
    // its own connection to a file that has to have tables already.
    Store::open(paths)?;
    Ok(Pacer::new(Arc::new(SqliteRateBudget::open(paths)?))
        .with_cancel(cancel)
        .waiting_at_most(max_wait)
        .announcing(announce)
        .observed_by(crate::telemetry::requests::observer()))
}

/// `--stop-when-stdin-closes`, beside `--max-wait`: the other run-wide
/// setting `main` hands every pacer, through the cancellation token.
pub use crate::platform::system::interrupt::stop_when_stdin_closes;

/// And stopping when the parent goes, which `main` asks of every command and
/// which watches only where a program drives the run (`parent`).
pub use crate::platform::system::interrupt::stop_when_parent_exits;

/// The refusal of a run given `--spend-alone` while another holds the
/// account: exit 1, with `busy` as the reason a program reads.
pub fn held_elsewhere() -> anyhow::Error {
    crate::foundations::exit::ExitError::new(
        snob_core::outcome::Outcome::Error,
        "another snob started by an agent is using this account on Instagram, and only one \
         may at a time; nothing was sent",
    )
    .with_reason("busy")
    .with_hint("wait for it to finish, then ask again")
    .into()
}

/// The account's `spend.lock` when `spend_alone` is set, taken before any
/// request: by [`Acting::open_with`], and by a command that builds no `Acting` and
/// sends a request of its own (`whoami`).
///
/// **For runs an agent started** (`snob mcp` gives `--spend-alone` to every
/// child that may reach Instagram): an agent makes its calls in parallel by
/// habit, and two processes walking one account interleave their requests. A
/// command a person types does not set it (docs/mcp.md, "The MCP server").
///
/// Refused as [`held_elsewhere`] while another run holds it, and `None` when
/// `spend_alone` is false. Held as long as the file is.
pub fn hold_alone(paths: &AccountPaths, spend_alone: bool) -> Result<Option<std::fs::File>> {
    if !spend_alone {
        return Ok(None);
    }
    paths.ensure_dirs()?;
    Ok(Some(
        crate::store::fs_security::try_lock_file(&paths.spend_lock())?
            .ok_or_else(held_elsewhere)?,
    ))
}

/// `pacer` with the announcement the single-request commands, `login` and
/// `whoami`, want: one line on `notices`, because there is nothing for a bar to
/// count.
pub fn pacer_saying_a_line(
    paths: &AccountPaths,
    cancel: CancelToken,
    max_wait: Option<std::time::Duration>,
    notices: Arc<dyn Notices>,
) -> Result<Pacer> {
    pacer(
        paths,
        max_wait,
        Arc::new(move |waited: std::time::Duration| {
            notices.info(&format!(
                "The request budget is rationing; waiting {}.",
                snob_core::duration::format(waited)
            ));
        }),
        cancel,
    )
}

/// [`Pacer::cooldown`], and whether it is the brake on every account.
pub(crate) fn held(pacer: &Pacer, paths: Option<&AppPaths>) -> Result<Option<Held>> {
    let Some(until_ms) = pacer.cooldown()? else {
        return Ok(None);
    };
    Ok(Some(held_by(until_ms, pacer.brake()?.as_ref(), paths)))
}

/// A cooldown until `until_ms`, named as [`held`] names it: by the accounts
/// whose push-backs braked every account when `brake` is what lasts longest.
pub fn held_by(
    until_ms: EpochMs,
    brake: Option<&snob_core::budget::Brake>,
    paths: Option<&AppPaths>,
) -> Held {
    let braked = match brake {
        Some(brake) if brake.until >= until_ms => {
            let registry = paths
                .and_then(|paths| Registry::load(paths).ok())
                .unwrap_or_default();
            brake
                .accounts
                .iter()
                .map(|&pk| label(pk, registry.get(pk).map(|r| r.username.as_str())))
                .collect()
        }
        _ => Vec::new(),
    };
    Held { until_ms, braked }
}

#[deprecated(note = "renamed `Acting`, kept for one release")]
pub type App = Acting;

pub struct Acting {
    /// Shared, for the one place that fans work out across tasks: the story
    /// downloads. Everywhere else reads it through [`Acting::client`].
    client: Arc<IgClient>,
    db: Store,
    progress: Arc<dyn Progress>,
    ask: Arc<dyn crate::foundations::host::Ask>,
    notices: Arc<dyn Notices>,
    config: OpenConfig,
    consent_in_advance: ConsentInAdvance,
    viewer: Viewer,
    /// Where the other accounts are named, for [`Acting::held`].
    app_paths: Option<AppPaths>,
    consented: Option<String>,
    /// What was asked for, what it resolved to, and the action it was resolved
    /// in.
    ///
    /// **The question is part of the key, not just the answer**, because `snob
    /// watch` walks several configured accounts through a single `Acting`: keyed on
    /// the target alone, the second account would be handed the first one's
    /// target, and its changes committed under the first account's marks.
    resolved: Option<Memo>,
    /// Asked between every two pages of a walk: `true` stops it there, kept for
    /// the next run.
    stop_between_pages: Option<fn() -> bool>,
    /// The account's `spend.lock`, held for as long as the run, under
    /// `--spend-alone` (`OpenConfig::spend_alone`). Never read: holding it is the point.
    _alone: Option<std::fs::File>,
}

/// One resolution, and the question it answers.
struct Memo {
    /// The `--target` this was resolved for, exactly as it was given.
    asked: Option<String>,
    target: target::Target,
    /// `Pacer::actions()` when it was resolved, or its counters were read.
    action: u32,
}

impl Acting {
    /// Opens everything for a run that acts as the account `paths` is, using
    /// default [`OpenConfig`].
    pub fn open(
        secrets: &SessionStore,
        paths: &AccountPaths,
        front: impl FnOnce() -> Front,
    ) -> Result<Option<Self>> {
        Self::open_with(secrets, paths, front, OpenConfig::default())
    }

    /// Opens everything for a run that acts as the account `paths` is, with
    /// explicit [`OpenConfig`].
    ///
    /// **A session this computer no longer sends as is refused here**, with the
    /// no-session exit and a sentence that says so
    /// (`sentences::signed_out_here`): its account was signed out of here
    /// since it was stored, which `owner::signed_out` asks again before every
    /// request, the backstop for one signed out of while the run goes on.
    /// The run reports to and asks through what `front` makes, once the
    /// session is known to be one it may send as.
    pub fn open_with(
        secrets: &SessionStore,
        paths: &AccountPaths,
        front: impl FnOnce() -> Front,
        config: OpenConfig,
    ) -> Result<Option<Self>> {
        let Some(mut session) = secrets.load()? else {
            return Ok(None);
        };
        if session.ds_user_id != paths.pk() {
            anyhow::bail!(
                "the session stored for account {} is account {}'s; log in again with \
                 \"snob login\"",
                paths.pk(),
                session.ds_user_id
            );
        }
        if crate::browser::owner::signed_out(paths, &session) {
            return Err(crate::foundations::sentences::signed_out_here());
        }

        // Before anything that could send a request: a run refused here has
        // spent nothing.
        let alone = hold_alone(paths, config.spend_alone)?;

        // Done here rather than at login because a browser updates long after
        // the session was created, and this is the only moment every command
        // passes through.
        if crate::browser::refresh_user_agent(&mut session)
            && let Err(e) = secrets.save(&session)
        {
            tracing::debug!(error = %e, "could not store the refreshed User-Agent");
        }

        let viewer = Viewer {
            pk: session.ds_user_id,
            username: session.username.clone(),
        };
        // Before the client is built: it sends from the browsers.
        crate::browser::owner::ensure(paths);

        let db = Store::open(paths)?;
        // Retention, for the commands that are not the monitor.
        crate::actions::lists::retention::settle_daily(&db);
        let Front {
            progress,
            ask,
            notices,
            cancel,
        } = front();
        // Taken before the pacer opens the store and the budget, so a stop
        // during those opens ends the run in order rather than killing it.
        // `root` installs the handler only in a process that opened no
        // engine (a front not on the engine's open yet), as every run here
        // did; under an engine's root it installs nothing.
        let root = interrupt::root();
        let cancel = cancel.unwrap_or_else(|| interrupt::run_stop_under(&root));

        let pacer = pacer(
            paths,
            config.max_wait,
            {
                let progress = Arc::clone(&progress);
                // `waiting` rather than `note`: the number counts down on the
                // bar instead of being frozen into the message at the moment
                // the wait began.
                Arc::new(move |waited: std::time::Duration| {
                    progress.waiting(Wait::Budget, waited);
                })
            },
            cancel,
        )?;

        Ok(Some(Self {
            client: Arc::new(IgClient::new(session, pacer)?),
            db,
            progress,
            ask,
            notices,
            config,
            viewer,
            app_paths: Some(AppPaths::clone(paths)),
            consented: None,
            consent_in_advance: ConsentInAdvance::default(),
            resolved: None,
            stop_between_pages: None,
            _alone: alone,
        }))
    }

    /// An app wired by hand, so the engine can be driven against a mock server.
    #[cfg(any(test, feature = "fixtures"))]
    pub(crate) fn for_test(client: IgClient, db: Store, viewer: Viewer) -> Self {
        let Front {
            progress,
            ask,
            notices,
            ..
        } = Front::quiet();
        Self {
            client: Arc::new(client),
            db,
            progress,
            ask,
            notices,
            config: OpenConfig::default(),
            viewer,
            app_paths: None,
            consented: None,
            consent_in_advance: ConsentInAdvance::default(),
            resolved: None,
            stop_between_pages: None,
            _alone: None,
        }
    }

    /// An in-memory app wired by hand for integration tests outside `snob-engine`.
    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn for_test_in_memory(client: IgClient, viewer: Viewer) -> Result<Self> {
        Ok(Self::for_test(client, Store::in_memory()?, viewer))
    }

    /// An app wired by hand against a SQLite file at `db_path` for integration tests.
    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn for_test_at(
        client: IgClient,
        db_path: &std::path::Path,
        viewer: Viewer,
    ) -> Result<Self> {
        Ok(Self::for_test(client, Store::open_at(db_path)?, viewer))
    }

    /// An app wired by hand against `account`'s database for integration tests.
    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn for_test_account(
        client: IgClient,
        account: &AccountPaths,
        viewer: Viewer,
    ) -> Result<Self> {
        Ok(Self::for_test(client, Store::open(account)?, viewer))
    }

    /// Seeds a user row in an in-memory test app's database.
    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn seed_user_for_test(&self, user: &snob_core::model::User) -> Result<()> {
        crate::store::db::users::upsert(self.db.conn(), user)?;
        Ok(())
    }

    /// Seeds an account row in an in-memory test app's database.
    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn seed_account_for_test(&self, pk: Pk, is_self: bool) -> Result<()> {
        crate::store::db::accounts::upsert(self.db.conn(), pk, is_self)?;
        Ok(())
    }

    /// Seeds counter poll values in an in-memory test app's database.
    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn seed_poll_for_test(
        &self,
        pk: Pk,
        followers: Option<u64>,
        following: Option<u64>,
    ) -> Result<()> {
        crate::store::db::accounts::record_poll(self.db.conn(), pk, followers, following)?;
        Ok(())
    }

    /// The client, for the engine's own modules: a front reaches Instagram
    /// through the engine's door alone.
    pub(crate) fn client(&self) -> &IgClient {
        &self.client
    }

    /// The client, for another crate's test to look into.
    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn client_for_test(&self) -> &IgClient {
        &self.client
    }

    /// How many requests this run's pacer has sent so far.
    pub fn spent(&self) -> u32 {
        self.client.pacer().spent()
    }

    /// Whether this run sends through a browser page.
    pub fn has_page(&self) -> bool {
        self.client.has_page()
    }

    /// Waits the default step between requests; returns `true` when canceled.
    pub async fn step_between(&self) -> bool {
        self.client
            .step_between(&snob_ig::pace::Pace::default())
            .await
    }

    /// Downloads a preview picture from the CDN for a view to draw, returning a
    /// `'static` future so a TUI gallery can hold it without borrowing `&Acting`.
    pub fn download_preview(
        &self,
        url: &str,
    ) -> impl std::future::Future<Output = Option<Vec<u8>>> + Send + 'static {
        crate::session::cache::download_preview(Arc::clone(&self.client), url.to_string())
    }

    /// Resolves the signed-in account's username from Instagram.
    pub async fn whoami_username(&self) -> Result<Option<String>> {
        Ok(self.client.whoami().await?.username)
    }

    /// Returns the most recently stored username for `pk` without sending a request.
    pub fn known_username(&self, pk: Pk) -> Result<Option<String>> {
        Ok(crate::store::db::users::name(self.db.conn(), pk)?)
    }

    /// Returns the stored `(followers, following)` counters for `pk` without sending a request.
    pub fn account_counters(&self, pk: Pk) -> Result<Option<(Option<u64>, Option<u64>)>> {
        Ok(crate::store::db::accounts::find(self.db.conn(), pk)?
            .map(|a| (a.follower_count, a.following_count)))
    }

    /// The directories this run's account is under: none for an app wired by
    /// hand.
    pub(crate) fn app_paths(&self) -> Option<&AppPaths> {
        self.app_paths.as_ref()
    }

    /// What keeps the answers of this run's account in its cache
    /// (`crate::session::cache`): none for an app wired by hand.
    pub fn cache(&self) -> Option<crate::session::cache::Keeper> {
        let paths = self.app_paths.as_ref()?;
        Some(crate::session::cache::Keeper::new(
            paths.account(self.viewer.pk),
            self.client.session(),
        ))
    }

    /// `IgClient::profile_named`, **the same requests**, with what it
    /// answered kept in the account's cache for a view to show at once next
    /// time. A list's resolve and the monitor read through here; a check,
    /// which writes nothing, does not (`watch::check`).
    pub async fn profile_named(
        &self,
        name: &str,
        known: Option<Pk>,
    ) -> Result<snob_ig::model::WebProfileInfo, snob_ig::error::IgError> {
        let profile = self.client.profile_named(name, known).await?;
        if let Some(keeper) = self.cache() {
            keeper.profile(&profile);
        }
        Ok(profile)
    }

    /// The client, to be held by a task.
    pub(crate) fn client_shared(&self) -> Arc<IgClient> {
        Arc::clone(&self.client)
    }

    /// The three pieces a walk needs at once: it reads through the client and
    /// writes through the store while both are borrowed.
    pub(crate) fn parts(&mut self) -> (&IgClient, &mut Store, &dyn Progress) {
        (&self.client, &mut self.db, &*self.progress)
    }

    pub(crate) fn db(&self) -> &Store {
        &self.db
    }

    /// The store, for a write that takes a transaction of its own.
    pub(crate) fn db_mut(&mut self) -> &mut Store {
        &mut self.db
    }

    pub fn progress(&self) -> &Arc<dyn Progress> {
        &self.progress
    }

    /// Where notices for this run go.
    pub fn notices(&self) -> &Arc<dyn Notices> {
        &self.notices
    }

    /// The maximum wait allowed on the rate budget for this run, if any.
    pub fn max_wait(&self) -> Option<std::time::Duration> {
        self.config.max_wait
    }

    /// Whether this run holds the account's `spend.lock`.
    pub fn spend_alone(&self) -> bool {
        self.config.spend_alone
    }

    /// Whether somebody is there to answer the run's questions.
    pub fn can_ask(&self) -> bool {
        self.ask.can_ask()
    }

    /// A yes-or-no question whose answer, unless one is given, is no, asked
    /// without holding an async worker while the person thinks about it.
    pub async fn confirm(&self, question: String) -> Result<bool> {
        use anyhow::Context as _;
        let ask = Arc::clone(&self.ask);
        tokio::task::spawn_blocking(move || ask.confirm(&question))
            .await
            .context("the question could not be asked")?
    }

    /// The token the client's pacer watches, so canceling it reaches a request.
    pub fn cancel(&self) -> &CancelToken {
        self.client.pacer().cancel_token()
    }

    /// Until when this account may send nothing, and why. See [`held`].
    pub fn held(&self) -> Result<Option<Held>> {
        held(self.client.pacer(), self.app_paths.as_ref())
    }

    /// The account this run acts as.
    pub fn viewer(&self) -> &Viewer {
        &self.viewer
    }

    /// Whether the user has already agreed, in this run, to enumerate somebody
    /// else's account.
    ///
    /// **The account is part of the key, not just the answer**, as in the
    /// `resolved` memo: `run_accounts` walks every account one viewer reads
    /// through one `Acting`, on purpose, and a yes about @alice must not let @bob's
    /// lists be enumerated with no question printed.
    pub fn has_consent(&self, asked: &str) -> bool {
        self.consented
            .as_deref()
            .is_some_and(|given| given.eq_ignore_ascii_case(asked))
    }

    pub fn record_consent(&mut self, asked: &str) {
        self.consented = Some(asked.to_string());
    }

    /// How this run could have been given consent before it started.
    pub fn consent_in_advance(&self) -> ConsentInAdvance {
        self.consent_in_advance
    }

    /// Said by the monitor's two walking entry points, and nothing else.
    pub fn consent_comes_from_the_config(&mut self) {
        self.consent_in_advance = ConsentInAdvance::WatchConfig;
    }

    /// Said by the monitor: a walk stops between two pages once `critical` says
    /// the battery is, rather than being cut off by the system hibernating
    /// under it, and the next run picks it up.
    pub fn stops_on_a_critical_battery(&mut self, critical: fn() -> bool) {
        self.stop_between_pages = Some(critical);
    }

    /// What a walk asks between two pages, if anything: see
    /// [`Acting::stops_on_a_critical_battery`].
    pub fn stop_between_pages(&self) -> Option<fn() -> bool> {
        self.stop_between_pages
    }

    /// What `asked` resolved to earlier in this run, if it was the same
    /// question.
    ///
    /// **The counters do go stale**, and they are handed back only while no new
    /// action has begun — which is to say, only while no time has passed that
    /// the account could have moved in.
    pub fn resolved_target(&self, asked: Option<&str>) -> Option<target::Target> {
        let memo = self.resolved.as_ref()?;
        if memo.asked.as_deref() != asked {
            return None;
        }
        let mut target = memo.target.clone();
        if memo.action != self.client.pacer().actions() {
            target.counters = None;
        }
        Some(target)
    }

    /// Remembers what a question resolved to, stamped with the action it was
    /// resolved in.
    pub fn remember_target(&mut self, asked: Option<&str>, target: target::Target) {
        self.resolved = Some(Memo {
            asked: asked.map(str::to_string),
            target,
            action: self.client.pacer().actions(),
        });
    }

    /// Adds the counters a poll just obtained, and re-stamps.
    ///
    /// What must invalidate them is an action begun **after** they were read —
    /// a walk, a sitting, a monitor tick — because that is time in which the
    /// account can have moved.
    pub fn remember_counters(&mut self, counters: target::Counters) {
        let action = self.client.pacer().actions();
        if let Some(memo) = &mut self.resolved {
            memo.target.counters = Some(counters);
            memo.action = action;
        }
    }

    /// A warning, through the progress bar when there is one so it does not
    /// land in the middle of a drawn line.
    pub fn warn(&self, text: &str) {
        self.progress.warn(text);
    }
}

/// How a client is named in the record of what it was told yes to: its name and
/// version as it declared them, **through `printable`, then cut to letters,
/// digits, spaces and `._/-`, and to 64 characters**.
pub fn client_label(name: &str, version: &str) -> Option<String> {
    let said = snob_core::model::printable(&format!("{name} {version}"));
    let kept: String = said
        .chars()
        .filter(|&c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '/' | '-'))
        .collect();
    let kept: String = kept
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(64)
        .collect();
    let kept = kept.trim_end();
    (!kept.is_empty()).then(|| kept.to_string())
}

/// The account's database and its request budget as they stand at `now`, read
/// **writing nothing**: an account that has never sent anything is read over an
/// empty database rather than having its file made, and a `shared.db` that
/// cannot be read counts no brake.
pub(crate) fn standing(
    paths: &AccountPaths,
    now: snob_core::EpochMs,
) -> Result<(
    crate::store::db::Store,
    crate::store::db::rate_budget::BudgetState,
)> {
    use crate::store::db::Store;
    use crate::store::db::shared::Shared;
    let store = match Store::read_existing(paths)? {
        Some(store) => store,
        None => Store::in_memory()?,
    };
    let shared = Shared::read_existing(paths).unwrap_or_else(|e| {
        tracing::debug!(error = %e, "shared.db could not be read; no brake is counted");
        None
    });
    let budget = crate::store::db::rate_budget::state(store.conn(), shared.as_ref(), now)?;
    Ok((store, budget))
}

/// The cooldown the account is in at `now`, if it is in one, out of its
/// budget's state ([`standing`]), named as a run would name it
/// (`Acting::held`).
pub(crate) fn held_in(
    budget: &crate::store::db::rate_budget::BudgetState,
    paths: &AccountPaths,
    now: snob_core::EpochMs,
) -> Option<crate::session::app::Held> {
    let until = budget.held_until(now)?;
    Some(crate::session::app::held_by(
        until,
        budget.brake.as_ref(),
        Some(&**paths),
    ))
}

#[cfg(test)]
mod tests {
    use super::{Acting, Viewer};
    use snob_core::Pk;

    /// An account's paths with another account's session in them is refused
    /// before anything is opened: its requests would be paid for, and its
    /// cooldowns recorded, in the wrong account's database.
    #[test]
    fn a_session_that_is_another_accounts_is_refused() {
        use snob_core::session::{Session, SessionOrigin};
        let tmp = tempfile::tempdir().unwrap();
        let paths = crate::store::paths::AppPaths::rooted_at(tmp.path());
        let secrets = crate::store::secrets::SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-app-open-{}", std::process::id()));
        let other = paths.account(Pk::new(43));
        let store = secrets.session_of(&other);
        store
            .save(
                &Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste)
                    .unwrap(),
            )
            .unwrap();

        let refused = Acting::open(&store, &other, crate::foundations::host::Front::quiet)
            .err()
            .expect("another account's session is refused");
        assert!(refused.to_string().contains("account 42"), "{refused}");
        assert!(!other.db_file().exists(), "nothing was opened");
        store.delete().unwrap();
    }

    /// A session stored here whose account was signed out of since, as a
    /// `logout` that could not remove it leaves it, is refused at the start
    /// with the no-session exit and a sentence that says so, and nothing is
    /// opened for it.
    #[test]
    fn a_session_signed_out_of_here_is_refused_before_anything_is_opened() {
        use snob_core::session::{Session, SessionOrigin};
        let tmp = tempfile::tempdir().unwrap();
        let paths = crate::store::paths::AppPaths::rooted_at(tmp.path());
        let secrets = crate::store::secrets::SecretStore::new(paths.clone(), true).with_service(
            &format!("snob-ig-test-app-signed-out-{}", std::process::id()),
        );
        let account = paths.account(Pk::new(42));
        let store = secrets.session_of(&account);
        store
            .save(
                &Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste)
                    .unwrap(),
            )
            .unwrap();

        let refused = Acting::open(&store, &account, crate::foundations::host::Front::quiet)
            .err()
            .expect("a session signed out of is refused");
        assert_eq!(
            crate::foundations::exit::from_chain(&refused),
            Some(snob_core::outcome::Outcome::NoSession)
        );
        assert!(
            refused.to_string().contains("signed out on this computer"),
            "{refused}"
        );
        assert!(!account.db_file().exists(), "nothing was opened");
        store.delete().unwrap();
    }

    /// A program that outlives its runs hands each a token of its own
    /// (`Front::cancel`): stopping one run leaves the next one running.
    #[tokio::test]
    async fn a_run_handed_its_own_token_is_stopped_alone() {
        use crate::foundations::host::Front;
        use snob_core::session::{Session, SessionOrigin};
        use snob_ig::pace::CancelToken;
        let tmp = tempfile::tempdir().unwrap();
        let paths = crate::store::paths::AppPaths::rooted_at(tmp.path());
        let secrets = crate::store::secrets::SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-app-cancel-{}", std::process::id()));
        let account = paths.account(Pk::new(42));
        let store = secrets.session_of(&account);
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        account.admit_session(session.created_at).unwrap();
        store.save(&session).unwrap();

        // Not the process's token: another test of this binary cancels it.
        let above = CancelToken::default();
        let open = |cancel: CancelToken| {
            Acting::open(&store, &account, || Front {
                cancel: Some(cancel),
                ..Front::quiet()
            })
            .unwrap()
            .expect("a session is stored")
        };
        let (first, second) = (open(above.child()), open(above.child()));

        first.cancel().cancel();
        assert!(first.cancel().is_canceled());
        assert!(!second.cancel().is_canceled());

        above.cancel();
        assert!(second.cancel().is_canceled());
        store.delete().unwrap();
    }

    /// The name here came from Instagram — `whoami` writes it out of
    /// `resolve_username` — not from the command line, and it ends up as the
    /// progress bar's prefix, redrawn several times a second.
    ///
    /// What is left is the brackets as text, which is `printable`'s contract:
    /// it removes what a terminal obeys, not what it prints. Without the escape
    /// in front of them they are three characters in a name.
    #[test]
    fn a_viewer_label_does_not_carry_what_a_terminal_would_obey() {
        let viewer = Viewer {
            pk: Pk::new(42),
            username: Some(format!("me{esc}[2K{esc}[A", esc = '\x1b')),
        };

        let label = viewer.label();
        assert!(!label.contains('\x1b'), "{label:?}");
        assert_eq!(label, "@me[2K[A");
    }

    /// Without a name there is nothing to filter and the id stands in.
    #[test]
    fn an_unnamed_viewer_is_still_nameable() {
        let viewer = Viewer {
            pk: Pk::new(42),
            username: None,
        };

        assert_eq!(viewer.label(), "account 42");
    }

    /// An app over a fake that answers every request, so a test can spend
    /// requests without beginning an action.
    async fn app_spending_on(server: &wiremock::MockServer) -> Acting {
        use wiremock::{Mock, ResponseTemplate, matchers::any};
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(server)
            .await;
        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(url::Url::parse(&server.uri()).unwrap());
        Acting::for_test(
            client,
            crate::store::db::Store::in_memory().unwrap(),
            Viewer {
                pk: Pk::new(42),
                username: Some("me".into()),
            },
        )
    }

    /// Spends one request or more, whatever the fake answers: the requests
    /// that open a profile, or a poll, as far as the memo can tell.
    async fn spend(app: &Acting) {
        let before = app.client().pacer().spent();
        let _ = app.client().counters(Pk::new(7), Some("someone")).await;
        assert!(app.client().pacer().spent() > before, "a request was spent");
    }

    fn someone() -> crate::actions::lists::target::Target {
        crate::actions::lists::target::Target {
            pk: Pk::new(7),
            username: Some("someone".into()),
            is_self: false,
            counters: None,
        }
    }

    const COUNTERS: crate::actions::lists::target::Counters =
        crate::actions::lists::target::Counters {
            followers: Some(25),
            following: Some(11),
        };

    /// The counters a poll read survive the requests of the same action: the
    /// hover card that read them, and whatever else opening the profile asks.
    #[tokio::test]
    async fn the_counters_survive_the_requests_of_one_action() {
        let server = wiremock::MockServer::start().await;
        let mut app = app_spending_on(&server).await;

        spend(&app).await;
        app.remember_target(Some("someone"), someone());
        spend(&app).await;
        app.remember_counters(COUNTERS);
        spend(&app).await;

        let target = app
            .resolved_target(Some("someone"))
            .expect("the same question");
        assert_eq!(target.counters, Some(COUNTERS));
    }

    /// Once a walk has begun, the counters read before it are dropped; who
    /// the account is is not.
    #[tokio::test]
    async fn the_counters_drop_once_a_walk_has_begun() {
        let server = wiremock::MockServer::start().await;
        let mut app = app_spending_on(&server).await;

        app.remember_target(Some("someone"), someone());
        app.remember_counters(COUNTERS);
        app.client().pacer().begin_action();

        let target = app
            .resolved_target(Some("someone"))
            .expect("the identity outlives the action");
        assert_eq!(target.pk, Pk::new(7));
        assert_eq!(target.counters, None);

        // A poll in the new action is good for the rest of it.
        app.remember_counters(COUNTERS);
        spend(&app).await;
        assert_eq!(
            app.resolved_target(Some("someone")).unwrap().counters,
            Some(COUNTERS)
        );
    }

    /// The memo answers only the question it was resolved for, whatever the
    /// action.
    #[tokio::test]
    async fn a_different_question_never_reuses_the_memo() {
        let server = wiremock::MockServer::start().await;
        let mut app = app_spending_on(&server).await;

        app.remember_target(Some("someone"), someone());
        app.remember_counters(COUNTERS);

        assert!(app.resolved_target(None).is_none(), "your own account");
        assert!(app.resolved_target(Some("Someone")).is_none());
        assert!(app.resolved_target(Some("another")).is_none());
    }

    #[tokio::test]
    async fn open_config_applies_max_wait_and_spend_alone_per_app() {
        use super::OpenConfig;
        use snob_core::session::{Session, SessionOrigin};
        use std::time::Duration;

        let tmp = tempfile::tempdir().unwrap();
        let paths = crate::store::paths::AppPaths::rooted_at(tmp.path());
        let secrets = crate::store::secrets::SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-open-config-{}", std::process::id()));
        let account = paths.account(Pk::new(42));
        let store = secrets.session_of(&account);
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        account.admit_session(session.created_at).unwrap();
        store.save(&session).unwrap();

        let config = OpenConfig {
            max_wait: Some(Duration::from_secs(75)),
            spend_alone: true,
        };
        let first = Acting::open_with(
            &store,
            &account,
            crate::foundations::host::Front::quiet,
            config.clone(),
        )
        .unwrap()
        .expect("a session is stored");
        assert_eq!(first.max_wait(), Some(Duration::from_secs(75)));
        assert!(first.spend_alone());
        assert_eq!(
            first.client().pacer().max_wait(),
            Some(Duration::from_secs(75))
        );

        let busy = Acting::open_with(
            &store,
            &account,
            crate::foundations::host::Front::quiet,
            config,
        )
        .err()
        .expect("second spend-alone run is refused while the first holds the lock");
        let exit_err = busy
            .downcast_ref::<crate::foundations::exit::ExitError>()
            .unwrap();
        assert_eq!(exit_err.reason(), Some("busy"));

        let shared = Acting::open_with(
            &store,
            &account,
            crate::foundations::host::Front::quiet,
            OpenConfig {
                max_wait: Some(Duration::from_secs(10)),
                spend_alone: false,
            },
        )
        .unwrap()
        .expect("a run without spend_alone does not take spend.lock");
        assert_eq!(shared.max_wait(), Some(Duration::from_secs(10)));
        assert!(!shared.spend_alone());

        drop(shared);
        drop(first);
        let _ = store.delete();
    }
}
