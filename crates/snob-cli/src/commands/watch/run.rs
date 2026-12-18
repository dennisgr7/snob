//! CLI presentation observer for monitor and automation runs.

use snob_core::automation::Automation;
use snob_core::model::ListKind;
use snob_core::{Epoch, Pk};
use snob_engine::automation::automations::payload::{found_event, found_payload};
use snob_engine::automation::automations::read::Found;
use snob_engine::automation::automations::run::{
    AutomationObserver, RunSummary as AutomationSummary,
};
use snob_engine::automation::monitor::delivery::Delivery;
use snob_engine::automation::monitor::posts::PostsSkipped;
use snob_engine::automation::monitor::run::{RunObserver, RunSummary};
use snob_engine::automation::monitor::{RunTiming, Skipped, TickReport, Watched};
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::app::Viewer;

use crate::report;
use crate::ui;

use super::say::{describe_tick, found_lines, posts_refusal_line, refusal_line};
use super::wire::{failed_tick_json, json_line, tick_json};

/// How much a run says out loud about a tick.
///
/// The two modes differ here and nowhere else, and **only in prose**: with
/// `--json` both write one compact line per account and run, news or not.
#[derive(Clone, Copy)]
pub(super) struct Printing {
    json: bool,
    watching: bool,
}

impl Printing {
    /// How a failure is told, decided by the same flag as the result.
    pub(super) fn wording(self) -> report::Wording {
        if self.json {
            report::Wording::Json
        } else {
            report::Wording::Prose
        }
    }

    pub(super) fn unattended(json: bool) -> Self {
        Self {
            json,
            watching: false,
        }
    }

    pub(super) fn watched(json: bool) -> Self {
        Self {
            json,
            watching: true,
        }
    }
}

/// Prints ticks, refusals, findings, and errors according to [`Printing`].
pub(super) struct CliObserver {
    printing: Printing,
}

impl CliObserver {
    pub(super) fn new(printing: Printing) -> Self {
        Self { printing }
    }
}

impl RunObserver for CliObserver {
    fn viewer_opened(&mut self, viewer: &Viewer) {
        crate::front::act_as(viewer.clone());
    }

    fn describe_tick(&self, tick: &TickReport) -> Vec<String> {
        describe_tick(tick)
    }

    fn on_tick(&mut self, tick: &TickReport, lines: &[String]) {
        if self.printing.json {
            ui::say!("{}", json_line(&tick_json(tick)));
        } else if self.printing.watching || tick.report.has_changes() {
            for line in lines {
                ui::say!("{line}");
            }
        }
    }

    fn on_list_refusal(&mut self, kind: ListKind, skipped: Skipped) {
        ui::warn(&refusal_line(kind, skipped));
    }

    fn on_posts_refusal(&mut self, username: Option<&str>, skipped: PostsSkipped) {
        if let Some(line) = posts_refusal_line(username, skipped) {
            ui::warn(&line);
        }
    }

    fn on_failed_tick(
        &mut self,
        viewer: Option<&Viewer>,
        watched: &Watched,
        error: &anyhow::Error,
        at: Epoch,
        requests: u32,
    ) {
        if self.printing.json {
            let line = failed_tick_json(viewer, watched, error, at, requests);
            ui::say!("{}", json_line(&line));
        }
    }

    fn on_earlier_error(&mut self, viewer: Option<&Viewer>, error: &anyhow::Error) {
        report::print_error_as(error, self.printing.wording(), viewer);
    }
}

impl AutomationObserver for CliObserver {
    fn describe_found(&self, found: &Found) -> Vec<String> {
        found_lines(found)
    }

    fn on_found(
        &mut self,
        automation: &Automation,
        found: &Found,
        viewer: &Viewer,
        lines: &[String],
    ) {
        if self.printing.json {
            let at = snob_core::clock::now();
            let line = found_payload(
                automation,
                found,
                viewer,
                "",
                found_event(found.has_news()),
                at,
            );
            ui::say!("{}", json_line(&line));
        } else {
            for line in lines {
                ui::say!("{line}");
            }
        }
    }
}

/// Runs `run_viewers` with the CLI front and [`CliObserver`].
pub(super) async fn run_viewers(
    paths: &AppPaths,
    secrets: &SecretStore,
    watched: &[Watched],
    delivery: Option<&Delivery>,
    printing: Printing,
    with_progress: bool,
    timing: RunTiming,
) -> RunSummary {
    let mut observer = CliObserver::new(printing);
    let summary = snob_engine::automation::monitor::run::run_viewers(
        paths,
        secrets,
        watched,
        delivery,
        timing,
        crate::front::open_config(),
        || crate::front::front(with_progress),
        &mut observer,
    )
    .await;
    if summary.failed.is_some() {
        crate::front::set_acting_as(summary.failed_viewer.clone());
    }
    summary
}

/// Runs `run_automation` with the CLI front and [`CliObserver`].
#[expect(
    clippy::too_many_arguments,
    reason = "matches the CLI parameters passed down from watch once"
)]
pub(super) async fn run_automation(
    paths: &AppPaths,
    secrets: &SecretStore,
    automation: &Automation,
    started: snob_core::automation::Started,
    printing: Printing,
    with_progress: bool,
    timing: RunTiming,
    in_use: Option<Pk>,
) -> AutomationSummary {
    let mut observer = CliObserver::new(printing);
    let mut make_front = || crate::front::front(with_progress);
    let summary = snob_engine::automation::automations::run::run_automation(
        paths,
        secrets,
        automation,
        started,
        timing,
        in_use,
        crate::front::open_config(),
        &mut make_front,
        &mut observer,
    )
    .await;
    if summary.failed.is_some() {
        crate::front::set_acting_as(summary.failed_viewer.clone());
    }
    summary
}

/// Runs `run_due` with the CLI front and [`CliObserver`].
pub(super) async fn run_due(
    paths: &AppPaths,
    secrets: &SecretStore,
    printing: Printing,
    with_progress: bool,
    in_use: Option<Pk>,
) -> Vec<AutomationSummary> {
    let mut observer = CliObserver::new(printing);
    let mut make_front = || crate::front::front(with_progress);
    snob_engine::automation::automations::run::run_due(
        paths,
        secrets,
        in_use,
        crate::front::open_config(),
        &mut make_front,
        &mut observer,
    )
    .await
}
