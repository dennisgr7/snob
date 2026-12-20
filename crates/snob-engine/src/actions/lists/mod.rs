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

use crate::session::app::Acting;
use snob_core::outcome::Outcome;

pub use crate::foundations::facts::Provenance;
pub use snob_ig::pager::Limited;

#[derive(Debug, Clone)]
pub struct ListOutcome {
    pub provenance: Provenance,
    pub reason: StopReason,
    pub requests: u32,
    pub started_at: Epoch,
    pub taken_at: Epoch,
    pub account_pk: Pk,
    pub snapshot_id: i64,
    pub stopped_by: Option<Outcome>,
    pub resumable: bool,
    pub own_changes: usize,
    pub limited: Option<Limited>,
}

impl ListOutcome {
    pub(crate) fn cached(snapshot: &snapshots::Snapshot, provenance: Provenance) -> Self {
        debug_assert!(
            !matches!(provenance, Provenance::Walked),
            "a stored list was not walked"
        );
        Self {
            provenance,
            reason: StopReason::Completed,
            requests: 0,
            started_at: snapshot.started_at,
            taken_at: snapshot.taken_at.unwrap_or_default(),
            account_pk: snapshot.account_pk,
            snapshot_id: snapshot.id,
            stopped_by: None,
            resumable: false,
            own_changes: 0,
            limited: None,
        }
    }

    pub fn is_stored(&self) -> bool {
        self.provenance != Provenance::Walked
    }

    pub fn is_complete(&self) -> bool {
        self.reason.yields_complete_list()
    }

    pub fn exit_code(&self) -> Outcome {
        self.stopped_by
            .unwrap_or_else(|| crate::foundations::exit::from_stop_reason(self.reason))
    }

    pub fn refusal(&self, message: impl Into<String>) -> crate::foundations::exit::ExitError {
        let refused = crate::foundations::exit::ExitError::new(self.exit_code(), message);
        match self.limited {
            Some(_) => refused.with_reason(crate::foundations::sentences::LIMITED_REASON),
            None => refused,
        }
    }

    pub fn exit_code_for_a_printed_result(&self) -> Outcome {
        match self.reason {
            StopReason::Completed | StopReason::PageLimit => Outcome::Ok,
            _ => self.exit_code(),
        }
    }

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

    pub fn is_own(&self, viewer: &crate::session::app::Viewer) -> bool {
        self.account_pk == viewer.pk
    }
}

#[derive(Debug, Clone)]
pub struct ListQuery {
    pub target: Option<String>,
    pub yes: bool,
    pub refresh: bool,
    pub cache: bool,
    pub max_age: std::time::Duration,
    pub no_resume: bool,
    pub max_pages: Option<u32>,
    pub over_budget: Option<snob_ig::pager::OverBudget>,
    pub walk_at_most_every: Option<std::time::Duration>,
}

impl ListQuery {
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

    pub fn stored(target: Option<String>) -> Self {
        Self {
            cache: true,
            ..Self::walk(target)
        }
    }

    #[must_use]
    pub fn consented(self) -> Self {
        Self { yes: true, ..self }
    }

    #[must_use]
    pub fn refresh(self, on: bool) -> Self {
        Self {
            refresh: on,
            ..self
        }
    }

    #[must_use]
    pub fn max_age(self, age: std::time::Duration) -> Self {
        Self {
            max_age: age,
            ..self
        }
    }

    #[must_use]
    pub fn max_pages(self, pages: Option<u32>) -> Self {
        Self {
            max_pages: pages,
            ..self
        }
    }

    #[must_use]
    pub fn same_day(self, on: bool) -> Self {
        Self {
            over_budget: on.then_some(snob_ig::pager::OverBudget::Continue),
            ..self
        }
    }
}

impl ListOutcome {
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

#[derive(Debug)]
pub struct ListRead {
    pub kind: ListKind,
    pub len: usize,
    pub outcome: ListOutcome,
}

#[derive(Debug)]
pub struct Read {
    pub ask: ListAsk,
    pub accounts: Vec<User>,
    pub total: usize,
    pub base: ListRead,
    pub against: Option<ListRead>,
    pub subject: String,
    pub name: Option<String>,
}

impl snob_core::doc::Document for Read {
    const NAME: &'static str = "list";
    const CARRY: snob_core::doc::Carry = snob_core::doc::Carry::Partial;
    fn outcome(&self) -> Outcome {
        self.base.outcome.exit_code_for_a_printed_result()
    }
    fn reason(&self) -> Option<snob_core::doc::error::Reason> {
        self.base
            .outcome
            .limited
            .map(|_| snob_core::doc::error::Reason::ListLimited)
    }
    fn to_json(&self) -> serde_json::Value {
        snob_core::doc::json(&self.accounts)
    }
}

impl snob_core::doc::schema::Described for Read {
    fn schema() -> serde_json::Value {
        snob_core::doc::schema::array(snob_core::doc::schema::user())
    }
}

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

pub async fn list(
    app: &mut Acting,
    args: &ListQuery,
    kind: ListKind,
) -> Result<(Vec<User>, ListOutcome)> {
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

    if !args.cache {
        let someone_is_there = app.can_ask();
        ask_consent_with(app, args, someone_is_there).await?;
    }

    if let Some(held) = app.held()? {
        return cooldown::serve(app, args, kind, &held);
    }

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
        return serve_stored(app, &snapshot, Provenance::CacheFlag);
    }

    freshness::decide_and_fetch(app, args, kind, &target, stored).await
}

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

#[doc(hidden)]
pub async fn ask_consent_with(
    app: &mut Acting,
    args: &ListQuery,
    someone_is_there: bool,
) -> Result<()> {
    let Some(typed) = args.target.as_deref() else {
        return Ok(());
    };
    let Some(shown) = consent::asked(app.viewer(), |name| app.has_consent(name), args) else {
        return Ok(());
    };
    let name = target::clean(typed);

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

pub(crate) async fn rest_before_a_page(app: &Acting, of: &str) -> Result<bool> {
    rest_before_a_page_telling(app, of, |_| {}).await
}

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

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    use snob_core::doc::Document as _;
    let read: Read = populated();
    vec![("list", read.to_json())]
}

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
        assert_eq!(outcome.account_pk, Pk::new(7));
    }

    #[test]
    fn the_exit_code_reports_what_stopped_the_walk() {
        let exit_code = |provenance, reason| {
            ListOutcome::for_test(provenance, reason).exit_code_for_a_printed_result()
        };
        let walked = |reason| exit_code(Provenance::Walked, reason);
        for reason in [StopReason::Completed, StopReason::PageLimit] {
            assert_eq!(walked(reason), Outcome::Ok);
        }
        assert_eq!(walked(StopReason::RateLimit), Outcome::RateLimited);
        assert_eq!(walked(StopReason::Canceled), Outcome::Interrupted);
        assert_eq!(walked(StopReason::SessionInvalid), Outcome::NoSession);
        for stopped in [StopReason::Truncated, StopReason::Network] {
            assert_eq!(
                walked(stopped),
                Outcome::Error,
                "{stopped:?} is not something the user asked for"
            );
        }
        assert_eq!(
            exit_code(Provenance::CounterVerified, StopReason::Completed),
            Outcome::Ok
        );
    }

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

        let _ = read(
            &mut app,
            ListAsk::Followers,
            &ListQuery::stored(None),
            &snob_core::filters::Filter::default(),
        )
        .await
        .unwrap();
        assert_eq!(served(&heard.lines()), ["served followers stored"]);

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
