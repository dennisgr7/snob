//! Home's design 1 as [`HomeFeed`] keeps it between two frames: the stories
//! tray and the home feed, read once for the account in use and a page at a
//! time after the first as the person nears its end, a post's heart, its
//! save (Instagram's bookmark) and a copy kept, the own profile's counts as
//! its cache kept them, and the few automations the summary names.
//!
//! **The tray and the feed are read once an account**, when Home is first
//! shown for it, the feed after the tray since both are one page, and kept
//! while the app runs: Home shown again sends nothing. **Nothing else here sends anything**: the profile is the cache's
//! (`ProfileBackend::profile_kept`) and the automations are files, both read
//! again each time Home is shown. **A like, a save or a repost goes out only
//! from a press of its heart, its bookmark or its repost**, one at a time a
//! post ([`HeartState`]), a repost once the person said yes to its question,
//! and nothing here marks a story as seen: a story pressed opens the story
//! viewer, which may with Incognito off (`seen_here` colors its ring after),
//! a post its viewer. **The bookmark and the repost know only this run's
//! presses**: no read says whether a post is saved or reposted, so both start
//! unpressed.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Bounds, Context, FocusHandle, Pixels, WeakEntity, Window};
use snob_core::telemetry::AppAction;
use snob_core::{Epoch, Pk};
use snob_engine::actions::writes::like::HeartState;
use snob_engine::api::CancelToken;
use tokio::sync::watch;

use super::Shell;
use super::post::Opening;
use crate::backend::feed::{FeedPost, FeedUnread, Saved, TrayEntry};
use crate::backend::stories::Open;
use crate::backend::{Backend, Cursor, Profile, TileKind};
use crate::state::flow::Named;
use crate::state::home::{self as design, AutomationFacts, AutomationLine};
use crate::state::profile::{self, Tab};
use crate::ui::input::act;
use crate::ui::look::Look;

/// What a press on a post of the feed is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FeedPress {
    /// Its heart: a like, or its undo.
    Heart,
    /// Its bookmark: a save, or its undo.
    Bookmark,
    /// Its repost to the followers, once asked, or its undo.
    Repost,
}

/// The question a repost asks before anything is sent: **only a yes
/// reposts**.
pub(crate) struct RepostQuestion {
    /// The post, by its code.
    pub code: String,
    /// Whose post it is.
    pub owner: Named,
    pub focus: FocusHandle,
    /// The answer focus starts on: the one that sends nothing.
    pub cancel: FocusHandle,
    pub from: Option<FocusHandle>,
}

/// What was read of the tray or the feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Load<T> {
    Reading,
    Read(T),
    /// The engine cannot read it yet: Home shows its summary alone.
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

/// What the frame before measured of the feed's scroll, and of what.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FeedMeasured {
    pub posts: usize,
    pub window: gpui_kit::Size<Pixels>,
    pub text_scale: f32,
    pub stacked: bool,
}

/// What a frame of Home knows of whether the feed's next page is due.
pub(crate) struct FeedDue {
    /// How far the panel is scrolled, how tall all of it is, how much shows.
    pub sizes: (f32, f32, f32),
    pub measured: FeedMeasured,
    pub settled: bool,
    pub held_back: bool,
    pub at_rest: bool,
}

/// How the feed reads on past its first page. **The cursor stays in
/// [`HomeFeed::next`]** until a page comes, so a page failed is asked again
/// from where it was.
#[derive(Default)]
pub(crate) struct Further {
    /// The page on its way: which ask, and what stops it.
    reading: Option<(u64, CancelToken)>,
    pub resting_until: Option<Epoch>,
    /// Why the last page was not read, until somebody asks again.
    pub failed: Option<FeedUnread>,
    measured: Option<FeedMeasured>,
}

impl Further {
    pub(crate) fn is_reading(&self) -> bool {
        self.reading.is_some()
    }
}

/// Home's tray, feed and summary, for the account in use.
pub(crate) struct HomeFeed {
    backend: Arc<dyn Backend>,
    shell: WeakEntity<Shell>,
    /// The account all of it is of.
    of: Option<Pk>,
    pub tray: Load<Vec<TrayEntry>>,
    pub feed: Load<Vec<FeedPost>>,
    /// Where the feed reads on.
    pub next: Option<Cursor>,
    pub further: Further,
    asks: u64,
    pub hearts: HashMap<String, HeartState>,
    /// Each post's bookmark, as this run's presses left it.
    pub bookmarks: HashMap<String, HeartState>,
    /// Each post's repost, as this run's presses left it.
    pub reposts: HashMap<String, HeartState>,
    /// The question a repost asks, while it is open.
    pub repost_question: Option<RepostQuestion>,
    /// Until when Instagram asked for a pause, as a like's or a save's
    /// answer said: both are unavailable until then.
    pub paused_until: Option<Epoch>,
    /// The posts whose copy is being kept.
    pub keeping: HashSet<String>,
    /// The account in use's profile, as its cache kept it.
    pub profile: Option<Profile>,
    /// What the summary says of the automations, once read.
    pub automations: Option<Vec<AutomationLine>>,
    /// Stops the tray's and the first page's reads: Home left before they
    /// answered, or another account.
    first_stop: CancelToken,
    /// Stops the rings' pictures being fetched for the account before.
    rings_stop: CancelToken,
    /// Each story's and each post's focus, and where each story was drawn:
    /// where focus goes back and the viewer grows from.
    story_focus: HashMap<Pk, FocusHandle>,
    story_drawn: HashMap<Pk, Rc<Cell<Bounds<Pixels>>>>,
    post_focus: HashMap<String, FocusHandle>,
}

impl HomeFeed {
    /// Every story `owner` has up was marked seen by the story viewer: its
    /// ring loses its color here, as Instagram's would. Nothing is read.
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
            repost_question: None,
            paused_until: None,
            keeping: HashSet::new(),
            profile: None,
            automations: None,
            first_stop: CancelToken::default(),
            rings_stop: CancelToken::default(),
            story_focus: HashMap::new(),
            story_drawn: HashMap::new(),
            post_focus: HashMap::new(),
        }
    }

    /// The focus of the story of `pk`, made the first time it is drawn.
    pub(crate) fn story_focus(&mut self, pk: Pk, cx: &mut Context<Self>) -> FocusHandle {
        self.story_focus
            .entry(pk)
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Where the story of `pk` is drawn.
    pub(crate) fn story_drawn(&mut self, pk: Pk) -> Rc<Cell<Bounds<Pixels>>> {
        Rc::clone(self.story_drawn.entry(pk).or_default())
    }

    /// The focus of the post `code`, made the first time it is drawn.
    pub(crate) fn post_focus(&mut self, code: &str, cx: &mut Context<Self>) -> FocusHandle {
        self.post_focus
            .entry(code.to_string())
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Whether the feed's left column has anything to show: a tray or a
    /// feed read, or one being read. Otherwise Home is its summary alone.
    pub(crate) fn shows_the_feed(&self) -> bool {
        let no_tray = match &self.tray {
            Load::Read(entries) => entries.is_empty(),
            Load::Reading => false,
            Load::NotYet | Load::Failed(_) => true,
        };
        !(no_tray && matches!(self.feed, Load::NotYet))
    }

    /// Everything of the account before let go of: another is in use, or
    /// nobody.
    pub(crate) fn forget(&mut self, cx: &mut Context<Self>) {
        if let Some((_, stop)) = self.further.reading.take() {
            stop.cancel();
        }
        self.first_stop.cancel();
        self.rings_stop.cancel();
        let (backend, shell) = (Arc::clone(&self.backend), self.shell.clone());
        *self = Self::new(backend, shell);
        cx.notify();
    }

    /// Home left with its tray or its first page still being read: both
    /// are let go of, so the engine is free for the screen shown, and read
    /// again when Home is shown next.
    pub(crate) fn left(&mut self, cx: &mut Context<Self>) {
        if matches!(self.tray, Load::Reading) || matches!(self.feed, Load::Reading) {
            self.forget(cx);
        }
    }

    /// Home is shown for `own`, the account in use: the tray and the feed
    /// read the first time for it, the profile and the automations each
    /// time, from files. **The band is not told the engine was asked**:
    /// while the engine cannot read the feed it answers at once, without
    /// its browser; the answer says when it went through it.
    pub(crate) fn shown(&mut self, own: Named, window: &mut Window, cx: &mut Context<Self>) {
        let viewer = own.pk;
        if self.of != Some(viewer) {
            self.forget(cx);
            self.of = Some(viewer);
            // The two are read off one page: one after the other, as the
            // engine asks, so the page is loaded once.
            self.read_the_tray(viewer, window, cx);
        }
        self.read_the_profile(own, cx);
        self.read_the_automations(cx);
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
                cx.notify();
                this.read_the_first_page(viewer, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// The rings' pictures not on disk yet, through the app's way of
    /// fetching an account's small picture: each comes in as it is kept.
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
            // An answer of "not yet" did not go through the browser.
            let through = !matches!(read, Err(FeedUnread::NotYet));
            let said = this
                .update(cx, |this, cx| {
                    if this.of != Some(viewer) {
                        return None;
                    }
                    let said = this.first_page_came(read, cx);
                    // The rings' pictures after the page, one thing at a
                    // time; none while Instagram asks for a pause.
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

    /// The first page came, or did not: what is said of it, and whether
    /// Instagram asked for a pause.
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

    /// "Try again" under a feed that could not be read, or a page past the
    /// first: the same page asked for again.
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

    /// On a frame of Home, from what the frame before measured: asks for the
    /// feed's next page when `state::profile::reads_on` says it is due,
    /// right after this frame, as a profile's tab does.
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

    /// Reads the page `after` points at. **The engine sets the pace**: Home
    /// says that it reads, and until when it rests when the engine says so.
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

    /// A page past the first came, or did not: its posts go after the
    /// others, or the feed says it was not read and waits for "Try again".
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
                        // A post the page before had is not shown twice.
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
                    look.tr("home-feed-more-failed"),
                    matches!(why, FeedUnread::Paused(_)),
                ));
                self.further.failed = Some(why);
            }
            None => self.further.failed = Some(FeedUnread::Failed(String::new())),
        }
        cx.notify();
        said
    }

    /// The account in use's profile, as its cache kept it: **nothing sent**.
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

    /// The automations, each with its newest run, when it is next due and
    /// what its run going reads: **all from files**.
    fn read_the_automations(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let reading = backend.automations();
        cx.spawn(async move |this, cx| {
            let Ok(all) = reading.await else {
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

    /// Whether a like, a save and a repost are unavailable at `now`:
    /// Instagram asked for a pause that has not ended.
    pub(crate) fn paused(&self, now: Epoch) -> bool {
        self.paused_until.is_some_and(|until| until > now)
    }

    /// A press of the heart, the repost or the bookmark of the post `code`:
    /// **the one way a like, a repost or a save is sent**, one at a time a
    /// post and a press. A repost asks first ([`Self::repost_confirmed`]);
    /// taking it back does not.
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
        let reposting = what == FeedPress::Repost
            && !self.reposts.get(&code).copied().unwrap_or_default().shows();
        if reposting {
            let Some(owner) = self
                .feed
                .read()
                .and_then(|posts| posts.iter().find(|post| post.tile.code == code))
                .map(|post| post.owner.clone())
            else {
                return;
            };
            let from = window.focused(cx);
            let (focus, cancel) = (cx.focus_handle(), cx.focus_handle());
            window.focus(&cancel, cx);
            self.repost_question = Some(RepostQuestion {
                code,
                owner,
                focus,
                cancel,
                from,
            });
            cx.notify();
            return;
        }
        self.pressed(what, code, window, cx);
    }

    /// The answer to a repost's question was yes: it is sent.
    pub(crate) fn repost_confirmed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.repost_question.take() else {
            return;
        };
        if let Some(from) = &asked.from {
            window.focus(from, cx);
        }
        self.pressed(FeedPress::Repost, asked.code, window, cx);
    }

    /// The answer to a repost's question was no: nothing is sent.
    pub(crate) fn keep_from_reposting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(asked) = self.repost_question.take() {
            if let Some(from) = asked.from {
                window.focus(&from, cx);
            }
            cx.notify();
        }
    }

    /// A press that is sent, `what` of the post `code`.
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
                let state = this.presses(what).entry(code.clone()).or_default();
                let next = state.answered(answer.as_ref().ok().copied().ok_or(()));
                cx.notify();
                this.shell
                    .update(cx, |shell, cx| shell.announce(said, cx))
                    .ok();
                if let Some(wanted) = next {
                    this.send(what, viewer, code, wanted, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Keeps the files of the post `code` in `folder`, the system's
    /// downloads.
    pub(crate) fn keep(
        &mut self,
        code: String,
        folder: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(viewer) = self.of else {
            return;
        };
        if self.keeping.contains(&code) {
            return;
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
                let look = Look::now(cx).clone();
                let said = match saved {
                    Ok(Saved::Saved { name }) => look.tr_with("stories-saved", &[("name", &name)]),
                    Ok(Saved::AlreadySaved { .. }) => look.tr("home-already-saved"),
                    Err(FeedUnread::NotYet) => look.tr("home-save-not-yet"),
                    Err(FeedUnread::Paused(until)) => {
                        unread_words(&FeedUnread::Paused(until), &look)
                    }
                    Err(_) => look.tr("stories-save-failed"),
                };
                this.shell
                    .update(cx, |shell, cx| shell.announce(said, cx))
                    .ok();
            })
            .ok();
        })
        .detach();
    }
}

/// Why the feed, a page of it or a like was not read or sent, in the app's
/// own words: **never the engine's sentence**.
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

impl Shell {
    /// Home is shown: its tray and feed read the first time for the account
    /// in use, its summary's profile and automations from files.
    pub(crate) fn show_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(own) = self.active().map(|account| account.named.clone()) else {
            return;
        };
        self.home.update(cx, |home, cx| home.shown(own, window, cx));
    }

    /// "Try again" under Home's feed, or under a page of it past the first.
    pub(crate) fn feed_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home.update(cx, |home, cx| home.try_again(window, cx));
    }

    /// A press of the heart, the repost or the bookmark of the feed's post
    /// `code`.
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

    /// "Repost" in the question a repost asks: it is sent.
    pub(crate) fn repost_the_post(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home
            .update(cx, |home, cx| home.repost_confirmed(window, cx));
    }

    /// "Cancel" in the question a repost asks, or it closed: nothing is
    /// sent.
    pub(crate) fn keep_from_reposting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home
            .update(cx, |home, cx| home.keep_from_reposting(window, cx));
    }

    /// A press of the download of the feed's post `code`: its files kept in
    /// the system's downloads, or why not.
    pub(crate) fn keep_feed_post(
        &mut self,
        code: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.system.downloads() else {
            let look = Look::now(cx).clone();
            self.announce(look.tr("reels-no-downloads"), cx);
            return;
        };
        self.home
            .update(cx, |home, cx| home.keep(code, folder, window, cx));
    }

    /// Let go of the tray and the feed: nobody is signed in, or another
    /// account is in use.
    pub(crate) fn forget_home(&mut self, cx: &mut Context<Self>) {
        self.home.update(cx, |home, cx| home.forget(cx));
    }

    /// A press on the story of `pk` in Home's tray: the story viewer opens
    /// on what the account has up, **one request**; what it shows is marked
    /// seen only with Incognito off.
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

    /// A press on the post `code` of Home's feed, or on its comments: the
    /// post viewer opens over Home, its card's focus where focus goes back.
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
            looked_at: window.is_window_active(),
            visit: self.post_visit + 1,
            from_home: true,
        };
        self.open_post_with(opening, window, cx);
    }

    /// A press on an account of Home's feed: its profile.
    pub(crate) fn open_a_feed_profile(
        &mut self,
        who: Named,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_profile(who, window, cx);
    }

    /// A count of Home's last scan: its set opened, read from what is
    /// stored, **nothing sent**.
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

    /// Home's Scan: the account in use's scan, its cost read first and its
    /// question asked as the profile's Scan asks it.
    pub(crate) fn scan_from_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scans
            .update(cx, |scans, cx| scans.press_scan_of_the_own(window, cx));
    }
}
