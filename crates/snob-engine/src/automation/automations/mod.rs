//! Automations, as every front reads, keeps and runs them: the command line's
//! `snob watch` and the desktop app's automations are one thing.
//!
//! - **What one is** is `snob_core::automation`; `watch.toml` is one more,
//!   with the id `watch` (`crate::store::automations::from_watch`), kept in
//!   that file and written back to it ([`save`]).
//! - **What one reads** is [`read`]: the monitor's tick for lists and posts
//!   (`watch`, through [`watched`]), and [`read::read`] for the
//!   rest, every list through `actions::lists::list` with its consent, pace, budget
//!   and cooldown. **Nothing here writes to Instagram.**
//! - **When one runs**: on its schedules, through `snob watch` (the scheduled
//!   mode, or a timer running `snob watch once --when-due`), or at once
//!   ([`run_now`], which starts `snob watch once --automation <id>`), the
//!   only way one with a manual trigger alone runs ([`Next::ByHand`]). A run
//!   counts from its start, written down before its work
//!   (`Shared::record_automation_run`), and keeps what it found as data
//!   beside its sentences ([`found`]). **One run of an automation at a time**
//!   ([`claim`]), whichever timers ask.

pub mod claim;
pub mod found;
pub mod going;
pub mod inspect;
pub mod library;
pub mod notify;
pub mod payload;
pub mod read;
pub mod results;
pub mod run;

use std::ffi::OsString;

use crate::store::automations as files;
use crate::store::config;
use crate::store::db::shared::{AutomationRun, Shared};
use crate::store::paths::AppPaths;
use crate::store::registry::Registry;
use crate::store::secrets::{Kind, SecretStore};
use anyhow::{Context, Result};
use snob_core::automation::{Automation, Planned, Problem, WATCH_TOML};
use snob_core::watch::schedule::{self, Due};
use snob_core::{Epoch, Pk};

pub use crate::automation::monitor::Unreported;
use crate::automation::monitor::Watched;
pub use crate::automation::monitor::status::StatusSnapshot;

pub use snob_core::automation;

/// What [`all`] found, with what could not be read said apart.
#[derive(Debug, Default)]
pub struct Kept {
    /// `watch.toml`'s first, when there is one, then the files by id.
    pub automations: Vec<Automation>,
    /// A sentence for each file that could not be read.
    pub unreadable: Vec<String>,
}

/// Every automation: `watch.toml`'s and the ones kept as files.
pub fn all(paths: &AppPaths) -> Kept {
    let mut kept = Kept::default();
    match config::load(paths) {
        Ok(Some(config)) => kept.automations.push(files::from_watch(&config)),
        Ok(None) => {}
        Err(e) => kept.unreadable.push(e.to_string()),
    }
    let (found, failed) = files::list(paths);
    kept.automations.extend(found);
    kept.unreadable
        .extend(failed.into_iter().map(|e| e.to_string()));
    kept
}

/// The automation `id`, if there is one.
pub fn find(paths: &AppPaths, id: &str) -> Result<Option<Automation>> {
    if id == WATCH_TOML {
        return Ok(config::load(paths)?.map(|config| files::from_watch(&config)));
    }
    Ok(files::load(paths, id)?)
}

/// What keeps `automation` from running among the others: its own problems,
/// then each list or grid another automation already reads.
pub fn problems(paths: &AppPaths, automation: &Automation) -> Vec<Problem> {
    problems_among(automation, &all(paths).automations)
}

/// [`problems`] among `kept`, the automations a front already holds: reads
/// nothing.
pub fn problems_among(automation: &Automation, kept: &[Automation]) -> Vec<Problem> {
    let mut problems = automation.problems();
    if automation.id == WATCH_TOML
        && let Err(more) = files::to_watch(automation)
    {
        problems.extend(more);
    }
    for other in kept.iter().filter(|other| other.id != automation.id) {
        problems.extend(automation.clashes_with(other));
    }
    problems
}

/// Keeps `automation`, finished or not: `watch.toml`'s back in that file,
/// **only when the file can hold it** and it is finished, any other in its
/// own file. `secrets` says whether the file is to say its webhook's body is
/// signed (`config::template`).
pub fn save(paths: &AppPaths, secrets: &SecretStore, automation: &Automation) -> Result<()> {
    if automation.id != WATCH_TOML {
        files::save(paths, automation)?;
        return Ok(());
    }
    let config = files::to_watch(automation).map_err(|problems| {
        anyhow::anyhow!(
            "watch.toml cannot hold this: {}",
            problems
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        )
    })?;
    let signed = secrets
        .load_secret(Kind::WatchSigningKey)
        .is_ok_and(|stored| stored.found().is_some());
    let registry = Registry::load(paths).unwrap_or_default();
    let text = config::template(&config, signed, |pk| {
        crate::session::account::username(&registry, pk).map(str::to_string)
    });
    config::write(paths, &text)?;
    Ok(())
}

/// Removes the automation `id`, its history and its webhooks' secrets.
/// `watch.toml` is never removed here: it is the person's file.
pub fn remove(paths: &AppPaths, id: &str) -> Result<bool> {
    if id == WATCH_TOML {
        anyhow::bail!("watch.toml is removed by hand, not from here");
    }
    remove_with(paths, None, id)
}

/// [`remove`], taking the keyring's secrets of its webhooks out of `secrets`
/// too.
pub fn remove_with(paths: &AppPaths, secrets: Option<&SecretStore>, id: &str) -> Result<bool> {
    if id == WATCH_TOML {
        anyhow::bail!("watch.toml is removed by hand, not from here");
    }
    if let (Some(secrets), Ok(Some(kept))) = (secrets, files::load(paths, id)) {
        let nodes = kept
            .nodes
            .iter()
            .filter(|node| matches!(node.step, automation::Step::Webhook(_)))
            .map(|node| node.id);
        if let Err(e) = secrets.forget_webhook_secrets(id, nodes) {
            tracing::warn!(error = %e, "a webhook's secret of the automation stayed in the keyring");
        }
    }
    let removed = files::remove(paths, id)?;
    if let Err(e) = results::forget(paths, id) {
        tracing::warn!(error = %e, "the automation's library was not removed");
    }
    if let Ok(shared) = Shared::open(paths) {
        shared.forget_automation_runs(id)?;
    }
    Ok(removed)
}

/// Whether the keyring keeps a token and a signing key for the webhook
/// `node` of the automation `id`. Never the secrets themselves.
pub fn webhook_secrets(secrets: &SecretStore, id: &str, node: u32) -> (bool, bool) {
    use crate::store::secrets::WebhookSecret;
    let kept = |which| {
        secrets
            .load_webhook_secret(id, node, which)
            .is_ok_and(|stored| stored.found().is_some())
    };
    (kept(WebhookSecret::Token), kept(WebhookSecret::SigningKey))
}

/// Keeps in the keyring what was typed for the webhook `node` of the
/// automation `id`: both forgotten first when `forget`, then each one typed.
/// **Keyring only**: a computer without one keeps none, and says so.
pub fn keep_webhook_secrets(
    secrets: &SecretStore,
    id: &str,
    node: u32,
    token: Option<&snob_core::secret::Secret>,
    signing_key: Option<&snob_core::secret::Secret>,
    forget: bool,
) -> Result<()> {
    use crate::store::secrets::WebhookSecret;
    anyhow::ensure!(
        crate::store::automations::possible_id(id),
        "\"{}\" cannot name an automation",
        snob_core::model::printable(id)
    );
    if forget {
        secrets.forget_webhook_secrets(id, [node])?;
    }
    for (which, typed) in [
        (WebhookSecret::Token, token),
        (WebhookSecret::SigningKey, signing_key),
    ] {
        if let Some(typed) = typed.filter(|typed| !typed.expose().trim().is_empty()) {
            secrets.save_webhook_secret(id, node, which, typed)?;
        }
    }
    Ok(())
}

/// An id no automation has: eight hexadecimal digits.
pub fn new_id(paths: &AppPaths) -> String {
    loop {
        let id = format!("{:08x}", fastrand::u32(..));
        if !crate::store::automations::possible_id(&id) {
            continue;
        }
        if files::load(paths, &id).ok().flatten().is_none() {
            return id;
        }
    }
}

/// How long after a scheduler last asked it still counts as running: twice
/// the timer's 15 minutes (`watch unit`), so one late or missed look is not
/// taken for no scheduler.
pub const SCHEDULER_ALIVE_FOR_SECS: i64 = 30 * 60;

/// Writes down that a scheduler asked at `now` whether a run is due; a
/// failure is said in the log only, never a reason not to run.
pub fn scheduler_asked(paths: &AppPaths, now: Epoch) {
    if let Err(e) = Shared::open(paths).and_then(|shared| shared.scheduler_asked(now)) {
        tracing::debug!(error = %e, "could not write down that a scheduler asked");
    }
}

/// Whether anything runs the automations on their schedules: a scheduler
/// asked within [`SCHEDULER_ALIVE_FOR_SECS`] of `now`. Reads, never writes.
pub fn scheduler_alive(paths: &AppPaths, now: Epoch) -> bool {
    scheduler_last_asked(paths).is_some_and(|asked| (now - asked) <= SCHEDULER_ALIVE_FOR_SECS)
}

/// When a scheduler last asked whether a run is due, if one ever did. Reads,
/// never writes.
pub fn scheduler_last_asked(paths: &AppPaths) -> Option<Epoch> {
    Shared::read_existing(paths)
        .ok()
        .flatten()
        .and_then(|shared| shared.scheduler_last_asked().ok().flatten())
}

/// The newest `limit` runs of the automation `id`, the newest first, as they
/// stand at `now`: whether each is still going is told from its last sign of
/// life ([`AutomationRun::running`]).
pub fn runs(paths: &AppPaths, id: &str, limit: usize, now: Epoch) -> Result<Vec<AutomationRun>> {
    match Shared::read_existing(paths)? {
        Some(shared) => Ok(shared.automation_runs(id, limit, now)?),
        None => Ok(Vec::new()),
    }
}

/// When a finished automation runs next: due now, at a moment, only when
/// somebody runs it (a manual trigger and no schedule), or never: not
/// finished, or no schedule of it comes round again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Now,
    At(Epoch),
    ByHand,
    Never,
}

/// When `automation` is next due at `now`, from its last start and the
/// moment a timer first asked (`Shared::ask_since`): due when any one of its
/// schedules is, or when its newest run ended for want of a network
/// (`run::offline`). The moment it was due for comes with `Now`.
pub fn next_run(
    paths: &AppPaths,
    automation: &Automation,
    now: Epoch,
) -> Result<(Next, Option<Epoch>)> {
    let Ok(program) = automation.program() else {
        return Ok((Next::Never, None));
    };
    if program.schedules.is_empty() {
        // Finished with no schedule: every trigger it has is manual.
        return Ok((Next::ByHand, None));
    }
    let (last_run, asked_since) = match Shared::read_existing(paths)? {
        Some(shared) => {
            // Its last run found no network: due again, at once.
            if let Some(started) = shared.newest_run_offline(&automation.id)? {
                return Ok((Next::Now, Some(started)));
            }
            (
                shared.automation_last_started(&automation.id)?,
                shared.asked_since()?.unwrap_or(now),
            )
        }
        None => (None, now),
    };
    let mut soonest: Option<Epoch> = None;
    for spec in &program.schedules {
        let Ok(schedule) = spec.build() else {
            continue;
        };
        let zone = jiff::tz::TimeZone::system();
        match schedule::due_asked_since(&schedule, last_run, asked_since, now, &zone) {
            Due::Now { .. } => {
                let due_at =
                    schedule::due_moment(&schedule, last_run, Some(asked_since), now, &zone);
                return Ok((Next::Now, due_at));
            }
            Due::At(at) => soonest = Some(soonest.map_or(at, |soonest| soonest.min(at))),
            Due::Never => {}
        }
    }
    Ok((soonest.map_or(Next::Never, Next::At), None))
}

/// What the monitor is set to do and what it did, from `watch.toml` and
/// every account's database, `in_use` standing for a viewer not named: what
/// `watch status` tells. Reads, never writes.
pub fn monitor_status(paths: &AppPaths, in_use: Option<Pk>, now: Epoch) -> Result<StatusSnapshot> {
    crate::automation::monitor::status::snapshot(paths, in_use, now)
}

/// What changed of the account `typed` (`None` the viewer's own) since the
/// monitor last reported it, out of `app`'s storage: what `watch diff`
/// tells. Sends nothing and moves no mark.
pub fn unreported(app: &crate::session::app::Acting, typed: Option<&str>) -> Result<Unreported> {
    crate::automation::monitor::unreported(app, typed)
}

/// The monitor's entries for the lists and posts `reads` asks for, one per
/// account and viewer as `watch.toml` has them, the account in use standing
/// for a viewer not named: what a tick reads ([`crate::automation::monitor::tick`]).
pub fn watched(reads: &[Planned], in_use: Option<Pk>) -> Vec<Watched> {
    crate::automation::monitor::watched::watched_of_reads(reads, in_use)
}

/// Starts a run of the automation `id` now, apart from the program asking:
/// `snob watch once --automation <id>` from the binary the engine starts
/// (`exe::start_as`), with the engine's globals and then `globals` before
/// it, its errors to the automations' log.
pub fn run_now(paths: &AppPaths, id: &str, globals: &[OsString]) -> Result<()> {
    // Unnamed, the program is the one asking, which may be an app that has
    // no `watch` to run.
    if !cfg!(test) {
        anyhow::ensure!(
            crate::platform::system::exe::has_snob(),
            "there is no snob beside this program to run it"
        );
    }
    let program =
        crate::platform::system::exe::program().context("could not find snob to start it")?;
    let dir = paths.data_dir().join("logs");
    crate::store::fs_security::create_private_dir(&dir)?;
    let args = run_now_line(id, globals);
    crate::platform::system::detach::spawn(&program, &args, None, &dir.join("automations.log"))
        .context("could not start the run")?;
    Ok(())
}

/// Runs what is due of every schedule, as a timer would: `snob watch once
/// --when-due`, started apart from the program asking (the app, every 15
/// minutes while it is open), its errors to the automations' log. **The run
/// decides what is due**, so asking when nothing is costs nothing.
pub fn run_when_due(paths: &AppPaths) -> Result<()> {
    anyhow::ensure!(
        crate::platform::system::exe::has_snob(),
        "there is no snob beside this program to run it"
    );
    let program =
        crate::platform::system::exe::program().context("could not find snob to start it")?;
    let dir = paths.data_dir().join("logs");
    crate::store::fs_security::create_private_dir(&dir)?;
    let args =
        crate::platform::system::exe::Work::WhenDue.argv(crate::platform::system::exe::globals());
    crate::platform::system::detach::spawn(&program, &args, None, &dir.join("automations.log"))
        .context("could not start the scheduled runs")?;
    Ok(())
}

/// What [`run_now`] starts: the engine's globals (`exe::globals`), the
/// caller's, then the run.
fn run_now_line(id: &str, globals: &[OsString]) -> Vec<OsString> {
    use crate::platform::system::exe;
    exe::Work::AutomationRun { id }.argv(exe::globals().into_iter().chain(globals.iter().cloned()))
}

/// Records the start of an automation run in `shared.db` for tests.
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn record_automation_run_for_test(
    paths: &AppPaths,
    automation: &str,
    at: Epoch,
) -> Result<i64> {
    let shared = Shared::open(paths)?;
    Ok(shared.record_automation_run(automation, at)?)
}

/// Finishes an automation run in `shared.db` for tests.
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn finish_automation_run_for_test(
    paths: &AppPaths,
    id: i64,
    at: Epoch,
    outcome: &str,
    requests: u32,
    summary: &str,
    found: Option<&str>,
) -> Result<()> {
    let shared = Shared::open(paths)?;
    shared.finish_automation_run(id, at, outcome, requests, summary, found)?;
    Ok(())
}

/// Writes a heartbeat for a running automation in `shared.db` for tests.
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn beat_automation_run_for_test(paths: &AppPaths, id: i64, at: Epoch) -> Result<()> {
    let shared = Shared::open(paths)?;
    shared.beat_automation_run(id, at)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::automation::{Account, Read, Step};

    fn reading(what: Read, name: Option<&str>, viewer: u64) -> Planned {
        Planned {
            node: 1,
            account: Account {
                username: name.map(str::to_string),
                viewer: Some(Pk::new(viewer)),
                consent: name.map(|_| Epoch::new(1)),
            },
            what,
            only: automation::Filters::default(),
            changes: false,
            delivered: false,
            routes: Vec::new(),
        }
    }

    /// A test app's sandbox comes first on every line the engine starts a
    /// process with, the owner's and a run's, and the command line's own
    /// globals after it (empty in the command line, which sets none).
    #[test]
    fn the_owner_and_a_run_now_are_started_with_them() {
        let sandbox: Vec<OsString> = ["--sandbox-root", "/srv/test root"]
            .map(OsString::from)
            .to_vec();
        crate::platform::system::exe::start_with(sandbox.clone());
        let owner = crate::browser::owner::start_line();
        assert_eq!(owner[..2], sandbox[..]);
        assert_eq!(owner.len(), 3);
        let run = run_now_line("a1", &["--no-keyring".into()]);
        assert_eq!(run[..2], sandbox[..]);
        assert_eq!(
            run[2..],
            ["--no-keyring", "watch", "once", "--automation", "a1"].map(OsString::from)
        );
    }

    #[test]
    fn the_lists_and_posts_of_one_account_are_one_entry_of_the_monitor() {
        let posts = Read::Posts {
            save_to: None,
            quality: None,
        };
        let entries = watched(
            &[
                reading(Read::Lists, Some("@Friend"), 1),
                reading(posts.clone(), Some("friend"), 1),
                reading(posts, Some("friend"), 2),
                reading(Read::Fans, None, 1),
                reading(Read::Lists, None, 1),
            ],
            None,
        );
        assert_eq!(entries.len(), 3, "the fans are not the monitor's");
        assert!(entries[0].lists() && entries[0].posts().is_some());
        assert_eq!(entries[0].name(), Some("Friend"));
        assert!(entries[0].may_run_unattended());
        assert!(!entries[1].lists() && entries[1].viewer() == Some(Pk::new(2)));
        assert_eq!(entries[2].name(), None);
    }

    #[test]
    fn an_automation_is_kept_and_found_again_and_watch_toml_is_never_removed() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        let secrets =
            SecretStore::new(paths.clone(), true).with_service("snob-ig-test-automations");
        let id = new_id(&paths);
        let mut automation = Automation::new(id.clone(), "Mine");
        automation.insert(
            Step::Read {
                account: None,
                what: Read::Fans,
                changes: None,
            },
            (0, 0),
        );
        save(&paths, &secrets, &automation).unwrap();
        assert_eq!(find(&paths, &id).unwrap(), Some(automation.clone()));
        assert_eq!(all(&paths).automations, [automation]);
        assert_eq!(
            next_run(&paths, &find(&paths, &id).unwrap().unwrap(), Epoch::new(0))
                .unwrap()
                .0,
            Next::Never,
            "unfinished"
        );
        assert!(remove(&paths, &id).unwrap());
        assert!(remove(&paths, WATCH_TOML).is_err());
    }

    #[test]
    fn a_finished_automation_with_a_manual_trigger_alone_runs_only_by_hand() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        let mut automation = Automation::new("ab12cd34", "By hand");
        let manual = automation.insert(Step::Manual {}, (0, 0));
        let lists = automation.insert(
            Step::Read {
                account: Some(Account::own(None)),
                what: Read::Lists,
                changes: None,
            },
            (200, 0),
        );
        automation.connect(manual, lists).unwrap();
        assert_eq!(
            next_run(&paths, &automation, Epoch::new(1_700_000_000)).unwrap(),
            (Next::ByHand, None)
        );
    }

    #[test]
    fn next_run_reads_without_creating_shared_db() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        let mut automation = Automation::new("cd34ef56", "Scheduled");
        let trigger = automation.insert(
            Step::Schedule {
                when: snob_core::watch::schedule::Spec {
                    every: Some(std::time::Duration::from_secs(3600)),
                    ..Default::default()
                },
            },
            (0, 0),
        );
        let lists = automation.insert(
            Step::Read {
                account: Some(Account::own(None)),
                what: Read::Lists,
                changes: None,
            },
            (200, 0),
        );
        automation.connect(trigger, lists).unwrap();

        let (next, _) = next_run(&paths, &automation, Epoch::new(1_700_000_000)).unwrap();
        assert_eq!(next, Next::Now);
        assert!(!paths.shared_db_file().exists());
    }

    #[test]
    fn a_scheduler_counts_as_running_for_thirty_minutes_after_it_asked() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        assert!(!scheduler_alive(&paths, Epoch::new(10_000)));
        assert!(!paths.shared_db_file().exists(), "asking writes nothing");
        scheduler_asked(&paths, Epoch::new(10_000));
        scheduler_asked(&paths, Epoch::new(9_000));
        assert!(scheduler_alive(
            &paths,
            Epoch::new(10_000 + SCHEDULER_ALIVE_FOR_SECS)
        ));
        assert!(!scheduler_alive(
            &paths,
            Epoch::new(10_001 + SCHEDULER_ALIVE_FOR_SECS)
        ));
    }
}
