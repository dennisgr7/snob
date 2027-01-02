use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, Bounds, Context, FocusHandle, Pixels, WeakEntity, Window};
use snob_core::telemetry::AppAction;
use snob_core::{Epoch, Pk};
use snob_engine::actions::writes::like::HeartState;
use snob_engine::api::CancelToken;
use tokio::sync::watch;

use super::Shell;
use super::post::Opening;
use crate::backend::feed::{FeedPost, FeedUnread, PostKept, Saved, TrayEntry};
use crate::backend::stories::Open;
use crate::backend::{Backend, Cursor, Profile, TileKind};
use crate::state::flow::Named;
use crate::state::home::{self as design, AutomationFacts, AutomationLine};
use crate::state::profile::{self, Tab};
use crate::ui::input::act;
use crate::ui::look::Look;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FeedPress {
    Heart,
    Bookmark,
    Repost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Load<T> {
    Reading,
    Read(T),
    NotYet,
    Failed(FeedUnread),
}

impl<T> Load<T> {
    pub(crate) fn read(&self) -> Option<&T> {
        match self {
            Self::Read(read) => Some(read),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FeedMeasured {
    pub posts: usize,
    pub window: gpui_kit::Size<Pixels>,
    pub text_scale: f32,
    pub stacked: bool,
}

pub(crate) struct FeedDue {
    pub sizes: (f32, f32, f32),
    pub measured: FeedMeasured,
    pub settled: bool,
    pub held_back: bool,
    pub at_rest: bool,
}

#[derive(Default)]
pub(crate) struct Further {
    reading: Option<(u64, CancelToken)>,
    pub resting_until: Option<Epoch>,
    pub failed: Option<FeedUnread>,
    measured: Option<FeedMeasured>,
}

impl Further {
    pub(crate) fn is_reading(&self) -> bool {
        self.reading.is_some()
    }
}

#[derive(Default)]
struct FeedWindow {
    measured: bool,
    stacked: bool,
    origin_at_zero_y: f32,
    width: f32,
    text_scale: f32,
    heights: HashMap<String, f32>,
}

pub(crate) struct HomeFeed {
    backend: Arc<dyn Backend>,
    shell: WeakEntity<Shell>,
    of: Option<Pk>,
    pub tray: Load<Vec<TrayEntry>>,
    pub feed: Load<Vec<FeedPost>>,
    pub next: Option<Cursor>,
    pub further: Further,
    asks: u64,
    pub hearts: HashMap<String, HeartState>,
    pub bookmarks: HashMap<String, HeartState>,
    pub reposts: HashMap<String, HeartState>,
    pub paused_until: Option<Epoch>,
    pub keeping: HashSet<String>,
    pub profile: Option<Profile>,
    pub automations: Option<Vec<AutomationLine>>,
    first_stop: CancelToken,
    rings_stop: CancelToken,
    story_focus: HashMap<Pk, FocusHandle>,
    story_drawn: HashMap<Pk, Rc<Cell<Bounds<Pixels>>>>,
    post_focus: HashMap<String, FocusHandle>,
    feed_window: RefCell<FeedWindow>,
    pub menu: Option<FeedMenu>,
    pub menu_drawn: Rc<Cell<Bounds<Pixels>>>,
}

pub(crate) struct FeedMenu {
    pub code: String,
    pub since: std::time::Instant,
    pub focus: FocusHandle,
}

impl HomeFeed {
    pub(crate) fn seen_here(&mut self, owner: Pk, cx: &mut Context<Self>) {
        if let Load::Read(entries) = &mut self.tray {
            for entry in entries.iter_mut().filter(|entry| entry.owner.pk == owner) {
                entry.seen = true;
            }
            cx.notify();
        }
    }
}

impl HomeFeed {
    pub(crate) fn new(backend: Arc<dyn Backend>, shell: WeakEntity<Shell>) -> Self {
        Self {
            backend,
            shell,
            of: None,
            tray: Load::Reading,
            feed: Load::Reading,
            next: None,
            further: Further::default(),
            asks: 0,
            hearts: HashMap::new(),
            bookmarks: HashMap::new(),
            reposts: HashMap::new(),
            paused_until: None,
            keeping: HashSet::new(),
            profile: None,
            automations: None,
            first_stop: CancelToken::default(),
            rings_stop: CancelToken::default(),
            story_focus: HashMap::new(),
            story_drawn: HashMap::new(),
            post_focus: HashMap::new(),
            menu: None,
            menu_drawn: Rc::new(Cell::new(Bounds::default())),
            feed_window: RefCell::default(),
        }
    }

    pub(crate) fn story_focus(&mut self, pk: Pk, cx: &mut Context<Self>) -> FocusHandle {
        self.story_focus
            .entry(pk)
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    pub(crate) fn story_drawn(&mut self, pk: Pk) -> Rc<Cell<Bounds<Pixels>>> {
        Rc::clone(self.story_drawn.entry(pk).or_default())
    }

    pub(crate) fn post_focus(&mut self, code: &str, cx: &mut Context<Self>) -> FocusHandle {
        self.post_focus
            .entry(code.to_string())
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    pub(crate) fn focused_post(&self, posts: &[FeedPost], window: &Window) -> Option<usize> {
        posts.iter().position(|post| {
            self.post_focus
                .get(&post.tile.code)
                .is_some_and(|focus| focus.is_focused(window))
        })
    }

    pub(crate) fn feed_band(&self, stacked: bool, text_scale: f32) -> (bool, f32, f32) {
        let win = self.feed_window.borrow();
        if win.measured && win.stacked == stacked && (win.text_scale - text_scale).abs() <= 0.001 {
            (true, win.origin_at_zero_y, win.width)
        } else {
            (false, 0.0, 0.0)
        }
    }

    pub(crate) fn record_feed_bounds(
        &self,
        stacked: bool,
        text_scale: f32,
        origin_at_zero_y: f32,
        width: f32,
    ) -> bool {
        let mut win = self.feed_window.borrow_mut();
        let resized = (win.width - width).abs() > 1.0
            || (win.text_scale - text_scale).abs() > 0.001
            || win.stacked != stacked;
        let moved =
            !win.measured || resized || (win.origin_at_zero_y - origin_at_zero_y).abs() > 1.0;
        if resized {
            win.heights.clear();
        }
        win.measured = true;
        win.stacked = stacked;
        win.origin_at_zero_y = origin_at_zero_y;
        win.width = width;
        win.text_scale = text_scale;
        moved
    }

    pub(crate) fn post_height(&self, code: &str) -> Option<f32> {
        self.feed_window.borrow().heights.get(code).copied()
    }

    pub(crate) fn record_post_height(&self, code: &str, height: f32) {
        if height > 0.0 {
            self.feed_window
                .borrow_mut()
                .heights
                .insert(code.to_owned(), height);
        }
    }

    pub(crate) fn shows_the_feed(&self) -> bool {
        let no_tray = match &self.tray {
            Load::Read(entries) => entries.is_empty(),
            Load::Reading => false,
            Load::NotYet | Load::Failed(_) => true,
        };
        !(no_tray && matches!(self.feed, Load::NotYet))
    }

    pub(crate) fn reads_first(&self) -> bool {
        self.of.is_some()
            && (matches!(self.tray, Load::Reading) || matches!(self.feed, Load::Reading))
    }

    pub(crate) fn forget(&mut self, cx: &mut Context<Self>) -> bool {
        let reading = self.reads_first();
        if let Some((_, stop)) = self.further.reading.take() {
            stop.cancel();
        }
        self.first_stop.cancel();
        self.rings_stop.cancel();
        let (backend, shell) = (Arc::clone(&self.backend), self.shell.clone());
        *self = Self::new(backend, shell);
        cx.notify();
        reading
    }

    pub(crate) fn left(&mut self, cx: &mut Context<Self>) -> bool {
        (matches!(self.tray, Load::Reading) || matches!(self.feed, Load::Reading))
            && self.forget(cx)
    }

    pub(crate) fn shown(
        &mut self,
        own: Named,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let viewer = own.pk;
        let first = self.of != Some(viewer);
        if first {
            self.forget(cx);
            self.of = Some(viewer);
            self.read_the_tray(viewer, window, cx);
        }
        self.read_the_profile(own, cx);
        self.read_the_automations(cx);
        first
    }

    fn read_the_tray(&mut self, viewer: Pk, window: &mut Window, cx: &mut Context<Self>) {
        self.tray = Load::Reading;
        let reading = self.backend.stories_tray(viewer, self.first_stop.clone());
        cx.spawn_in(window, async move |this, cx| {
            let read = reading
                .await
                .unwrap_or_else(|_| Err(FeedUnread::Failed(String::new())));
            this.update_in(cx, |this, window, cx| {
                if this.of != Some(viewer) {
                    return;
                }
                this.tray = match read {
                    Ok(tray) => Load::Read(design::tray_order(tray.entries)),
                    Err(FeedUnread::NotYet) => Load::NotYet,
                    Err(why) => Load::Failed(why),
                };
                let through = !matches!(this.tray, Load::NotYet);
                this.shell
                    .update(cx, |shell, cx| {
                        if through {
                            shell.engine_answered(cx);
                        } else {
                            shell.engine_let_go(cx);
                        }
                    })
                    .ok();
                cx.notify();
                this.read_the_first_page(viewer, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn fetch_the_rings(&mut self, viewer: Pk, cx: &mut Context<Self>) {
        let Load::Read(entries) = &self.tray else {
            return;
        };
        let wanted: Vec<(Pk, String)> = entries
            .iter()
            .filter(|entry| entry.picture.is_none())
            .filter_map(|entry| Some((entry.owner.pk, entry.picture_at.clone()?)))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let (came, mut heard) = tokio::sync::mpsc::unbounded_channel();
        let answer = self
            .backend
            .pictures(wanted, viewer, came, self.rings_stop.clone());
        cx.spawn(async move |this, cx| {
            while let Some((pk, picture, _)) = heard.recv().await {
                let told = this.update(cx, |this, cx| {
                    if this.of != Some(viewer) {
                        return;
                    }
                    if let Load::Read(entries) = &mut this.tray {
                        for entry in entries.iter_mut().filter(|entry| entry.owner.pk == pk) {
                            entry.picture = Some(picture.clone());
                        }
                        cx.notify();
                    }
                });
                if told.is_err() {
                    return;
                }
            }
            let _ = answer.await;
        })
        .detach();
    }

    fn read_the_first_page(&mut self, viewer: Pk, window: &mut Window, cx: &mut Context<Self>) {
        self.feed = Load::Reading;
        let (resting, _) = watch::channel(None);
        let reading = self
            .backend
            .home_feed(None, viewer, resting, self.first_stop.clone());
        cx.spawn_in(window, async move |this, cx| {
            let read = reading
                .await
                .unwrap_or_else(|_| Err(FeedUnread::Failed(String::new())));
            let through = !matches!(read, Err(FeedUnread::NotYet));
            let said = this
                .update(cx, |this, cx| {
                    if this.of != Some(viewer) {
                        return None;
                    }
                    let said = this.first_page_came(read, cx);
                    if !said.as_ref().is_some_and(|(_, paused)| *paused) {
                        this.fetch_the_rings(viewer, cx);
                    }
                    cx.notify();
                    said
                })
                .ok()
                .flatten();
            this.update_in(cx, |this, window, cx| {
                this.shell
                    .update(cx, |shell, cx| {
                        if through {
                            shell.engine_answered(cx);
                        }
                        if let Some((said, paused)) = said {
                            shell.announce(said, cx);
                            if paused {
                                shell.read_the_pause(window, cx);
                            }
                        }
                    })
                    .ok();
            })
            .ok();
        })
        .detach();
    }

    fn first_page_came(
        &mut self,
        read: Result<crate::backend::feed::FeedPage, FeedUnread>,
        cx: &mut Context<Self>,
    ) -> Option<(String, bool)> {
        match read {
            Ok(page) => {
                for post in &page.posts {
                    self.hearts
                        .entry(post.tile.code.clone())
                        .or_insert_with(|| HeartState::new(post.liked));
                }
                self.feed = Load::Read(page.posts);
                self.next = page.next;
                None
            }
            Err(FeedUnread::NotYet) => {
                self.feed = Load::NotYet;
                None
            }
            Err(why) => {
                let look = Look::now(cx).clone();
                let said = (
                    unread_words(&why, &look),
                    matches!(why, FeedUnread::Paused(_)),
                );
                self.feed = Load::Failed(why);
                Some(said)
            }
        }
    }

    pub(crate) fn try_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(viewer) = self.of else {
            return;
        };
        act!(cx, self.backend, AppAction::ReadMorePostsAgain);
        if matches!(self.feed, Load::Failed(_)) {
            self.read_the_first_page(viewer, window, cx);
        } else {
            self.further.failed = None;
        }
        cx.notify();
    }

    pub(crate) fn read_on_when_due(
        &mut self,
        due: FeedDue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(viewer) = self.of else {
            return;
        };
        if self.feed.read().is_none() {
            return;
        }
        let fresh = self.further.measured == Some(due.measured);
        if !fresh {
            self.further.measured = Some(due.measured);
            crate::ui::frames::ask(window);
        }
        let (scrolled, content, seen) = due.sizes;
        let ready = profile::reads_on(&profile::ReadOn {
            scrolled,
            content,
            seen,
            measured: fresh && due.settled,
            pending: self.further.reading.is_some(),
            next: self.next.is_some(),
            resting_until: self.further.resting_until,
            now: snob_core::clock::now(),
            failed: self.further.failed.is_some(),
            looked_at: window.is_window_active(),
            at_rest: due.at_rest,
            held_back: due.held_back,
            visible: true,
        });
        if let (true, Some(after)) = (ready, self.next) {
            self.asks += 1;
            let ask = self.asks;
            let stop = CancelToken::default();
            self.further.reading = Some((ask, stop.clone()));
            cx.defer_in(window, move |this, window, cx| {
                this.read_more(viewer, after, ask, stop, window, cx);
            });
        }
    }

    fn read_more(
        &mut self,
        viewer: Pk,
        after: Cursor,
        ask: u64,
        stop: CancelToken,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if stop.is_canceled() {
            if self
                .further
                .reading
                .as_ref()
                .is_some_and(|(id, _)| *id == ask)
            {
                self.further.reading = None;
            }
            return;
        }
        tracing::debug!("Home's feed reads on");
        let (resting, mut heard) = watch::channel(None);
        let reading = self.backend.home_feed(Some(after), viewer, resting, stop);
        self.shell
            .update(cx, |shell, cx| shell.engine_asked(cx))
            .ok();
        cx.spawn_in(window, async move |this, cx| {
            while heard.changed().await.is_ok() {
                let until = *heard.borrow_and_update();
                let told = this.update(cx, |this, cx| {
                    if this
                        .further
                        .reading
                        .as_ref()
                        .is_some_and(|(id, _)| *id == ask)
                    {
                        this.further.resting_until = until;
                        cx.notify();
                    }
                });
                if told.is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let read = reading.await.ok();
            let said = this
                .update(cx, |this, cx| this.more_came(viewer, ask, read, cx))
                .ok()
                .flatten();
            this.update_in(cx, |this, window, cx| {
                this.shell
                    .update(cx, |shell, cx| {
                        shell.engine_answered(cx);
                        if let Some((said, paused)) = said {
                            shell.announce(said, cx);
                            if paused {
                                shell.read_the_pause(window, cx);
                            }
                        }
                    })
                    .ok();
            })
            .ok();
        })
        .detach();
    }

    fn more_came(
        &mut self,
        viewer: Pk,
        ask: u64,
        read: Option<Result<crate::backend::feed::FeedPage, FeedUnread>>,
        cx: &mut Context<Self>,
    ) -> Option<(String, bool)> {
        if self.of != Some(viewer)
            || !self
                .further
                .reading
                .as_ref()
                .is_some_and(|(id, _)| *id == ask)
        {
            return None;
        }
        let stopped = self
            .further
            .reading
            .take()
            .is_some_and(|(_, stop)| stop.is_canceled());
        self.further.resting_until = None;
        let mut said = None;
        match read {
            Some(Ok(page)) => {
                if let Load::Read(posts) = &mut self.feed {
                    for post in page.posts {
                        if posts.iter().any(|one| one.tile.code == post.tile.code) {
                            continue;
                        }
                        self.hearts
                            .entry(post.tile.code.clone())
                            .or_insert_with(|| HeartState::new(post.liked));
                        posts.push(post);
                    }
                }
                self.next = page.next;
            }
            Some(Err(_)) | None if stopped => {}
            Some(Err(why)) => {
                let look = Look::now(cx).clone();
                said = Some((
                    look.tr("more-posts-failed"),
                    matches!(why, FeedUnread::Paused(_)),
                ));
                self.further.failed = Some(why);
            }
            None => self.further.failed = Some(FeedUnread::Failed(String::new())),
        }
        cx.notify();
        said
    }

    fn read_the_profile(&mut self, own: Named, cx: &mut Context<Self>) {
        let viewer = own.pk;
        let reading = self.backend.profile_kept(own, viewer);
        cx.spawn(async move |this, cx| {
            let Ok(kept) = reading.await else {
                return;
            };
            this.update(cx, |this, cx| {
                if this.of == Some(viewer) && this.profile != kept {
                    this.profile = kept;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn read_the_automations(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let reading = backend.automations();
        cx.spawn(async move |this, cx| {
            let Ok(Some(all)) = reading.await else {
                return;
            };
            let mut facts = Vec::with_capacity(all.len());
            for automation in all {
                let newest = backend
                    .automation_runs(automation.id.clone())
                    .await
                    .ok()
                    .and_then(|runs| runs.into_iter().next());
                let next = backend
                    .next_automation_run(automation.clone())
                    .await
                    .unwrap_or(crate::backend::Next::Never);
                let going = match &newest {
                    Some(run) if run.running => backend.run_going(run.id).await.ok().flatten(),
                    _ => None,
                };
                facts.push(AutomationFacts {
                    id: automation.id.clone(),
                    name: automation.name.clone(),
                    newest,
                    next,
                    going,
                });
            }
            let lines = design::automation_lines(&facts);
            this.update(cx, |this, cx| {
                if this.automations.as_ref() != Some(&lines) {
                    this.automations = Some(lines);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn paused(&self, now: Epoch) -> bool {
        self.paused_until.is_some_and(|until| until > now)
    }

    pub(crate) fn press(
        &mut self,
        what: FeedPress,
        code: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.of.is_none() || self.paused(crate::ui::now::of(cx)) {
            return;
        }
        self.pressed(what, code, window, cx);
    }

    fn pressed(
        &mut self,
        what: FeedPress,
        code: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(viewer) = self.of else {
            return;
        };
        if self.paused(crate::ui::now::of(cx)) {
            return;
        }
        let state = self.presses(what).entry(code.clone()).or_default();
        let wanted = !state.shows();
        let Some(send) = state.press(wanted) else {
            cx.notify();
            return;
        };
        cx.notify();
        self.send(what, viewer, code, send, window, cx);
    }

    fn presses(&mut self, what: FeedPress) -> &mut HashMap<String, HeartState> {
        match what {
            FeedPress::Heart => &mut self.hearts,
            FeedPress::Bookmark => &mut self.bookmarks,
            FeedPress::Repost => &mut self.reposts,
        }
    }

    fn send(
        &mut self,
        what: FeedPress,
        viewer: Pk,
        code: String,
        wanted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sending = match what {
            FeedPress::Heart => self.backend.like_feed_post(code.clone(), wanted, viewer),
            FeedPress::Bookmark => self.backend.save_feed_post(code.clone(), wanted, viewer),
            FeedPress::Repost => self.backend.repost_feed_post(code.clone(), wanted, viewer),
        };
        cx.spawn_in(window, async move |this, cx| {
            let answer = sending
                .await
                .unwrap_or_else(|_| Err(FeedUnread::Failed(String::new())));
            this.update_in(cx, |this, window, cx| {
                if this.of != Some(viewer) {
                    return;
                }
                let look = Look::now(cx).clone();
                let said = match (what, &answer) {
                    (FeedPress::Heart, Ok(true)) => look.tr("home-liked"),
                    (FeedPress::Heart, Ok(false)) => look.tr("home-unliked"),
                    (FeedPress::Bookmark, Ok(true)) => look.tr("home-saved"),
                    (FeedPress::Bookmark, Ok(false)) => look.tr("home-unsaved"),
                    (FeedPress::Repost, Ok(true)) => look.tr("home-reposted"),
                    (FeedPress::Repost, Ok(false)) => look.tr("home-unreposted"),
                    (_, Err(FeedUnread::Paused(until))) => {
                        this.paused_until = *until;
                        unread_words(&FeedUnread::Paused(*until), &look)
                    }
                    (_, Err(FeedUnread::NoSession)) => look.tr("profile-no-session"),
                    (_, Err(later @ FeedUnread::Later(_))) => unread_words(later, &look),
                    (FeedPress::Heart, Err(_)) => look.tr("home-like-failed"),
                    (FeedPress::Bookmark, Err(_)) => look.tr("home-save-failed"),
                    (FeedPress::Repost, Err(_)) => look.tr("home-repost-failed"),
                };
                let failed = answer.is_err();
                let state = this.presses(what).entry(code.clone()).or_default();
                let next = state.answered(answer.as_ref().ok().copied().ok_or(()));
                cx.notify();
                this.shell
                    .update(cx, |shell, cx| {
                        if failed {
                            shell.tell(said, cx);
                        } else {
                            shell.announce(said, cx);
                        }
                    })
                    .ok();
                if let Some(wanted) = next {
                    this.send(what, viewer, code, wanted, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn keep(
        &mut self,
        code: String,
        folder: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(viewer) = self.of else {
            return false;
        };
        if self.keeping.contains(&code) || self.paused(crate::ui::now::of(cx)) {
            return false;
        }
        self.keeping.insert(code.clone());
        cx.notify();
        let saving = self.backend.keep_feed_post(code.clone(), folder, viewer);
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving
                .await
                .unwrap_or_else(|_| Err(FeedUnread::Failed(String::new())));
            this.update(cx, |this, cx| {
                this.keeping.remove(&code);
                cx.notify();
                if this.of != Some(viewer) {
                    return;
                }
                let look = Look::now(cx).clone();
                let said = match saved {
                    Ok(kept) => kept_words(&kept, &look),
                    Err(FeedUnread::Paused(until)) => {
                        this.paused_until = until;
                        unread_words(&FeedUnread::Paused(until), &look)
                    }
                    Err(FeedUnread::NoSession) => look.tr("profile-no-session"),
                    Err(_) => look.tr("stories-save-failed"),
                };
                this.shell.update(cx, |shell, cx| shell.tell(said, cx)).ok();
            })
            .ok();
        })
        .detach();
        true
    }
}

pub(crate) fn unread_words(why: &FeedUnread, look: &Look) -> String {
    match why {
        FeedUnread::NotYet => look.tr("home-feed-not-yet"),
        FeedUnread::Paused(Some(until)) => look.tr_with(
            "error-paused-until",
            &[(
                "time",
                &crate::ui::screens::words::clock_words(*until, look),
            )],
        ),
        FeedUnread::Paused(None) => look.tr("error-paused"),
        FeedUnread::Later(at) => look.tr_with(
            "home-repost-later",
            &[("time", &crate::ui::screens::words::clock_words(*at, look))],
        ),
        FeedUnread::NoSession => look.tr("profile-no-session"),
        FeedUnread::Failed(_) => look.tr("home-feed-failed"),
    }
}

pub(crate) fn kept_words(kept: &PostKept, look: &Look) -> String {
    let count = |count: usize| count.to_string();
    match kept {
        PostKept::One(Saved::Saved { name }) => look.tr_with("stories-saved", &[("name", name)]),
        PostKept::One(Saved::AlreadySaved { .. }) => look.tr("home-already-saved"),
        PostKept::Several(all) if all.failed > 0 => look.tr_with(
            "stories-saved-some",
            &[
                ("saved", &count(all.saved + all.already)),
                ("failed", &count(all.failed)),
            ],
        ),
        PostKept::Several(all) => look.tr_with(
            "stories-saved-all",
            &[("saved", &count(all.saved + all.already))],
        ),
    }
}

impl Shell {
    pub(crate) fn show_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(own) = self.active().map(|account| account.named.clone()) else {
            return;
        };
        if self.home.update(cx, |home, cx| home.shown(own, window, cx)) {
            self.engine_asked(cx);
        }
    }

    pub(crate) fn feed_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home.update(cx, |home, cx| home.try_again(window, cx));
        if self.home.read(cx).reads_first() {
            self.engine_asked(cx);
        }
    }

    pub(crate) fn press_feed_post(
        &mut self,
        what: FeedPress,
        code: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.home
            .update(cx, |home, cx| home.press(what, code, window, cx));
    }

    pub(crate) fn toggle_feed_menu(
        &mut self,
        code: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self
            .home
            .read(cx)
            .menu
            .as_ref()
            .map(|menu| menu.code.clone());
        if self.close_feed_menu(window, cx) && open.as_deref() == Some(code.as_str()) {
            return;
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.home.update(cx, |home, cx| {
            home.menu = Some(FeedMenu {
                code,
                since: std::time::Instant::now(),
                focus,
            });
            cx.notify();
        });
    }

    pub(crate) fn close_feed_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.home.update(cx, |home, cx| {
            cx.notify();
            home.menu.take()
        }) else {
            return false;
        };
        let back = self
            .home
            .update(cx, |home, cx| home.post_focus(&menu.code, cx));
        window.focus(&back, cx);
        true
    }

    pub(crate) fn feed_menu_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.home
            .read(cx)
            .menu
            .as_ref()
            .map(|menu| menu.focus.clone())
    }

    fn feed_address(&self, code: &str, cx: &App) -> Option<String> {
        let reel = self.home.read(cx).feed.read().is_some_and(|posts| {
            posts
                .iter()
                .any(|post| post.tile.code == code && post.tile.kind == TileKind::Reel)
        });
        crate::system::post_address(code, reel)
    }

    pub(crate) fn copy_feed_link(&mut self, code: &str, cx: &mut Context<Self>) {
        let Some(address) = self.feed_address(code, cx) else {
            return;
        };
        act!(cx, self.backend, AppAction::PostCopyLink);
        self.system.copy(&address, cx);
        let said = Look::now(cx).tr("reels-link-copied");
        self.tell(said, cx);
    }

    pub(crate) fn open_feed_post_in_browser(&mut self, code: &str, cx: &mut Context<Self>) {
        let Some(address) = self.feed_address(code, cx) else {
            return;
        };
        act!(cx, self.backend, AppAction::PostOpenInBrowser);
        self.system.open_url(&address, cx);
        let said = Look::now(cx).tr("profile-opened-browser");
        self.tell(said, cx);
    }

    pub(crate) fn keep_feed_post(
        &mut self,
        code: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.system.downloads() else {
            let button = Some(Look::now(cx).tr("save-here"));
            let choosing = self.system.choose_folder(button, cx);
            cx.spawn_in(window, async move |this, cx| {
                let Ok(Some(folder)) = choosing.await else {
                    return;
                };
                this.update_in(cx, |this, window, cx| {
                    this.keep_feed_post_in(code, folder, window, cx);
                })
                .ok();
            })
            .detach();
            return;
        };
        self.keep_feed_post_in(code, folder, window, cx);
    }

    fn keep_feed_post_in(
        &mut self,
        code: String,
        folder: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .home
            .update(cx, |home, cx| home.keep(code, folder, window, cx))
        {
            let look = Look::now(cx).clone();
            self.tell(look.tr("home-post-saving"), cx);
        }
    }

    pub(crate) fn forget_home(&mut self, cx: &mut Context<Self>) {
        if self.home.update(cx, |home, cx| home.forget(cx)) {
            self.engine_let_go(cx);
        }
    }

    pub(crate) fn open_a_tray_story(
        &mut self,
        pk: Pk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self.home.update(cx, |home, cx| {
            let viewer = home.of?;
            let entry = home
                .tray
                .read()?
                .iter()
                .find(|entry| entry.owner.pk == pk)?
                .clone();
            Some((
                entry,
                viewer,
                home.story_drawn(pk),
                home.story_focus(pk, cx),
            ))
        });
        let Some((entry, viewer, origin, back_to)) = found else {
            return;
        };
        act!(cx, self.backend, AppAction::OpenStory);
        self.open_stories_of(
            entry.owner,
            viewer,
            entry.picture,
            Vec::new(),
            Open::Stories,
            true,
            (origin, back_to),
            window,
            cx,
        );
    }

    pub(crate) fn open_a_feed_post(
        &mut self,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self.home.update(cx, |home, cx| {
            let viewer = home.of?;
            let post = home
                .feed
                .read()?
                .iter()
                .find(|post| post.tile.code == code)?
                .clone();
            Some((post, viewer, home.post_focus(code, cx)))
        });
        let Some((post, viewer, back_to)) = found else {
            return;
        };
        let look = Look::now(cx).clone();
        let tab = if post.tile.kind == TileKind::Reel {
            Tab::Reels
        } else {
            Tab::Posts
        };
        let opening = Opening {
            tile: post.tile,
            tab,
            who: post.owner,
            viewer,
            picture: post.owner_picture,
            back_to,
            muted: self.reels_muted,
            reduce_motion: look.settings.reduce_motion,
            visible: self.window_visible,
            visit: self.post_visit + 1,
            from_home: true,
        };
        self.open_post_with(opening, window, cx);
    }

    pub(crate) fn open_a_feed_profile(
        &mut self,
        who: Named,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_profile(who, window, cx);
    }

    pub(crate) fn open_own_set(
        &mut self,
        owner: Named,
        set: snob_core::sets::ScanSet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        act!(cx, self.backend, AppAction::OpenSet, set = set.as_str());
        self.happened(
            crate::state::flow::Event::OpenSet { owner, set },
            window,
            cx,
        );
    }
}
