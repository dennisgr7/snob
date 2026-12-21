use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, Entity, FocusHandle, ScrollHandle, Task, WeakEntity, Window};
use snob_core::{Epoch, Pk};

use super::{PeopleList, Shell};
use crate::backend::{Backend, Going, NotStarted, Profile, Scan, ScanProgress, ScanSet, Unread};
use crate::state::flow::{Event, Named, Screen};
use crate::state::profile::Side;
use crate::state::scan::{self, Button, Facts, Question, Told};
use crate::state::status::{Band, Status};
use crate::ui::input::act;
use crate::ui::look::Look;
use crate::ui::screens::words;
use snob_core::telemetry::AppAction;

const WALKS_END_WITHIN: Duration = Duration::from_secs(5);

const WALKS_LOOKED_AT_EVERY: Duration = Duration::from_millis(50);

pub(crate) struct ScanAsk {
    pub question: Question,
    pub focus: FocusHandle,
    pub cancel: FocusHandle,
    pub from: Option<FocusHandle>,
    pub scroll: ScrollHandle,
    pub lines: FocusHandle,
    pub stop_asking: bool,
}

pub(crate) struct ScanFocus {
    pub button: FocusHandle,
    pub stop: FocusHandle,
}

pub(crate) struct ScanTracker {
    backend: Arc<dyn Backend>,
    shell: WeakEntity<Shell>,
    pub focus: ScanFocus,
    pub work: Option<scan::Work>,
    pub going: Option<Going>,
    pub told: Option<(Pk, Told)>,
    pub counting: Option<Pk>,
    pub starting: Option<Pk>,
    pub stop_takes_focus: bool,
    pub refused: Option<(Pk, NotStarted)>,
    pub asking: Option<ScanAsk>,
    pub home: Option<Vec<crate::backend::ScanRow>>,
    of: Option<Pk>,
    reading: Option<Task<()>>,
}

pub(crate) struct ScanRow {
    pub button: Button,
    pub progress: Option<ScanProgress>,
    pub stoppable: bool,
    pub ends_with_the_app: bool,
    pub told: Option<Told>,
    pub refused: Option<NotStarted>,
    pub claimed: Vec<Side>,
}

impl ScanTracker {
    pub(crate) fn new(
        backend: Arc<dyn Backend>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            backend,
            shell,
            focus: ScanFocus {
                button: cx.focus_handle(),
                stop: cx.focus_handle(),
            },
            work: None,
            going: None,
            told: None,
            counting: None,
            starting: None,
            stop_takes_focus: false,
            refused: None,
            asking: None,
            home: None,
            of: None,
            reading: None,
        }
    }

    pub(crate) fn scan_row(
        &self,
        viewer: Option<Pk>,
        owner: &Named,
        profile: Option<&Profile>,
        kept: Option<&Scan>,
        paused: Option<Epoch>,
        offline: bool,
    ) -> ScanRow {
        let row_viewer = viewer.unwrap_or(owner.pk);
        let work = self
            .work
            .as_ref()
            .filter(|work| work.of(row_viewer) && work.scanning.owner.pk == owner.pk);
        let going = work
            .map(|work| Going::Scan(work.scanning.clone()))
            .or_else(|| self.going.clone());
        let progress = work.and_then(|work| work.progress.clone());
        let starting = self.starting == Some(owner.pk);
        let button = if starting {
            Button::Going(scan::Phase::Starting)
        } else {
            scan::button(&Facts {
                viewer: row_viewer,
                owner,
                profile,
                kept,
                going: going.as_ref(),
                progress: progress.as_ref(),
                asking: self.counting == Some(owner.pk),
                paused,
                offline,
                has_snob: self.backend.has_snob(),
            })
        };
        ScanRow {
            button,
            progress,
            stoppable: work.is_some_and(|work| !work.ended()),
            ends_with_the_app: work.is_some_and(|work| work.scanning.ends_with_the_app),
            told: self
                .told
                .as_ref()
                .filter(|(pk, _)| *pk == owner.pk)
                .map(|(_, told)| told.clone()),
            refused: self
                .refused
                .as_ref()
                .filter(|(pk, _)| *pk == owner.pk)
                .map(|(_, why)| why.clone()),
            claimed: [Side::Followers, Side::Following]
                .into_iter()
                .filter(|side| self.claims(viewer, owner.pk, *side))
                .collect(),
        }
    }

    pub(crate) fn claims(&self, viewer: Option<Pk>, pk: Pk, side: Side) -> bool {
        if self.starting == Some(pk) {
            return true;
        }
        if let Some(work) = &self.work
            && Some(work.scanning.viewer) == viewer
            && work.scanning.owner.pk == pk
            && !work.ended()
        {
            return true;
        }
        match &self.going {
            Some(Going::Scan(scanning)) => {
                Some(scanning.viewer) == viewer && scanning.owner.pk == pk
            }
            Some(Going::Walk { owner_pk, sides }) => *owner_pk == Some(pk) && sides.contains(&side),
            Some(Going::Nothing) | None => false,
        }
    }

    pub(crate) fn clear_question(&mut self, cx: &mut Context<Self>) {
        if self.asking.take().is_some() | self.counting.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn ask_the_cost(
        &mut self,
        owner: Named,
        viewer: Pk,
        row: ScanRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !row.button.starts() {
            return;
        }
        act!(cx, self.backend, AppAction::Scan);
        self.counting = Some(owner.pk);
        self.refused = None;
        let costing = self.backend.scan_cost(owner.clone(), viewer);
        let asks = (owner.pk == viewer).then(|| self.backend.asks_before_own_scan());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let cost = costing
                .await
                .unwrap_or_else(|_| Err(Unread::Failed(String::new())));
            let asks = match asks {
                Some(asks) => asks.await.unwrap_or(true),
                None => true,
            };
            this.update_in(cx, |this, window, cx| {
                if this.counting != Some(owner.pk) {
                    return;
                }
                this.counting = None;
                if matches!(cost, Err(Unread::NoSession)) {
                    this.shell
                        .update(cx, |shell, cx| shell.look_again(window, cx))
                        .ok();
                }
                let info = this
                    .shell
                    .read_with(cx, |shell, cx| {
                        let now = shell.active().map(|account| account.named.pk)?;
                        let shown = match &shell.shown {
                            Screen::Profile(who) => who.pk == owner.pk,
                            Screen::Home => owner.pk == now,
                            _ => false,
                        };
                        let reading_here = shown.then(|| shell.reading_here(owner.pk, cx));
                        Some((now, reading_here))
                    })
                    .ok()
                    .flatten();
                let Some((now, reading_here)) = info.filter(|(now, _)| *now == viewer) else {
                    cx.notify();
                    return;
                };
                let Some(reading_here) = reading_here else {
                    cx.notify();
                    return;
                };
                let question = scan::question(owner, now, &cost, &reading_here);
                let from = window.focused(cx);
                let (focus, cancel) = (cx.focus_handle(), cx.focus_handle());
                window.focus(&cancel, cx);
                let unasked = question.goes_unasked(asks);
                this.asking = Some(ScanAsk {
                    question,
                    focus,
                    cancel,
                    from,
                    scroll: ScrollHandle::new(),
                    lines: cx.focus_handle().tab_stop(true),
                    stop_asking: false,
                });
                if unasked {
                    this.start_the_scan(window, cx);
                    return;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn stop_asking_for_the_own(&mut self, cx: &mut Context<Self>) {
        if let Some(asked) = self.asking.as_mut() {
            asked.stop_asking = !asked.stop_asking;
            cx.notify();
        }
    }

    pub(crate) fn keep_from_scanning(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(asked) = self.asking.take() {
            act!(cx, self.backend, AppAction::DeclineScan);
            if let Some(from) = asked.from {
                window.focus(&from, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn start_the_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.asking.take() else {
            return;
        };
        if let Some(from) = &asked.from {
            window.focus(from, cx);
        }
        if !asked.question.can_go {
            cx.notify();
            return;
        }
        if asked.question.own && asked.stop_asking {
            self.backend.remember_asks_before_own_scan(false);
        }
        let (owner, viewer) = (asked.question.owner, asked.question.viewer);
        act!(
            cx,
            self.backend,
            AppAction::StartScan,
            own = asked.question.own
        );
        self.stop_takes_focus = asked.from.as_ref() == Some(&self.focus.button);
        self.starting = Some(owner.pk);
        self.refused = None;
        self.told = None;
        let walks = self
            .shell
            .read_with(cx, |shell, cx| shell.walks_of(owner.pk, cx))
            .unwrap_or_default();
        for list in &walks {
            list.update(cx, |list, cx| list.stop_the_read(cx));
        }
        let walks: Vec<WeakEntity<PeopleList>> = walks.iter().map(Entity::downgrade).collect();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut waited = Duration::ZERO;
            let ended = loop {
                let ended = walks.iter().all(|list| {
                    list.read_with(cx, |list, _| list.reading.is_none())
                        .unwrap_or(true)
                });
                if ended || waited >= WALKS_END_WITHIN {
                    break ended;
                }
                cx.background_executor().timer(WALKS_LOOKED_AT_EVERY).await;
                waited += WALKS_LOOKED_AT_EVERY;
            };
            if !ended {
                tracing::info!("the app's own walk did not end: the scan was not started");
                this.update_in(cx, |this, window, cx| {
                    this.scan_started(owner, Err(NotStarted::ReadingHere), window, cx);
                })
                .ok();
                return;
            }
            let Ok(starting) =
                this.update(cx, |this, _| this.backend.start_scan(owner.clone(), viewer))
            else {
                return;
            };
            let started = starting.await.unwrap_or(Err(NotStarted::Failed(1)));
            this.update_in(cx, |this, window, cx| {
                this.scan_started(owner, started, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn scan_started(
        &mut self,
        owner: Named,
        started: Result<crate::backend::Scanning, NotStarted>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.starting = None;
        let look = Look::now(cx).clone();
        let covered = self
            .shell
            .read_with(cx, |shell, _| shell.settings_open())
            .unwrap_or(false);
        let takes_focus = std::mem::take(&mut self.stop_takes_focus) && !covered;
        if started.is_err() && takes_focus {
            window.focus(&self.focus.button, cx);
        }
        match started {
            Ok(scanning) => {
                tracing::info!("the scan's job started");
                if takes_focus {
                    window.focus(&self.focus.stop, cx);
                }
                let mut said = look.tr("scan-starting");
                if scanning.ends_with_the_app {
                    said = format!("{said} {}", look.tr("scan-ends-with-the-app"));
                }
                self.going = Some(Going::Scan(scanning.clone()));
                self.work = Some(scan::Work::new(scanning));
                self.shell
                    .update(cx, |shell, cx| {
                        shell.say(scanning_band(None), cx);
                        shell.announce(said, cx);
                    })
                    .ok();
                self.read_the_scan(window, cx);
            }
            Err(why) => {
                if why == NotStarted::NoSession {
                    self.shell
                        .update(cx, |shell, cx| shell.look_again(window, cx))
                        .ok();
                }
                let now = crate::ui::now::of(cx);
                let said = not_started_words(&why, now, &look);
                let (viewer, is_home) = self
                    .shell
                    .update(cx, |shell, cx| {
                        shell.announce(said, cx);
                        shell.release_the_claims(owner.pk, cx);
                        if matches!(&shell.shown, Screen::Profile(who) if who.pk == owner.pk) {
                            shell.open_the_scan_details(window, cx);
                        }
                        (
                            shell.active().map(|account| account.named.pk),
                            shell.shown == Screen::Home,
                        )
                    })
                    .unwrap_or((None, false));
                self.refused = Some((owner.pk, why));
                if self.find_the_scan(viewer, is_home, window, cx) {
                    self.shell
                        .update(cx, |shell, cx| shell.quiet(Band::clear_scan, cx))
                        .ok();
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn stop_the_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(work) = self.work.as_ref().filter(|work| !work.ended()) else {
            return;
        };
        act!(cx, self.backend, AppAction::StopScan);
        let stopping = self.backend.stop_scan(work.scanning.clone());
        cx.spawn_in(window, async move |this, cx| {
            let _ = stopping.await;
            this.update_in(cx, |this, window, cx| this.read_the_scan_anew(window, cx))
                .ok();
        })
        .detach();
    }

    pub(crate) fn find_the_scan(
        &mut self,
        viewer: Option<Pk>,
        is_home: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(viewer) = viewer else {
            return false;
        };
        let cleared_band = self.let_go_of_other_scans(viewer, cx);
        if is_home {
            self.read_the_scans(Some(viewer), cx);
        }
        let finding = self.backend.scan_going(viewer);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(going) = finding.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let active = this
                    .shell
                    .read_with(cx, |shell, _| {
                        shell.active().map(|account| account.named.pk)
                    })
                    .ok()
                    .flatten();
                if active != Some(viewer) {
                    return;
                }
                if let Going::Scan(scanning) = &going
                    && scanning.viewer == viewer
                    && this
                        .work
                        .as_ref()
                        .is_none_or(|work| work.scanning.id != scanning.id)
                {
                    tracing::info!("a scan going was found");
                    this.work = Some(scan::Work::new(scanning.clone()));
                    this.shell
                        .update(cx, |shell, cx| shell.say(scanning_band(None), cx))
                        .ok();
                    if let Some(reading) = this.reading.take() {
                        reading.detach();
                    }
                    this.read_the_scan(window, cx);
                }
                let going = match going {
                    Going::Scan(scanning) if scanning.viewer != viewer => Going::Nothing,
                    going => going,
                };
                if this.going.as_ref() != Some(&going) {
                    this.going = Some(going);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cleared_band
    }

    fn let_go_of_other_scans(&mut self, viewer: Pk, cx: &mut Context<Self>) -> bool {
        let mut cleared_band = false;
        if self.work.as_ref().is_some_and(|work| !work.of(viewer)) {
            self.work = None;
            self.reading = None;
            cleared_band = true;
            cx.notify();
        }
        if let Some(Going::Scan(scanning)) = &self.going
            && scanning.viewer != viewer
        {
            self.going = None;
            cx.notify();
        }
        if self.of != Some(viewer) {
            self.of = Some(viewer);
            self.told = None;
            self.refused = None;
            self.counting = None;
            self.starting = None;
            self.home = None;
            cx.notify();
        }
        cleared_band
    }

    pub(crate) fn read_the_scans(&mut self, viewer: Option<Pk>, cx: &mut Context<Self>) {
        let Some(viewer) = viewer else {
            return;
        };
        let reading = self.backend.scans(viewer);
        cx.spawn(async move |this, cx| {
            let Ok(rows) = reading.await else {
                return;
            };
            this.update(cx, |this, cx| {
                let active = this
                    .shell
                    .read_with(cx, |shell, _| {
                        shell.active().map(|account| account.named.pk)
                    })
                    .ok()
                    .flatten();
                if active != Some(viewer) {
                    return;
                }
                if this.home.as_ref() != Some(&rows) {
                    this.home = Some(rows);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn drop_the_scans(&mut self, cx: &mut Context<Self>) {
        self.work = None;
        self.going = None;
        self.told = None;
        self.counting = None;
        self.starting = None;
        self.stop_takes_focus = false;
        self.refused = None;
        self.asking = None;
        self.home = None;
        self.of = None;
        self.reading = None;
        cx.notify();
    }

    pub(crate) fn read_the_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading.is_some() {
            return;
        }
        let Some(work) = self.work.as_ref().filter(|work| !work.ended()) else {
            return;
        };
        let scanning = work.scanning.clone();
        let reading = self.backend.scan_progress(scanning.clone());
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let heard = reading.await;
            this.update_in(cx, |this, window, cx| {
                if let Some(reading) = this.reading.take() {
                    reading.detach();
                }
                match heard {
                    Ok(Ok(progress)) => this.scan_heard(&scanning.id, progress, window, cx),
                    Ok(Err(_)) | Err(_) => this.wait_to_read_the_scan(window, cx),
                }
            })
            .ok();
        }));
    }

    fn scan_heard(
        &mut self,
        id: &str,
        progress: Option<ScanProgress>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(work) = self.work.as_mut().filter(|work| work.scanning.id == id) else {
            return;
        };
        let before = work.progress.clone();
        if let Some(told) = work.took(progress) {
            self.scan_ended(told, window, cx);
            return;
        }
        if work.progress != before
            && let Some(progress) = &work.progress
        {
            let band = scan::band(progress);
            self.shell.update(cx, |shell, cx| shell.say(band, cx)).ok();
            cx.notify();
        }
        self.wait_to_read_the_scan(window, cx);
    }

    fn wait_to_read_the_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let resting = self
            .shell
            .read_with(cx, |shell, _| shell.is_resting())
            .unwrap_or(false);
        if resting || self.reading.is_some() {
            return;
        }
        if self.work.as_ref().is_none_or(scan::Work::ended) {
            return;
        }
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(scan::READ_EVERY).await;
            this.update_in(cx, |this, window, cx| {
                if let Some(waiting) = this.reading.take() {
                    waiting.detach();
                }
                this.read_the_scan(window, cx);
            })
            .ok();
        }));
    }

    pub(crate) fn read_the_scan_anew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(reading) = self.reading.take() {
            reading.detach();
        }
        self.read_the_scan(window, cx);
    }

    pub(crate) fn stop_reading_the_scan(&mut self) {
        self.reading = None;
    }

    fn scan_ended(&mut self, told: Told, window: &mut Window, cx: &mut Context<Self>) {
        let Some(work) = self.work.take() else {
            return;
        };
        self.reading = None;
        let owner = work.scanning.owner.clone();
        tracing::info!(told = ?told, "a scan ended");
        if self.focus.stop.is_focused(window) {
            window.focus(&self.focus.button, cx);
        }
        self.going = Some(Going::Nothing);
        self.told = Some((owner.pk, told.clone()));
        let look = Look::now(cx).clone();
        let now = crate::ui::now::of(cx);
        let said = told_words(&told, &owner, now, &look);
        let push_back = matches!(told, Told::Short(_, crate::backend::Short::PushBack { .. }));
        let (viewer, is_home) = self
            .shell
            .update(cx, |shell, cx| {
                shell.quiet(Band::clear_scan, cx);
                if push_back {
                    shell.read_the_pause(window, cx);
                }
                shell.release_the_claims(owner.pk, cx);
                if let Some(page) = shell.pages.profiles.get(&owner.pk) {
                    page.update(cx, |page, cx| page.read_the_scan_kept(cx));
                }
                if let Screen::Scan { owner: shown, set } = shell.shown.clone()
                    && shown.pk == owner.pk
                {
                    shell.show_the_results(shown, set, cx);
                }
                shell.announce(said, cx);
                (
                    shell.active().map(|account| account.named.pk),
                    shell.shown == Screen::Home,
                )
            })
            .unwrap_or((None, false));
        if self.find_the_scan(viewer, is_home, window, cx) {
            self.shell
                .update(cx, |shell, cx| shell.quiet(Band::clear_scan, cx))
                .ok();
        }
        cx.notify();
    }
}

impl Shell {
    pub(crate) fn scan_row(
        &self,
        owner: &Named,
        profile: Option<&Profile>,
        kept: Option<&Scan>,
        cx: &gpui_kit::App,
    ) -> ScanRow {
        let viewer = self.active().map(|account| account.named.pk);
        self.scans.read(cx).scan_row(
            viewer,
            owner,
            profile,
            kept,
            self.band.paused_until(),
            self.band.offline(),
        )
    }

    pub(crate) fn press_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(viewer) = self.active().map(|account| account.named.pk) else {
            return;
        };
        let Some(page_entity) = self.profile_page() else {
            return;
        };
        let page = page_entity.read(cx);
        let owner = page
            .profile
            .as_ref()
            .map_or_else(|| page.who.clone(), |profile| profile.named.clone());
        let row = self.scan_row(&owner, page.profile.as_ref(), page.scan.as_ref(), cx);
        self.scans.update(cx, |scans, cx| {
            scans.ask_the_cost(owner, viewer, row, window, cx)
        });
    }

    pub(crate) fn press_scan_of_the_own(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.active().map(|account| account.named.clone()) else {
            return;
        };
        let viewer = owner.pk;
        let row = self.scan_row(&owner, None, None, cx);
        self.scans.update(cx, |scans, cx| {
            scans.ask_the_cost(owner, viewer, row, window, cx)
        });
    }

    pub(crate) fn claims(&self, pk: Pk, side: Side, cx: &gpui_kit::App) -> bool {
        let viewer = self.active().map(|account| account.named.pk);
        self.scans.read(cx).claims(viewer, pk, side)
    }

    pub(crate) fn find_the_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let viewer = self.active().map(|account| account.named.pk);
        let is_home = self.shown == Screen::Home;
        let cleared = self.scans.update(cx, |scans, cx| {
            scans.find_the_scan(viewer, is_home, window, cx)
        });
        if cleared {
            self.quiet(Band::clear_scan, cx);
        }
        if is_home {
            self.show_home(window, cx);
        }
    }

    pub(crate) fn drop_the_scans(&mut self, cx: &mut Context<Self>) {
        self.scans.update(cx, |scans, cx| scans.drop_the_scans(cx));
        self.forget_home(cx);
        self.quiet(Band::clear_scan, cx);
    }

    pub(crate) fn read_the_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scans
            .update(cx, |scans, cx| scans.read_the_scan(window, cx));
    }

    pub(crate) fn read_the_scan_anew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scans
            .update(cx, |scans, cx| scans.read_the_scan_anew(window, cx));
    }

    pub(crate) fn stop_reading_the_scan(&mut self, cx: &mut gpui_kit::App) {
        self.scans
            .update(cx, |scans, _| scans.stop_reading_the_scan());
    }

    fn release_the_claims(&mut self, pk: Pk, cx: &mut Context<Self>) {
        let held = self
            .pages
            .lists
            .values()
            .chain(self.pages.parked_lists.values())
            .cloned()
            .chain(self.pages.detached.iter().filter_map(WeakEntity::upgrade))
            .collect::<Vec<_>>();
        for list in held {
            list.update(cx, |list, cx| {
                if list.owner.pk == pk && std::mem::take(&mut list.claimed) {
                    cx.notify();
                }
            });
        }
    }

    fn reading_here(&self, pk: Pk, cx: &gpui_kit::App) -> Vec<Side> {
        let walks = self.walks_of(pk, cx);
        [Side::Followers, Side::Following]
            .into_iter()
            .filter(|side| walks.iter().any(|list| list.read(cx).side == *side))
            .collect()
    }

    fn walks_of(&self, pk: Pk, cx: &gpui_kit::App) -> Vec<Entity<PeopleList>> {
        let mut found: Vec<Entity<PeopleList>> = Vec::new();
        let held = self
            .pages
            .lists
            .values()
            .chain(self.pages.parked_lists.values())
            .cloned()
            .chain(self.pages.detached.iter().filter_map(WeakEntity::upgrade));
        for list in held {
            let walking = {
                let read = list.read(cx);
                read.results.is_none() && read.owner.pk == pk && read.reading.is_some()
            };
            if walking && !found.iter().any(|one| one.entity_id() == list.entity_id()) {
                found.push(list);
            }
        }
        found
    }

    pub(crate) fn open_a_set(&mut self, set: ScanSet, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.profile_page().map(|page| {
            let page = page.read(cx);
            page.profile
                .as_ref()
                .map_or_else(|| page.who.clone(), |profile| profile.named.clone())
        }) else {
            return;
        };
        act!(cx, self.backend, AppAction::OpenSet, set = set.as_str());
        self.happened(Event::OpenSet { owner, set }, window, cx);
    }
}

fn scanning_band(progress: Option<&ScanProgress>) -> Status {
    match progress {
        Some(progress) => scan::band(progress),
        None => Status::Scanning {
            side: None,
            percent: None,
            resting_until: None,
            for_the_day: None,
        },
    }
}

pub(crate) fn not_started_words(why: &NotStarted, now: snob_core::Epoch, look: &Look) -> String {
    match why {
        NotStarted::Busy(Some(other)) => look.tr_with(
            "profile-scan-busy-of",
            &[("account", &crate::ui::screens::handle(other))],
        ),
        NotStarted::Busy(None) => look.tr("profile-scan-busy"),
        NotStarted::Elsewhere(_) => look.tr("scan-question-elsewhere"),
        NotStarted::Held(Some(until)) => look.tr_with(
            "profile-scan-held",
            &[("until", &words::until_words(*until, now, look))],
        ),
        NotStarted::Held(None) => look.tr("profile-scan-held-unknown"),
        NotStarted::NoSnob => look.tr("profile-scan-no-snob"),
        NotStarted::Hidden => look.tr("profile-scan-private"),
        NotStarted::NoSession => look.tr("profile-no-session"),
        NotStarted::ReadingHere => look.tr("scan-not-started-reading-here"),
        NotStarted::Failed(code) => {
            look.tr_with("scan-not-started", &[("code", &code.to_string())])
        }
    }
}

pub(crate) fn told_words(told: &Told, owner: &Named, now: snob_core::Epoch, look: &Look) -> String {
    match told {
        Told::Whole => look.tr_with(
            "scan-done",
            &[("account", &crate::ui::screens::handle(owner))],
        ),
        Told::Unchanged => look.tr("scan-unchanged"),
        Told::Stopped => look.tr("scan-stopped"),
        Told::Short(side, why) => words::short_words(*side, *why, now, look),
        Told::Apart => look.tr("scan-short-apart"),
        Told::Failed(_) => look.tr("scan-short-failed"),
    }
}
