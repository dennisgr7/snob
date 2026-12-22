use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::store::db::deliveries;
use crate::store::db::shared::{RUN_BEAT, Shared};
use crate::store::paths::AppPaths;
use crate::store::secrets::SecretStore;
use anyhow::Result;
use snob_core::automation::{self, Automation, NodeId, Planned, Read, Started, Step, WATCH_TOML};
use snob_core::model::printable;
use snob_core::{Epoch, Pk};

use super::found::{self, Said};
use super::going::{Live, SAID_EVERY};
use super::payload::{found_event, found_payload};
use super::read::{self, Found};
use super::{Next, all, find, next_run, problems, watched};
use crate::automation::monitor::RunTiming;
use crate::automation::monitor::delivery::{Delivery, Route, delivery_of_step, run_id, send_one};
use crate::automation::monitor::payload::outgoing;
use crate::automation::monitor::posts::refuse_what_cannot_be_saved;
use crate::automation::monitor::run::{RunItem, RunObserver, drain_all, run_viewers_routed};
use crate::foundations::exit::{ExitError, exit_code_for, for_want_of_a_network, from_chain};
use crate::foundations::host::Front;
use crate::session::app::{Acting, OpenConfig, Viewer};
use snob_core::outcome::Outcome;

pub trait AutomationObserver: RunObserver {
    fn describe_found(&self, _found: &Found) -> Vec<String> {
        Vec::new()
    }

    fn on_found(
        &mut self,
        _automation: &Automation,
        _found: &Found,
        _viewer: &Viewer,
        _lines: &[String],
    ) {
    }
}

pub struct QuietAutomationObserver;

impl RunObserver for QuietAutomationObserver {}

impl AutomationObserver for QuietAutomationObserver {}

pub struct RunSummary {
    pub spent: u32,
    pub code: Outcome,
    pub failed: Option<anyhow::Error>,
    pub failed_viewer: Option<Viewer>,
    pub said: Vec<String>,
    pub found: Vec<Said>,
}

impl RunSummary {
    pub fn into_result(self) -> Result<()> {
        match self.failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

pub fn summary_from_watch(watch: crate::automation::monitor::run::RunSummary) -> RunSummary {
    let found = watch
        .outcomes
        .into_iter()
        .map(|item| match item {
            RunItem::Tick(tick) => found::of_tick(&tick),
            RunItem::Failed { code, reason } => Said::Failed {
                code: code.as_str().to_string(),
                reason,
            },
        })
        .collect();
    RunSummary {
        spent: watch.spent,
        code: watch.code,
        failed: watch.failed,
        failed_viewer: watch.failed_viewer,
        said: watch.said,
        found,
    }
}

pub struct Recorded {
    shared: Shared,
    row: i64,
    beat: Option<(mpsc::Sender<()>, JoinHandle<()>)>,
    live: Arc<Live>,
}

impl Recorded {
    pub fn start(paths: &AppPaths, id: &str, at: Epoch) -> Option<Self> {
        Self::beating_every(paths, id, at, RUN_BEAT)
    }

    fn beating_every(paths: &AppPaths, id: &str, at: Epoch, every: Duration) -> Option<Self> {
        crate::automation::monitor::run::told(snob_core::telemetry::MonitorEvent::RunStarted, None);
        let started = Shared::open(paths).and_then(|shared| {
            let row = shared.record_automation_run(id, at)?;
            Ok(Self {
                shared,
                row,
                beat: None,
                live: Arc::default(),
            })
        });
        match started {
            Ok(mut recorded) => {
                recorded.beat = beat(paths, recorded.row, every, Arc::clone(&recorded.live));
                Some(recorded)
            }
            Err(e) => {
                tracing::debug!(error = %e, "could not write down that the run started");
                None
            }
        }
    }

    pub fn hears(&self, front: Front) -> Front {
        self.live.through(front)
    }

    pub fn finish_watch(self, summary: &crate::automation::monitor::run::RunSummary) {
        let found: Vec<Said> = summary
            .outcomes
            .iter()
            .map(|item| match item {
                RunItem::Tick(tick) => found::of_tick(tick),
                RunItem::Failed { code, reason } => Said::Failed {
                    code: code.as_str().to_string(),
                    reason: reason.clone(),
                },
            })
            .collect();
        let outcome = match &summary.failed {
            Some(e) if summary.code == Outcome::Ok => from_chain(e).unwrap_or(Outcome::Error),
            _ => summary.code,
        };
        let said = summary.said.join("\n");
        let offline = offline(summary.failed.as_ref(), &found);
        self.write_finish(outcome, summary.spent, &said, &found, offline);
    }

    pub fn finish(self, summary: &RunSummary) {
        let outcome = match &summary.failed {
            Some(e) if summary.code == Outcome::Ok => from_chain(e).unwrap_or(Outcome::Error),
            _ => summary.code,
        };
        let said = summary.said.join("\n");
        let offline = offline(summary.failed.as_ref(), &summary.found);
        self.write_finish(outcome, summary.spent, &said, &summary.found, offline);
    }

    fn write_finish(
        mut self,
        outcome: Outcome,
        spent: u32,
        said: &str,
        found_items: &[Said],
        offline: bool,
    ) {
        crate::automation::monitor::run::told(
            snob_core::telemetry::MonitorEvent::RunEnded,
            Some(outcome),
        );
        if let Some((stop, beating)) = self.beat.take() {
            drop(stop);
            if beating.join().is_err() {
                tracing::debug!("the run's beat stopped on a panic");
            }
        }
        let found = match serde_json::to_string(found_items) {
            Ok(found) => Some(found),
            Err(e) => {
                tracing::debug!(error = %e, "could not write down what the run found");
                None
            }
        };
        if let Err(e) = self.shared.finish_automation_run(
            self.row,
            snob_core::clock::now(),
            outcome.as_str(),
            spent,
            said,
            found.as_deref(),
        ) {
            tracing::debug!(error = %e, "could not write down what the run came to");
        }
        if offline && let Err(e) = self.shared.automation_run_offline(self.row) {
            tracing::debug!(error = %e, "could not write down that the run found no network");
        }
    }
}

pub(crate) fn offline(failed: Option<&anyhow::Error>, found: &[Said]) -> bool {
    failed.is_some_and(for_want_of_a_network)
        && found.iter().all(|said| matches!(said, Said::Failed { .. }))
}

fn beat(
    paths: &AppPaths,
    row: i64,
    every: Duration,
    live: Arc<Live>,
) -> Option<(mpsc::Sender<()>, JoinHandle<()>)> {
    let paths = paths.clone();
    let (stop, stopped) = mpsc::channel::<()>();
    let beating = std::thread::Builder::new()
        .name("run-beat".into())
        .spawn(move || {
            let shared = match Shared::open(&paths) {
                Ok(shared) => shared,
                Err(e) => {
                    tracing::debug!(error = %e, "the run's beat could not open shared.db");
                    return;
                }
            };
            let mut beaten = Instant::now();
            while let Err(mpsc::RecvTimeoutError::Timeout) =
                stopped.recv_timeout(every.min(SAID_EVERY))
            {
                let now = snob_core::clock::now();
                let written = match live.news() {
                    Some(going) => shared.automation_run_goes(row, &going, now),
                    None if beaten.elapsed() >= every => shared.beat_automation_run(row, now),
                    None => continue,
                };
                beaten = Instant::now();
                if let Err(e) = written {
                    tracing::debug!(error = %e, "could not write down that the run still goes");
                }
            }
        });
    match beating {
        Ok(beating) => Some((stop, beating)),
        Err(e) => {
            tracing::debug!(error = %e, "the run's beat could not start");
            None
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "what a run is handed, each from its own place"
)]
pub async fn run_automation(
    paths: &AppPaths,
    secrets: &SecretStore,
    automation: &Automation,
    started: Started,
    timing: RunTiming,
    in_use: Option<Pk>,
    open_config: OpenConfig,
    make_front: &mut dyn FnMut() -> Front,
    observer: &mut dyn AutomationObserver,
) -> RunSummary {
    let recorded = Recorded::start(paths, &automation.id, timing.began_at);
    let mut heard = || {
        let front = make_front();
        match &recorded {
            Some(recorded) => recorded.hears(front),
            None => front,
        }
    };
    let summary = run_program(
        paths,
        secrets,
        automation,
        started,
        timing,
        in_use,
        open_config,
        &mut heard,
        observer,
    )
    .await;
    if let Some(recorded) = recorded {
        recorded.finish(&summary);
    }
    summary
}

#[expect(
    clippy::too_many_arguments,
    reason = "what a run is handed, each from its own place"
)]
async fn run_program(
    paths: &AppPaths,
    secrets: &SecretStore,
    automation: &Automation,
    started: Started,
    timing: RunTiming,
    in_use: Option<Pk>,
    open_config: OpenConfig,
    make_front: &mut dyn FnMut() -> Front,
    observer: &mut dyn AutomationObserver,
) -> RunSummary {
    let problems = problems(paths, automation);
    if !problems.is_empty() {
        let said: Vec<String> = problems.iter().map(ToString::to_string).collect();
        return cannot_run(
            ExitError::new(
                Outcome::Error,
                format!(
                    "\"{}\" cannot run: {}",
                    printable(&automation.name),
                    said.join("; ")
                ),
            )
            .into(),
        );
    }
    let mut outputs: Vec<(NodeId, Delivery)> = Vec::new();
    for (node, webhook) in automation.webhooks() {
        match delivery_of_step(secrets, &automation.id, node, webhook) {
            Ok(Some(delivery)) => outputs.push((node, delivery)),
            Ok(None) => {}
            Err(e) => return failed(e),
        }
    }
    let notifies: Vec<NodeId> = automation
        .nodes
        .iter()
        .filter(|node| node.enabled && matches!(node.step, Step::Notify {}))
        .map(|node| node.id)
        .collect();
    let mut notes: Vec<String> = Vec::new();
    let routes_of = |read: &Planned| -> Vec<Route<'_>> {
        read.routes
            .iter()
            .filter_map(|route| {
                outputs
                    .iter()
                    .find(|(node, _)| *node == route.output)
                    .map(|(_, delivery)| Route {
                        delivery,
                        only: route.only.clone(),
                    })
            })
            .collect()
    };
    let mut reads = automation.reads_when(started);
    for read in &mut reads {
        if let Read::Posts { save_to, .. } = &mut read.what
            && save_to.is_none()
        {
            match super::results::media_dir(paths, &automation.id, read.node) {
                Ok(dir) => *save_to = Some(dir),
                Err(e) => tracing::warn!(error = %e, "the library has no folder for the media"),
            }
        }
    }
    let mut summary = RunSummary {
        spent: 0,
        code: Outcome::Ok,
        failed: None,
        failed_viewer: None,
        said: Vec::new(),
        found: Vec::new(),
    };
    let mut groups: Vec<(&[automation::Route], Vec<Planned>)> = Vec::new();
    for read in reads
        .iter()
        .filter(|read| matches!(read.what, Read::Lists | Read::Posts { .. }))
    {
        match groups
            .iter_mut()
            .find(|(routes, _)| *routes == read.routes.as_slice())
        {
            Some((_, group)) => group.push(read.clone()),
            None => groups.push((read.routes.as_slice(), vec![read.clone()])),
        }
    }
    for (_, group) in &groups {
        let entries = watched(group, in_use);
        if entries.is_empty() {
            continue;
        }
        if let Err(e) = refuse_what_cannot_be_saved(&entries) {
            fold(&mut summary, failed(e), observer);
            continue;
        }
        let to = routes_of(&group[0]);
        let ran = run_viewers_routed(
            paths,
            secrets,
            &entries,
            &to,
            timing,
            open_config.clone(),
            &mut *make_front,
            observer,
        )
        .await;
        keep_saved_media(paths, automation, group, &ran.outcomes);
        for route in group[0]
            .routes
            .iter()
            .filter(|route| notifies.contains(&route.output))
        {
            for item in &ran.outcomes {
                let RunItem::Tick(tick) = item else {
                    continue;
                };
                let narrowed = tick.narrowed(&route.only);
                if narrowed.report.has_changes() {
                    notes.extend(observer.describe_tick(&narrowed));
                }
            }
        }
        fold(&mut summary, summary_from_watch(ran), observer);
    }

    let others: Vec<&Planned> = reads
        .iter()
        .filter(|read| !matches!(read.what, Read::Lists | Read::Posts { .. }))
        .collect();
    if !others.is_empty() {
        let found = read_others(
            paths,
            secrets,
            automation,
            &others,
            &outputs,
            &notifies,
            &mut notes,
            in_use,
            open_config,
            make_front,
            observer,
        )
        .await;
        fold(&mut summary, found, observer);
        let cancel = crate::platform::system::interrupt::root();
        for (_, delivery) in &outputs {
            drain_all(paths, &cancel, delivery, false).await;
        }
    }
    if !notes.is_empty() {
        notify_of(paths, automation, &notes);
    }
    summary
}

fn keep_saved_media(
    paths: &AppPaths,
    automation: &Automation,
    group: &[Planned],
    outcomes: &[RunItem],
) {
    let at = snob_core::clock::now();
    for item in outcomes {
        let RunItem::Tick(tick) = item else {
            continue;
        };
        let Some(posts) = &tick.report.posts else {
            continue;
        };
        let name = tick.report.username.as_deref();
        let Some(read) = group.iter().find(|read| {
            matches!(read.what, Read::Posts { .. })
                && match (read.account.name(), name) {
                    (None, _) => tick.report.is_self,
                    (Some(one), Some(two)) => one.eq_ignore_ascii_case(two),
                    (Some(_), None) => false,
                }
        }) else {
            continue;
        };
        let files: Vec<std::path::PathBuf> = posts
            .saved
            .iter()
            .flat_map(|saved| {
                saved
                    .files
                    .iter()
                    .map(|file| std::path::Path::new(&saved.directory).join(file))
            })
            .collect();
        if let Err(e) = super::results::keep_media(
            paths,
            &automation.id,
            read.node,
            read.account.name(),
            &files,
            at,
        ) {
            tracing::warn!(error = %e, "the library did not keep the media");
        }
    }
}

fn notify_of(paths: &AppPaths, automation: &Automation, notes: &[String]) {
    if super::notify::left_to_the_app(paths, snob_core::clock::now()) {
        tracing::info!("the desktop app is open: it tells of what the run found");
        return;
    }
    if !super::notify::available() {
        tracing::warn!("this system shows no notification snob can send");
        return;
    }
    let (title, body) = super::notify::words(&automation.name, notes);
    if let Err(e) = super::notify::show(&title, &body) {
        tracing::warn!(error = %e, "the notification was not shown");
    }
}

fn fold(into: &mut RunSummary, part: RunSummary, observer: &mut dyn AutomationObserver) {
    into.spent += part.spent;
    if into.code == Outcome::Ok {
        into.code = part.code;
    }
    if let Some(earlier) = into.failed.take() {
        let earlier_viewer = into.failed_viewer.take();
        observer.on_earlier_error(earlier_viewer.as_ref(), &earlier);
    }
    into.failed = part.failed;
    into.failed_viewer = part.failed_viewer;
    into.said.extend(part.said);
    into.found.extend(part.found);
}

#[expect(
    clippy::too_many_arguments,
    reason = "what a batch of non-monitor actions needs"
)]
async fn read_others(
    paths: &AppPaths,
    secrets: &SecretStore,
    automation: &Automation,
    reads: &[&Planned],
    outputs: &[(NodeId, Delivery)],
    notifies: &[NodeId],
    notes: &mut Vec<String>,
    in_use: Option<Pk>,
    open_config: OpenConfig,
    make_front: &mut dyn FnMut() -> Front,
    observer: &mut dyn AutomationObserver,
) -> RunSummary {
    let mut summary = RunSummary {
        spent: 0,
        code: Outcome::Ok,
        failed: None,
        failed_viewer: None,
        said: Vec::new(),
        found: Vec::new(),
    };
    let mut viewers: Vec<Option<Pk>> = Vec::new();
    for read in reads {
        let viewer = read.account.viewer.or(in_use);
        if !viewers.contains(&viewer) {
            viewers.push(viewer);
        }
    }
    let cancel = crate::platform::system::interrupt::root();
    for viewer in viewers {
        if cancel.is_canceled() {
            break;
        }
        let Some(pk) = viewer else {
            let e = crate::foundations::sentences::no_session();
            fold(&mut summary, failed(e), observer);
            continue;
        };
        let account = paths.account(pk);
        let opened = Acting::open_with(
            &secrets.session_of(&account),
            &account,
            &mut *make_front,
            open_config.clone(),
        );
        let mut app = match opened {
            Ok(Some(app)) => {
                observer.viewer_opened(app.viewer());
                app
            }
            Ok(None) => {
                fold(
                    &mut summary,
                    failed(
                        ExitError::new(
                            Outcome::NoSession,
                            format!("no session is stored for account {pk}"),
                        )
                        .with_hint(format!("run \"snob login --account {pk}\""))
                        .into(),
                    ),
                    observer,
                );
                continue;
            }
            Err(e) => {
                fold(&mut summary, failed(e), observer);
                continue;
            }
        };
        app.consent_comes_from_the_config();
        app.stops_on_a_critical_battery(crate::platform::system::power::battery::critical);
        for (index, read) in reads
            .iter()
            .filter(|read| read.account.viewer.or(in_use) == viewer)
            .enumerate()
        {
            if app.cancel().is_canceled() {
                break;
            }
            if index > 0
                && app
                    .client()
                    .dwell_before_a_list(&snob_ig::pace::Pace::default())
                    .await
            {
                break;
            }
            let before = app.client().pacer().spent();
            let part = read_one(
                &mut app,
                paths,
                automation,
                read,
                (outputs, notifies),
                notes,
                observer,
            )
            .await;
            let spent = app.client().pacer().spent().saturating_sub(before);
            fold(
                &mut summary,
                RunSummary {
                    spent,
                    failed_viewer: part.failed.as_ref().map(|_| app.viewer().clone()),
                    ..part
                },
                observer,
            );
        }
    }
    summary
}

fn failed(e: anyhow::Error) -> RunSummary {
    let found = found::failed(&e);
    refusal(e, found)
}

fn cannot_run(e: anyhow::Error) -> RunSummary {
    refusal(e, Said::CannotRun)
}

fn refusal(e: anyhow::Error, found: Said) -> RunSummary {
    RunSummary {
        spent: 0,
        code: exit_code_for(&e),
        said: vec![format!("{e:#}")],
        found: vec![found],
        failed: Some(e),
        failed_viewer: None,
    }
}

async fn read_one(
    app: &mut Acting,
    paths: &AppPaths,
    automation: &Automation,
    read: &Planned,
    (outputs, notifies): (&[(NodeId, Delivery)], &[NodeId]),
    notes: &mut Vec<String>,
    observer: &mut dyn AutomationObserver,
) -> RunSummary {
    let found = read::read(app, paths, &automation.id, read).await;
    app.progress().finish();
    let found = match found {
        Ok(found) => found,
        Err(e) => return failed(e),
    };
    if let Err(e) =
        super::results::keep_accounts(paths, &automation.id, &found, snob_core::clock::now())
    {
        tracing::warn!(error = %e, "the library did not keep what the step found");
    }
    let lines = observer.describe_found(&found);
    observer.on_found(automation, &found, app.viewer(), &lines);
    for route in read
        .routes
        .iter()
        .filter(|route| notifies.contains(&route.output))
    {
        let narrowed = found.narrowed(&route.only);
        if narrowed.has_news() {
            notes.extend(observer.describe_found(&narrowed));
        }
    }
    let routes: Vec<FoundRoute<'_>> = read
        .routes
        .iter()
        .filter_map(|route| {
            let (_, delivery) = outputs.iter().find(|(node, _)| *node == route.output)?;
            let narrowed = found.narrowed(&route.only);
            let summary = if route.only.is_empty() {
                lines.join("\n")
            } else {
                observer.describe_found(&narrowed).join("\n")
            };
            Some(FoundRoute {
                delivery,
                found: narrowed,
                summary,
            })
        })
        .collect();
    if let Err(e) = deliver_found(app, automation, &found, &routes).await {
        return failed(e);
    }
    RunSummary {
        spent: 0,
        code: Outcome::Ok,
        failed: None,
        failed_viewer: None,
        said: lines,
        found: vec![found::of_found(&found)],
    }
}

pub struct FoundRoute<'a> {
    pub delivery: &'a Delivery,
    pub found: Found,
    pub summary: String,
}

pub async fn deliver_found(
    app: &mut Acting,
    automation: &Automation,
    found: &Found,
    routes: &[FoundRoute<'_>],
) -> Result<()> {
    let at = snob_core::clock::now();
    let made: Vec<_> = routes
        .iter()
        .filter_map(|route| {
            let news = route.found.has_news();
            if !news && !route.delivery.heartbeat {
                return None;
            }
            let event = found_event(news);
            let run_id = run_id(at, app.viewer().pk);
            let body = found_payload(automation, &route.found, app.viewer(), &run_id, event, at);
            let made = outgoing(route.delivery.format, body, &route.summary);
            let form = deliveries::Form {
                event: event.to_string(),
                content_type: made.content_type.to_string(),
            };
            Some((route.delivery, run_id, made.body, form))
        })
        .collect();

    let queued = {
        let conn = app.db().conn();
        let transaction = conn.unchecked_transaction()?;
        let mut queued = Vec::new();
        if !made.is_empty() {
            let viewer = app.viewer().pk;
            crate::store::db::users::ensure(&transaction, viewer)?;
            crate::store::db::accounts::upsert(&transaction, viewer, true)?;
        }
        for (delivery, run_id, body, form) in &made {
            queued.push(deliveries::enqueue_as(
                &transaction,
                run_id,
                app.viewer().pk,
                body,
                at,
                &delivery.destination,
                Some(form),
            )?);
        }
        read::commit(app, &automation.id, found, at)?;
        transaction.commit()?;
        queued
    };

    for (id, (delivery, run_id, body, form)) in queued.into_iter().zip(&made) {
        send_one(app.db(), delivery, id, run_id, body, Some(form), 1).await;
    }
    Ok(())
}

pub async fn run_due(
    paths: &AppPaths,
    secrets: &SecretStore,
    in_use: Option<Pk>,
    open_config: OpenConfig,
    make_front: &mut dyn FnMut() -> Front,
    observer: &mut dyn AutomationObserver,
) -> Vec<RunSummary> {
    super::scheduler_asked(paths, snob_core::clock::now());
    let kept = all(paths);
    for unreadable in &kept.unreadable {
        crate::foundations::host::warn(unreadable);
    }
    let mut ran = Vec::new();
    for automation in kept
        .automations
        .iter()
        .filter(|automation| automation.id != WATCH_TOML)
    {
        let _claim = match super::claim::claim(paths, &automation.id) {
            Ok(Some(claim)) => claim,
            Ok(None) => {
                tracing::debug!(id = %automation.id, "already running elsewhere");
                continue;
            }
            Err(e) => {
                crate::foundations::host::warn(&format!(
                    "\"{}\" was left for the next time round: {e:#}",
                    printable(&automation.name)
                ));
                continue;
            }
        };
        let now = snob_core::clock::now();
        let due_at = match next_run(paths, automation, now) {
            Ok((Next::Now, due_at)) => due_at,
            Ok(_) => continue,
            Err(e) => {
                tracing::debug!(error = %e, id = %automation.id, "could not tell whether it is due");
                continue;
            }
        };
        crate::foundations::host::info(&format!(
            "Running \"{}\", which is due.",
            printable(&automation.name)
        ));
        let timing = RunTiming::due(due_at, now, Duration::ZERO);
        let summary = run_automation(
            paths,
            secrets,
            automation,
            Started::BySchedule,
            timing,
            in_use,
            open_config.clone(),
            make_front,
            observer,
        )
        .await;
        ran.push(summary);
    }
    ran
}

pub fn any_on_a_schedule(paths: &AppPaths) -> bool {
    all(paths)
        .automations
        .iter()
        .filter(|automation| automation.id != WATCH_TOML)
        .flat_map(|automation| &automation.nodes)
        .any(|node| node.enabled && matches!(node.step, Step::Schedule { .. }))
}

pub fn named(paths: &AppPaths, id: &str) -> Result<Automation> {
    find(paths, id)?.ok_or_else(|| ExitError::new(Outcome::Error, no_such(id)).into())
}

pub(super) fn no_such(id: &str) -> String {
    format!("there is no automation \"{}\"", printable(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alive_at(paths: &AppPaths, row: i64) -> i64 {
        Shared::open(paths)
            .unwrap()
            .conn()
            .query_row(
                "SELECT alive_at FROM automation_runs WHERE id = ?1",
                [row],
                |row| row.get(0),
            )
            .unwrap()
    }

    #[test]
    fn the_heartbeat_stops_when_the_run_is_written_down() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let recorded = Recorded::beating_every(
            &paths,
            "abcd1234",
            Epoch::new(1_000),
            Duration::from_millis(10),
        )
        .unwrap();
        let row = recorded.row;
        let started = std::time::Instant::now();
        while alive_at(&paths, row) == 1_000 {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "the run never beat"
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        recorded.finish(&RunSummary {
            spent: 2,
            code: Outcome::Ok,
            failed: None,
            failed_viewer: None,
            said: vec!["Your fans: 1 account.".into()],
            found: vec![Said::CannotRun],
        });
        let now = snob_core::clock::now();
        let runs = super::super::runs(&paths, "abcd1234", 1, now).unwrap();
        assert!(!runs[0].running && runs[0].ended_at.is_some());
        assert_eq!(
            runs[0].found.as_deref().and_then(found::read),
            Some(vec![Said::CannotRun])
        );
        let last = alive_at(&paths, row);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(
            alive_at(&paths, row),
            last,
            "no beat once it is written down"
        );
    }

    #[tokio::test]
    async fn a_due_automation_another_run_holds_is_left_to_it() {
        use snob_core::automation::{Account, Read};
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let mut automation = Automation::new("cd34ef56", "Scheduled");
        let trigger = automation.insert(
            Step::Schedule {
                when: snob_core::watch::schedule::Spec {
                    every: Some(Duration::from_secs(3600)),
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
        crate::fixtures::save_automation_file(&paths, &automation).unwrap();
        let now = snob_core::clock::now();
        assert_eq!(next_run(&paths, &automation, now).unwrap().0, Next::Now);

        let _held = super::super::claim::claim(&paths, "cd34ef56")
            .unwrap()
            .unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-claim-{}", std::process::id()));
        let ran = run_due(
            &paths,
            &secrets,
            None,
            OpenConfig::default(),
            &mut || unreachable!("nothing runs, so no front is made"),
            &mut QuietAutomationObserver,
        )
        .await;
        assert!(ran.is_empty());
        assert!(
            super::super::runs(&paths, "cd34ef56", 5, now)
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn a_paused_automation_is_never_due_until_it_resumes() {
        use snob_core::automation::{Account, Read};
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let mut automation = Automation::new("cd34ef57", "Paused");
        let trigger = automation.insert(
            Step::Schedule {
                when: snob_core::watch::schedule::Spec {
                    every: Some(Duration::from_secs(3600)),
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
        automation.paused = true;
        crate::fixtures::save_automation_file(&paths, &automation).unwrap();
        let now = snob_core::clock::now();
        assert_eq!(next_run(&paths, &automation, now).unwrap().0, Next::Never);
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-paused-{}", std::process::id()));
        let ran = run_due(
            &paths,
            &secrets,
            None,
            OpenConfig::default(),
            &mut || unreachable!("nothing runs, so no front is made"),
            &mut QuietAutomationObserver,
        )
        .await;
        assert!(ran.is_empty());
        let kept = super::super::find(&paths, "cd34ef57").unwrap().unwrap();
        assert!(kept.paused, "the pause is kept with the automation");
        automation.paused = false;
        assert_eq!(next_run(&paths, &automation, now).unwrap().0, Next::Now);
    }

    #[test]
    fn only_a_run_that_found_no_network_and_nothing_else_is_offline() {
        use snob_ig::error::IgError;
        let unreachable = anyhow::Error::new(IgError::Unreachable("dns".into()))
            .context("could not open the account");
        assert!(offline(Some(&unreachable), &[]));
        let failed = Said::Failed {
            code: "error".into(),
            reason: None,
        };
        assert!(offline(Some(&unreachable), &[failed]));
        assert!(!offline(Some(&unreachable), &[Said::CannotRun]));
        assert!(!offline(
            Some(&anyhow::Error::new(IgError::RateLimited)),
            &[]
        ));
        assert!(!offline(None, &[]));
    }

    #[test]
    fn an_automation_whose_last_run_found_no_network_is_due_again() {
        use snob_core::automation::{Account, Read};
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let mut automation = Automation::new("cd34ef56", "Scheduled");
        let trigger = automation.insert(
            Step::Schedule {
                when: snob_core::watch::schedule::Spec {
                    every: Some(Duration::from_secs(6 * 3600)),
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
        let now = Epoch::new(1_700_000_000);
        let shared = Shared::open(&paths).unwrap();
        let row = shared
            .record_automation_run("cd34ef56", Epoch::new(now.get() - 900))
            .unwrap();
        assert!(matches!(
            next_run(&paths, &automation, now).unwrap().0,
            Next::At(_)
        ));
        shared.automation_run_offline(row).unwrap();
        assert_eq!(
            next_run(&paths, &automation, now).unwrap(),
            (Next::Now, Some(Epoch::new(now.get() - 900)))
        );
        shared.record_automation_run("cd34ef56", now).unwrap();
        assert!(matches!(
            next_run(&paths, &automation, Epoch::new(now.get() + 60))
                .unwrap()
                .0,
            Next::At(_)
        ));
    }
}
