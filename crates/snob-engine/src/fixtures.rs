//! Hidden test and harness fixtures for integration tests outside `snob-engine`.
//!
//! All helpers operate on `&Acting`, `&AccountPaths`, `&AppPaths`, or a custom
//! database `&Path` using pure domain types, keeping `Store` and
//! `rusqlite::Connection` private inside `snob-engine`.

use std::path::Path;

use anyhow::Result;
use snob_core::automation::Automation;
use snob_core::budget::Sitting;
use snob_core::model::{ListKind, StopReason, User};
use snob_core::{Epoch, EpochMs, Pk};

use crate::session::app::Acting;
use crate::store::automations as automation_files;
use crate::store::db::{
    Store, accounts, automation_marks, deliveries, mcp_acts, own_writes, rate_budget, shared,
    snapshots, users, watch, watch_posts,
};
use crate::store::paths::{AccountPaths, AppPaths};

pub use crate::store::db::deliveries::{
    Delivery, Form as DeliveryForm, MAX_AGE_SECS as DELIVERY_MAX_AGE_SECS,
    Outcome as DeliveryOutcome,
};
pub use crate::store::db::mcp_acts::Via as McpActVia;
pub use crate::store::db::own_writes::Verb as OwnWriteVerb;
pub use crate::store::db::snapshots::Snapshot;
pub use crate::store::db::watch::{
    AccountMark as WatchAccountMark, Mark as WatchMark, Run as WatchRun,
};
pub use crate::store::db::watch_posts::{
    Commit as WatchPostsCommit, Mark as WatchPostsMark, Seen as WatchPostsSeen,
};
pub use crate::store::registry::{Registered, Registry, RegistryError};

/// Parameters for seeding a snapshot with one page of members.
#[derive(Debug, Clone, Copy)]
pub struct SnapshotSeed<'a> {
    pub account: Pk,
    pub is_self: bool,
    pub kind: ListKind,
    pub declared: Option<u64>,
    pub members: &'a [User],
    pub cursor: Option<&'a str>,
    pub reason: StopReason,
}

fn seed_snapshot_in(store: &mut Store, seed: &SnapshotSeed<'_>) -> Result<i64> {
    users::ensure(store.conn(), seed.account)?;
    accounts::upsert(store.conn(), seed.account, seed.is_self)?;
    let opened = snapshots::begin(store.conn(), seed.account, seed.kind, seed.declared)?;
    snapshots::save_page(store, opened.id, seed.members, seed.cursor)?;
    snapshots::close(store.conn(), opened.id, seed.reason)?;
    Ok(opened.id)
}

/// Ensures a placeholder user row exists in `app`'s database.
pub fn ensure_user(app: &Acting, pk: Pk) -> Result<()> {
    users::ensure(app.db().conn(), pk)?;
    Ok(())
}

/// Ensures a placeholder user row exists in the database at `db_path`.
pub fn ensure_user_at(db_path: &Path, pk: Pk) -> Result<()> {
    let store = Store::open_at(db_path)?;
    users::ensure(store.conn(), pk)?;
    Ok(())
}

/// Inserts or updates a user in `app`'s database, returning the previous username on rename.
pub fn upsert_user(app: &Acting, user: &User) -> Result<Option<String>> {
    Ok(users::upsert(app.db().conn(), user)?)
}

/// Inserts or updates a user in the database at `db_path`, returning the previous username on rename.
pub fn upsert_user_at(db_path: &Path, user: &User) -> Result<Option<String>> {
    let store = Store::open_at(db_path)?;
    Ok(users::upsert(store.conn(), user)?)
}

/// Inserts or updates an account row in `app`'s database.
pub fn upsert_account(app: &Acting, pk: Pk, is_self: bool) -> Result<()> {
    accounts::upsert(app.db().conn(), pk, is_self)?;
    Ok(())
}

/// Inserts or updates an account row in the database at `db_path`.
pub fn upsert_account_at(db_path: &Path, pk: Pk, is_self: bool) -> Result<()> {
    let store = Store::open_at(db_path)?;
    accounts::upsert(store.conn(), pk, is_self)?;
    Ok(())
}

/// Seeds a snapshot with one page of members in `app`'s database.
pub fn seed_snapshot(app: &mut Acting, seed: &SnapshotSeed<'_>) -> Result<i64> {
    seed_snapshot_in(app.db_mut(), seed)
}

/// Seeds a snapshot with one page of members in the database at `db_path`.
pub fn seed_snapshot_at(db_path: &Path, seed: &SnapshotSeed<'_>) -> Result<i64> {
    let mut store = Store::open_at(db_path)?;
    seed_snapshot_in(&mut store, seed)
}

/// Returns the newest complete capture of `account`'s `kind` in `app`'s database.
pub fn latest_complete_snapshot(
    app: &Acting,
    account: Pk,
    kind: ListKind,
) -> Result<Option<Snapshot>> {
    Ok(snapshots::latest_complete(app.db().conn(), account, kind)?)
}

/// Returns the newest complete capture of `account`'s `kind` in the database at `db_path`.
pub fn latest_complete_snapshot_at(
    db_path: &Path,
    account: Pk,
    kind: ListKind,
) -> Result<Option<Snapshot>> {
    let store = Store::open_at(db_path)?;
    Ok(snapshots::latest_complete(store.conn(), account, kind)?)
}

/// Returns the total number of snapshot rows in the database at `db_path`.
pub fn snapshot_count_at(db_path: &Path) -> Result<i64> {
    let store = Store::open_at(db_path)?;
    let count: i64 = store
        .conn()
        .query_row("SELECT count(*) FROM snapshots", [], |row| row.get(0))?;
    Ok(count)
}

/// Shifts snapshot timestamps backward by `seconds` in the database at `db_path`.
pub fn shift_snapshot_times_at(
    db_path: &Path,
    owner: Option<Pk>,
    kind: Option<ListKind>,
    seconds: i64,
) -> Result<()> {
    let store = Store::open_at(db_path)?;
    let owner_pk = owner.map(|pk| pk.get() as i64);
    let kind_str = kind.map(ListKind::as_str);
    store.conn().execute(
        "UPDATE snapshots SET started_at = started_at - ?1, taken_at = taken_at - ?1
         WHERE (?2 IS NULL OR account_pk = ?2) AND (?3 IS NULL OR kind = ?3)",
        (seconds, owner_pk, kind_str),
    )?;
    Ok(())
}

/// Sets `read_at` on all `snapshot_pages` rows in the database at `db_path`.
pub fn set_snapshot_pages_read_at(db_path: &Path, read_at: Epoch) -> Result<()> {
    let store = Store::open_at(db_path)?;
    store
        .conn()
        .execute("UPDATE snapshot_pages SET read_at = ?1", [read_at.get()])?;
    Ok(())
}

/// Records an own follow/unfollow write in `app`'s database.
pub fn record_own_write(app: &Acting, target: Pk, verb: OwnWriteVerb, at: Epoch) -> Result<()> {
    own_writes::record(app.db().conn(), target, verb, at)?;
    Ok(())
}

/// Records an own follow/unfollow write in the database at `db_path`.
pub fn record_own_write_at(
    db_path: &Path,
    target: Pk,
    verb: OwnWriteVerb,
    at: Epoch,
) -> Result<()> {
    let store = Store::open_at(db_path)?;
    own_writes::record(store.conn(), target, verb, at)?;
    Ok(())
}

/// Returns `(target_pk, verb)` rows from `own_writes` in the database at `db_path`.
pub fn own_writes_at(db_path: &Path) -> Result<Vec<(Pk, String)>> {
    let store = Store::open_at(db_path)?;
    let mut stmt = store
        .conn()
        .prepare("SELECT target_pk, verb FROM own_writes")?;
    let rows = stmt.query_map([], |row| {
        let pk: i64 = row.get(0)?;
        let verb: String = row.get(1)?;
        Ok((Pk::new(pk as u64), verb))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Stores a `meta` key-value entry in `account`'s database.
pub fn remember_at(account: &AccountPaths, key: &str, value: &str) -> Result<()> {
    let store = Store::open(account)?;
    store.remember(key, value)?;
    Ok(())
}

/// Reads the current sitting state from the database at `db_path`.
pub fn sitting_at(db_path: &Path) -> Result<Option<Sitting>> {
    let store = Store::open_at(db_path)?;
    Ok(rate_budget::sitting(store.conn())?)
}

/// Seeds the singleton `sitting` row in the database at `db_path`.
pub fn seed_sitting_at(
    db_path: &Path,
    pages: i64,
    last_page_at: EpochMs,
    rest_until: Option<EpochMs>,
) -> Result<()> {
    let store = Store::open_at(db_path)?;
    store.conn().execute(
        "INSERT OR REPLACE INTO sitting (id, pages, last_page_at, rest_until)
         VALUES (1, ?1, ?2, ?3)",
        (pages, last_page_at.get(), rest_until.map(EpochMs::get)),
    )?;
    Ok(())
}

/// Reads `(bucket, tat_ms)` pairs ordered by `bucket` from `rate_budget` at `db_path`.
pub fn rate_budget_rows_at(db_path: &Path) -> Result<Vec<(String, i64)>> {
    let store = Store::open_at(db_path)?;
    let mut stmt = store
        .conn()
        .prepare("SELECT bucket, tat_ms FROM rate_budget ORDER BY bucket")?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Reads a monitor list mark from `app`'s database.
pub fn watch_mark(app: &Acting, account_pk: Pk, kind: ListKind) -> Result<Option<WatchMark>> {
    Ok(watch::mark(app.db().conn(), account_pk, kind)?)
}

/// Reads a monitor list mark from the database at `db_path`.
pub fn watch_mark_at(db_path: &Path, account_pk: Pk, kind: ListKind) -> Result<Option<WatchMark>> {
    let store = Store::open_at(db_path)?;
    Ok(watch::mark(store.conn(), account_pk, kind)?)
}

/// Reads all monitor list marks from `app`'s database.
pub fn all_watch_marks(app: &Acting) -> Result<Vec<WatchAccountMark>> {
    Ok(watch::all_marks(app.db().conn())?)
}

/// Reads all monitor list marks from the database at `db_path`.
pub fn all_watch_marks_at(db_path: &Path) -> Result<Vec<WatchAccountMark>> {
    let store = Store::open_at(db_path)?;
    Ok(watch::all_marks(store.conn())?)
}

/// Reads the latest monitor run per account from the database at `db_path`.
pub fn watch_last_runs_at(db_path: &Path) -> Result<Vec<WatchRun>> {
    let store = Store::open_at(db_path)?;
    Ok(watch::last_runs(store.conn())?)
}

/// Reads the monitor rename cursor for `account_pk` from `app`'s database.
pub fn watch_rename_cursor(app: &Acting, account_pk: Pk) -> Result<i64> {
    Ok(watch::rename_cursor(app.db().conn(), account_pk)?)
}

/// Reads the `username_history` head id from the database at `db_path`.
pub fn watch_history_head_at(db_path: &Path) -> Result<i64> {
    let store = Store::open_at(db_path)?;
    Ok(watch::history_head(store.conn())?)
}

/// Shifts `watch_runs` timestamps backward by `seconds` in the database at `db_path`.
pub fn shift_watch_runs_at(db_path: &Path, seconds: i64) -> Result<()> {
    let store = Store::open_at(db_path)?;
    store.conn().execute(
        "UPDATE watch_runs SET started_at = started_at - ?1, finished_at = finished_at - ?1",
        [seconds],
    )?;
    Ok(())
}

/// Reads the posts watch mark for `account_pk` from the database at `db_path`.
pub fn watch_posts_mark_at(db_path: &Path, account_pk: Pk) -> Result<Option<WatchPostsMark>> {
    let store = Store::open_at(db_path)?;
    Ok(watch_posts::mark(store.conn(), account_pk)?)
}

/// Reads the `limit` newest watched post media pks for `account_pk` at `db_path`.
pub fn watch_posts_newest_at(db_path: &Path, account_pk: Pk, limit: usize) -> Result<Vec<u64>> {
    let store = Store::open_at(db_path)?;
    Ok(watch_posts::newest(store.conn(), account_pk, limit)?)
}

/// Reads pending watched post media saves `(media_pk, code)` for `account_pk` at `db_path`.
pub fn watch_posts_pending_saves_at(db_path: &Path, account_pk: Pk) -> Result<Vec<(u64, String)>> {
    let store = Store::open_at(db_path)?;
    Ok(watch_posts::pending_saves(store.conn(), account_pk)?)
}

/// Shifts `watch_post_marks.read_at` backward by `seconds` in the database at `db_path`.
pub fn shift_watch_post_marks_at(db_path: &Path, seconds: i64) -> Result<()> {
    let store = Store::open_at(db_path)?;
    store.conn().execute(
        "UPDATE watch_post_marks SET read_at = read_at - ?1",
        [seconds],
    )?;
    Ok(())
}

/// Commits a posts-only watch report into the database at `db_path`.
pub fn commit_watch_posts_report_at(
    db_path: &Path,
    account_pk: Pk,
    at: Epoch,
    posts: &WatchPostsCommit,
) -> Result<()> {
    let mut store = Store::open_at(db_path)?;
    watch::commit_report(
        &mut store,
        account_pk,
        &[],
        at,
        None,
        &[],
        Some(posts),
        None,
    )?;
    Ok(())
}

/// Sets an automation node's "changes" mark in `app`'s database.
pub fn set_automation_mark(
    app: &Acting,
    automation: &str,
    node: u32,
    taken_at: Epoch,
    members: &[Pk],
) -> Result<()> {
    automation_marks::set(app.db().conn(), automation, node, taken_at, members)?;
    Ok(())
}

/// Saves a canvas automation JSON file under `paths`.
pub fn save_automation_file(paths: &AppPaths, automation: &Automation) -> Result<()> {
    automation_files::save(paths, automation)?;
    Ok(())
}

/// Enqueues a webhook delivery in `app`'s database.
pub fn enqueue_delivery(
    app: &Acting,
    run_id: &str,
    account_pk: Pk,
    body: &str,
    at: Epoch,
    destination: &str,
) -> Result<i64> {
    Ok(deliveries::enqueue(
        app.db().conn(),
        run_id,
        account_pk,
        body,
        at,
        destination,
    )?)
}

/// Returns webhook deliveries due at `now` for `destination` from `app`'s database.
pub fn due_deliveries(
    app: &Acting,
    now: Epoch,
    limit: usize,
    destination: &str,
) -> Result<Vec<Delivery>> {
    Ok(deliveries::due(app.db().conn(), now, limit, destination)?)
}

/// Records a failed webhook delivery attempt in `app`'s database.
pub fn delivery_failed(
    app: &Acting,
    id: i64,
    status: Option<u16>,
    error: &str,
    permanent: bool,
    now: Epoch,
) -> Result<DeliveryOutcome> {
    Ok(deliveries::failed(
        app.db().conn(),
        id,
        status,
        error,
        permanent,
        now,
    )?)
}

/// Marks a webhook delivery as delivered in `app`'s database.
pub fn delivery_delivered(app: &Acting, id: i64, status: u16, at: Epoch) -> Result<()> {
    deliveries::delivered(app.db().conn(), id, status, at)?;
    Ok(())
}

/// Returns the state string of webhook delivery `id` from `app`'s database.
pub fn delivery_state(app: &Acting, id: i64) -> Result<Option<String>> {
    Ok(deliveries::state(app.db().conn(), id)?)
}

/// Returns the count of pending webhook deliveries in `app`'s database.
pub fn pending_deliveries(app: &Acting) -> Result<usize> {
    Ok(deliveries::pending(app.db().conn())?)
}

/// Returns the count of recorded MCP acts in the database at `db_path`.
pub fn mcp_acts_count_at(db_path: &Path) -> Result<i64> {
    let store = Store::open_at(db_path)?;
    Ok(mcp_acts::count(store.conn())?)
}

/// Records an MCP act in the database at `db_path`, returning `Some(id)` or `None` if capped.
pub fn record_mcp_act_at(
    db_path: &Path,
    action: &str,
    target: Option<&str>,
    via: McpActVia,
    client: Option<&str>,
    cap: Option<u32>,
    now: EpochMs,
) -> Result<Option<i64>> {
    let mut store = Store::open_at(db_path)?;
    let act = mcp_acts::NewAct {
        action,
        target,
        via,
        client,
    };
    Ok(match mcp_acts::record(&mut store, &act, cap, now)? {
        mcp_acts::Recorded::Done(id) => Some(id),
        mcp_acts::Recorded::Capped { .. } => None,
    })
}

/// Records a push-back in `shared.db` under `paths`.
pub fn shared_record_pushback(
    paths: &AppPaths,
    pk: Pk,
    at: EpochMs,
    until: EpochMs,
    reason: &str,
) -> Result<()> {
    shared::Shared::open(paths)?.record(pk, at, until, reason)?;
    Ok(())
}

/// Returns account pks with active push-backs at `now` in `shared.db`.
pub fn shared_pushback_pks(paths: &AppPaths, now: EpochMs) -> Result<Vec<Pk>> {
    let pks = shared::Shared::open(paths)?
        .pushbacks(now)?
        .into_iter()
        .map(|pb| pb.pk)
        .collect();
    Ok(pks)
}

/// Records `monitor_asked_since` in `shared.db` if not already set.
pub fn shared_ask_since(paths: &AppPaths, at: Epoch) -> Result<Epoch> {
    Ok(shared::Shared::open(paths)?.ask_since(at)?)
}

/// Records `interval_seeded_at` in `shared.db` if not already set.
pub fn shared_seed_interval(paths: &AppPaths, at: Epoch) -> Result<Epoch> {
    Ok(shared::Shared::open(paths)?.seed_interval(at)?)
}

/// Shifts `monitor_started_at` backward by `seconds` in `shared.db`.
pub fn shift_shared_monitor_started_at(paths: &AppPaths, seconds: i64) -> Result<()> {
    shared::Shared::open(paths)?.conn().execute(
        "UPDATE meta SET value = CAST(CAST(value AS INTEGER) - ?1 AS TEXT)
         WHERE key = 'monitor_started_at'",
        [seconds],
    )?;
    Ok(())
}

pub use crate::store::db::snapshots::LimitedCapture;

/// Returns `claimed_by` on the incomplete snapshot in `db_path`.
pub fn incomplete_snapshot_holder_at(db_path: &Path) -> Result<Option<String>> {
    let store = Store::open_at(db_path)?;
    Ok(store.conn().query_row(
        "SELECT claimed_by FROM snapshots WHERE complete = 0",
        [],
        |row| row.get(0),
    )?)
}

/// Claims the incomplete snapshot at `db_path` for `holder` at `at`.
pub fn claim_incomplete_snapshot_at(db_path: &Path, holder: &str, at: Epoch) -> Result<()> {
    let store = Store::open_at(db_path)?;
    store.conn().execute(
        "UPDATE snapshots SET claimed_by = ?1, claimed_at = ?2 WHERE complete = 0",
        rusqlite::params![holder, at.get()],
    )?;
    Ok(())
}

/// Updates `started_at` and `taken_at` for snapshots of `kind` at `db_path`.
pub fn set_snapshot_window_at(
    db_path: &Path,
    kind: ListKind,
    started_at: Epoch,
    taken_at: Epoch,
) -> Result<()> {
    let store = Store::open_at(db_path)?;
    store.conn().execute(
        "UPDATE snapshots SET started_at = ?1, taken_at = ?2 WHERE kind = ?3",
        rusqlite::params![started_at.get(), taken_at.get(), kind.as_str()],
    )?;
    Ok(())
}

/// Returns the row id of the incomplete snapshot in `db_path`.
pub fn incomplete_snapshot_id_at(db_path: &Path) -> Result<i64> {
    let store = Store::open_at(db_path)?;
    Ok(store
        .conn()
        .query_row("SELECT id FROM snapshots WHERE complete = 0", [], |row| {
            row.get(0)
        })?)
}

/// Returns `(id, member_count, resumes)` of the complete snapshot in `db_path`.
pub fn complete_snapshot_stats_at(db_path: &Path) -> Result<(i64, i64, i64)> {
    let store = Store::open_at(db_path)?;
    Ok(store.conn().query_row(
        "SELECT id, member_count, resumes FROM snapshots WHERE complete = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?)
}

/// Reads stored snapshot members for `snapshot_id` from `db_path`.
pub fn snapshot_members_at(db_path: &Path, snapshot_id: i64) -> Result<Vec<User>> {
    let store = Store::open_at(db_path)?;
    Ok(snapshots::members(store.conn(), snapshot_id)?)
}

/// Returns the newest limited capture of `account_pk`'s `kind` in `app`'s database.
pub fn newest_limited_snapshot(
    app: &Acting,
    account_pk: Pk,
    kind: ListKind,
) -> Result<Option<LimitedCapture>> {
    Ok(snapshots::newest_limited(
        app.db().conn(),
        account_pk,
        kind,
    )?)
}

/// Returns whether `account_pk`'s `kind` has a resumable partial capture in `app`'s database.
pub fn is_resumable_snapshot(app: &Acting, account_pk: Pk, kind: ListKind) -> Result<bool> {
    Ok(snapshots::is_resumable(app.db().conn(), account_pk, kind)?)
}
