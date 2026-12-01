//! Getting a list, and everything that decides how.

/// How old a stored capture whose counter has not moved may be and still be
/// served: a day.
pub const DEFAULT_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

pub mod consent;
pub mod cooldown;
pub mod cross;
pub mod estimate;
pub mod freshness;
pub mod people;
pub mod retention;
pub mod scan;
pub mod target;
pub mod walk;

use crate::store::db::{accounts, snapshots, users};
use anyhow::Result;
use snob_core::doc::lists::ListAsk;
use snob_core::filters::Filter;
use snob_core::model::{ListKind, StopReason, User};
use snob_core::{Epoch, Pk};

use crate::foundations::exit::ExitCode;
use crate::session::app::Acting;

pub use crate::foundations::facts::Provenance;
pub use snob_ig::pager::Limited;

#[derive(Debug, Clone)]
pub struct ListOutcome {
    /// How this list was obtained, and therefore what is known about whether it
    /// is still true.
    pub provenance: Provenance,
    pub reason: StopReason,
    pub requests: u32,
    /// When the walk that produced this list **began**.
    pub started_at: Epoch,
    /// When it finished.
    pub taken_at: Epoch,
    /// Whose list this is.
    pub account_pk: Pk,
    /// The stored capture these users came out of.
    pub snapshot_id: i64,
    /// What Instagram actually said, when a walk stopped because it said
    /// something.
    pub stopped_by: Option<ExitCode>,
    /// Whether a second run would continue this walk rather than start it
    /// again.
    pub resumable: bool,
    /// How many follows and unfollows the account made through snob since a
    /// stored list of its own following was walked, which it is handed out with
    /// applied (`serve_stored`).
    pub own_changes: usize,
    /// **Instagram's own word that it shows only part of this list**, said on
    /// a page of the walk (`snob_ig::pager::Limited`): `reason` is then
    /// `Truncated`, and the list is never stored or served as a whole one.
    pub limited: Option<Limited>,
}

impl ListOutcome {
    /// What a stored snapshot answers with.
    pub(crate) fn cached(snapshot: &snapshots::Snapshot, provenance: Provenance) -> Self {
        debug_assert!(
            !matches!(provenance, Provenance::Walked),
            "a stored list was not walked"
        );
        Self {
            provenance,
            reason: StopReason::Completed,
            // Filled in by `list`, which is the only place that sees the whole
            // run and can ask the pacer what it really charged.
            requests: 0,
            started_at: snapshot.started_at,
            // The view this comes from cannot return an open snapshot, so the
            // fallback is unreachable.
            taken_at: snapshot.taken_at.unwrap_or_default(),
            account_pk: snapshot.account_pk,
            snapshot_id: snapshot.id,
            stopped_by: None,
            // A stored list is a finished one — the view this comes from cannot
            // return anything else — so there is nothing left to continue.
            resumable: false,
            // `serve_stored` counts them once it has applied them.
            own_changes: 0,
            // A stored list is a whole one.
            limited: None,
        }
    }

    /// Whether this list came out of storage rather than a walk in this run:
    /// every provenance but `Walked`, `CounterVerified` included.
    pub fn is_stored(&self) -> bool {
        self.provenance != Provenance::Walked
    }

    pub fn is_complete(&self) -> bool {
        self.reason.yields_complete_list()
    }

    /// The code a command should exit with when it has to refuse this result.
    pub fn exit_code(&self) -> ExitCode {
        self.stopped_by
            .unwrap_or_else(|| crate::foundations::exit::from_stop_reason(self.reason))
    }

    /// The refusal of a result that needed this list whole, saying
    /// `message`: its exit code, and the reason a front keys on when
    /// Instagram said it shows only part of the list
    /// ([`crate::foundations::sentences::LIMITED_REASON`]). **The one place that rule is
    /// decided**; the wording is the front's.
    pub fn refusal(&self, message: impl Into<String>) -> crate::foundations::exit::ExitError {
        let refused = crate::foundations::exit::ExitError::new(self.exit_code(), message);
        match self.limited {
            Some(_) => refused.with_reason(crate::foundations::sentences::LIMITED_REASON),
            None => refused,
        }
    }

    /// The code for a result that **was printed** out of this list, short or
    /// not.
    pub fn exit_code_for_a_printed_result(&self) -> ExitCode {
        match self.reason {
            StopReason::Completed | StopReason::PageLimit => ExitCode::Ok,
            _ => self.exit_code(),
        }
    }

    /// A walked-or-stored outcome with every other field at its plainest: one
    /// request, epoch zero, account and capture 1.
    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn for_test(provenance: Provenance, reason: StopReason) -> Self {
        Self {
            provenance,
            reason,
            requests: 1,
            started_at: Epoch::default(),
            taken_at: Epoch::default(),
            account_pk: Pk::new(1),
            snapshot_id: 1,
            stopped_by: None,
            resumable: false,
            own_changes: 0,
            limited: None,
        }
    }

    /// Whether this is the list of the account the run acts as.
    pub fn is_own(&self, viewer: &crate::session::app::Viewer) -> bool {
        self.account_pk == viewer.pk
    }
}

/// What a list is asked for: which account, and how the answer may be got.
#[derive(Debug, Clone)]
pub struct ListQuery {
    /// The account, as typed. `None` is the session's own.
    pub target: Option<String>,
    /// Consent given in advance, for a list that is somebody else's.
    pub yes: bool,
    /// Walk even when storage could answer.
    pub refresh: bool,
    /// Answer out of storage and spend nothing.
    pub cache: bool,
    /// How old a stored list may be and still be served.
    pub max_age: std::time::Duration,
    /// Start over rather than continue an interrupted walk.
    pub no_resume: bool,
    /// Stop after this many pages.
    pub max_pages: Option<u32>,
    /// What a walk does when the day's accounts run out before the list does.
    pub over_budget: Option<snob_ig::pager::OverBudget>,
    /// The shortest gap between two walks of one list, whatever the counter
    /// says. `None` walks whenever the stored list no longer answers.
    pub walk_at_most_every: Option<std::time::Duration>,
}

impl ListQuery {
    /// A list of `target`, or of the viewer's own account, walked when the
    /// stored one no longer answers: no yes given, a day's [`DEFAULT_MAX_AGE`],
    /// an interrupted walk continued, no page cap, a pause for the day's
    /// accounts.
    pub fn walk(target: Option<String>) -> Self {
        Self {
            target,
            yes: false,
            refresh: false,
            cache: false,
            max_age: DEFAULT_MAX_AGE,
            no_resume: false,
            max_pages: None,
            over_budget: None,
            walk_at_most_every: None,
        }
    }

    /// The stored list of `target` alone, spending nothing (`--offline`).
    pub fn stored(target: Option<String>) -> Self {
        Self {
            cache: true,
            ..Self::walk(target)
        }
    }

    /// With the yes to read somebody else's lists given ahead (`-y`, or a
    /// front that asked in its own words when `consent::needed` said to).
    #[must_use]
    pub fn consented(self) -> Self {
        Self { yes: true, ..self }
    }

    /// Walked even when storage could answer (`--refresh`).
    #[must_use]
    pub fn refresh(self, on: bool) -> Self {
        Self {
            refresh: on,
            ..self
        }
    }

    /// How old a stored list may be and still be served.
    #[must_use]
    pub fn max_age(self, age: std::time::Duration) -> Self {
        Self {
            max_age: age,
            ..self
        }
    }

    /// Stopped after this many pages.
    #[must_use]
    pub fn max_pages(self, pages: Option<u32>) -> Self {
        Self {
            max_pages: pages,
            ..self
        }
    }

    /// Read past the day's accounts rather than pause for them
    /// (`--same-day`).
    #[must_use]
    pub fn same_day(self, on: bool) -> Self {
        Self {
            over_budget: on.then_some(snob_ig::pager::OverBudget::Continue),
            ..self
        }
    }
}

impl ListOutcome {
    /// Where this list of `kind` came from, as a program reads it: the
    /// `served` line. `cooldown_until` is when the cooldown it was served
    /// in lifts ([`served_in`]).
    pub fn served(
        &self,
        kind: ListKind,
        cooldown_until: Option<Epoch>,
    ) -> snob_core::doc::lists::Served {
        snob_core::doc::lists::Served {
            list: kind,
            from: self.provenance.as_str().to_string(),
            taken_at: self.taken_at,
            cooldown_until,
            reason: self.reason,
            own_changes: self.own_changes,
            limited: self.limited.is_some(),
        }
    }
}

/// When the cooldown `outcome` was served in lifts, read from `app`'s
/// budget: only a list served in one has such a moment.
pub fn served_in(app: &Acting, outcome: &ListOutcome) -> Option<Epoch> {
    match outcome.provenance {
        Provenance::Cooldown => app
            .held()
            .ok()
            .flatten()
            .map(|held| held.until_ms.to_epoch_not_before()),
        _ => None,
    }
}

/// Tells the front where the list of `kind` came from
/// ([`crate::foundations::host::Progress::served`]), once `outcome` is final.
pub fn tell_served(app: &Acting, kind: ListKind, outcome: &ListOutcome) {
    app.progress().served(&crate::foundations::host::Served {
        list: kind,
        from: outcome.provenance.as_str(),
        taken_at: outcome.taken_at,
        cooldown_until: served_in(app, outcome),
        reason: outcome.reason,
        own_changes: outcome.own_changes,
        limited: outcome.limited,
    });
}

/// [`list`], told to the front as it goes: `walking` before, and `served`
/// once the list is decided, its provenance final and `check` passed, or
/// `finish` when either fails, so no bar is left drawn over the failure and
/// a list refused by `check` is never said to be served. Whose list it is
/// was said before (`Progress::begin`), by [`read`] or by the view that
/// walks.
///
/// It does **not** finish on success: a crossing walks two lists through
/// one bar. A read that draws no walk, such as a stored list an agent
/// reads, tells `served` alone: [`list`], then [`tell_served`].
pub async fn list_and_tell(
    app: &mut Acting,
    query: &ListQuery,
    kind: ListKind,
    check: impl FnOnce(&ListOutcome) -> Result<()>,
) -> Result<(Vec<User>, ListOutcome)> {
    app.progress().walking(kind);
    let result = list(app, query, kind).await.and_then(|pair| {
        check(&pair.1)?;
        Ok(pair)
    });
    match &result {
        Ok((_, outcome)) => tell_served(app, kind, outcome),
        Err(_) => app.progress().finish(),
    }
    result
}

/// One list of a [`Read`]: how many accounts it held and how its walk ended.
#[derive(Debug)]
pub struct ListRead {
    pub kind: ListKind,
    pub len: usize,
    pub outcome: ListOutcome,
}

/// A list or a crossing as a front is handed it ([`read`]): its accounts,
/// and what its closing line and its view say of where they came from.
#[derive(Debug)]
pub struct Read {
    pub ask: ListAsk,
    /// The list's accounts, or the crossing's, the filter applied.
    pub accounts: Vec<User>,
    /// How many there were before the filter.
    pub total: usize,
    /// The list the accounts come out of: the list itself, or the
    /// crossing's base.
    pub base: ListRead,
    /// The list a crossing is crossed against, read first.
    pub against: Option<ListRead>,
    /// How the account read is named on screen.
    pub subject: String,
    /// Its name, for another account to read the same lists with.
    pub name: Option<String>,
}

impl snob_core::doc::Document for Read {
    const NAME: &'static str = "list";
    const CARRY: snob_core::doc::Carry = snob_core::doc::Carry::Partial;
    /// Decided by what stopped the base list alone: every account in the
    /// answer really is in the list, only some may be missing.
    fn outcome(&self) -> ExitCode {
        self.base.outcome.exit_code_for_a_printed_result()
    }
    fn reason(&self) -> Option<snob_core::doc::error::Reason> {
        self.base
            .outcome
            .limited
            .map(|_| snob_core::doc::error::Reason::ListLimited)
    }
    /// The accounts alone, as `--format json` prints a list.
    fn to_json(&self) -> serde_json::Value {
        snob_core::doc::json(&self.accounts)
    }
}

impl snob_core::doc::schema::Described for Read {
    fn schema() -> serde_json::Value {
        snob_core::doc::schema::array(snob_core::doc::schema::user())
    }
}

/// Reads what `ask` asks for as `app`: the list, or both lists of the
/// crossing, the one crossed against first and only a whole one crossed
/// ([`cross::cross`]), each told to the front as it is decided
/// ([`list_and_tell`]), then narrowed by `filter`. A crossing whose first
/// list was not read whole fails as [`cross::Incomplete`], which a front
/// words.
pub async fn read(
    app: &mut Acting,
    ask: ListAsk,
    query: &ListQuery,
    filter: &Filter,
) -> Result<Read> {
    let subject = target::label(app, query.target.as_deref());
    app.progress().begin(&subject);
    let walk = async |app: &mut Acting, query: &ListQuery, kind: ListKind| {
        list_and_tell(app, query, kind, |_| Ok(())).await
    };
    let read = match ask.crossing() {
        None => {
            let kind = match ask {
                ListAsk::Following => ListKind::Following,
                _ => ListKind::Followers,
            };
            walk(app, query, kind).await.map(|(found, outcome)| {
                let base = ListRead {
                    kind,
                    len: found.len(),
                    outcome,
                };
                (found, base, None)
            })
        }
        Some(crossing) => cross::cross(app, query, crossing, walk)
            .await
            .map(|crossed| {
                let base = ListRead {
                    kind: crossing.base(),
                    len: crossed.base_len,
                    outcome: crossed.base_outcome,
                };
                let against = ListRead {
                    kind: crossing.against(),
                    len: crossed.against_len,
                    outcome: crossed.against_outcome,
                };
                (crossed.result, base, Some(against))
            }),
    };
    app.progress().finish();
    let (found, base, against) = read?;
    let name = match query.target.as_deref() {
        Some(typed) => Some(target::clean(typed).to_string()),
        None => app.known_username(base.outcome.account_pk)?,
    };
    let total = found.len();
    Ok(Read {
        ask,
        accounts: filter.apply(found),
        total,
        base,
        against,
        subject,
        name,
    })
}

/// Gets one list, deciding along the way whether anything needs fetching.
pub async fn list(
    app: &mut Acting,
    args: &ListQuery,
    kind: ListKind,
) -> Result<(Vec<User>, ListOutcome)> {
    // Measured rather than added up along the way.
    let before = app.client().pacer().spent();
    let (users, mut outcome) = decide(app, args, kind).await?;
    outcome.requests = app.client().pacer().spent().saturating_sub(before);
    Ok((users, outcome))
}

async fn decide(
    app: &mut Acting,
    args: &ListQuery,
    kind: ListKind,
) -> Result<(Vec<User>, ListOutcome)> {
    if let Some(held) = app.held()? {
        return cooldown::serve(app, args, kind, &held);
    }

    // **`--offline` is not asked about**, because there is nothing to agree to:
    // consent governs enumerating somebody else's lists, and this reads a list
    // that was already walked — with permission — off this machine's own disk.
    if !args.cache {
        let someone_is_there = app.can_ask();
        ask_consent_with(app, args, someone_is_there).await?;
    }

    // The check at the top cannot see a cooldown that landed while the
    // confirmation prompt was open — one written by the service sharing this
    // database, for instance — and resolving is itself a request, so the
    // second check comes here, before `target::resolve`: in cooldown nothing
    // may be spent, not even the counter poll.
    if let Some(held) = app.held()? {
        return cooldown::serve(app, args, kind, &held);
    }

    // A crossing asks for two lists, and resolving is a request.
    let target = match app.resolved_target(args.target.as_deref()) {
        Some(target) => target,
        None => {
            let target = if args.cache {
                target::from_store(app, args.target.as_deref(), kind)?
            } else {
                target::resolve(app, args).await?
            };
            app.remember_target(args.target.as_deref(), target.clone());
            target
        }
    };

    // The user row has to exist before the account row: `accounts.pk`
    // references `users.pk`.
    match target.username.as_deref() {
        Some(username) => {
            users::upsert(app.db().conn(), &User::named(target.pk, username)).map(|_| ())?
        }
        None => users::ensure(app.db().conn(), target.pk)?,
    }
    accounts::upsert(app.db().conn(), target.pk, target.is_self)?;

    let stored = crate::store::db::snapshots::latest_complete(app.db().conn(), target.pk, kind)?;

    if args.cache {
        let Some(snapshot) = stored else {
            return Err(crate::foundations::sentences::refuse_nothing_stored(
                kind,
                args.target.as_deref(),
            ));
        };
        // `--offline` is a promise not to spend a request, so nothing here
        // checked whether the stored list is still true.
        return serve_stored(app, &snapshot, Provenance::CacheFlag);
    }

    freshness::decide_and_fetch(app, args, kind, &target, stored).await
}

/// A stored capture as the answer: its members, and where they came from.
///
/// **The account's own following is handed out with the follows and unfollows
/// it made through snob since the walk applied**
/// (`crate::store::db::own_writes`), and says so, naming them: the list is
/// still the walk's, of its date and provenance, plus what this computer knows
/// it changed, having sent it. **How every row of any stored list stands is
/// set from the same writes made after the page that read it**
/// (`own_writes::stand`), unsaid: no row comes or goes.
pub(super) fn serve_stored(
    app: &Acting,
    snapshot: &snapshots::Snapshot,
    provenance: Provenance,
) -> Result<(Vec<User>, ListOutcome)> {
    let (members, outcome, applied) =
        stored_members(app.db(), app.viewer().pk, snapshot, provenance)?;
    if !applied.is_empty() {
        app.warn(&crate::foundations::sentences::own_writes_applied(
            outcome.taken_at,
            &applied,
        ));
    }
    Ok((members, outcome))
}

/// [`serve_stored`] on a database, as `viewer`, saying nothing: the members,
/// the outcome and the own writes applied to the viewer's own following,
/// which the caller says. **The one way own writes stand on a stored list**,
/// a stored scan's too (`cross::kept`).
pub(crate) fn stored_members(
    store: &crate::store::db::Store,
    viewer: Pk,
    snapshot: &snapshots::Snapshot,
    provenance: Provenance,
) -> Result<(
    Vec<User>,
    ListOutcome,
    Vec<crate::store::db::own_writes::Applied>,
)> {
    let conn = store.conn();
    let mut members = snapshots::members(conn, snapshot.id)?;
    let mut outcome = ListOutcome::cached(snapshot, provenance);
    let mut applied = Vec::new();
    if snapshot.kind == ListKind::Following && snapshot.account_pk == viewer {
        applied = crate::store::db::own_writes::apply(conn, &mut members, outcome.taken_at)?;
        outcome.own_changes = applied.len();
    }
    crate::store::db::own_writes::stand(conn, &mut members, snapshot.id, outcome.taken_at)?;
    Ok((members, outcome, applied))
}

/// Asks before enumerating somebody else's account, at most once per run.
///
/// It happens **before** the account is resolved, because resolving is already
/// a request: asking afterwards means that answering "no" has still spent one
/// on a run the user never authorized.
///
/// **The third argument is for tests only**; `decide` passes
/// `Acting::can_ask`.
#[doc(hidden)]
pub async fn ask_consent_with(
    app: &mut Acting,
    args: &ListQuery,
    someone_is_there: bool,
) -> Result<()> {
    let Some(typed) = args.target.as_deref() else {
        return Ok(()); // your own account, nothing to agree to
    };
    let Some(shown) = consent::asked(app.viewer(), |name| app.has_consent(name), args) else {
        return Ok(());
    };
    // Cleaned before it is used as a key, so the answer is filed under the
    // account rather than under a spelling of it.
    let name = target::clean(typed);

    // Being unable to ask and being told no are two different events: `confirm`
    // answers with its default the moment nobody can answer, which would blame
    // the user for a "no" nobody gave.
    if !someone_is_there {
        return Err(crate::foundations::sentences::refuse_unconsented(
            &shown,
            app.consent_in_advance(),
        ));
    }

    app.warn(crate::foundations::sentences::READING_SOMEBODY_ELSES_LIST);
    if !app
        .confirm(crate::foundations::sentences::ask_to_continue(&shown))
        .await?
    {
        return Err(crate::foundations::sentences::refuse_declined(&shown));
    }
    app.record_consent(name);
    Ok(())
}

/// Pays a rest the account's sitting owes before the next page of `of`, and
/// says so ([`crate::foundations::host::info`]): a page read with no bar of its own would
/// otherwise stand still for minutes. `true` when the wait was stopped.
pub(crate) async fn rest_before_a_page(app: &Acting, of: &str) -> Result<bool> {
    rest_before_a_page_telling(app, of, |_| {}).await
}

/// [`rest_before_a_page`], telling `tell` how long the rest is before it
/// begins, as a view that shows the wait must know.
pub(crate) async fn rest_before_a_page_telling(
    app: &Acting,
    of: &str,
    tell: impl FnOnce(std::time::Duration),
) -> Result<bool> {
    Ok(app
        .client()
        .rest_before_a_page(&snob_ig::pace::Pace::default(), |left| {
            tell(left);
            crate::foundations::host::info(&format!(
                "Resting {} between sittings before the next page of {of}.",
                crate::foundations::sentences::rest_left(left)
            ));
        })
        .await?)
}

/// The fans of an account, two of them, walked whole.
#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Read {
    let walked = |kind, len| ListRead {
        kind,
        len,
        outcome: ListOutcome::for_test(Provenance::Walked, StopReason::Completed),
    };
    Read {
        ask: ListAsk::Fans,
        accounts: vec![
            User {
                full_name: Some("Close Friend".into()),
                is_private: Some(false),
                is_verified: Some(true),
                you_follow: Some(false),
                ..User::named(Pk::new(5001), "close")
            },
            User::named(Pk::new(5002), "other"),
        ],
        total: 3,
        base: walked(ListKind::Followers, 40),
        against: Some(walked(ListKind::Following, 38)),
        subject: "@someone".into(),
        name: Some("someone".into()),
    }
}

/// Read by no code: it exists for the documents guard (`snob-core`'s
/// `tests/documents.rs`), which wants a sample beside every `impl Document`,
/// this engine value's included.
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    use snob_core::doc::Document as _;
    let read: Read = populated();
    vec![("list", read.to_json())]
}

/// A complete stored capture of account 1's followers, the row the storage
/// paths serve from.
#[cfg(test)]
pub(crate) fn stored_snapshot(
    started_at: Epoch,
    taken_at: Epoch,
    declared_count: Option<u64>,
) -> snapshots::Snapshot {
    snapshots::Snapshot {
        id: 1,
        account_pk: Pk::new(1),
        kind: ListKind::Followers,
        started_at,
        taken_at: Some(taken_at),
        member_count: 0,
        declared_count,
        next_cursor: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list prints its accounts alone, and nothing of where they came
    /// from, which its `served` line says.
    #[test]
    fn a_populated_list_serializes_to_the_contract_shape() {
        use snob_core::doc::Document as _;
        use snob_core::doc::schema::{Described as _, accepts};
        assert_eq!(samples().len(), 1);
        assert_eq!(accepts(&Read::schema(), &populated().to_json()), Ok(()));
        insta::assert_snapshot!(serde_json::to_string_pretty(&populated().to_json()).unwrap());
    }

    #[test]
    fn a_cached_outcome_is_complete_by_construction() {
        let snapshot = snapshots::Snapshot {
            account_pk: Pk::new(7),
            ..stored_snapshot(Epoch::default(), Epoch::default(), None)
        };
        let outcome = ListOutcome::cached(&snapshot, Provenance::CounterVerified);
        assert!(outcome.is_complete());
        assert!(outcome.is_stored());
        // Both ends of the interval come off the row, so they cannot disagree
        // with the members read from the same one.
        assert_eq!(outcome.account_pk, Pk::new(7));
    }

    /// A cap the user asked for is not a failure, on either side of a
    /// crossing (`cli.rs` promises 0 for it), and neither is anything served
    /// from storage. Everything else keeps the code that says what happened,
    /// so a script can tell "wait" from "log in again".
    #[test]
    fn the_exit_code_reports_what_stopped_the_walk() {
        let exit_code = |provenance, reason| {
            ListOutcome::for_test(provenance, reason).exit_code_for_a_printed_result()
        };
        let walked = |reason| exit_code(Provenance::Walked, reason);
        for reason in [StopReason::Completed, StopReason::PageLimit] {
            assert_eq!(walked(reason), ExitCode::Ok);
        }
        assert_eq!(walked(StopReason::RateLimit), ExitCode::RateLimited);
        assert_eq!(walked(StopReason::Canceled), ExitCode::Interrupted);
        assert_eq!(walked(StopReason::SessionInvalid), ExitCode::NoSession);
        // A plain list prints what it got and still exits with what stopped
        // it: the truncation wall is not a success.
        for stopped in [StopReason::Truncated, StopReason::Network] {
            assert_eq!(
                walked(stopped),
                ExitCode::Error,
                "{stopped:?} is not something the user asked for"
            );
        }
        // A stored list is a stored list, whatever ended the walk that made it.
        assert_eq!(
            exit_code(Provenance::CounterVerified, StopReason::Completed),
            ExitCode::Ok
        );
    }

    /// The constructors build what MCP's `snob_list` wrote out by hand, and
    /// the command line's defaults.
    #[test]
    fn the_constructors_build_the_queries_the_fronts_wrote_by_hand() {
        let same = |built: ListQuery, by_hand: ListQuery| {
            assert_eq!(format!("{built:?}"), format!("{by_hand:?}"));
        };
        let by_hand = |cache: bool| ListQuery {
            target: Some("ghost".into()),
            yes: true,
            refresh: !cache,
            cache,
            max_age: std::time::Duration::from_secs(3600),
            no_resume: false,
            max_pages: Some(3),
            over_budget: Some(snob_ig::pager::OverBudget::Continue),
            walk_at_most_every: None,
        };
        same(
            ListQuery::walk(Some("ghost".into()))
                .consented()
                .refresh(true)
                .max_age(std::time::Duration::from_secs(3600))
                .max_pages(Some(3))
                .same_day(true),
            by_hand(false),
        );
        same(
            ListQuery::stored(Some("ghost".into()))
                .consented()
                .max_age(std::time::Duration::from_secs(3600))
                .max_pages(Some(3))
                .same_day(true),
            by_hand(true),
        );
        same(
            ListQuery::walk(None),
            ListQuery {
                target: None,
                yes: false,
                refresh: false,
                cache: false,
                max_age: DEFAULT_MAX_AGE,
                no_resume: false,
                max_pages: None,
                over_budget: None,
                walk_at_most_every: None,
            },
        );
        let off = ListQuery::walk(None)
            .refresh(true)
            .refresh(false)
            .same_day(false);
        assert!(!off.refresh);
        assert!(off.over_budget.is_none());
    }

    /// The `served` document is the line the command line's
    /// `--progress-json` and MCP's in-process walk said, built as both
    /// built it from what the engine told them.
    #[test]
    fn the_served_document_is_the_line_each_front_told() {
        let todays = |served: &crate::foundations::host::Served<'_>| {
            let mut said = serde_json::json!({
                "list": served.list.as_str(),
                "from": served.from,
                "taken_at": served.taken_at,
                "cooldown_until": served.cooldown_until,
                "reason": served.reason.as_str(),
            });
            if served.own_changes > 0 {
                said["own_changes"] = serde_json::json!(served.own_changes);
            }
            if served.limited.is_some() {
                said["limited"] = serde_json::json!(true);
            }
            said
        };
        let walked = ListOutcome::for_test(Provenance::Walked, StopReason::Completed);
        let cut_short = ListOutcome {
            limited: Some(Limited {
                shown: 49,
                declared: Some(600),
            }),
            ..ListOutcome::for_test(Provenance::Walked, StopReason::Truncated)
        };
        let in_a_cooldown = ListOutcome {
            own_changes: 3,
            taken_at: Epoch::new(1_773_583_200),
            ..ListOutcome::for_test(Provenance::Cooldown, StopReason::Completed)
        };
        for (outcome, kind, lifts) in [
            (walked, ListKind::Followers, None),
            (cut_short, ListKind::Following, None),
            (
                in_a_cooldown,
                ListKind::Following,
                Some(Epoch::new(1_773_590_400)),
            ),
        ] {
            let told = crate::foundations::host::Served {
                list: kind,
                from: outcome.provenance.as_str(),
                taken_at: outcome.taken_at,
                cooldown_until: lifts,
                reason: outcome.reason,
                own_changes: outcome.own_changes,
                limited: outcome.limited,
            };
            assert_eq!(
                snob_core::doc::Document::to_json(&outcome.served(kind, lifts)),
                todays(&told)
            );
        }
    }

    /// What a [`crate::foundations::host::Progress`] was told, in order.
    #[derive(Default)]
    struct Heard(std::sync::Mutex<Vec<String>>);

    impl Heard {
        fn said(&self, line: String) {
            self.0.lock().unwrap().push(line);
        }
        fn lines(&self) -> Vec<String> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }
    }

    impl crate::foundations::host::Progress for Heard {
        fn event(&self, _: &snob_ig::pager::Event) {}
        fn warn(&self, _: &str) {}
        fn waiting(&self, _: crate::foundations::host::Wait, _: std::time::Duration) {}
        fn begin(&self, subject: &str) {
            self.said(format!("begin {subject}"));
        }
        fn walking(&self, list: ListKind) {
            self.said(format!("walking {}", list.as_str()));
        }
        fn served(&self, served: &crate::foundations::host::Served<'_>) {
            self.said(format!("served {} {}", served.list.as_str(), served.from));
        }
        fn finish(&self) {
            self.said("finish".into());
        }
        fn paused(&self, f: &mut dyn FnMut()) {
            f();
        }
    }

    /// An account `42` signed in under a data directory of its own, with
    /// its session in files, nobody to ask, and `progress` as its front's.
    pub(super) struct Sandboxed {
        pub(super) account: crate::store::paths::AccountPaths,
        pub(super) sessions: crate::store::secrets::SessionStore,
        _dir: tempfile::TempDir,
    }

    impl Sandboxed {
        pub(super) fn new(name: &str) -> Self {
            use snob_core::session::{Session, SessionOrigin};
            let dir = tempfile::tempdir().unwrap();
            let paths = crate::store::paths::AppPaths::rooted_at(dir.path());
            let secrets = crate::store::secrets::SecretStore::new(paths.clone(), true)
                .with_service(&format!("snob-ig-test-{name}-{}", std::process::id()));
            let account = paths.account(Pk::new(42));
            let sessions = secrets.session_of(&account);
            let session =
                Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste)
                    .unwrap();
            account.admit_session(session.created_at).unwrap();
            sessions.save(&session).unwrap();
            Self {
                account,
                sessions,
                _dir: dir,
            }
        }

        /// The account opened as a run opens it, telling `progress`.
        pub(super) fn open(
            &self,
            progress: std::sync::Arc<dyn crate::foundations::host::Progress>,
        ) -> Acting {
            use crate::foundations::host::Front;
            Acting::open(&self.sessions, &self.account, move || Front {
                progress,
                ..Front::quiet()
            })
            .unwrap()
            .expect("a session is stored")
        }
    }

    impl Drop for Sandboxed {
        fn drop(&mut self) {
            let _ = self.sessions.delete();
        }
    }

    /// The engine's walk tells the front which list it reads, then where it
    /// came from once, or that it is done when it or its check fails; the
    /// walk's name stays the front's. Nothing here is sent: the lists are
    /// read offline.
    #[tokio::test]
    async fn a_walk_tells_walking_then_served_once_and_finish_on_a_failure() {
        let sandbox = Sandboxed::new("list-and-tell");
        let heard = std::sync::Arc::new(Heard::default());
        let mut app = sandbox.open(heard.clone());
        let members = [User::named(Pk::new(8), "someone")];
        crate::fixtures::seed_snapshot(
            &mut app,
            &crate::fixtures::SnapshotSeed {
                account: Pk::new(42),
                is_self: true,
                kind: ListKind::Followers,
                declared: Some(1),
                members: &members,
                cursor: None,
                reason: StopReason::Completed,
            },
        )
        .unwrap();

        let passes = |_: &ListOutcome| Ok(());
        let (users, outcome) = list_and_tell(
            &mut app,
            &ListQuery::stored(None),
            ListKind::Followers,
            passes,
        )
        .await
        .unwrap();
        assert_eq!(users.len(), 1);
        assert_eq!(outcome.provenance, Provenance::CacheFlag);
        assert_eq!(
            heard.lines(),
            ["walking followers", "served followers stored"]
        );

        let refused = list_and_tell(
            &mut app,
            &ListQuery::stored(Some("ghost".into())),
            ListKind::Following,
            passes,
        )
        .await;
        assert!(refused.is_err(), "nothing of ghost's is stored");
        assert_eq!(heard.lines(), ["walking following", "finish"]);

        let checked = list_and_tell(
            &mut app,
            &ListQuery::stored(None),
            ListKind::Followers,
            |outcome: &ListOutcome| {
                assert_eq!(outcome.provenance, Provenance::CacheFlag);
                Err(anyhow::anyhow!("not whole"))
            },
        )
        .await;
        assert!(checked.is_err(), "the check refused it");
        assert_eq!(heard.lines(), ["walking followers", "finish"]);
    }

    /// A single list, a crossing, and a scan each report each list's `served`
    /// line exactly once — never duplicated across the inner reads.
    #[tokio::test]
    async fn each_served_line_is_told_once() {
        let sandbox = Sandboxed::new("served-once");
        let heard = std::sync::Arc::new(Heard::default());
        let mut app = sandbox.open(heard.clone());
        let followers = [User::named(Pk::new(8), "a"), User::named(Pk::new(9), "b")];
        let following = [User::named(Pk::new(9), "b"), User::named(Pk::new(10), "c")];
        for (kind, members) in [
            (ListKind::Followers, &followers[..]),
            (ListKind::Following, &following[..]),
        ] {
            crate::fixtures::seed_snapshot(
                &mut app,
                &crate::fixtures::SnapshotSeed {
                    account: Pk::new(42),
                    is_self: true,
                    kind,
                    declared: Some(members.len() as u64),
                    members,
                    cursor: None,
                    reason: StopReason::Completed,
                },
            )
            .unwrap();
        }
        let served = |lines: &[String]| -> Vec<String> {
            lines
                .iter()
                .filter(|line| line.starts_with("served "))
                .cloned()
                .collect()
        };

        // Single list.
        let _ = read(
            &mut app,
            ListAsk::Followers,
            &ListQuery::stored(None),
            &snob_core::filters::Filter::default(),
        )
        .await
        .unwrap();
        assert_eq!(served(&heard.lines()), ["served followers stored"]);

        // Crossing (unfollowers): followers once, following once.
        let _ = read(
            &mut app,
            ListAsk::Unfollowers,
            &ListQuery::stored(None),
            &snob_core::filters::Filter::default(),
        )
        .await
        .unwrap();
        let cross_served = served(&heard.lines());
        assert_eq!(
            cross_served
                .iter()
                .filter(|line| line.as_str() == "served followers stored")
                .count(),
            1,
            "{cross_served:?}"
        );
        assert_eq!(
            cross_served
                .iter()
                .filter(|line| line.as_str() == "served following stored")
                .count(),
            1,
            "{cross_served:?}"
        );
        assert_eq!(cross_served.len(), 2, "{cross_served:?}");

        // Scan: followers once, following once.
        let _ = scan::read(
            &mut app,
            &ListQuery::stored(None),
            &snob_core::filters::Filter::default(),
        )
        .await
        .unwrap();
        let scan_served = served(&heard.lines());
        assert_eq!(
            scan_served
                .iter()
                .filter(|line| line.as_str() == "served followers stored")
                .count(),
            1,
            "{scan_served:?}"
        );
        assert_eq!(
            scan_served
                .iter()
                .filter(|line| line.as_str() == "served following stored")
                .count(),
            1,
            "{scan_served:?}"
        );
        assert_eq!(scan_served.len(), 2, "{scan_served:?}");
    }
}
