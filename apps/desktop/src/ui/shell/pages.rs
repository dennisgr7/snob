use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, Entity, FocusHandle, Pixels, Point, ScrollHandle,
    SharedString, Subscription, UniformListScrollHandle, WeakEntity, Window,
};
use snob_core::{Epoch, Pk};
use snob_engine::api::CancelToken;
use tokio::sync::{mpsc, watch};

use super::Shell;
use crate::backend::{
    Backend, Cursor, Listed, MOST_PICTURES, Narrow, Person, Profile, Scan, ScanSet, Tiles, Unread,
    Walked,
};
use crate::state::filters::{self, Panel};
use crate::state::flow::{Event, Named, Screen};
use crate::state::people;
use crate::state::profile::{self, Layout, PictureClick, Rect, Run, Showing, Side, Tab, Way, Zoom};
use crate::state::status::Status;
use crate::system::chosen::Chosen;
use crate::theme::motion;
use crate::theme::tokens::frame;
use crate::ui::input::act;
use crate::ui::look::Look;
use crate::ui::parts;
use snob_core::telemetry::AppAction;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TabRead {
    Reading,
    Read(Tiles),
    Failed(Unread),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Measured {
    pub tab: Tab,
    pub layout: Layout,
    pub showing: Showing,
    pub posts: usize,
    pub window: gpui_kit::Size<Pixels>,
    pub text_scale: f32,
}

pub(crate) struct ReadDue {
    pub sizes: (f32, f32, f32),
    pub measured: Measured,
    pub settled: bool,
    pub held_back: bool,
    pub at_rest: bool,
}

#[derive(Clone)]
pub(crate) struct Reading {
    id: u64,
    stop: CancelToken,
}

static READS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Default)]
pub(crate) struct Further {
    pub reading: Option<Reading>,
    pub resting_until: Option<Epoch>,
    pub failed: Option<Unread>,
    pub came: Vec<(usize, Instant)>,
    pub measured: Option<Measured>,
}

impl Further {
    pub fn pages(&self) -> u32 {
        u32::try_from(self.came.len()).map_or(u32::MAX, |came| came.saturating_add(1))
    }

    fn stop(&mut self) {
        if let Some(reading) = &self.reading {
            reading.stop.cancel();
        }
        self.resting_until = None;
        self.measured = None;
    }

    fn let_go(&mut self) {
        self.stop();
        self.reading = None;
    }

    fn is_reading(&self, id: u64) -> bool {
        self.reading
            .as_ref()
            .is_some_and(|reading| reading.id == id)
    }
}

struct ProfileReadEffect {
    account: Option<Profile>,
    asked_engine: bool,
    announce: Option<String>,
    look_again: bool,
}

#[derive(Default)]
struct TilesWindow {
    measured: bool,
    layout: Layout,
    showing: Showing,
    origin_at_zero_y: f32,
    width: f32,
    text_scale: f32,
    heights: HashMap<(Tab, String), f32>,
}

pub(crate) struct ProfilePage {
    pub who: Named,
    pub viewer: Pk,
    pub profile: Option<Profile>,
    pub read_at: Option<Instant>,
    pub failed: Option<Unread>,
    pub tab: Tab,
    pub tab_from: (Tab, Instant),
    pub tabs: HashMap<Tab, TabRead>,
    pub further: HashMap<Tab, Further>,
    pub kept_tabs: HashMap<Tab, Tiles>,
    pub shown_since: Instant,
    pub highlights_since: Option<Instant>,
    pub scroll: ScrollHandle,
    pub card_scroll: ScrollHandle,
    pub highlights: ScrollHandle,
    pub picture_button: FocusHandle,
    pub options_button: FocusHandle,
    pub details_button: FocusHandle,
    pub picture_drawn: Rc<Cell<Bounds<Pixels>>>,
    pub options_drawn: Rc<Cell<Bounds<Pixels>>>,
    pub picture_clip: Rc<Cell<Bounds<Pixels>>>,
    highlight_buttons: RefCell<HashMap<String, FocusHandle>>,
    highlights_drawn: RefCell<HashMap<String, Rc<Cell<Bounds<Pixels>>>>>,
    pub(super) over: super::tiles::TilesOver,
    tiles_window: RefCell<TilesWindow>,
    known_tiles: RefCell<HashMap<Tab, HashSet<String>>>,
    pub scan: Option<Scan>,
    pub following_sent: bool,
    backend: Arc<dyn Backend>,
    shell: WeakEntity<Shell>,
}

impl ProfilePage {
    pub(crate) fn new(
        who: Named,
        viewer: Pk,
        backend: Arc<dyn Backend>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Self {
        let now = Instant::now();
        Self {
            who,
            viewer,
            profile: None,
            read_at: None,
            failed: None,
            tab: Tab::Posts,
            tab_from: (Tab::Posts, now),
            tabs: HashMap::new(),
            further: HashMap::new(),
            kept_tabs: HashMap::new(),
            shown_since: now,
            highlights_since: None,
            scroll: ScrollHandle::new(),
            card_scroll: ScrollHandle::new(),
            highlights: ScrollHandle::new(),
            picture_button: cx.focus_handle(),
            options_button: cx.focus_handle(),
            details_button: cx.focus_handle(),
            picture_drawn: Rc::default(),
            options_drawn: Rc::default(),
            picture_clip: Rc::default(),
            highlight_buttons: RefCell::default(),
            highlights_drawn: RefCell::default(),
            over: super::tiles::TilesOver::default(),
            tiles_window: RefCell::default(),
            known_tiles: RefCell::default(),
            scan: None,
            following_sent: false,
            backend,
            shell,
        }
    }

    pub(crate) fn highlight_button(&self, id: &str, cx: &App) -> FocusHandle {
        self.highlight_buttons
            .borrow_mut()
            .entry(id.to_owned())
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    pub(crate) fn highlight_drawn(&self, id: &str) -> Rc<Cell<Bounds<Pixels>>> {
        self.highlights_drawn
            .borrow_mut()
            .entry(id.to_owned())
            .or_default()
            .clone()
    }

    pub(crate) fn note_tile_rendered(&self, tab: Tab, code: &str) {
        self.known_tiles
            .borrow_mut()
            .entry(tab)
            .or_default()
            .insert(code.to_owned());
    }

    pub(crate) fn focused_tile_index(
        &self,
        tab: Tab,
        tiles: &Tiles,
        window: &Window,
        cx: &App,
    ) -> Option<usize> {
        let known = self.known_tiles.borrow();
        let known = known.get(&tab);
        tiles.tiles.iter().position(|tile| {
            self.over_since(tab, &tile.code).is_some()
                || known.is_some_and(|set| set.contains(&tile.code))
                    && self.tile_button(tab, &tile.code, cx).is_focused(window)
        })
    }

    pub(crate) fn tiles_band(
        &self,
        layout: Layout,
        showing: Showing,
        text_scale: f32,
    ) -> (bool, f32, f32) {
        let win = self.tiles_window.borrow();
        if win.measured
            && win.layout == layout
            && win.showing == showing
            && (win.text_scale - text_scale).abs() <= 0.001
        {
            (true, win.origin_at_zero_y, win.width)
        } else {
            (false, 0.0, 0.0)
        }
    }

    pub(crate) fn record_tiles_bounds(
        &self,
        layout: Layout,
        showing: Showing,
        text_scale: f32,
        origin_at_zero_y: f32,
        width: f32,
    ) -> bool {
        let mut win = self.tiles_window.borrow_mut();
        let resized = (win.width - width).abs() > 1.0
            || (win.text_scale - text_scale).abs() > 0.001
            || win.layout != layout
            || win.showing != showing;
        let moved =
            !win.measured || resized || (win.origin_at_zero_y - origin_at_zero_y).abs() > 1.0;
        if resized {
            win.heights.clear();
        }
        win.measured = true;
        win.layout = layout;
        win.showing = showing;
        win.origin_at_zero_y = origin_at_zero_y;
        win.width = width;
        win.text_scale = text_scale;
        moved
    }

    pub(crate) fn tile_height(&self, tab: Tab, code: &str) -> Option<f32> {
        self.tiles_window
            .borrow()
            .heights
            .get(&(tab, code.to_owned()))
            .copied()
    }

    pub(crate) fn record_tile_height(&self, tab: Tab, code: &str, height: f32) {
        if height > 0.0 {
            self.tiles_window
                .borrow_mut()
                .heights
                .insert((tab, code.to_owned()), height);
        }
    }

    pub(crate) fn is_loading(&self) -> bool {
        (self.failed.is_none() && self.profile.as_ref().is_none_or(|profile| !profile.read))
            || matches!(self.tabs.get(&self.tab), Some(TabRead::Reading))
    }

    pub(crate) fn start_reading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_the_scan_kept(cx);
        let pk = self.who.pk;
        let viewer = self.viewer;
        let kept = self.backend.profile_kept(self.who.clone(), viewer);
        let kept_tabs: Vec<_> = Tab::ALL
            .into_iter()
            .map(|tab| (tab, self.backend.tiles_kept(self.who.clone(), tab, viewer)))
            .collect();
        let reading = self.backend.profile(self.who.clone(), viewer);
        let shell = self.shell.clone();
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Some(kept)) = kept.await {
                this.update(cx, |page, cx| {
                    if page.profile.as_ref().is_none_or(|shown| !shown.read) {
                        page.profile = Some(kept);
                        cx.notify();
                    }
                })
                .ok();
            }
            for (tab, kept) in kept_tabs {
                let Ok(Some(kept)) = kept.await else {
                    continue;
                };
                this.update(cx, |page, cx| {
                    if page.tab == tab && !matches!(page.tabs.get(&tab), Some(TabRead::Read(_))) {
                        page.shown_since = Instant::now();
                    }
                    page.kept_tabs.insert(tab, kept);
                    cx.notify();
                })
                .ok();
            }
            let read = reading.await;
            let effect = this
                .update_in(cx, |page, window, cx| {
                    page.profile_read(read.ok(), window, cx)
                })
                .ok();
            shell
                .update_in(cx, |shell, window, cx| {
                    shell.engine_answered(cx);
                    if let Some(effect) = effect {
                        let look_again = effect.look_again;
                        shell.apply_profile_read(pk, effect, cx);
                        if look_again {
                            shell.look_again(window, cx);
                        }
                    }
                })
                .ok();
        })
        .detach();
    }

    fn profile_read(
        &mut self,
        read: Option<Result<Profile, Unread>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ProfileReadEffect {
        let mut effect = ProfileReadEffect {
            account: None,
            asked_engine: false,
            announce: None,
            look_again: false,
        };
        match read {
            Some(Ok(profile)) => {
                effect.account = Some(profile.clone());
                let visible = profile.visible == Some(true);
                let ids = |profile: &Profile| -> Vec<String> {
                    profile.highlights.iter().map(|h| h.id.clone()).collect()
                };
                let now = Instant::now();
                if self
                    .profile
                    .as_ref()
                    .is_none_or(|shown| ids(shown) != ids(&profile))
                {
                    self.highlights_since = Some(now);
                }
                self.profile = Some(profile);
                self.read_at = Some(now);
                self.failed = None;
                if visible {
                    effect.asked_engine = self.read_the_tab(self.tab, window, cx);
                }
            }
            Some(Err(why)) => {
                let said = super::super::screens::profile::unread_words(&why, Look::now(cx));
                effect.look_again = why == Unread::NoSession;
                self.failed = Some(why);
                effect.announce = Some(said);
            }
            None => self.failed = Some(Unread::Failed(String::new())),
        }
        cx.notify();
        effect
    }

    fn read_the_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.tabs.contains_key(&tab) {
            return false;
        }
        let who = self
            .profile
            .as_ref()
            .map_or_else(|| self.who.clone(), |profile| profile.named.clone());
        self.tabs.insert(tab, TabRead::Reading);
        let reading = self.backend.tiles(who, tab, self.viewer);
        let shell = self.shell.clone();
        cx.spawn_in(window, async move |this, cx| {
            let read = reading.await;
            shell.update(cx, |shell, cx| shell.engine_answered(cx)).ok();
            this.update(cx, |page, cx| {
                let read = match read {
                    Ok(Ok(tiles)) => TabRead::Read(tiles),
                    Ok(Err(why)) => TabRead::Failed(why),
                    Err(_) => TabRead::Failed(Unread::Failed(String::new())),
                };
                let kept = page
                    .kept_tabs
                    .get(&tab)
                    .is_some_and(|kept| !kept.tiles.is_empty());
                if !kept {
                    page.shown_since = Instant::now();
                }
                page.tabs.insert(tab, read);
                cx.notify();
            })
            .ok();
        })
        .detach();
        true
    }

    pub(crate) fn read_on_when_due(
        &mut self,
        due: ReadDue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.tab;
        let visible = self
            .profile
            .as_ref()
            .is_some_and(|profile| profile.visible == Some(true));
        let Some(TabRead::Read(tiles)) = self.tabs.get(&tab) else {
            return;
        };
        let next = tiles.next;
        let further = self.further.entry(tab).or_default();
        let fresh = further.measured == Some(due.measured);
        if !fresh {
            further.measured = Some(due.measured);
            crate::ui::frames::ask(window);
        }
        let (scrolled, content, seen) = due.sizes;
        let ready = profile::reads_on(&profile::ReadOn {
            scrolled,
            content,
            seen,
            measured: fresh && due.settled,
            pending: further.reading.is_some(),
            next: next.is_some(),
            resting_until: further.resting_until,
            now: snob_core::clock::now(),
            failed: further.failed.is_some(),
            looked_at: window.is_window_active(),
            at_rest: due.at_rest,
            held_back: due.held_back,
            visible,
        });
        if let (true, Some(after)) = (ready, next) {
            let reading = Reading {
                id: READS.fetch_add(1, Ordering::Relaxed),
                stop: CancelToken::default(),
            };
            further.reading = Some(reading.clone());
            cx.defer_in(window, move |page, window, cx| {
                page.read_more(tab, after, reading, window, cx);
            });
        }
    }

    fn read_more(
        &mut self,
        tab: Tab,
        after: Cursor,
        asked: Reading,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, listening) = (asked.id, asked.stop.clone());
        if listening.is_canceled() {
            if let Some(further) = self.further.get_mut(&tab)
                && further.is_reading(id)
            {
                further.reading = None;
            }
            return;
        }
        let who = self
            .profile
            .as_ref()
            .map_or_else(|| self.who.clone(), |profile| profile.named.clone());
        tracing::debug!(?tab, "a profile's tab reads on");
        let (resting, mut heard) = watch::channel(None);
        let reading =
            self.backend
                .more_tiles(who, tab, after, self.viewer, resting, asked.stop.clone());
        let shell = self.shell.clone();
        shell.update(cx, |shell, cx| shell.engine_asked(cx)).ok();
        cx.spawn_in(window, async move |this, cx| {
            while heard.changed().await.is_ok() {
                let until = *heard.borrow_and_update();
                let told = this.update(cx, |page, cx| {
                    if listening.is_canceled() {
                        return;
                    }
                    let Some(further) = page.further.get_mut(&tab).filter(|f| f.is_reading(id))
                    else {
                        return;
                    };
                    further.resting_until = until;
                    cx.notify();
                    let left = until.map_or(0, |until| {
                        until.get().saturating_sub(snob_core::clock::now().get())
                    });
                    if let Ok(left @ 1..) = u64::try_from(left) {
                        cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(Duration::from_secs(left))
                                .await;
                            this.update(cx, |_, cx| cx.notify()).ok();
                        })
                        .detach();
                    }
                });
                if told.is_err() || listening.is_canceled() {
                    return;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let read = reading.await;
            let outcome = this
                .update(cx, |page, cx| page.more_read(tab, &asked, read.ok(), cx))
                .ok()
                .flatten();
            shell
                .update_in(cx, |shell, window, cx| {
                    shell.engine_answered(cx);
                    if let Some((said, paused)) = outcome {
                        shell.announce(said, cx);
                        if paused {
                            shell.read_the_pause(window, cx);
                        }
                    }
                })
                .ok();
        })
        .detach();
    }

    fn more_read(
        &mut self,
        tab: Tab,
        asked: &Reading,
        read: Option<Result<Tiles, Unread>>,
        cx: &mut Context<Self>,
    ) -> Option<(String, bool)> {
        let further = self
            .further
            .get_mut(&tab)
            .filter(|f| f.is_reading(asked.id))?;
        let stopped = asked.stop.is_canceled();
        further.reading = None;
        further.resting_until = None;
        let mut outcome = None;
        match read {
            Some(Ok(more)) => {
                if let Some(TabRead::Read(tiles)) = self.tabs.get_mut(&tab) {
                    further.came.push((tiles.tiles.len(), Instant::now()));
                    tiles.tiles.extend(more.tiles);
                    tiles.more = more.more;
                    tiles.next = more.next;
                }
            }
            Some(Err(_)) | None if stopped => {}
            Some(Err(why)) => {
                let paused = matches!(why, Unread::Paused(_));
                let look = Look::now(cx).clone();
                let said = match &why {
                    Unread::Failed(_) => look.tr("more-posts-failed"),
                    other => super::super::screens::profile::unread_words(other, &look),
                };
                further.failed = Some(why);
                outcome = Some((said, paused));
            }
            None => further.failed = Some(Unread::Failed(String::new())),
        }
        cx.notify();
        outcome
    }

    pub(crate) fn read_again(
        &mut self,
        held_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        act!(cx, self.backend, AppAction::ProfileRetry);
        if held_back {
            return;
        }
        if self.failed.take().is_some() {
            self.start_reading(window, cx);
        } else if matches!(self.tabs.get(&self.tab), Some(TabRead::Failed(_))) {
            self.tabs.remove(&self.tab);
            self.read_the_tab(self.tab, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn read_more_again(&mut self, held_back: bool, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::ReadMorePostsAgain);
        if held_back {
            return;
        }
        if let Some(further) = self.further.get_mut(&self.tab) {
            further.failed = None;
        }
        cx.notify();
    }

    pub(crate) fn choose_tab(
        &mut self,
        tab: Tab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tab == tab {
            return false;
        }
        act!(cx, self.backend, AppAction::ChooseProfileTab);
        if let Some(left) = self.further.get_mut(&self.tab) {
            left.stop();
        }
        self.tab_from = (self.tab, Instant::now());
        self.tab = tab;
        self.shown_since = Instant::now();
        let visible = self
            .profile
            .as_ref()
            .is_some_and(|profile| profile.visible == Some(true));
        let asked = if visible {
            self.read_the_tab(tab, window, cx)
        } else {
            false
        };
        cx.notify();
        asked
    }

    pub(crate) fn read_the_scan_kept(&mut self, cx: &mut Context<Self>) {
        let reading = self.backend.scan_kept(self.who.clone(), self.viewer);
        cx.spawn(async move |this, cx| {
            let Ok(kept) = reading.await else {
                return;
            };
            this.update(cx, |page, cx| {
                if page.scan != kept {
                    page.scan = kept;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn stop_reading_on(&mut self) {
        for further in self.further.values_mut() {
            further.stop();
        }
    }

    pub(crate) fn forget_reading_on(&mut self) {
        for further in self.further.values_mut() {
            further.let_go();
        }
        for read in self.tabs.values_mut() {
            if let TabRead::Read(tiles) = read {
                tiles.next = None;
            }
        }
    }
}

impl Drop for ProfilePage {
    fn drop(&mut self) {
        self.stop_reading_on();
    }
}

pub struct PeopleList {
    pub owner: Named,
    pub side: Side,
    pub viewer: Pk,
    pub people: Vec<Person>,
    pub answered: Option<people::Answered>,
    pub reading: Option<Walked>,
    pub failed: Option<Unread>,
    pub arrived: Vec<(usize, Instant)>,
    pub window: Option<AnyWindowHandle>,
    pub scroll: UniformListScrollHandle,
    pub drawn: Rc<Cell<Range<usize>>>,
    pub came: HashMap<Pk, Instant>,
    pub selection: people::Selection,
    pub copied: Option<usize>,
    pub menu: Option<ListMenu>,
    pub options_button: FocusHandle,
    pub options_drawn: Rc<Cell<Bounds<Pixels>>>,
    pub results: Option<Results>,
    pub claimed: bool,
    parked: bool,
    tried: HashMap<Pk, String>,
    asking: HashSet<Pk>,
    asked_for: Range<usize>,
    batch: u64,
    look_after: bool,
    pictures: HashMap<Pk, PathBuf>,
    read_id: u64,
    looked: u64,
    stop: CancelToken,
    picture_stop: Option<CancelToken>,
    backend: Arc<dyn Backend>,
    shell: WeakEntity<Shell>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reads {
    Itself,
    OnlyWhatIsKept,
    Nothing,
}

pub struct ListMenu {
    pub focus: FocusHandle,
    pub since: Instant,
}

pub struct Results {
    pub panel: Panel,
    pub kept: Option<Scan>,
    pub crossed: Option<bool>,
    pub filters_button: FocusHandle,
    pub close: FocusHandle,
    pub sets: Vec<FocusHandle>,
    pub narrows: Vec<FocusHandle>,
    pub trap: FocusHandle,
    pub narrows_since: Instant,
    pub docked: Rc<Cell<bool>>,
    pub sheet_drawn: Rc<Cell<bool>>,
    pub scroll: ScrollHandle,
    remembered: Rc<Cell<bool>>,
    asked: u64,
}

impl Results {
    pub fn is_a_sheet(&self) -> bool {
        self.panel.open && !self.docked.get()
    }

    pub fn set_focus(&self, set: ScanSet) -> Option<&FocusHandle> {
        let at = ScanSet::ALL.iter().position(|one| *one == set)?;
        self.sets.get(at)
    }
}

impl PeopleList {
    fn new(
        owner: Named,
        side: Side,
        viewer: Pk,
        backend: Arc<dyn Backend>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            owner,
            side,
            viewer,
            people: Vec::new(),
            answered: None,
            reading: None,
            failed: None,
            arrived: Vec::new(),
            window: None,
            scroll: UniformListScrollHandle::new(),
            drawn: Rc::default(),
            came: HashMap::new(),
            selection: people::Selection::default(),
            copied: None,
            menu: None,
            options_button: cx.focus_handle(),
            options_drawn: Rc::default(),
            results: None,
            claimed: false,
            parked: false,
            tried: HashMap::new(),
            asking: HashSet::new(),
            asked_for: 0..0,
            batch: 0,
            look_after: false,
            pictures: HashMap::new(),
            read_id: 0,
            looked: 0,
            stop: CancelToken::default(),
            picture_stop: None,
            backend,
            shell,
        }
    }

    fn results(
        owner: Named,
        set: ScanSet,
        viewer: Pk,
        remembered: Rc<Cell<bool>>,
        backend: Arc<dyn Backend>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut list = Self::new(owner, side_of(set), viewer, backend, shell, cx);
        list.results = Some(Results {
            panel: Panel::new(set, remembered.get()),
            kept: None,
            crossed: None,
            filters_button: cx.focus_handle(),
            close: cx.focus_handle(),
            sets: ScanSet::ALL.iter().map(|_| cx.focus_handle()).collect(),
            narrows: filters::narrows()
                .iter()
                .map(|_| cx.focus_handle())
                .collect(),
            trap: cx.focus_handle(),
            narrows_since: Instant::now(),
            docked: Rc::new(Cell::new(true)),
            sheet_drawn: Rc::new(Cell::new(false)),
            scroll: ScrollHandle::new(),
            remembered,
            asked: 0,
        });
        list
    }

    fn show_the_scan(&mut self, set: ScanSet, cx: &mut Context<Self>) {
        let Some(results) = &mut self.results else {
            return;
        };
        let anew = results.panel.chosen.set != set;
        if anew {
            results.panel.chosen.set = set;
            results.narrows_since = Instant::now();
            self.side = side_of(set);
        }
        let kept = self.backend.scan_kept(self.owner.clone(), self.viewer);
        cx.spawn(async move |this, cx| {
            let Ok(kept) = kept.await else {
                return;
            };
            this.update(cx, |list, cx| {
                if let Some(results) = &mut list.results {
                    results.kept = kept;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        self.read_the_set(anew, cx);
    }

    fn read_the_set(&mut self, anew: bool, cx: &mut Context<Self>) {
        let Some(results) = &mut self.results else {
            return;
        };
        results.asked += 1;
        let asked = results.asked;
        let chosen = results.panel.chosen;
        let rows =
            self.backend
                .scan_set(self.owner.clone(), chosen.set, chosen.narrow, self.viewer);
        cx.spawn(async move |this, cx| {
            let Ok(rows) = rows.await else {
                return;
            };
            this.update(cx, |list, cx| list.set_came(asked, rows, anew, cx))
                .ok();
        })
        .detach();
    }

    fn set_came(&mut self, asked: u64, rows: Option<Listed>, anew: bool, cx: &mut Context<Self>) {
        let Some(results) = &mut self.results else {
            return;
        };
        if results.asked != asked {
            return;
        }
        results.crossed = Some(rows.is_some());
        let listed = rows.unwrap_or_else(|| Listed {
            people: Vec::new(),
            whole: false,
            taken_at: Epoch::new(0),
            limited: None,
        });
        if anew {
            let state = self.scroll.0.borrow();
            state
                .base_handle
                .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)));
        }
        let came = listed.people.len();
        self.selection.keep_among(
            listed
                .people
                .iter()
                .map(|person| person.named.pk)
                .collect::<Vec<_>>(),
        );
        self.answered = Some(answered_of(&listed));
        self.people = listed.people;
        self.arrived = vec![(came, Instant::now())];
        self.copied = None;
        self.take_the_pictures();
        cx.notify();
        self.look_for_pictures(cx);
    }

    pub fn choose_the_set(
        &mut self,
        set: ScanSet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(results) = &mut self.results else {
            return false;
        };
        let Some(kept) = results.kept.as_ref() else {
            return false;
        };
        let was = results.panel.chosen.set;
        if !results.panel.choose(set, kept) {
            return false;
        }
        act!(cx, self.backend, AppAction::ChooseSet, set = set.as_str());
        let sheet = results.is_a_sheet();
        if was != set {
            results.narrows_since = Instant::now();
            self.side = side_of(set);
            self.read_the_set(true, cx);
        }
        if sheet {
            self.put_the_sheet_away(window, cx);
        }
        cx.notify();
        true
    }

    pub fn narrow_the_set(
        &mut self,
        narrow: Option<Narrow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(results) = &mut self.results else {
            return;
        };
        act!(
            cx,
            self.backend,
            AppAction::NarrowSet,
            narrow = narrow.map_or("all", Narrow::as_str)
        );
        let sheet = results.is_a_sheet();
        if results.panel.chosen.narrow != narrow {
            results.panel.narrow(narrow);
            self.read_the_set(true, cx);
        }
        if sheet {
            self.put_the_sheet_away(window, cx);
        }
        cx.notify();
    }

    pub fn toggle_the_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(results) = &mut self.results else {
            return;
        };
        if results.panel.open {
            self.close_the_filters(window, cx);
            return;
        }
        act!(cx, self.backend, AppAction::OpenFilters);
        self.backend.record(snob_core::telemetry::Event::Screen {
            screen: snob_core::telemetry::Screen::Filters,
        });
        results.panel.toggle();
        results
            .scroll
            .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)));
        results.remembered.set(true);
        self.backend.remember_filters_open(true);
        if let Some(focus) = results.set_focus(results.panel.chosen.set) {
            window.focus(focus, cx);
        }
        cx.notify();
    }

    pub fn close_the_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(results) = &mut self.results else {
            return false;
        };
        if !results.panel.open {
            return false;
        }
        results.panel.toggle();
        results.remembered.set(false);
        self.backend.remember_filters_open(false);
        window.focus(&results.filters_button, cx);
        cx.notify();
        true
    }

    fn put_the_sheet_away(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(results) = &mut self.results else {
            return;
        };
        if !results.panel.open {
            return;
        }
        results.panel.toggle();
        window.focus(&results.filters_button, cx);
        cx.notify();
    }

    pub fn arrived_at(&self, at: usize) -> Option<Instant> {
        self.arrived
            .iter()
            .find(|(until, _)| at < *until)
            .map(|(_, when)| *when)
    }

    fn drawn(&self) -> Range<usize> {
        let drawn = self.drawn.take();
        self.drawn.set(drawn.clone());
        drawn
    }

    pub fn said(&self) -> people::Said {
        let going = self.reading.as_ref().map(|walked| people::Going {
            read: walked.people.len(),
            expected: walked.expected,
        });
        people::said(self.answered, going, self.failed.is_some())
    }

    fn show_kept(&mut self, listed: Listed, cx: &mut Context<Self>) {
        if !self.people.is_empty() || self.answered.is_some() {
            return;
        }
        self.answered = Some(answered_of(&listed));
        self.people = listed.people;
        self.take_the_pictures();
        cx.notify();
        self.look_for_pictures(cx);
    }

    fn start_reading(&mut self, stop: CancelToken) -> u64 {
        self.stop.cancel();
        self.stop = stop;
        self.read_id += 1;
        self.reading = Some(Walked::default());
        self.failed = None;
        self.read_id
    }

    fn heard(&mut self, id: u64, walked: Walked, cx: &mut Context<Self>) {
        if id != self.read_id || self.reading.is_none() {
            return;
        }
        if self.answered.is_none() && walked.people.len() >= self.people.len() {
            if walked.people.len() > self.people.len() {
                self.arrived.push((walked.people.len(), Instant::now()));
            }
            self.people.clone_from(&walked.people);
            self.take_the_pictures();
            self.look_for_pictures(cx);
        }
        self.reading = Some(walked);
        cx.notify();
    }

    fn read_ended(
        &mut self,
        id: u64,
        ended: Result<Listed, Unread>,
        cx: &mut Context<Self>,
    ) -> bool {
        if id != self.read_id || self.reading.is_none() {
            return false;
        }
        self.reading = None;
        match ended {
            Ok(listed) => {
                let before: Vec<Pk> = self.people.iter().map(|person| person.named.pk).collect();
                let after: Vec<Pk> = listed.people.iter().map(|person| person.named.pk).collect();
                if self.answered.is_some()
                    && let Some(by) = people::moved_by(self.drawn().start, &before, &after)
                {
                    self.scroll_rows(by, before.len());
                }
                if self.answered.is_none() && listed.people.len() > self.people.len() {
                    self.arrived.push((listed.people.len(), Instant::now()));
                }
                self.answered = Some(answered_of(&listed));
                self.people = listed.people;
                self.selection.keep_among(after);
                self.take_the_pictures();
                self.look_for_pictures(cx);
            }
            Err(why) => self.failed = Some(why),
        }
        cx.notify();
        true
    }

    fn scroll_rows(&self, rows: isize, count: usize) {
        let state = self.scroll.0.borrow();
        let Some(size) = state.last_item_size.filter(|_| count > 0) else {
            return;
        };
        let offset = state.base_handle.offset();
        let by = size.contents.height / count as f32 * rows as f32;
        state
            .base_handle
            .set_offset(gpui_kit::point(offset.x, offset.y - by));
    }

    fn take_the_pictures(&mut self) {
        for person in &mut self.people {
            if person.picture.is_none()
                && let Some(picture) = self.pictures.get(&person.named.pk)
            {
                person.picture = Some(picture.clone());
            }
        }
    }

    pub fn look_for_pictures(&mut self, cx: &mut Context<Self>) {
        if self.parked {
            return;
        }
        self.looked += 1;
        let looked = self.looked;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(people::SETTLES_AFTER).await;
            this.update(cx, |list, cx| {
                if list.looked == looked {
                    list.ask_for_pictures(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn ask_for_pictures(&mut self, cx: &mut Context<Self>) {
        let resting = self
            .shell
            .upgrade()
            .is_some_and(|shell| shell.read(cx).is_resting());
        if self.parked || resting {
            return;
        }
        let drawn = self.drawn();
        let mut wanted =
            people::wanted_pictures(&self.people, drawn.clone(), &self.tried, |person| {
                let from = person
                    .picture
                    .is_none()
                    .then_some(person.picture_from.as_deref());
                (person.named.pk, from.flatten())
            });
        if wanted.is_empty() {
            return;
        }
        if self.picture_stop.is_some() {
            if drawn != self.asked_for {
                self.let_go_of_the_pictures();
            }
            self.look_after = true;
            return;
        }
        wanted.truncate(MOST_PICTURES);
        for (pk, from) in &wanted {
            self.tried.insert(*pk, from.clone());
        }
        self.asking = wanted.iter().map(|(pk, _)| *pk).collect();
        self.asked_for = drawn;
        self.batch += 1;
        let batch = self.batch;
        let stop = CancelToken::default();
        self.picture_stop = Some(stop.clone());
        let (came, mut heard) = mpsc::unbounded_channel();
        let answer = self.backend.pictures(wanted, self.viewer, came, stop);
        cx.spawn(async move |this, cx| {
            while let Some((pk, picture, fetched)) = heard.recv().await {
                let told = this.update(cx, |list, cx| list.picture_came(pk, picture, fetched, cx));
                if told.is_err() {
                    return;
                }
            }
            let _ = answer.await;
            this.update(cx, |list, cx| list.pictures_ended(batch, cx))
                .ok();
        })
        .detach();
    }

    fn pictures_ended(&mut self, batch: u64, cx: &mut Context<Self>) {
        if batch != self.batch {
            return;
        }
        self.picture_stop = None;
        self.asking.clear();
        if std::mem::take(&mut self.look_after) {
            self.ask_for_pictures(cx);
        }
    }

    fn let_go_of_the_pictures(&mut self) {
        if let Some(stop) = &self.picture_stop {
            stop.cancel();
        }
        for pk in self.asking.drain() {
            self.tried.remove(&pk);
        }
    }

    fn picture_came(&mut self, pk: Pk, picture: PathBuf, fetched: bool, cx: &mut Context<Self>) {
        self.asking.remove(&pk);
        self.pictures.insert(pk, picture.clone());
        if let Some(person) = self.people.iter_mut().find(|person| person.named.pk == pk) {
            person.picture = Some(picture);
        }
        let now = Instant::now();
        self.came
            .retain(|_, since| now.saturating_duration_since(*since) < Duration::from_secs(1));
        if fetched {
            self.came.insert(pk, now);
        }
        cx.notify();
    }

    pub(super) fn stop_the_read(&mut self, cx: &mut Context<Self>) {
        self.stop.cancel();
        cx.notify();
    }

    fn park(&mut self) {
        self.parked = true;
        self.stop.cancel();
        self.reading = None;
        self.let_go_of_the_pictures();
        self.look_after = false;
        self.menu = None;
    }

    fn unpark(&mut self, cx: &mut Context<Self>) {
        self.parked = false;
        self.tried.clear();
        self.came.clear();
        self.look_for_pictures(cx);
    }

    pub fn toggle_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            self.close_the_menu(window, cx);
            return;
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.menu = Some(ListMenu {
            focus,
            since: Instant::now(),
        });
        cx.notify();
    }

    pub fn close_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            window.focus(&self.options_button, cx);
            cx.notify();
        }
    }

    pub fn move_in_the_menu(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(inside) = self.menu.as_ref().map(|menu| menu.focus.clone()) else {
            return;
        };
        parts::walk_focus(&inside, forward, window, cx);
    }

    pub fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::ChooseInList);
        self.close_the_menu(window, cx);
        self.selection.start();
        self.copied = None;
        cx.notify();
    }

    pub fn toggle(&mut self, pk: Pk, cx: &mut Context<Self>) {
        self.selection.toggle(pk);
        self.copied = None;
        cx.notify();
    }

    pub fn choose_all(&mut self, cx: &mut Context<Self>) {
        self.selection
            .all(self.people.iter().map(|person| person.named.pk));
        self.copied = None;
        cx.notify();
    }

    pub fn stop_choosing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selection.stop();
        self.copied = None;
        window.focus(&self.options_button, cx);
        cx.notify();
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.menu.is_some() {
            self.close_the_menu(window, cx);
        } else if self.close_the_filters(window, cx) {
        } else if self.selection.choosing() {
            self.stop_choosing(window, cx);
        } else {
            return false;
        }
        true
    }

    pub fn chosen_usernames(&self) -> (String, usize) {
        self.selection.usernames(
            self.people
                .iter()
                .map(|person| (person.named.pk, person.named.username.as_deref())),
        )
    }
}

impl Drop for PeopleList {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(stop) = &self.picture_stop {
            stop.cancel();
        }
    }
}

pub(crate) fn side_of(set: ScanSet) -> Side {
    match set.base() {
        snob_core::model::ListKind::Followers => Side::Followers,
        snob_core::model::ListKind::Following => Side::Following,
    }
}

fn answered_of(listed: &Listed) -> people::Answered {
    people::Answered {
        count: listed.people.len(),
        whole: listed.whole,
        taken_at: listed.taken_at,
        limited: listed.limited,
    }
}

pub(crate) struct PictureViewer {
    pub who: Named,
    pub seen_as: Pk,
    pub small: Option<PathBuf>,
    pub large: Option<PathBuf>,
    pub large_since: Option<Instant>,
    pub zoom: Zoom,
    pub way: Way,
    pub run: Run,
    pub since: Instant,
    pub on_the_page: Rc<Cell<Bounds<Pixels>>>,
    pub clip: Rc<Cell<Bounds<Pixels>>>,
    pub focus: FocusHandle,
    pub dragging: Option<Point<Pixels>>,
    pub menu: Option<Point<Pixels>>,
    pub menu_focus: FocusHandle,
    pub said: Option<SharedString>,
    pub back_to: Option<FocusHandle>,
}

pub(crate) struct LeavingPicture {
    pub who: Named,
    pub small: Option<PathBuf>,
    pub large: Option<PathBuf>,
    pub large_shown: f32,
    pub zoom: Zoom,
    pub way: Way,
    pub run: Run,
    pub since: Instant,
    pub end: Rect,
    pub end_corner: f32,
    pub shown: f32,
    pub on_the_page: Rc<Cell<Bounds<Pixels>>>,
    pub done: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PopupKind {
    Picture,
    Options,
}

pub(crate) struct Popup {
    pub kind: PopupKind,
    pub focus: FocusHandle,
    pub since: Instant,
}

pub(crate) struct ListQuestion {
    pub owner: Named,
    pub side: Side,
    pub viewer: Pk,
    pub focus: FocusHandle,
    pub cancel: FocusHandle,
    pub from: Option<FocusHandle>,
}

pub(crate) struct AboutAccount {
    pub who: Named,
    pub full_name: Option<String>,
    pub picture: Option<PathBuf>,
    pub known: profile::About,
    pub focus: FocusHandle,
    pub close: FocusHandle,
    pub scroll: ScrollHandle,
}

pub(crate) struct ScanDetails {
    pub focus: FocusHandle,
    pub close: FocusHandle,
    pub scroll: ScrollHandle,
}

#[derive(Default)]
pub(crate) struct Pages {
    pub profiles: HashMap<Pk, Entity<ProfilePage>>,
    _profile_obs: HashMap<Pk, Subscription>,
    pub lists: HashMap<(Pk, Side), Entity<PeopleList>>,
    pub viewer: Option<PictureViewer>,
    pub leaving: Option<LeavingPicture>,
    pub popup: Option<Popup>,
    pub asking: Option<ListQuestion>,
    pub about: Option<AboutAccount>,
    pub scan_details: Option<ScanDetails>,
    pub layout: Layout,
    pub showing: Showing,
    pub showing_from: Option<(Showing, Instant)>,
    pub detached: Vec<WeakEntity<PeopleList>>,
    pub parked: people::Parked<(Pk, Side)>,
    pub parked_lists: HashMap<(Pk, Side), Entity<PeopleList>>,
    pub consented: Option<(Pk, Side, Pk)>,
    pub come_back_to: HashSet<(Pk, Side)>,
    pub results: HashMap<Pk, Entity<PeopleList>>,
    pub parked_results: people::Parked<Pk>,
    pub parked_result_lists: HashMap<Pk, Entity<PeopleList>>,
    pub filters_open: Rc<Cell<bool>>,
}

impl Shell {
    pub(crate) fn open_own_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.active().map(|account| account.named.clone()) else {
            return;
        };
        self.close_the_menu(window, cx);
        self.open_profile(account, window, cx);
    }

    pub(crate) fn open_profile(&mut self, who: Named, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flow.screen().signed_in() {
            return;
        }
        act!(cx, self.backend, AppAction::OpenProfile);
        self.pages.popup = None;
        self.happened(Event::OpenProfile(who), window, cx);
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.has_a_menu()
            && (self.settings.is_some()
                || self.post.is_some()
                || self.stories.is_some()
                || self.is_editing()
                || self.has_an_automation_open()
                || self.flow.can_go_back())
    }

    pub(crate) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_a_menu() {
            if self.settings.is_none() && self.palette.is_none() && self.backs_out_of_signing_in() {
                self.happened(Event::Back, window, cx);
            }
            return;
        }
        if self.dismiss_in_the_settings(window, cx) {
            return;
        }
        if self.post.is_some() {
            self.close_the_post(window, cx);
            return;
        }
        if self.stories.is_some() {
            self.close_the_stories(window, cx);
            return;
        }
        if self.is_editing() {
            self.leave_the_editor(window, cx);
        } else if self.has_an_automation_open() {
            self.close_the_automation(window, cx);
        } else if self.flow.can_go_back() {
            act!(cx, self.backend, AppAction::Back);
            self.menu = None;
            self.happened(Event::Back, window, cx);
        }
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        self.has_a_menu()
            && self.settings.is_none()
            && self.post.is_none()
            && self.stories.is_none()
            && !self.is_editing()
            && !self.has_an_automation_open()
            && self.flow.can_go_forward()
    }

    pub(crate) fn go_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_go_forward() {
            return;
        }
        act!(cx, self.backend, AppAction::Forward);
        self.menu = None;
        self.happened(Event::Forward, window, cx);
    }

    pub(crate) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_a_menu()
            || self.leaving.is_some()
            || self.is_editing()
            || self.something_covers_the_screen(cx)
        {
            return;
        }
        match self.shown.clone() {
            Screen::Automations => {
                let Some(page) = self.automations.clone() else {
                    return;
                };
                act!(cx, self.backend, AppAction::Reload);
                page.update(cx, |page, cx| page.refresh_from_files(window, cx));
            }
            Screen::Home => {
                if self.reads_held_back() || self.home.read(cx).reads_first() {
                    return;
                }
                act!(cx, self.backend, AppAction::Reload);
                self.home.update(cx, |home, cx| home.forget(cx));
                self.show_home(window, cx);
            }
            Screen::Profile(who) => {
                let reading = self
                    .profile_page()
                    .is_some_and(|page| page.read(cx).is_loading());
                if self.reads_held_back() || reading {
                    return;
                }
                act!(cx, self.backend, AppAction::Reload);
                if let Some(page) = self.pages.profiles.remove(&who.pk) {
                    page.update(cx, |page, _| {
                        page.stop_reading_on();
                        page.let_go_of_the_blurs(window);
                    });
                }
                self.read_the_profile(who, window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    pub(crate) fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.settings.clone() {
            let search = page.read(cx).search.clone();
            search.update(cx, |search, cx| search.focus(window, cx));
            return;
        }
        if self.palette.is_some() {
            return;
        }
        if self.shown == Screen::Automations
            && !self.something_covers_the_screen(cx)
            && let Some(page) = self.automations.clone()
        {
            let found = page.update(cx, |page, cx| page.find(window, cx));
            if found {
                return;
            }
        }
        self.toggle_the_palette(window, cx);
    }

    pub(super) fn settle_the_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held: Vec<Screen> = self
            .flow
            .trail()
            .iter()
            .chain(std::iter::once(self.flow.screen()))
            .cloned()
            .collect();
        let viewer = self.active().map(|account| account.named.pk);
        self.pages.profiles.retain(|pk, page| {
            let kept = Some(page.read(cx).viewer) == viewer
                && held
                    .iter()
                    .any(|screen| matches!(screen, Screen::Profile(who) if who.pk == *pk));
            if !kept || !matches!(&self.shown, Screen::Profile(who) if who.pk == *pk) {
                page.update(cx, |page, _| {
                    page.stop_reading_on();
                    page.let_go_of_the_blurs(window);
                });
            }
            kept
        });
        self.pages
            ._profile_obs
            .retain(|pk, _| self.pages.profiles.contains_key(pk));
        let mut left = Vec::new();
        self.pages.lists.retain(|(pk, side), list| {
            let kept = held.iter().any(|screen| {
                matches!(screen, Screen::People { owner, side: shown } if owner.pk == *pk && shown == side)
            });
            if !kept {
                left.push(((*pk, *side), list.clone()));
            }
            kept
        });
        self.park_the_lists(left, cx);
        let mut left = Vec::new();
        self.pages.results.retain(|pk, list| {
            let kept = held
                .iter()
                .any(|screen| matches!(screen, Screen::Scan { owner, .. } if owner.pk == *pk));
            if !kept {
                left.push((*pk, list.clone()));
            }
            kept
        });
        self.park_the_results(left, cx);
        for list in self.pages.lists.values().chain(self.pages.results.values()) {
            list.update(cx, |list, _| list.menu = None);
        }
        let consented = self.pages.consented.take();
        self.scans.update(cx, |scans, cx| scans.clear_question(cx));
        self.pages.popup = None;
        self.pages.viewer = None;
        self.pages.leaving = None;
        self.pages.about = None;
        self.pages.scan_details = None;
        self.leave_stories(window, cx);
        self.leave_post(window, cx);
        match self.shown.clone() {
            Screen::Profile(who) if !self.pages.profiles.contains_key(&who.pk) => {
                self.read_the_profile(who, window, cx);
                self.find_the_scan(window, cx);
            }
            Screen::Profile(who) => {
                if let Some(page) = self.pages.profiles.get(&who.pk) {
                    page.update(cx, |page, cx| page.read_the_scan_kept(cx));
                }
                self.find_the_scan(window, cx);
            }
            Screen::Scan { owner, set } => self.show_the_results(owner, set, cx),
            Screen::Home => self.find_the_scan(window, cx),
            Screen::People { owner, side } if !self.pages.lists.contains_key(&(owner.pk, side)) => {
                self.find_the_scan(window, cx);
                let claimed = self.claims(owner.pk, side, cx);
                let came_back = self.pages.come_back_to.remove(&(owner.pk, side));
                let may_read = !claimed
                    && !came_back
                    && self.active().is_some_and(|viewer| {
                        let viewer = viewer.named.pk;
                        consented == Some((owner.pk, side, viewer))
                            || !profile::asks_first(owner.pk, viewer)
                    });
                self.pages.detached.retain(|list| list.upgrade().is_some());
                let going = self.pages.detached.iter().find_map(|list| {
                    let list = list.upgrade()?;
                    let same = {
                        let read = list.read(cx);
                        read.results.is_none() && read.owner.pk == owner.pk && read.side == side
                    };
                    same.then_some(list)
                });
                let key = (owner.pk, side);
                let parked = going
                    .is_none()
                    .then(|| {
                        self.pages.parked.take(&key);
                        self.pages.parked_lists.remove(&key)
                    })
                    .flatten();
                match (going, parked) {
                    (Some(list), _) => {
                        self.pages.lists.insert(key, list);
                    }
                    (None, Some(list)) => {
                        self.pages.lists.insert(key, list.clone());
                        list.update(cx, |list, cx| {
                            list.claimed = claimed;
                            list.unpark(cx);
                        });
                        if may_read {
                            self.read_the_rows(&list, window, cx);
                        }
                    }
                    (None, None) => {
                        let reads = match (may_read, came_back) {
                            (true, _) => Reads::Itself,
                            (false, true) => Reads::OnlyWhatIsKept,
                            (false, false) => Reads::Nothing,
                        };
                        self.open_the_list(owner, side, reads, window, cx);
                        if let Some(list) = self.pages.lists.get(&key) {
                            list.update(cx, |list, _| list.claimed = claimed);
                        }
                    }
                }
            }
            _ => {}
        }
        self.tell_the_band_about_the_page(cx);
    }

    pub(crate) fn tell_the_band_about_the_page(&mut self, cx: &mut Context<Self>) {
        let loading = self
            .profile_page()
            .is_some_and(|page| page.read(cx).is_loading());
        match (loading, self.band.holds(&Status::Loading)) {
            (true, false) => self.say(Status::Loading, cx),
            (false, true) => self.quiet(|band| band.clear_kind(&Status::Loading), cx),
            _ => {}
        }
    }

    fn read_the_profile(&mut self, who: Named, window: &mut Window, cx: &mut Context<Self>) {
        let Some(viewer) = self.active().map(|account| account.named.pk) else {
            return;
        };
        let pk = who.pk;
        let backend = Arc::clone(&self.backend);
        let shell = cx.entity().downgrade();
        let page = cx.new(|cx| ProfilePage::new(who, viewer, backend, shell, cx));
        let obs = cx.observe(&page, |shell, page, cx| {
            if shell
                .profile_page()
                .is_some_and(|shown| shown.entity_id() == page.entity_id())
            {
                shell.tell_the_band_about_the_page(cx);
            }
            cx.notify();
        });
        self.pages.profiles.insert(pk, page.clone());
        self.pages._profile_obs.insert(pk, obs);
        page.update(cx, |page, cx| page.start_reading(window, cx));
        self.engine_asked(cx);
        self.tell_the_band_about_the_page(cx);
    }

    fn apply_profile_read(&mut self, pk: Pk, effect: ProfileReadEffect, cx: &mut Context<Self>) {
        if let Some(profile) = effect.account
            && let Some(account) = self.accounts.iter_mut().find(|a| a.named.pk == pk)
        {
            account.full_name = profile.full_name.clone().or(account.full_name.take());
            account.biography = profile.biography.clone().or(account.biography.take());
            if account.picture.is_none() {
                account.picture = profile.picture.clone();
            }
        }
        if effect.asked_engine {
            self.engine_asked(cx);
        }
        if let Some(said) = effect.announce {
            self.announce(said, cx);
        }
        self.tell_the_band_about_the_page(cx);
        cx.notify();
    }

    pub(crate) fn profile_page(&self) -> Option<Entity<ProfilePage>> {
        match &self.shown {
            Screen::Profile(who) => self.pages.profiles.get(&who.pk).cloned(),
            _ => None,
        }
    }

    pub(crate) fn reads_held_back(&self) -> bool {
        self.band.holds(&Status::Offline)
            || self.band.holds(&Status::Paused {
                until: Epoch::new(0),
            })
    }

    pub(crate) fn forget_reading_on(&mut self, cx: &mut App) {
        for page in self.pages.profiles.values() {
            page.update(cx, |page, _| page.forget_reading_on());
        }
    }

    pub(crate) fn show_posts_as(&mut self, showing: Showing, cx: &mut Context<Self>) {
        if self.pages.showing == showing {
            return;
        }
        act!(cx, self.backend, AppAction::ShowPostsAs, ?showing);
        self.pages.showing_from = Some((self.pages.showing, Instant::now()));
        self.pages.showing = showing;
        cx.notify();
    }

    pub(super) fn a_page_scrolls_itself(&self) -> bool {
        matches!(self.shown, Screen::People { .. } | Screen::Scan { .. })
            || (matches!(self.shown, Screen::Profile(_)) && self.pages.layout == Layout::Split)
    }

    pub(crate) fn click_the_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self
            .profile_page()
            .and_then(|page| page.read(cx).profile.clone())
        else {
            return;
        };
        match profile::picture_click(profile.story_up) {
            PictureClick::Open => self.open_the_picture(window, cx),
            PictureClick::Choose => self.open_a_popup(PopupKind::Picture, window, cx),
        }
    }

    pub(crate) fn open_a_popup(
        &mut self,
        kind: PopupKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .pages
            .popup
            .as_ref()
            .is_some_and(|popup| popup.kind == kind)
        {
            self.close_the_popup(window, cx);
            return;
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.pages.popup = Some(Popup {
            kind,
            focus,
            since: Instant::now(),
        });
        cx.notify();
    }

    pub(crate) fn close_the_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self.pages.popup.take() else {
            return;
        };
        if let Some(page) = self.profile_page() {
            let page = page.read(cx);
            let back = match popup.kind {
                PopupKind::Picture => page.picture_button.clone(),
                PopupKind::Options => page.options_button.clone(),
            };
            window.focus(&back, cx);
        }
        cx.notify();
    }

    pub(crate) fn copy_of_the_profile(
        &mut self,
        what: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self
            .profile_page()
            .and_then(|page| page.read(cx).profile.clone())
        else {
            return;
        };
        let username = profile.named.username.clone().unwrap_or_default();
        let (text, said) = match what {
            "username" => (username, "profile-copied-username"),
            "link" => {
                let Some(address) = crate::system::profile_address(&username) else {
                    self.close_the_popup(window, cx);
                    return;
                };
                (address, "profile-copied-link")
            }
            _ => (profile.named.pk.to_string(), "profile-copied-id"),
        };
        act!(cx, self.backend, AppAction::CopyFromProfile, what);
        self.system.copy(&text, cx);
        self.close_the_popup(window, cx);
        let said = Look::now(cx).tr(said);
        self.tell(said, cx);
    }

    pub(crate) fn open_in_the_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self
            .profile_page()
            .and_then(|page| page.read(cx).profile.clone())
        else {
            return;
        };
        self.close_the_popup(window, cx);
        let Some(address) = profile
            .named
            .username
            .as_deref()
            .and_then(crate::system::profile_address)
        else {
            tracing::warn!("a name that cannot be a username was not opened in the browser");
            return;
        };
        act!(cx, self.backend, AppAction::OpenProfileInBrowser);
        self.system.open_url(&address, cx);
        let said = Look::now(cx).tr("profile-opened-browser");
        self.announce(said, cx);
    }

    pub(crate) fn open_about_the_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self
            .profile_page()
            .and_then(|page| page.read(cx).profile.clone())
        else {
            return;
        };
        act!(cx, self.backend, AppAction::OpenAboutAccount);
        self.pages.popup = None;
        let (focus, close) = (cx.focus_handle(), cx.focus_handle());
        window.focus(&close, cx);
        self.pages.about = Some(AboutAccount {
            who: profile.named,
            full_name: profile.full_name,
            picture: profile.picture,
            known: profile::About::default(),
            focus,
            close,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    pub(crate) fn close_about_the_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pages.about.take().is_some() {
            if let Some(page) = self.profile_page() {
                let focus = page.read(cx).options_button.clone();
                window.focus(&focus, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn open_the_scan_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profile_page().is_none()
            || self.pages.scan_details.is_some()
            || self.settings.is_some()
        {
            return;
        }
        act!(cx, self.backend, AppAction::OpenScanDetails);
        self.pages.popup = None;
        let (focus, close) = (cx.focus_handle(), cx.focus_handle());
        window.focus(&close, cx);
        self.pages.scan_details = Some(ScanDetails {
            focus,
            close,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    pub(crate) fn close_the_scan_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pages.scan_details.take().is_some() {
            if let Some(page) = self.profile_page() {
                let focus = page.read(cx).details_button.clone();
                window.focus(&focus, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn open_the_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.profile_page() else {
            return;
        };
        let (profile, seen_as, back_to, on_the_page, clip) = {
            let page = page.read(cx);
            let Some(profile) = page.profile.clone() else {
                return;
            };
            (
                profile,
                page.viewer,
                Some(page.picture_button.clone()),
                page.picture_drawn.clone(),
                page.picture_clip.clone(),
            )
        };
        act!(cx, self.backend, AppAction::OpenProfilePicture);
        self.pages.popup = None;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let who = profile.named.clone();
        let look = Look::now(cx).clone();
        let mut way = way_now(&on_the_page, &clip, window, &look);
        let (mut run, mut zoom, mut large, mut large_since) = (Run::OPENING, Zoom::FIT, None, None);
        if let Some(leaving) = self
            .pages
            .leaving
            .take()
            .filter(|leaving| leaving.who.pk == who.pk && !leaving.done)
        {
            let at = leaving.run.at(
                leaving.since.elapsed(),
                whole_way(false, &look),
                motion::STANDARD,
            );
            run = leaving.run.turned(at);
            if leaving.way == Way::Fades {
                way = Way::Fades;
            }
            zoom = leaving.zoom;
            large = leaving.large;
            if leaving.large_shown >= 1.0 {
                let now = Instant::now();
                large_since = Some(now.checked_sub(motion::FADE).unwrap_or(now));
            }
        }
        self.pages.viewer = Some(PictureViewer {
            who: who.clone(),
            seen_as,
            small: profile.picture.clone(),
            large,
            large_since,
            zoom,
            way,
            run,
            since: Instant::now(),
            on_the_page,
            clip,
            focus,
            dragging: None,
            menu: None,
            menu_focus: cx.focus_handle(),
            said: None,
            back_to,
        });
        let fetching = self.backend.full_picture(who.clone(), seen_as);
        self.engine_asked(cx);
        cx.spawn_in(window, async move |this, cx| {
            let large = fetching.await;
            this.update(cx, |this, cx| {
                this.engine_answered(cx);
                let Ok(large) = large else {
                    return;
                };
                if let Some(viewer) = &mut this.pages.viewer
                    && viewer.who.pk == who.pk
                    && large.is_some()
                    && viewer.large != large
                {
                    let all_in = viewer
                        .large_since
                        .is_some_and(|since| since.elapsed() >= motion::FADE);
                    let before = std::mem::replace(&mut viewer.large, large);
                    if all_in {
                        viewer.small = before;
                    }
                    viewer.large_since = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn close_the_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(viewer) = self.pages.viewer.take() else {
            return;
        };
        if let Some(back) = &viewer.back_to {
            window.focus(back, cx);
        }
        let look = Look::now(cx).clone();
        let at = viewer.run.at(
            viewer.since.elapsed(),
            whole_way(true, &look),
            motion::STANDARD,
        );
        let fit = viewer_fit(window);
        let drawn = viewer.drawn(at, fit);
        let way = match viewer.way {
            Way::Moves => way_now(&viewer.on_the_page, &viewer.clip, window, &look),
            Way::Fades => Way::Fades,
        };
        let (end, end_corner) = match way {
            Way::Moves => (viewer.end(fit), viewer.end_corner()),
            Way::Fades => (drawn.rect, drawn.corner),
        };
        let large_shown = viewer.large_since.map_or(0.0, |since| {
            motion::STANDARD.at(motion::progress(since.elapsed(), motion::FADE))
        });
        self.pages.leaving = Some(LeavingPicture {
            who: viewer.who,
            small: viewer.small,
            large: viewer.large,
            large_shown,
            zoom: viewer.zoom,
            way,
            run: viewer.run.turned(at),
            since: Instant::now(),
            end,
            end_corner,
            shown: drawn.shown,
            on_the_page: viewer.on_the_page,
            done: false,
        });
        cx.notify();
    }

    pub fn picture_is_away(&self, pk: Pk) -> bool {
        let viewer = self
            .pages
            .viewer
            .as_ref()
            .is_some_and(|viewer| viewer.who.pk == pk && viewer.way == Way::Moves);
        let leaving = self.pages.leaving.as_ref().is_some_and(|leaving| {
            leaving.who.pk == pk && leaving.way == Way::Moves && !leaving.done
        });
        viewer || leaving
    }

    pub(crate) fn zoom_the_picture(
        &mut self,
        notches: f32,
        at: (f32, f32),
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        if let Some(viewer) = &mut self.pages.viewer {
            viewer.zoom = viewer.zoom.wheeled(notches, at, size);
            cx.notify();
        }
    }

    pub(crate) fn pinch_the_picture(
        &mut self,
        delta: f32,
        at: (f32, f32),
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        if let Some(viewer) = &mut self.pages.viewer {
            viewer.zoom = viewer
                .zoom
                .scaled(crate::state::gestures::pinched(delta), at, size);
            cx.notify();
        }
    }

    pub(crate) fn move_the_picture(
        &mut self,
        by: (f32, f32),
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        if let Some(viewer) = &mut self.pages.viewer {
            viewer.zoom = viewer.zoom.dragged(by, size);
            cx.notify();
        }
    }

    pub(crate) fn drag_the_picture(
        &mut self,
        to: Point<Pixels>,
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        if let Some(viewer) = &mut self.pages.viewer
            && let Some(from) = viewer.dragging
        {
            let by = (f32::from(to.x - from.x), f32::from(to.y - from.y));
            viewer.zoom = viewer.zoom.dragged(by, size);
            viewer.dragging = Some(to);
            cx.notify();
        }
    }

    pub(crate) fn hold_the_picture(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if let Some(viewer) = &mut self.pages.viewer {
            viewer.dragging = at.filter(|_| viewer.zoom.zoomed());
            cx.notify();
        }
    }

    pub(crate) fn fit_the_picture(&mut self, cx: &mut Context<Self>) {
        if let Some(viewer) = &mut self.pages.viewer {
            viewer.zoom = Zoom::FIT;
            cx.notify();
        }
    }

    pub(crate) fn picture_menu(
        &mut self,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(viewer) = &mut self.pages.viewer {
            viewer.menu = at;
            let focus = if at.is_some() {
                viewer.menu_focus.clone()
            } else {
                viewer.focus.clone()
            };
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    pub(crate) fn save_the_picture(
        &mut self,
        ask: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(viewer) = &mut self.pages.viewer else {
            return;
        };
        viewer.menu = None;
        let (who, seen_as) = (viewer.who.clone(), viewer.seen_as);
        window.focus(&viewer.focus.clone(), cx);
        act!(cx, self.backend, AppAction::SaveProfilePicture, ask);
        let chosen = if ask {
            let stem = who.username.as_deref().unwrap_or("picture");
            let button = Look::now(cx).tr("save-here");
            crate::system::choose_where(&*self.system, &format!("{stem}.jpg"), button, window, cx)
        } else {
            crate::backend::answered(self.system.downloads().map(Chosen::Folder))
        };
        let backend = self.backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(chosen)) = chosen.await else {
                return;
            };
            let saved = match chosen.began() {
                Some(saving) => {
                    let Ok(saved) = backend.save_picture(who, seen_as, saving.folder()).await
                    else {
                        return;
                    };
                    match saved {
                        Some(path) => {
                            let name = path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                            cx.background_executor()
                                .spawn(async move { saving.settled(&name) })
                                .await
                        }
                        None => None,
                    }
                }
                None => None,
            };
            this.update(cx, |this, cx| {
                let look = Look::now(cx).clone();
                let said = match &saved {
                    Some(name) => look.tr_with("viewer-saved", &[("file", name)]),
                    None => look.tr("viewer-not-saved"),
                };
                if let Some(viewer) = &mut this.pages.viewer {
                    viewer.said = Some(said.clone().into());
                }
                this.announce(said, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn copy_the_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(viewer) = &mut self.pages.viewer else {
            return;
        };
        viewer.menu = None;
        window.focus(&viewer.focus.clone(), cx);
        act!(cx, self.backend, AppAction::CopyProfilePicture);
        let reading = self
            .backend
            .picture_bytes(viewer.who.clone(), viewer.seen_as);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(bytes) = reading.await else {
                return;
            };
            this.update(cx, |this, cx| {
                let look = Look::now(cx).clone();
                let said = match bytes {
                    Some(bytes) => {
                        this.system.copy_image(bytes, cx);
                        look.tr("viewer-copied")
                    }
                    None => look.tr("viewer-not-copied"),
                };
                if let Some(viewer) = &mut this.pages.viewer {
                    viewer.said = Some(said.clone().into());
                }
                this.announce(said, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn open_a_list(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let Some((profile, scanned)) = self.profile_page().and_then(|page| {
            let page = page.read(cx);
            let profile = page.profile.clone()?;
            let scanned = crate::state::scan::crossings_shown(page.scan.as_ref());
            Some((profile, scanned))
        }) else {
            return;
        };
        let Some(viewer) = self.active().map(|account| account.named.pk) else {
            return;
        };
        if profile.visible == Some(false) {
            return;
        }
        if scanned {
            let set = match side {
                Side::Followers => ScanSet::Followers,
                Side::Following => ScanSet::Following,
            };
            self.happened(
                Event::OpenSet {
                    owner: profile.named,
                    set,
                },
                window,
                cx,
            );
            return;
        }
        if profile::asks_first(profile.named.pk, viewer) {
            let from = window.focused(cx);
            let (focus, cancel) = (cx.focus_handle(), cx.focus_handle());
            window.focus(&cancel, cx);
            self.pages.asking = Some(ListQuestion {
                owner: profile.named,
                side,
                viewer,
                focus,
                cancel,
                from,
            });
            cx.notify();
        } else {
            self.pages.come_back_to.remove(&(profile.named.pk, side));
            self.happened(
                Event::OpenList {
                    owner: profile.named,
                    side,
                },
                window,
                cx,
            );
        }
    }

    pub(crate) fn keep_the_list_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pages.consented = None;
        if let Some(asked) = self.pages.asking.take() {
            act!(cx, self.backend, AppAction::DeclineList);
            if let Some(from) = asked.from {
                window.focus(&from, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn read_the_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(asked) = self.pages.asking.take() {
            act!(cx, self.backend, AppAction::ConsentToList);
            self.pages.consented = Some((asked.owner.pk, asked.side, asked.viewer));
            self.pages
                .come_back_to
                .remove(&(asked.owner.pk, asked.side));
            self.happened(
                Event::OpenList {
                    owner: asked.owner,
                    side: asked.side,
                },
                window,
                cx,
            );
        }
    }

    fn open_the_list(
        &mut self,
        owner: Named,
        side: Side,
        reads: Reads,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(viewer) = self.active().map(|account| account.named.pk) else {
            return;
        };
        let (backend, shell) = (self.backend.clone(), cx.entity().downgrade());
        let pk = owner.pk;
        let list = cx.new(|cx| PeopleList::new(owner.clone(), side, viewer, backend, shell, cx));
        self.pages.lists.insert((owner.pk, side), list.clone());
        let kept = self.backend.list_kept(owner.clone(), side, viewer);
        cx.spawn_in(window, async move |this, cx| {
            let kept = kept.await.ok().flatten();
            this.update_in(cx, |this, window, cx| {
                let nothing_kept = kept.is_none();
                if let Some(kept) = kept {
                    list.update(cx, |list, cx| list.show_kept(kept, cx));
                }
                let shown = this
                    .pages
                    .lists
                    .values()
                    .any(|held| held.entity_id() == list.entity_id());
                let unread = list.read(cx).read_id == 0;
                let claimed = this.claims(pk, side, cx);
                if claimed {
                    list.update(cx, |list, cx| {
                        list.claimed = true;
                        cx.notify();
                    });
                }
                if reads == Reads::Itself && shown && unread && !claimed {
                    this.read_the_rows(&list, window, cx);
                }
                let here = Screen::People { owner, side };
                if reads == Reads::OnlyWhatIsKept
                    && nothing_kept
                    && !claimed
                    && *this.flow.screen() == here
                {
                    this.happened(Event::Back, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn read_the_rows(
        &mut self,
        list: &Entity<PeopleList>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stop = CancelToken::default();
        let (said, mut heard) = watch::channel(Walked::default());
        let (id, owner, side, viewer) = list.update(cx, |list, cx| {
            let id = list.start_reading(stop.clone());
            cx.notify();
            (id, list.owner.clone(), list.side, list.viewer)
        });
        let walking = self.backend.list(owner, side, viewer, said, stop);
        self.engine_asked(cx);
        let weak = list.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let mut first = true;
            while heard.changed().await.is_ok() {
                if std::mem::take(&mut first) {
                    this.update(cx, |this, cx| this.engine_answered(cx)).ok();
                }
                let walked = heard.borrow_and_update().clone();
                if weak
                    .update(cx, |list, cx| list.heard(id, walked, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        let weak = list.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            let ended = walking
                .await
                .unwrap_or_else(|_| Err(Unread::Failed(String::new())));
            let look_again = matches!(ended, Err(Unread::NoSession));
            let said = weak
                .update(cx, |list, cx| {
                    list.read_ended(id, ended, cx).then(|| {
                        let look = Look::now(cx).clone();
                        let now = crate::ui::now::of(cx);
                        super::super::screens::people::progress_words(list, now, &look)
                    })
                })
                .ok()
                .flatten();
            this.update_in(cx, |this, window, cx| {
                this.engine_answered(cx);
                if let Some(said) = said {
                    this.announce(said, cx);
                }
                if look_again {
                    this.look_again(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn park_the_lists(&mut self, left: Vec<((Pk, Side), Entity<PeopleList>)>, cx: &mut App) {
        let viewer = self.active().map(|account| account.named.pk);
        for (key, list) in left {
            let (alone, theirs) = {
                let read = list.read(cx);
                (read.window.is_some(), Some(read.viewer) == viewer)
            };
            if alone || !theirs {
                continue;
            }
            list.update(cx, |list, _| list.park());
            for gone in self.pages.parked.park(key) {
                self.pages.parked_lists.remove(&gone);
            }
            self.pages.parked_lists.insert(key, list);
        }
        let lists = &self.pages.parked_lists;
        let others = self.pages.parked.let_go(|key| {
            lists
                .get(key)
                .is_some_and(|list| Some(list.read(cx).viewer) == viewer)
        });
        for gone in others {
            self.pages.parked_lists.remove(&gone);
        }
    }

    pub(super) fn look_for_the_lists_pictures(&mut self, cx: &mut Context<Self>) {
        self.pages.detached.retain(|list| list.upgrade().is_some());
        let shown = self
            .people_list()
            .into_iter()
            .chain(self.pages.detached.iter().filter_map(WeakEntity::upgrade));
        for list in shown.collect::<Vec<_>>() {
            list.update(cx, |list, cx| list.look_for_pictures(cx));
        }
    }

    pub(crate) fn copy_the_usernames(&mut self, list: &Entity<PeopleList>, cx: &mut Context<Self>) {
        let (text, count) = list.read(cx).chosen_usernames();
        if count == 0 {
            return;
        }
        act!(cx, self.backend, AppAction::CopyUsernames, count);
        self.system.copy(&text, cx);
        list.update(cx, |list, cx| {
            list.copied = Some(count);
            cx.notify();
        });
        let look = Look::now(cx);
        let count = count as u64;
        let grouped = crate::ui::screens::profile::grouped(count, look.texts.language());
        let said = look.tr_count("people-copied", count, &[("count", &grouped)]);
        self.announce(said, cx);
    }

    pub(crate) fn people_list(&self) -> Option<Entity<PeopleList>> {
        match &self.shown {
            Screen::People { owner, side } => self.pages.lists.get(&(owner.pk, *side)).cloned(),
            Screen::Scan { owner, .. } => self.pages.results.get(&owner.pk).cloned(),
            _ => None,
        }
    }

    pub(super) fn show_the_results(&mut self, owner: Named, set: ScanSet, cx: &mut Context<Self>) {
        let Some(viewer) = self.active().map(|account| account.named.pk) else {
            return;
        };
        let key = owner.pk;
        let list = match self.pages.results.get(&key).cloned() {
            Some(list) => list,
            None => {
                let parked = self
                    .pages
                    .parked_results
                    .take(&key)
                    .then(|| self.pages.parked_result_lists.remove(&key))
                    .flatten();
                let list = match parked {
                    Some(list) => {
                        list.update(cx, |list, cx| list.unpark(cx));
                        list
                    }
                    None => {
                        let (backend, shell) = (self.backend.clone(), cx.entity().downgrade());
                        let open = Rc::clone(&self.pages.filters_open);
                        cx.new(|cx| {
                            PeopleList::results(owner, set, viewer, open, backend, shell, cx)
                        })
                    }
                };
                self.pages.results.insert(key, list.clone());
                list
            }
        };
        list.update(cx, |list, cx| list.show_the_scan(set, cx));
    }

    fn park_the_results(&mut self, left: Vec<(Pk, Entity<PeopleList>)>, cx: &mut App) {
        let viewer = self.active().map(|account| account.named.pk);
        for (key, list) in left {
            let (alone, theirs) = {
                let read = list.read(cx);
                (read.window.is_some(), Some(read.viewer) == viewer)
            };
            if alone || !theirs {
                continue;
            }
            list.update(cx, |list, _| list.park());
            for gone in self.pages.parked_results.park(key) {
                self.pages.parked_result_lists.remove(&gone);
            }
            self.pages.parked_result_lists.insert(key, list);
        }
        let lists = &self.pages.parked_result_lists;
        let others = self.pages.parked_results.let_go(|key| {
            lists
                .get(key)
                .is_some_and(|list| Some(list.read(cx).viewer) == viewer)
        });
        for gone in others {
            self.pages.parked_result_lists.remove(&gone);
        }
    }

    pub(crate) fn choose_a_set(
        &mut self,
        set: ScanSet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = self.people_list() else {
            return;
        };
        let chosen = list.update(cx, |list, cx| list.choose_the_set(set, window, cx));
        if chosen && self.flow.retarget(set) && matches!(self.shown, Screen::Scan { .. }) {
            self.shown = self.flow.screen().clone();
            cx.notify();
        }
    }

    pub(crate) fn detach_the_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.people_list() else {
            return;
        };
        act!(cx, self.backend, AppAction::DetachList);
        list.update(cx, |list, _| list.menu = None);
        let main = window.window_handle();
        let shell = cx.entity().downgrade();
        let system = Rc::clone(&self.system);
        let opened = crate::ui::detached::open(list.clone(), shell, main, system, cx);
        match opened {
            Ok(handle) => {
                list.update(cx, |list, _| list.window = Some(handle));
                self.pages.detached.push(list.downgrade());
                self.go_back(window, cx);
            }
            Err(e) => tracing::warn!(error = %e, "the list could not have a window of its own"),
        }
    }

    pub(super) fn dismiss_a_page_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.dismiss_the_post(window, cx) || self.dismiss_the_stories(window, cx) {
            return true;
        }
        if self
            .pages
            .viewer
            .as_ref()
            .is_some_and(|viewer| viewer.menu.is_some())
        {
            self.picture_menu(None, window, cx);
        } else if self.pages.viewer.is_some() {
            self.close_the_picture(window, cx);
        } else if self.pages.about.is_some() {
            self.close_about_the_account(window, cx);
        } else if self.scans.read(cx).asking.is_some() {
            self.scans
                .update(cx, |scans, cx| scans.keep_from_scanning(window, cx));
        } else if self.pages.scan_details.is_some() {
            self.close_the_scan_details(window, cx);
        } else if self.pages.asking.is_some() {
            self.keep_the_list_closed(window, cx);
        } else if self.pages.popup.is_some() {
            self.close_the_popup(window, cx);
        } else if let Some(list) = self.people_list().filter(|_| self.menu.is_none()) {
            return list.update(cx, |list, cx| list.dismiss(window, cx));
        } else {
            return false;
        }
        true
    }

    pub(super) fn a_page_overlay_is_open(&self, cx: &App) -> bool {
        self.pages.viewer.is_some()
            || self.stories.is_some()
            || self.post.is_some()
            || self.pages.asking.is_some()
            || self.scans.read(cx).asking.is_some()
            || self.pages.popup.is_some()
            || self.pages.about.is_some()
            || self.pages.scan_details.is_some()
            || self.people_list().is_some_and(|list| {
                let read = list.read(cx);
                read.menu.is_some() || read.results.as_ref().is_some_and(Results::is_a_sheet)
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PictureDrawn {
    pub rect: Rect,
    pub corner: f32,
    pub shown: f32,
    pub backdrop: f32,
}

impl PictureViewer {
    pub(crate) fn along(&self, look: &Look) -> (f32, bool) {
        let (elapsed, whole) = (self.since.elapsed(), whole_way(true, look));
        (
            self.run.at(elapsed, whole, motion::STANDARD),
            self.run.arrived(elapsed, whole),
        )
    }

    pub(crate) fn arrives(&self, look: &Look) -> Instant {
        self.since + self.run.lasts(whole_way(true, look))
    }

    pub(crate) fn end(&self, fit: Rect) -> Rect {
        let side = fit.w * self.zoom.scale;
        Rect {
            x: fit.x + (fit.w - side) / 2.0 + self.zoom.x,
            y: fit.y + (fit.h - side) / 2.0 + self.zoom.y,
            w: side,
            h: side,
        }
    }

    pub(crate) fn end_corner(&self) -> f32 {
        if self.zoom.zoomed() {
            0.0
        } else {
            profile::VIEWER_CORNER
        }
    }

    pub(crate) fn drawn(&self, at: f32, fit: Rect) -> PictureDrawn {
        let (end, end_corner) = (self.end(fit), self.end_corner());
        let (rect, corner, shown) = match self.way {
            Way::Moves => {
                let page = place_on_the_page(&self.on_the_page);
                let (rect, corner) = profile::moved_picture(page, end, end_corner, at);
                (rect, corner, 1.0)
            }
            Way::Fades => (end, end_corner, at),
        };
        PictureDrawn {
            rect,
            corner,
            shown,
            backdrop: at,
        }
    }
}

impl LeavingPicture {
    pub(crate) fn along(&self, look: &Look) -> (f32, bool) {
        let (elapsed, whole) = (self.since.elapsed(), whole_way(false, look));
        (
            self.run.at(elapsed, whole, motion::STANDARD),
            self.run.arrived(elapsed, whole),
        )
    }

    pub(crate) fn drawn(&self, at: f32) -> PictureDrawn {
        let (rect, corner, shown) = match self.way {
            Way::Moves => {
                let page = place_on_the_page(&self.on_the_page);
                let (rect, corner) = profile::moved_picture(page, self.end, self.end_corner, at);
                (rect, corner, 1.0)
            }
            Way::Fades => (self.end, self.end_corner, self.shown * self.run.left(at)),
        };
        PictureDrawn {
            rect,
            corner,
            shown,
            backdrop: at,
        }
    }
}

pub(crate) fn whole_way(opening: bool, look: &Look) -> std::time::Duration {
    let lasts = if opening { motion::ENTER } else { motion::EXIT };
    look.moved(lasts, 0.0, 1.0).lasts
}

pub(crate) fn viewer_fit(window: &Window) -> Rect {
    let size = window.viewport_size();
    profile::viewer_place(f32::from(size.width), f32::from(size.height), frame::BAND)
}

fn way_now(
    on_the_page: &Rc<Cell<Bounds<Pixels>>>,
    clip: &Rc<Cell<Bounds<Pixels>>>,
    window: &Window,
    look: &Look,
) -> Way {
    let size = window.viewport_size();
    let seen = Rect {
        x: 0.0,
        y: frame::BAND,
        w: f32::from(size.width),
        h: f32::from(size.height) - frame::BAND,
    };
    profile::way(
        place_on_the_page(on_the_page),
        seen,
        rect_of(clip.get()),
        look.settings.reduce_motion,
    )
}

fn place_on_the_page(drawn: &Rc<Cell<Bounds<Pixels>>>) -> Rect {
    rect_of(drawn.get()).inset(super::super::screens::profile::AROUND_THE_PICTURE)
}

fn rect_of(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        w: f32::from(bounds.size.width),
        h: f32::from(bounds.size.height),
    }
}

pub(crate) fn eased(since: Instant, lasts: std::time::Duration, window: &mut Window) -> f32 {
    moving(motion::STANDARD, since, lasts, window)
}

pub fn moving(
    curve: motion::Curve,
    since: Instant,
    lasts: std::time::Duration,
    window: &mut Window,
) -> f32 {
    let at = motion::progress(since.elapsed(), lasts);
    if at < 1.0 {
        crate::ui::frames::ask(window);
    }
    curve.at(at)
}
