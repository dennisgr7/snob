//! The app as one view: the flow's screen inside the frame, what the band
//! says, the accounts, and everything that happens to them. **A screen never
//! calls the engine or the system**: it says what the person did
//! ([`Shell::happened`] and the few methods beside it), and what follows is
//! decided by the flow (`state::flow`) and done here, off the window's
//! thread.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, FocusHandle, ImgResourceLoader, PowerMode, Resource,
    ScrollHandle, SharedString, Subscription, Window, point, px,
};
use snob_core::secret::Secret;
use snob_core::telemetry as recorded;
use snob_core::{Epoch, Pk};
use snob_engine::accounts::login::Failure;
use snob_engine::api::CancelToken;
use tokio::sync::watch;

use super::look::{Backdrop, Look};
use super::parts;
use super::{frame, screens};
use crate::backend::{Account, Backend, Loaded, SessionCheck, SessionChecked, SignIn};
use crate::state::automations::Introduced;
use crate::state::commands::{self, Command};
use crate::state::flow::{
    self, Effect, Event, Flow, Found, Method, Named, Place, Progress, Screen, Update,
};
use crate::state::frame::{self as shape, Icon, Morph, Pill, SECTIONS};
use crate::state::frames::FrameMeter;
use crate::state::paste::{self, Field};
use crate::state::rest::{self, Rest};
use crate::state::status::{self, Band, Status};
use crate::state::updates::{Fetch, Looked, Press, Stand, Updates};
use crate::system::{self, System};
use crate::theme::motion;
use crate::ui::input::act;
use snob_core::telemetry::AppAction;

mod follow;
mod home;
mod pages;
mod post;
mod reels;
mod scanning;
mod settings;
mod stories;
mod tiles;

pub(crate) use follow::button_of as follow_button;
pub(crate) use home::{FeedDue, FeedMeasured, FeedPress, Load, unread_words};
pub(crate) use pages::{
    Further, Measured, Pages, PictureDrawn, PopupKind, ProfilePage, ReadDue, TabRead, eased,
    viewer_fit,
};
pub use pages::{PeopleList, Results, moving};
pub(crate) use post::{PostPage, column_of, paused_words, placed};
pub(crate) use reels::ReelsPage;
pub(crate) use scanning::{ScanRow, not_started_words};
pub(crate) use settings::{ClientsSaid, Done, KeyAsk, McpSaid, SettingsPage, TelemetrySaid};
pub(crate) use stories::{StoriesPage, card_place, column_in, place_of, stage};

/// How long the window rests before where it is gets remembered: a drag
/// says it moved many times a second.
const SETTLED_AFTER: Duration = Duration::from_millis(500);

/// How often an app left open asks the backend about the session, which
/// asks Instagram once a day at most (`prefs::CHECKED_FOR_SECS`).
const SESSION_ASKED_EVERY: Duration = Duration::from_secs(60 * 60);

/// How often an app left open asks again whether a newer version is out:
/// the day's check a command makes.
const UPDATE_ASKED_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// Where the screen shown is in its coming and going.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phase {
    /// From 0, not there, to 1, there.
    pub presence: f32,
    /// How far under its place it still is, in logical pixels.
    pub rise: f32,
    /// Its scale beside 1.
    pub scale: f32,
}

impl Phase {
    pub const THERE: Self = Self {
        presence: 1.0,
        rise: 0.0,
        scale: 1.0,
    };
}

/// The frame as it is drawn on this frame: how open, how far each of the
/// rail's icons has come in, and where the selection is.
pub(crate) struct FrameNow {
    pub openness: f32,
    pub icons: [Icon; SECTIONS],
    /// The sections on the rail, in its order: the first `places.len()` of
    /// `icons` are theirs.
    pub places: &'static [Place],
    pub pill: Option<Pill>,
    /// The section the app is in, whose button is the one chosen.
    pub selected: Option<usize>,
}

/// The field a session ID is pasted into, for as long as its screen is
/// shown. **Gone with the screen, and what was in it with it.**
pub(crate) struct PasteForm {
    pub input: Entity<InputState>,
    /// Whether the person asked to see what is in the field.
    pub revealed: bool,
    /// What the field was judged to hold: nothing yet while the person is
    /// still typing.
    pub judged: Option<Field>,
    /// Whether Instagram is being asked about it.
    pub checking: bool,
    /// How many times the field changed.
    edits: usize,
    /// Whether the change under way is a paste, which is judged at once.
    pasting: bool,
    /// The browsers the session can be said to come from: not known until
    /// the backend has looked.
    pub browsers: Option<Vec<String>>,
    /// Which of them it is said to come from.
    pub browser: usize,
    /// Whether the list of them is open.
    pub choosing: bool,
    /// The field that opens the list, where focus goes back when it closes.
    pub browser_field: FocusHandle,
    _watching: Subscription,
}

/// The command palette, while it is open.
pub(crate) struct Palette {
    pub input: Entity<InputState>,
    /// Which of the commands listed Enter does.
    pub selected: usize,
    /// What keeps focus inside it.
    pub focus: FocusHandle,
    /// What its list is scrolled by, so the row chosen stays in sight.
    pub list: ScrollHandle,
    /// Where focus was, and returns when it closes.
    back_to: Option<FocusHandle>,
    _watching: Subscription,
}

/// The account's menu, while it is open.
pub(crate) struct AccountMenu {
    /// What keeps focus inside it.
    pub focus: FocusHandle,
    /// Since when the other accounts are listed, once they are.
    pub switching: Option<Instant>,
    /// What scrolls when the window is too low for it whole.
    pub scroll: ScrollHandle,
}

/// The question signing out asks first, while it is asked.
pub(crate) struct SigningOut {
    pub account: Named,
    pub focus: FocusHandle,
    /// The answer focus starts on: the one that changes nothing.
    pub cancel: FocusHandle,
    /// The code a yes before this one failed under: it was not signed out.
    pub failed: Option<String>,
}

/// A screen as the log names it: which one, and nothing of what is on it.
fn name(screen: &Screen) -> &'static str {
    match screen {
        Screen::Splash => "splash",
        Screen::Start { .. } => "start",
        Screen::Updating { .. } => "updating",
        Screen::Browser => "browser",
        Screen::Paste => "paste",
        Screen::Failed { .. } => "failed",
        Screen::Welcome(_) => "welcome",
        Screen::Home => "home",
        Screen::Search => "search",
        Screen::Reels => "reels",
        Screen::Automations => "automations",
        Screen::Profile(_) => "profile",
        Screen::People { .. } => "people",
        Screen::Scan { .. } => "scan",
    }
}

/// What happened, as the log names it.
fn event_name(event: &Event) -> &'static str {
    match event {
        Event::Loaded { .. } => "loaded",
        Event::Chose(Method::Browser) => "chose_browser",
        Event::Chose(Method::Paste) => "chose_paste",
        Event::Checked(_) => "update_checked",
        Event::Downloaded(_) => "update_progress",
        Event::Staged => "update_staged",
        Event::UpdateFailed => "update_failed",
        Event::SignedIn(_) => "signed_in",
        Event::GaveUp => "gave_up",
        Event::Failed { .. } => "sign_in_failed",
        Event::Retry => "retry",
        Event::Back => "back",
        Event::Welcomed => "welcomed",
        Event::Go(_) => "go",
        Event::AddAccount => "add_account",
        Event::SignedOut { .. } => "signed_out",
        Event::Expired(_) => "session_expired",
        Event::OpenProfile(_) => "open_profile",
        Event::OpenList { .. } => "open_list",
        Event::OpenSet { .. } => "open_set",
    }
}

/// The app.
pub struct Shell {
    backend: Arc<dyn Backend>,
    pub(crate) system: Rc<dyn System>,
    flow: Flow,
    band: Band,
    /// When a read through the engine's browser was last answered: what the
    /// band's [`Status::Starting`] is said from.
    engine_answered: Option<Instant>,
    /// Whether the app has rested since: a browser nobody waits on is closed
    /// sooner (`snob_engine::browser::IDLE_UNATTENDED`).
    rested_since_answered: bool,
    accounts: Vec<Account>,
    /// The screen drawn: the flow's, once the one before it has left.
    shown: Screen,
    /// When the screen shown was first drawn: **its coming in is timed from
    /// its first frame**, however long that one took, so it is always seen.
    entered: Cell<Option<Instant>>,
    leaving: Option<Instant>,
    /// Where focus goes when a screen comes in: its title.
    pub(crate) title: FocusHandle,
    pub(crate) scroll: ScrollHandle,
    /// What the window was last asked to be laid on: GPUI does not say.
    pub(crate) backdrop: Backdrop,
    /// The light the band takes from the pictures a screen says may go
    /// under it (`ui::glow`).
    pub glow: super::glow::Glow,
    /// What stops the login window that is open.
    browser: Option<CancelToken>,
    /// Which sign-in is the one whose answer counts: an answer to one the
    /// person left is not acted on.
    attempt: usize,
    /// How many times the window was moved or resized.
    moved: usize,
    /// Where it settled last, so the same place is told once.
    settled: crate::state::telemetry::Settled,
    /// The account whose expired session the sign-in under way renews.
    renewing: Option<Pk>,
    /// Until when Instagram asked to wait, when the failure shown said so.
    pub(crate) failed_until: Option<Epoch>,
    pub(crate) details_open: bool,
    /// What a screen reader was last told.
    pub announced: SharedString,
    /// Something said once, under the screen's title: an update that failed.
    pub(crate) notice: Option<SharedString>,
    /// The report of a crash nobody has been shown yet.
    pub(crate) crash: Option<String>,
    /// Whether the notice of what snob records is still to be read here.
    pub(crate) telemetry_notice: bool,
    /// The export offered after a failure or a crash, while it is.
    pub(crate) export_offer: Option<recorded::OfferAfter>,
    /// What keeps focus inside the question offering it, and the answer
    /// focus starts on: "Not now", which writes nothing.
    pub(crate) offer_trap: FocusHandle,
    pub(crate) offer_not_now: FocusHandle,
    /// Whether the offered export is being written.
    pub(crate) exporting_after_failure: bool,
    /// Whether the person answered an offer in this run: one raised later
    /// is taken as shown.
    offer_answered: bool,
    /// Whether starting with the system is offered now, after a first
    /// automation with a schedule was saved.
    pub(crate) start_offer: bool,
    /// What keeps focus inside that question, and the answer focus starts
    /// on: "Not now", which changes nothing.
    pub(crate) start_offer_trap: FocusHandle,
    pub(crate) start_offer_later: FocusHandle,
    /// Whether the offers raised in this process are listened to.
    watching_offers: bool,
    pub(crate) paste: Option<PasteForm>,
    /// The settings, while they are open over the screen shown.
    pub(crate) settings: Option<Entity<settings::SettingsPage>>,
    _settings_obs: Option<Subscription>,
    /// What is being cleared or deleted, for one account or with `None` for
    /// all of them. **The shell's, not the settings'**: it runs on in the
    /// backend whatever screen is shown, and the settings opened again show
    /// it running.
    pub(crate) storage_work: Option<Option<Pk>>,
    /// What the last of it did, and for whom.
    pub(crate) storage_done: Option<(Option<Pk>, Done)>,
    pub(crate) menu: Option<AccountMenu>,
    pub(crate) palette: Option<Palette>,
    /// What opens the menu, and where focus returns when it closes.
    pub(crate) account_button: FocusHandle,
    pub(crate) signing_out: Option<SigningOut>,
    /// Whether the report of the last crash is unfolded.
    pub(crate) crash_open: bool,
    /// Whether the app rests (`state::rest`), and when anything last moved:
    /// a frame drawn, the window looked at or away from. By the executor's
    /// clock, which a test moves.
    rest: Rest,
    stirred: Instant,
    /// How often frames come while something moves (`state::frames`),
    /// and what the last one was drawn in.
    frames: FrameMeter,
    drawn_in: Option<DrawnIn>,
    /// The meter's summaries summed for the recorder, a run at a time.
    frames_sum: crate::state::telemetry::FramesSum,
    /// The area in sight's scrolling, and whether a look at its gesture
    /// resting is on its way.
    scrolling: crate::state::telemetry::Scrolling,
    scroll_looking: bool,
    /// Whether a look at the rest is already on its way.
    looking: bool,
    /// Every account picture asked for, and how far each has come in on
    /// this frame.
    pictures: HashMap<PathBuf, Picture>,
    pictures_in: crate::ui::parts::Shown,
    /// The frame's shape and its way between them (`state::frame`), since
    /// when, by the executor's clock.
    frame: Morph,
    frame_since: Instant,
    /// The rail's selection: the section it left, the one it is going to,
    /// and since when.
    pill: (Option<usize>, Option<usize>, Instant),
    /// The automations section while it is shown (`ui::automations`).
    pub(crate) automations: Option<Entity<super::automations::AutomationsPage>>,
    _automations_obs: Option<Subscription>,
    pub(crate) automations_editing: bool,
    pub(crate) automations_open: bool,
    /// What a notification pressed is about, kept until there is a
    /// signed-in screen to open it on: a window opened by the press itself
    /// is still reading who is signed in.
    asked_to_open: Option<system::Notice>,
    /// The accounts that went past the automations' introduction.
    pub(crate) introduced: Introduced,
    /// What is asked of the backend to keep automations, one at a time.
    pub(crate) automation_saves: crate::state::editing::Saves,
    /// The profiles and lists the way back holds, and what is open over
    /// them (`pages`).
    pub(crate) pages: Pages,
    /// The scans of the account in use (`scanning`): **the shell's**, as
    /// their jobs go on whatever screen is shown.
    pub(crate) scans: Entity<scanning::ScanTracker>,
    _scans_obs: Subscription,
    /// Home's tray, feed and summary (`home::HomeFeed`).
    pub(crate) home: Entity<home::HomeFeed>,
    _home_obs: Subscription,
    /// The Reels section while it is shown (`reels`).
    pub(crate) reels: Option<Entity<reels::ReelsPage>>,
    _reels_obs: Option<Subscription>,
    reels_visit: u64,
    /// Remembered mute state for Reels (`state::prefs::Prefs::reels_muted`).
    reels_muted: bool,
    /// The story viewer while it is open over a profile (`stories`).
    pub(crate) stories: Option<Entity<stories::StoriesPage>>,
    _stories_obs: Option<Subscription>,
    stories_visit: u64,
    /// What the viewer closed leaves on its way back to the page.
    pub(crate) stories_leaving: Option<stories::StoriesLeaving>,
    /// Whether stories go on by themselves
    /// (`state::prefs::Prefs::stories_advance`).
    stories_advance: bool,
    /// The post viewer while it is open over a profile (`post`).
    pub(crate) post: Option<Entity<post::PostPage>>,
    _post_obs: Option<Subscription>,
    post_visit: u64,
    /// Whether the startup update check was skipped because the system was
    /// offline and should run once when connectivity returns.
    update_check_deferred: bool,
    /// The account the window opened signed in as, while its browser was
    /// not started for it yet: the next check of its session starts it
    /// (`SessionCheck::Opening`), the one made as the window opens, or the
    /// first once there is a network. **Let go of when the account in use
    /// changes or signs out**, so no load of Instagram follows a later
    /// sign-in.
    browser_to_start: Option<Pk>,
    /// What the person's own check for a newer version answered, and how
    /// far fetching one has come: what the settings' row says of it.
    updates: Updates,
    /// Whether the window is currently visible (`system::Event::Visible`).
    window_visible: bool,
    /// What hears the keys typed, for how a control was reached.
    _keys: Subscription,
}

impl Shell {
    pub fn new(
        backend: Arc<dyn Backend>,
        system: Rc<dyn System>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let started = Instant::now();
        let title = cx.focus_handle();
        window.focus(&title, cx);

        let mut band = Band::default();
        if system.online() == Some(false) {
            band.set(Status::Offline);
        }

        let loading = backend.load();
        cx.spawn_in(window, async move |this, cx| {
            let loaded = loading.await;
            let left = motion::SPLASH_AT_LEAST.saturating_sub(started.elapsed());
            cx.background_executor().timer(left).await;
            this.update_in(cx, |this, window, cx| match loaded {
                Ok(loaded) => this.loaded(loaded, window, cx),
                Err(_) => tracing::error!("the app could not read what is on this computer"),
            })
            .ok();
        })
        .detach();

        // The check starts under the splash, so a method chosen later finds
        // it answered. **No network is said, no check is made.**
        let update_check_deferred = system.online() == Some(false);
        if update_check_deferred {
            tracing::info!(why = "offline", "the update check was skipped");
        }
        let checking = (!update_check_deferred).then(|| backend.check_for_update());
        cx.spawn_in(window, async move |this, cx| {
            let update = match checking {
                Some(checking) => checking.await.unwrap_or(Update::None),
                None => Update::None,
            };
            this.update_in(cx, |this, window, cx| {
                tracing::info!(?update, "the update check answered");
                this.happened(Event::Checked(update), window, cx);
            })
            .ok();
        })
        .detach();

        let mut heard = system.events();
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = heard.recv().await {
                let told = this.update_in(cx, |this, window, cx| {
                    this.system_said(event, window, cx);
                });
                if told.is_err() {
                    break;
                }
            }
        })
        .detach();

        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(UPDATE_ASKED_EVERY).await;
                let Ok(checking) = this.update_in(cx, |this, _, _| this.backend.check_for_update())
                else {
                    break;
                };
                let update = checking.await.unwrap_or(Update::None);
                let told = this.update_in(cx, |this, window, cx| {
                    this.happened(Event::Checked(update), window, cx);
                });
                if told.is_err() {
                    break;
                }
            }
        })
        .detach();

        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(SESSION_ASKED_EVERY).await;
                let asked = this.update_in(cx, |this, window, cx| {
                    this.check_the_session(window, cx);
                });
                if asked.is_err() {
                    break;
                }
            }
        })
        .detach();

        // Looked at again: the command line may have signed somebody in or
        // out meanwhile.
        cx.observe_window_activation(window, |this, window, cx| {
            this.backend.record(recorded::Event::Window {
                what: if window.is_window_active() {
                    recorded::WindowEvent::Focused
                } else {
                    recorded::WindowEvent::Unfocused
                },
            });
            this.stirred = cx.background_executor().now();
            this.judge_the_rest(window, cx);
            if window.is_window_active() {
                this.look_again(window, cx);
                this.look_at_the_runs_again(window, cx);
            }
            // What waits on the window being looked at: an automation's
            // runs read again, and a profile's posts read on.
            if this.automations.is_some() || this.profile_page().is_some() {
                cx.notify();
            }
        })
        .detach();

        // A control that leaves the screen with focus, as a row of a list
        // scrolled out of sight, leaves the keys nowhere: Tab and Escape are
        // bound under the window's root, which a key starts from only while
        // something drawn has focus. **Focus goes back to the title.**
        cx.on_focus_lost(window, |this, window, cx| {
            window.focus(&this.title, cx);
        })
        .detach();

        // Where the window is, remembered once it has stopped moving.
        cx.observe_window_bounds(window, |this, window, cx| {
            this.moved += 1;
            let moved = this.moved;
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(SETTLED_AFTER).await;
                this.update_in(cx, |this, window, _| {
                    if this.moved == moved {
                        this.window_settled(window);
                    }
                })
                .ok();
            })
            .detach();
        })
        .detach();

        let shell = cx.entity().downgrade();
        let scans =
            cx.new(|cx| scanning::ScanTracker::new(Arc::clone(&backend), shell.clone(), cx));
        let _scans_obs = cx.observe(&scans, |_, _, cx| cx.notify());
        let home = cx.new(|_| home::HomeFeed::new(Arc::clone(&backend), shell));
        let _home_obs = cx.observe(&home, |_, _, cx| cx.notify());

        tracing::info!(screen = "splash", "screen");
        record_what_the_window_is_on(&*backend, window, cx);
        Self {
            backend,
            system,
            flow: Flow::default(),
            band,
            engine_answered: None,
            rested_since_answered: false,
            accounts: Vec::new(),
            shown: Screen::Splash,
            entered: Cell::new(Some(started)),
            leaving: None,
            title,
            scroll: ScrollHandle::new(),
            // What the window was opened on (`window::open`).
            backdrop: Look::now(cx).backdrop(),
            glow: super::glow::Glow::default(),
            browser: None,
            attempt: 0,
            moved: 0,
            settled: crate::state::telemetry::Settled::default(),
            renewing: None,
            failed_until: None,
            details_open: false,
            announced: SharedString::default(),
            notice: None,
            crash: None,
            telemetry_notice: false,
            export_offer: None,
            offer_trap: cx.focus_handle(),
            offer_not_now: cx.focus_handle(),
            exporting_after_failure: false,
            offer_answered: false,
            start_offer: false,
            start_offer_trap: cx.focus_handle(),
            start_offer_later: cx.focus_handle(),
            watching_offers: false,
            paste: None,
            settings: None,
            _settings_obs: None,
            storage_work: None,
            storage_done: None,
            menu: None,
            palette: None,
            account_button: cx.focus_handle(),
            signing_out: None,
            crash_open: false,
            rest: Rest::default(),
            stirred: cx.background_executor().now(),
            frames: FrameMeter::default(),
            drawn_in: None,
            frames_sum: Default::default(),
            scrolling: Default::default(),
            scroll_looking: false,
            looking: false,
            pictures: HashMap::new(),
            pictures_in: crate::ui::parts::Shown::new(),
            frame: Morph::still(shape::Shape::Closed),
            frame_since: cx.background_executor().now(),
            pill: (None, None, cx.background_executor().now()),
            automations: None,
            _automations_obs: None,
            automations_editing: false,
            asked_to_open: None,
            automations_open: false,
            automation_saves: crate::state::editing::Saves::default(),
            introduced: Introduced::default(),
            pages: Pages::default(),
            scans,
            _scans_obs,
            home,
            _home_obs,
            reels: None,
            _reels_obs: None,
            reels_visit: 0,
            reels_muted: true,
            stories: None,
            _stories_obs: None,
            stories_visit: 0,
            stories_leaving: None,
            stories_advance: true,
            post: None,
            _post_obs: None,
            post_visit: 0,
            update_check_deferred,
            browser_to_start: None,
            updates: Updates::default(),
            window_visible: true,
            _keys: super::input::keys(cx),
        }
    }

    /// Sends the frame toward the shape `screen` is drawn in, from wherever
    /// it is: nothing when it is going there already.
    fn aim_the_frame(&mut self, screen: &Screen, cx: &App) {
        let shape = shape::shape_of(screen);
        if self.frame.to() == shape {
            return;
        }
        let now = cx.background_executor().now();
        let elapsed = now.saturating_duration_since(self.frame_since);
        let reduce = Look::now(cx).settings.reduce_motion;
        self.frame = self.frame.toward(shape, elapsed, reduce);
        self.frame_since = now;
    }

    /// The frame on this frame, asking for the next one while anything of
    /// it moves.
    pub(crate) fn frame_now(&mut self, window: &mut Window, cx: &App) -> FrameNow {
        let now = cx.background_executor().now();
        let reduce = Look::now(cx).settings.reduce_motion;
        let elapsed = now.saturating_duration_since(self.frame_since);
        let places = self.flow.offered();
        let selected = self
            .flow
            .section()
            .and_then(|place| places.iter().position(|each| *each == place));
        if selected != self.pill.1 {
            self.pill = (self.pill.1, selected, now);
        }
        let (from, to, since) = self.pill;
        let sliding = now.saturating_duration_since(since);
        let pill = shape::pill(from, to, sliding, reduce);
        let settled = shape::pill(from, to, motion::INTERACTION, reduce);
        if self.frame.moving(elapsed, places.len()) || pill != settled {
            crate::ui::frames::ask(window);
        }
        FrameNow {
            openness: self.frame.openness(elapsed),
            icons: std::array::from_fn(|at| self.frame.icon(at, elapsed)),
            places,
            pill,
            selected,
        }
    }

    /// How wide the panel is drawn now, in logical pixels: the window less
    /// the frame at its sides.
    pub(crate) fn panel_width(&self, window: &Window, cx: &App) -> f32 {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.frame_since);
        let geometry = shape::geometry(self.frame.openness(elapsed));
        f32::from(window.viewport_size().width) - geometry.left - geometry.right
    }

    /// How far right of the window's middle the panel's middle is now: what
    /// a screen moves something left by to center it on the window, under
    /// the brand, rather than in the panel beside the rail.
    pub(crate) fn panel_off_center(&self, cx: &App) -> f32 {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.frame_since);
        let geometry = shape::geometry(self.frame.openness(elapsed));
        (geometry.left - geometry.right) / 2.0
    }

    /// The radii of the panel's top corners now, left and right, in logical
    /// pixels.
    pub(crate) fn panel_top_corners(&self, cx: &App) -> [f32; 2] {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.frame_since);
        let [left, right, ..] = shape::geometry(self.frame.openness(elapsed)).radii;
        [left, right]
    }

    /// Starts reading and decoding each account's picture kept on disk, so
    /// a screen that shows one draws it in its first frame, from the cache,
    /// rather than an empty circle first. **A picture written again since it
    /// was read is read again**, and comes in. Nothing is fetched: a picture
    /// is a file of the account's, or nothing.
    fn decode_the_pictures(&mut self, cx: &mut App) {
        // A picture no account names any more (the cache cleared, an account
        // gone) is forgotten, and so is what was decoded of it.
        let named: Vec<&PathBuf> = self
            .accounts
            .iter()
            .filter_map(|a| a.picture.as_ref())
            .collect();
        self.pictures.retain(|path, _| {
            let kept = named.contains(&path);
            if !kept {
                cx.remove_asset::<ImgResourceLoader>(&Resource::from(path.clone()));
            }
            kept
        });
        for account in &self.accounts {
            let Some(path) = account.picture.clone() else {
                continue;
            };
            let resource = Resource::from(path.clone());
            match self.pictures.get_mut(&path) {
                Some(known) if known.kept_at != account.picture_kept_at => {
                    cx.remove_asset::<ImgResourceLoader>(&resource);
                    *known = Picture {
                        kept_at: account.picture_kept_at,
                        arrival: Arrival::Reading,
                    };
                }
                Some(_) => {}
                None => {
                    self.pictures.insert(
                        path,
                        Picture {
                            kept_at: account.picture_kept_at,
                            arrival: Arrival::Unseen,
                        },
                    );
                }
            }
            let _ = cx.fetch_asset::<ImgResourceLoader>(&resource);
        }
    }

    /// How far each account's picture has come in on this frame, asking for
    /// another frame while one is coming in.
    fn see_the_pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let lasts = if Look::now(cx).settings.reduce_motion {
            motion::FADE
        } else {
            motion::PICTURE_ARRIVES
        };
        // The splash draws no picture: one read under it is there at once.
        let drawn = self.shown != Screen::Splash;
        let mut coming = false;
        self.pictures_in.clear();
        for account in &self.accounts {
            let Some(path) = &account.picture else {
                continue;
            };
            let read = window
                .use_asset::<ImgResourceLoader>(&Resource::from(path.clone()), cx)
                .is_some();
            let picture = self.pictures.entry(path.clone()).or_insert(Picture {
                kept_at: account.picture_kept_at,
                arrival: Arrival::Unseen,
            });
            picture.arrival = match (picture.arrival, read) {
                (Arrival::Unseen, true) => Arrival::AtOnce,
                (Arrival::Unseen, false) if !drawn => Arrival::Unseen,
                (Arrival::Unseen | Arrival::Reading, false) => Arrival::Reading,
                (Arrival::Reading, true) => Arrival::At(now),
                (arrival, _) => arrival,
            };
            let shown = match picture.arrival {
                Arrival::Unseen | Arrival::Reading => 0.0,
                Arrival::AtOnce => 1.0,
                Arrival::At(since) => {
                    let at =
                        now.saturating_duration_since(since).as_secs_f32() / lasts.as_secs_f32();
                    coming |= at < 1.0;
                    if at < 1.0 { motion::ease_out(at) } else { 1.0 }
                }
            };
            self.pictures_in.insert(account.named.pk, shown);
        }
        if coming {
            crate::ui::frames::ask(window);
        }
    }

    /// How far each account's picture has come in on this frame.
    pub fn pictures_shown(&self) -> &crate::ui::parts::Shown {
        &self.pictures_in
    }

    /// Rests the app, or wakes it, as `state::rest` judges what is seen now.
    fn judge_the_rest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Any of the app's windows in front counts: a list moved out to its
        // own reads its pictures there.
        let seen = rest::Seen {
            looked_at: window.is_window_active() || cx.active_window().is_some(),
            waited_on: self.browser.is_some(),
            still_for: cx
                .background_executor()
                .now()
                .saturating_duration_since(self.stirred),
        };
        // Pause a playing reel immediately when this window loses focus (E.5),
        // without waiting for the 10 s rest threshold.
        self.reels_window_active(window.is_window_active(), cx);
        self.stories_window_active(window.is_window_active(), window, cx);
        self.post_window_active(window.is_window_active(), cx);
        loop {
            match self.rest.judge(seen) {
                rest::Next::Rest => {
                    self.stop_reading_the_runs(cx);
                    self.stop_reading_the_scan(cx);
                    self.pause_reels(crate::state::reels::PauseCause::Rest, cx);
                    self.pause_stories(window, cx);
                    self.pause_post(window, cx);
                    self.system.rest(true);
                    self.system.attended(false);
                    self.rested_since_answered = true;
                }
                rest::Next::Wake => {
                    self.system.rest(false);
                    self.system.attended(true);
                    self.look_for_the_lists_pictures(cx);
                    // A scan going is read at once: what it did at rest.
                    self.read_the_scan(window, cx);
                    // Woken by a frame as well as by a look: a run that
                    // went on at rest is read again either way.
                    self.keep_reading_while_live(window, cx);
                }
                rest::Next::LookIn(after) => {
                    self.look_at_the_rest_in(after, window, cx);
                    break;
                }
                rest::Next::Stay => break,
            }
        }
    }

    /// Where the area in sight is scrolled to, on the screen it is: the
    /// panel's own scroll, or a list's or a profile's that scrolls itself.
    fn scroll_in_sight(&self, cx: &App) -> Option<(recorded::Screen, f32, f32)> {
        let handle = match &self.shown {
            Screen::People { .. } | Screen::Scan { .. } => self
                .people_list()?
                .read(cx)
                .scroll
                .0
                .borrow()
                .base_handle
                .clone(),
            Screen::Profile(_) if self.a_page_scrolls_itself() => {
                self.profile_page()?.read(cx).scroll.clone()
            }
            _ if self.scrolls_itself() => return None,
            _ => self.scroll.clone(),
        };
        Some((
            crate::state::telemetry::screen(&self.shown),
            -f32::from(handle.offset().y),
            f32::from(handle.bounds().size.height),
        ))
    }

    /// Reads where the area in sight is scrolled to, at a frame: a gesture
    /// is recorded once it rests, looked at again after `RESTED` while it
    /// goes and never at rest.
    fn watch_the_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let watched = self.scroll_in_sight(cx);
        if let Some(gesture) = self.scrolling.stands(watched, self.stirred) {
            self.backend.record(gesture);
        }
        if !self.scrolling.going() || self.scroll_looking {
            return;
        }
        self.scroll_looking = true;
        cx.spawn_in(window, async move |this, cx| {
            let mut wait = crate::state::telemetry::RESTED;
            loop {
                cx.background_executor().timer(wait).await;
                let next = this.update(cx, |this, cx| {
                    let now = cx.background_executor().now();
                    if let Some(gesture) = this.scrolling.rested(now) {
                        this.backend.record(gesture);
                    }
                    let next = this.scrolling.rests_in(now);
                    this.scroll_looking = next.is_some();
                    next
                });
                match next {
                    Ok(Some(after)) => wait = after,
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// Judges the rest again `after` this long, unless a look is already on
    /// its way: that one asks for the next.
    fn look_at_the_rest_in(
        &mut self,
        after: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.looking {
            return;
        }
        self.looking = true;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(after).await;
            this.update_in(cx, |this, window, cx| {
                this.looking = false;
                this.judge_the_rest(window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Another of the app's windows was looked at or away from: the rest is
    /// judged again from now.
    pub(crate) fn stirred_elsewhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stirred = cx.background_executor().now();
        self.judge_the_rest(window, cx);
    }

    /// Whether the app rests now.
    pub fn is_resting(&self) -> bool {
        self.rest.is_resting()
    }

    /// What the window is laid on, as it was last asked.
    pub fn backdrop(&self) -> Backdrop {
        self.backdrop
    }

    /// The screen drawn.
    pub fn shown(&self) -> &Screen {
        &self.shown
    }

    /// How far a first way in has come on the screen drawn.
    pub(crate) fn onboarding(&self) -> Option<Progress> {
        flow::onboarding(&self.shown, self.flow.first(), self.telemetry_notice)
    }

    /// The screen drawn, as the log names it.
    pub fn screen_name(&self) -> &'static str {
        name(&self.shown)
    }

    /// Whether the settings are open over the screen drawn.
    pub fn settings_open(&self) -> bool {
        self.settings.is_some()
    }

    /// Every account signed in here, the one in use first.
    pub fn accounts(&self) -> &[Account] {
        &self.accounts
    }

    /// The account in use, once somebody is signed in.
    pub fn active(&self) -> Option<&Account> {
        self.accounts.iter().find(|account| account.active)
    }

    /// What the band says.
    pub fn status(&self) -> Option<&Status> {
        self.band.shown()
    }

    pub(crate) fn backend(&self) -> &Arc<dyn Backend> {
        &self.backend
    }

    /// Whether the account's menu can be opened now: on the screens of an
    /// app somebody is signed in to, and not on the way to signing in.
    pub(crate) fn has_a_menu(&self) -> bool {
        self.shown.signed_in() && self.flow.screen().signed_in()
    }

    /// Whether the app is where somebody signed in is, whatever is still
    /// drawn on the way there.
    fn is_signed_in(&self) -> bool {
        self.flow.screen().signed_in()
    }

    /// Opens the account's menu, or closes it.
    pub(crate) fn toggle_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            self.close_the_menu(window, cx);
            return;
        }
        if !self.has_a_menu() || self.settings.is_some() {
            return;
        }
        act!(cx, self.backend, AppAction::OpenAccountMenu);
        self.backend.record(recorded::Event::Screen {
            screen: recorded::Screen::AccountMenu,
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.menu = Some(AccountMenu {
            focus,
            switching: None,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    /// Closes the menu and hands focus back to what opened it.
    pub(crate) fn close_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            window.focus(&self.account_button, cx);
            cx.notify();
        }
    }

    /// Goes to the next item of the open menu, the account's or a
    /// profile's, or the one before, around its ends: what the arrows do.
    pub(crate) fn move_in_the_menu(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(inside) = self
            .menu
            .as_ref()
            .map(|menu| menu.focus.clone())
            .or_else(|| self.pages.popup.as_ref().map(|popup| popup.focus.clone()))
            .or_else(|| self.reels_share_menu_focus(cx))
            .or_else(|| self.stories_menu_focus(cx))
        else {
            return;
        };
        parts::walk_focus(&inside, forward, window, cx);
    }

    /// The commands the palette lists: what the screen offers that answers
    /// what was typed, the best first, each with what it is called and
    /// what it does.
    pub(crate) fn listed(&self, cx: &App) -> Vec<super::palette::Listed> {
        let Some(palette) = &self.palette else {
            return Vec::new();
        };
        let typed = palette.input.read(cx).value();
        let look = Look::now(cx);
        let others: Vec<Pk> = self
            .accounts
            .iter()
            .filter(|account| !account.active)
            .map(|account| account.named.pk)
            .collect();
        let offered = commands::offered(self.flow.screen(), &others, self.flow.offered())
            .into_iter()
            .map(|command| super::palette::Listed {
                command,
                name: super::palette::label(command, self, look),
                note: super::palette::note(command, look),
            })
            .collect();
        commands::rank(offered, &typed, |listed| (&listed.name, &listed.note))
    }

    /// Whether what the palette has typed in it is nothing.
    pub(crate) fn palette_untyped(&self, cx: &App) -> bool {
        self.palette
            .as_ref()
            .is_none_or(|palette| palette.input.read(cx).value().trim().is_empty())
    }

    /// Opens the command palette, or closes it. Not over the settings or
    /// the question signing out asks, and not where there is nothing to
    /// offer.
    pub(crate) fn toggle_the_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_the_palette(window, cx);
            return;
        }
        let settled = name(&self.shown) == name(self.flow.screen());
        if !settled
            || self.signing_out.is_some()
            || self.offer_is_asked(cx)
            || self.settings.is_some()
            || self.automations_ask(cx)
            || self.a_page_overlay_is_open(cx)
            || commands::offered(self.flow.screen(), &[], self.flow.offered()).is_empty()
        {
            return;
        }
        act!(cx, self.backend, AppAction::OpenCommandPalette);
        self.backend.record(recorded::Event::Screen {
            screen: recorded::Screen::Palette,
        });
        self.close_the_menu(window, cx);
        self.reels_close_share_quiet(cx);
        self.stories_close_menu_quiet(window, cx);
        let placeholder = Look::now(cx).tr("palette-placeholder");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let watching = cx.subscribe_in(
            &input,
            window,
            |shell, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if let Some(palette) = &mut shell.palette {
                        palette.selected = 0;
                        palette.list.set_offset(point(px(0.), px(0.)));
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => shell.run_the_selected(window, cx),
                _ => {}
            },
        );
        let back_to = window.focused(cx);
        input.update(cx, |input, cx| input.focus(window, cx));
        self.palette = Some(Palette {
            input,
            selected: 0,
            focus: cx.focus_handle(),
            list: ScrollHandle::new(),
            back_to,
            _watching: watching,
        });
        cx.notify();
    }

    /// Closes the palette and hands focus back to where it was.
    pub(crate) fn close_the_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.take() {
            window.focus(palette.back_to.as_ref().unwrap_or(&self.title), cx);
            cx.notify();
        }
    }

    /// Chooses the command `by` rows further down, around the ends, and
    /// scrolls it into sight.
    pub(crate) fn palette_moves(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        let listed = self.listed(cx);
        let headed = super::palette::headed(&listed, self.palette_untyped(cx));
        if let Some(palette) = &mut self.palette
            && !listed.is_empty()
        {
            palette.selected =
                (palette.selected as isize + by).rem_euclid(listed.len() as isize) as usize;
            super::palette::keep_in_sight(
                &palette.list,
                &listed,
                headed,
                palette.selected,
                f32::from(window.rem_size()) / 16.0,
            );
            cx.notify();
        }
    }

    /// Enter in the palette: does the command chosen.
    fn run_the_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.palette.as_ref().map(|palette| palette.selected);
        let command = chosen.and_then(|at| self.listed(cx).get(at).map(|listed| listed.command));
        if let Some(command) = command {
            self.run_from_the_palette(command, window, cx);
        }
    }

    /// Closes the palette and does `command`, as its button would.
    pub(crate) fn run_from_the_palette(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_the_palette(window, cx);
        super::input::acted_by(recorded::How::Palette, cx);
        match command {
            Command::SignInBrowser => self.chose(Method::Browser, window, cx),
            Command::SignInPaste => self.chose(Method::Paste, window, cx),
            Command::Go(place) => self.go(place, window, cx),
            Command::Settings => self.open_settings(window, cx),
            Command::AddAccount => self.add_an_account(window, cx),
            Command::SwitchTo(pk) => self.switch_to(pk, window, cx),
            Command::SignOut => self.ask_to_sign_out(window, cx),
            Command::OpenLogs => self.open_the_logs(cx),
            Command::CopyReport => self.copy_the_report(window, cx),
            Command::Profile => self.open_own_profile(window, cx),
        }
    }

    /// Closes whatever is open over the screen: the palette or the question
    /// first, then the menu.
    pub(crate) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.start_offer_is_asked(cx) {
            self.dismiss_start_offer(window, cx);
            return;
        }
        if self.offer_is_asked(cx) {
            self.dismiss_export_offer(window, cx);
            return;
        }
        if self.dismiss_in_the_settings(window, cx) {
            return;
        }
        if self.palette.is_none() && self.dismiss_a_page_overlay(window, cx) {
            return;
        }
        if self.palette.is_none() && self.menu.is_none() && self.dismiss_reels_overlay(window, cx) {
            return;
        }
        if self.palette.is_some() {
            self.close_the_palette(window, cx);
        } else if self.paste.as_ref().is_some_and(|form| form.choosing) {
            self.toggle_the_browsers(window, cx);
        } else if self.signing_out.is_some() {
            self.keep_signed_in(window, cx);
        } else if self.menu.is_none() && self.automations_ask(cx) {
            self.dismiss_what_automations_ask(window, cx);
        } else if self.menu.is_none()
            && self
                .automations
                .as_ref()
                .is_some_and(|page| page.read(cx).is_editing())
        {
            // What is over the canvas, then the panel's search, then its way
            // back to the kinds, and only then the editor itself.
            if !self.dismiss_an_editor_overlay(window, cx)
                && !self.close_the_search(window, cx)
                && !self.back_to_the_kinds(window, cx)
            {
                self.leave_the_editor(window, cx);
            }
        } else if self.menu.is_none()
            && self
                .automations
                .as_ref()
                .is_some_and(|page| page.read(cx).has_an_automation_open())
        {
            self.close_the_automation(window, cx);
        } else {
            self.close_the_menu(window, cx);
        }
    }

    /// Lists the other accounts under "Switch account".
    pub(crate) fn list_the_other_accounts(&mut self, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.menu {
            menu.switching = match menu.switching {
                Some(_) => None,
                None => Some(Instant::now()),
            };
            cx.notify();
        }
    }

    /// Makes `pk` the account in use.
    pub(crate) fn switch_to(&mut self, pk: Pk, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::SwitchAccount);
        self.browser_to_start = None;
        self.close_the_menu(window, cx);
        self.forget_reading_on(cx);
        self.leave_reels(crate::state::reels::PauseCause::SwitchAccount, window, cx);
        self.leave_stories(window, cx);
        self.leave_post(window, cx);
        let switching = self.backend.switch_to(pk);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(accounts) = switching.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.accounts = accounts;
                // The pause is the account's: the band says the new one's.
                this.quiet(Band::clear_pause, cx);
                this.read_the_pause(window, cx);
                this.check_the_session(window, cx);
                this.find_the_scan(window, cx);
                if let Some(active) = this.active() {
                    let said = Look::now(cx).tr_with(
                        "account-switched",
                        &[("account", &screens::handle(&active.named))],
                    );
                    this.announce(said, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// On to signing another account in.
    pub(crate) fn add_an_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::AddAccount);
        self.close_the_menu(window, cx);
        self.happened(Event::AddAccount, window, cx);
    }

    /// To a section of the app: what its button on the rail does.
    pub(crate) fn go(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_signed_in() {
            return;
        }
        act!(cx, self.backend, AppAction::Go);
        self.menu = None;
        self.happened(Event::Go(place), window, cx);
    }

    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_a_menu() {
            return;
        }
        act!(cx, self.backend, AppAction::OpenSettings);
        self.show_settings(None, window, cx);
    }

    /// Asks before signing the account in use out.
    pub(crate) fn ask_to_sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.active().map(|account| account.named.clone()) else {
            return;
        };
        self.menu = None;
        let (focus, cancel) = (cx.focus_handle(), cx.focus_handle());
        window.focus(&cancel, cx);
        self.signing_out = Some(SigningOut {
            account,
            focus,
            cancel,
            failed: None,
        });
        cx.notify();
    }

    /// The answer was no.
    pub(crate) fn keep_signed_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.signing_out.take().is_some() {
            window.focus(&self.account_button, cx);
            cx.notify();
        }
    }

    /// The answer was yes: the account in use is signed out of this
    /// computer.
    pub(crate) fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.signing_out.take() else {
            return;
        };
        act!(cx, self.backend, AppAction::SignOut);
        self.leave_reels(crate::state::reels::PauseCause::SignOut, window, cx);
        self.leave_stories(window, cx);
        self.leave_post(window, cx);
        let signing_out = self.backend.sign_out(asked.account.pk);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(signed_out) = signing_out.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let accounts = match signed_out {
                    Ok(accounts) => accounts,
                    // Still signed in: the question again, saying so.
                    Err(code) => {
                        let said =
                            Look::now(cx).tr_with("sign-out-failed", &[("code", code.as_str())]);
                        window.focus(&asked.cancel, cx);
                        this.signing_out = Some(SigningOut {
                            failed: Some(code),
                            ..asked
                        });
                        this.announce(said, cx);
                        return;
                    }
                };
                this.accounts = accounts;
                this.browser_to_start = None;
                this.quiet(Band::clear_pause, cx);
                // Signing out stopped the account's jobs in the engine.
                this.drop_the_scans(cx);
                let next = this.active().map(|account| account.named.clone());
                if next.is_some() {
                    this.read_the_pause(window, cx);
                    this.find_the_scan(window, cx);
                }
                this.happened(Event::SignedOut { next }, window, cx);
                window.focus(&this.title, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Whether the screen shown scrolls on its own, under a header that
    /// stays: the panel then holds still.
    pub(crate) fn scrolls_itself(&self) -> bool {
        (self.automations.is_some() && self.shown == Screen::Automations)
            || self.shown == Screen::Reels
            || self.a_page_scrolls_itself()
    }

    /// Copies the report of the last crash.
    pub(crate) fn copy_the_crash(&mut self, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::CopyCrashReport);
        if let Some(report) = self.crash.clone() {
            self.system.copy(&report, cx);
            let said = Look::now(cx).tr("crash-copied");
            self.announce(said, cx);
        }
    }

    /// The crash was seen: it is not offered again.
    pub(crate) fn dismiss_the_crash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::DismissCrashReport);
        self.crash = None;
        self.crash_open = false;
        self.backend.crash_shown();
        let title = match &self.settings {
            Some(page) => page.read(cx).title.clone(),
            None => self.title.clone(),
        };
        window.focus(&title, cx);
        cx.notify();
    }

    /// Asks whether the notice of what snob records is still to be read here.
    fn ask_for_the_notice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asking = self.backend.notice_due();
        cx.spawn_in(window, async move |this, cx| {
            let due = asking.await.unwrap_or(false);
            this.update(cx, |this, cx| {
                this.telemetry_notice = due;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The notice is read: it is not shown here again.
    pub(crate) fn dismiss_the_notice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::DismissTelemetryNotice);
        self.telemetry_notice = false;
        self.backend.notice_shown();
        window.focus(&self.title, cx);
        cx.notify();
    }

    /// The notice is read, and its section of the settings opened.
    pub(crate) fn notice_to_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_a_menu() {
            return;
        }
        act!(cx, self.backend, AppAction::OpenTelemetrySettings);
        self.telemetry_notice = false;
        self.backend.notice_shown();
        // The notice's button is drawn no more: the settings hand focus
        // back to the title.
        window.focus(&self.title, cx);
        self.show_settings(
            Some(crate::state::settings::Section::Diagnostics),
            window,
            cx,
        );
    }

    /// Asks for the export waiting to be offered here, and again each time
    /// this process raises one: what a run before left (a crash, a failure
    /// nobody watched) is offered at the start, a failure now at once.
    fn watch_the_offers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.watching_offers, true) {
            return;
        }
        let mut raised = self.backend.offers();
        let backend = Arc::clone(&self.backend);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                if let Ok(Some(after)) = backend.offer_due().await {
                    let shown = this.update(cx, |this, cx| this.offer_an_export(after, cx));
                    if shown.is_err() {
                        return;
                    }
                }
                if raised.changed().await.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Whether something is over the screen: a menu, the palette, a
    /// question, a sheet. The export offered waits under none of them.
    pub(crate) fn something_covers_the_screen(&self, cx: &App) -> bool {
        self.palette.is_some()
            || self.menu.is_some()
            || self.signing_out.is_some()
            || self.paste.as_ref().is_some_and(|form| form.choosing)
            || self.settings.is_some()
            || self.automations_ask(cx)
            || self.a_page_overlay_is_open(cx)
    }

    /// Whether the export offered is the question over the screen: it is
    /// asked once nothing else is.
    pub(crate) fn offer_is_asked(&self, cx: &App) -> bool {
        self.export_offer.is_some() && !self.something_covers_the_screen(cx)
    }

    /// Shows the export offered after `after`: once on this front. One
    /// raised after the person answered one in this run is taken as shown
    /// and asks nothing: the same failure, met again, would ask each time.
    fn offer_an_export(&mut self, after: recorded::OfferAfter, cx: &mut Context<Self>) {
        if self.offer_answered {
            self.backend.offer_shown();
            return;
        }
        self.export_offer = Some(after);
        self.backend.offer_shown();
        let said = Look::now(cx).tr(super::offer::words_id(after));
        self.announce(said, cx);
        cx.notify();
    }

    /// Writes what led to the failure into a folder the person chooses: the
    /// failures' depth, or the level chosen when it holds more, the file
    /// said where it was written.
    pub(crate) fn export_after_failure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.exporting_after_failure {
            return;
        }
        act!(cx, self.backend, AppAction::ExportAfterFailure);
        // From the press: a second one while the folder is being chosen
        // opens no second chooser.
        self.exporting_after_failure = true;
        cx.notify();
        let folder = self.system.choose_folder(cx);
        let backend = Arc::clone(&self.backend);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(folder)) = folder.await else {
                this.update(cx, |this, cx| {
                    this.exporting_after_failure = false;
                    cx.notify();
                })
                .ok();
                return;
            };
            // What led to the failure at least, more when the person chose
            // more.
            let chosen = backend
                .diagnostics_level()
                .await
                .unwrap_or(recorded::Depth::Failures);
            let depth = chosen.max(recorded::Depth::Failures);
            let written = backend.export_recorded(depth, folder).await;
            this.update_in(cx, |this, window, cx| {
                this.exporting_after_failure = false;
                let look = Look::now(cx).clone();
                let said = match written {
                    Ok(Ok(exported)) => {
                        // Focus leaves a question still asked, never one
                        // answered "Not now" while the file was written.
                        if this.export_offer.take().is_some() {
                            window.focus(&this.title, cx);
                        }
                        this.offer_answered = true;
                        look.tr_with("telemetry-exported", &[("file", &exported.file)])
                    }
                    _ => look.tr("telemetry-not-exported"),
                };
                this.announce(said, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Whether starting with the system is the question over the screen:
    /// after the export's, once nothing else is.
    pub(crate) fn start_offer_is_asked(&self, cx: &App) -> bool {
        self.start_offer && !self.offer_is_asked(cx) && !self.something_covers_the_screen(cx)
    }

    /// Offers starting with the system, once ever, and only while it is off.
    pub fn offer_start_with_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let offered = self.backend.offered_start_with_system();
        let starts = self.backend.starts_with_system();
        cx.spawn_in(window, async move |this, cx| {
            let (Ok(offered), Ok(starts)) = (offered.await, starts.await) else {
                return;
            };
            if offered || starts {
                return;
            }
            this.update(cx, |this, cx| {
                this.backend.remember_offered_start_with_system();
                this.start_offer = true;
                let said = Look::now(cx).tr("start-offer-title");
                this.announce(said, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// "Start with my computer": turned on, and said whether it took.
    pub(crate) fn accept_start_offer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_offer = false;
        window.focus(&self.title, cx);
        let changing = self.backend.start_with_system(true);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let took = changing.await.unwrap_or(false);
            this.update(cx, |this, cx| {
                let look = Look::now(cx);
                let said = if took {
                    look.tr("start-offer-done")
                } else {
                    look.tr("settings-start-with-system-refused")
                };
                this.announce(said, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// "Not now": nothing changes, and it is not asked again.
    pub(crate) fn dismiss_start_offer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_offer = false;
        window.focus(&self.title, cx);
        cx.notify();
    }

    /// "Not now": the export is offered nowhere again.
    pub(crate) fn dismiss_export_offer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::DismissExportOffer);
        self.export_offer = None;
        self.offer_answered = true;
        self.backend.offer_dismissed();
        window.focus(&self.title, cx);
        cx.notify();
    }

    fn loaded(&mut self, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        self.flow.follow_flags(loaded.flags);
        self.introduced.merge(&loaded.introduced);
        self.pages.filters_open.set(loaded.filters_open);
        self.reels_muted = loaded.reels_muted;
        self.stories_advance = loaded.stories_advance;
        self.accounts = loaded.accounts;
        // Under the splash's way out, so home's first frame has them.
        self.decode_the_pictures(cx);
        self.crash = loaded.crash;
        self.ask_for_the_notice(window, cx);
        self.watch_the_offers(window, cx);
        let signed_in = match &loaded.found {
            Found::SignedIn(named) => Some(named.pk),
            _ => None,
        };
        if signed_in.is_some() {
            self.read_the_pause(window, cx);
        }
        self.happened(
            Event::Loaded {
                found: loaded.found,
                resume: loaded.resume,
            },
            window,
            cx,
        );
        if signed_in.is_some() {
            self.browser_to_start = signed_in;
            self.check_the_session(window, cx);
            self.find_the_scan(window, cx);
        }
    }

    /// Reads again who is signed in on this computer, **from files alone**,
    /// where the answer can change what is shown: at home, in the settings,
    /// and where nobody is signed in yet.
    fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = matches!(self.flow.screen(), Screen::Start { back: false, .. });
        let settled = name(&self.shown) == name(self.flow.screen());
        if !settled || !(self.is_signed_in() || waiting) {
            return;
        }
        let loading = self.backend.load();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(loaded) = loading.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| this.found_again(loaded, window, cx))
                .ok();
        })
        .detach();
    }

    /// What a second look found: another account in use, nobody left, or
    /// somebody signed in from the command line.
    fn found_again(&mut self, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        if self.flow.follow_flags(loaded.flags) {
            self.follow(window, cx);
        }
        cx.notify();
        let waiting = matches!(self.flow.screen(), Screen::Start { back: false, .. });
        self.introduced.merge(&loaded.introduced);
        match (self.is_signed_in(), loaded.found) {
            (true, Found::SignedIn(now)) => {
                let before = self.active().map(|account| account.named.pk);
                self.accounts = loaded.accounts;
                self.decode_the_pictures(cx);
                if before != Some(now.pk) {
                    tracing::info!("the account in use was changed from outside the app");
                    self.browser_to_start = None;
                    self.quiet(Band::clear_pause, cx);
                    self.read_the_pause(window, cx);
                    self.find_the_scan(window, cx);
                    let said = Look::now(cx)
                        .tr_with("account-switched", &[("account", &screens::handle(&now))]);
                    self.announce(said, cx);
                } else if self.shown == Screen::Home {
                    // What the command line scanned meanwhile.
                    self.find_the_scan(window, cx);
                }
                cx.notify();
            }
            (true, Found::Nobody) => {
                tracing::info!("everybody was signed out from outside the app");
                self.accounts = loaded.accounts;
                self.browser_to_start = None;
                (self.menu, self.signing_out, self.palette) = (None, None, None);
                self.quiet(Band::clear_pause, cx);
                self.drop_the_scans(cx);
                self.happened(Event::SignedOut { next: None }, window, cx);
            }
            (true, Found::Expired(account)) => self.session_expired(account, window, cx),
            (false, Found::SignedIn(now)) if waiting => {
                tracing::info!("somebody signed in from outside the app");
                self.accounts = loaded.accounts;
                self.decode_the_pictures(cx);
                self.read_the_pause(window, cx);
                self.happened(Event::SignedIn(now), window, cx);
            }
            _ => {}
        }
    }

    /// Asks whether the session of the account in use still works, behind
    /// what is shown: the backend asks Instagram once a day at most, and
    /// here nothing is asked while the system says there is no network.
    /// **The first check of a window just opened starts the account's
    /// browser**, so what the person does next does not wait for it.
    fn check_the_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_signed_in() || self.system.online() == Some(false) {
            return;
        }
        let active = self.active().map(|account| account.named.pk);
        let check = if self
            .browser_to_start
            .take()
            .is_some_and(|pk| Some(pk) == active)
        {
            SessionCheck::Opening
        } else {
            SessionCheck::Later
        };
        let checking = self.backend.expired_session(check);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(checked) = checking.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                match checked {
                    SessionChecked::Expired(account) => {
                        return this.session_expired(account, window, cx);
                    }
                    // The band does not say the browser is being prepared
                    // at the first read; while Home waits for its own page
                    // to open, it goes on saying so until that answers.
                    SessionChecked::BrowserAnswered if this.home.read(cx).reads_first() => {
                        this.engine_answered = Some(Instant::now());
                    }
                    SessionChecked::BrowserAnswered => this.engine_answered(cx),
                    SessionChecked::NoBrowserAnswer => {}
                }
                // A check that went out kept what the account's tab said of
                // it, a new picture included: read from the files.
                this.look_again(window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// The session of the account in use stopped working: it is asked back,
    /// and somebody not looking at the window is told by the system.
    fn session_expired(&mut self, account: Named, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_signed_in() {
            return;
        }
        self.leave_reels(crate::state::reels::PauseCause::SignOut, window, cx);
        self.leave_stories(window, cx);
        self.leave_post(window, cx);
        self.browser_to_start = None;
        self.menu = None;
        self.signing_out = None;
        self.palette = None;
        if !window.is_window_active() {
            let look = Look::now(cx);
            let body = match &account.username {
                Some(_) => look.tr_with(
                    "notify-expired-body",
                    &[("account", &screens::handle(&account))],
                ),
                None => look.tr("notify-expired-body-unnamed"),
            };
            let notification = system::Notification::words(
                system::Notice::SessionExpired,
                look.tr("notify-expired-title"),
                body,
            );
            self.system.notify(notification, cx);
        }
        self.happened(Event::Expired(account), window, cx);
    }

    /// Takes what happened: the flow decides what is shown, and what it asks
    /// for beside that is done.
    pub fn happened(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard_the_editor(&event, window, cx) {
            return;
        }
        tracing::info!(event = event_name(&event), "event");
        self.backend.record(recorded::Event::Flow {
            event: crate::state::telemetry::flow(&event),
        });
        let before = self.flow.update();
        for effect in self.flow.on(event) {
            self.run(effect, window, cx);
        }
        // Once, and again after one that failed.
        if self.flow.update() == Update::Ready
            && self.flow.screen().signed_in()
            && matches!(self.updates.fetch, Fetch::Idle | Fetch::Failed)
        {
            self.fetch_for_the_next_start(window, cx);
        }
        if self.flow.update() != before
            && matches!(self.flow.update(), Update::OnAsk | Update::ByItsManager)
        {
            self.say(Status::UpdateAvailable, cx);
            if !window.is_window_active() {
                let look = Look::now(cx);
                let notification = system::Notification::words(
                    system::Notice::UpdateReady,
                    look.tr("notify-update-title"),
                    look.tr("notify-update-body"),
                );
                self.system.notify(notification, cx);
            }
        }
        self.follow(window, cx);
    }

    /// A method chosen on the start screen.
    pub fn chose(&mut self, method: Method, window: &mut Window, cx: &mut Context<Self>) {
        self.renewing = match self.flow.screen() {
            Screen::Start {
                expired: Some(account),
                ..
            } => Some(account.pk),
            _ => None,
        };
        self.notice = None;
        self.happened(Event::Chose(method), window, cx);
    }

    fn run(&mut self, effect: Effect, window: &mut Window, cx: &mut Context<Self>) {
        match effect {
            Effect::WaitForTheCheck(patience) => {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(patience).await;
                    this.update_in(cx, |this, window, cx| {
                        this.happened(Event::Checked(Update::Unknown), window, cx);
                    })
                    .ok();
                })
                .detach();
            }
            Effect::Download { then } => self.download(then, window, cx),
            Effect::Restart => {
                tracing::info!("restarting into the update");
                self.system.restart(cx);
            }
            Effect::OpenBrowser => self.open_browser(window, cx),
            Effect::CloseBrowser => {
                if let Some(stop) = self.browser.take() {
                    stop.cancel();
                }
            }
            Effect::SayUpdateFailed => {
                let said = Look::now(cx).tr("update-failed");
                self.announce(said.clone(), cx);
                self.notice = Some(said.into());
            }
            Effect::ForgetResume => self.backend.remember_method(None),
        }
    }

    /// Fetches the newer version while the person goes on, signed in: it
    /// goes in place the next time the app starts, which the band and, with
    /// the window away, a notification say.
    fn fetch_for_the_next_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (progress, mut watched) = watch::channel(None);
        let fetching = self.backend.fetch_update(progress);
        self.updates.fetch = Fetch::Going(None);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            while watched.changed().await.is_ok() {
                let percent = *watched.borrow_and_update();
                let told = this.update(cx, |this, cx| {
                    if matches!(this.updates.fetch, Fetch::Going(_)) {
                        this.updates.fetch = Fetch::Going(percent);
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
            let ready = fetching.await.unwrap_or(false);
            this.update_in(cx, |this, window, cx| {
                tracing::info!(ready, "the update was fetched for the next start");
                this.updates.fetch = if ready { Fetch::Staged } else { Fetch::Failed };
                this.say_the_update(cx);
                if !ready {
                    return;
                }
                this.say(Status::UpdateAvailable, cx);
                if !window.is_window_active() {
                    let look = Look::now(cx);
                    let notification = system::Notification::words(
                        system::Notice::UpdateReady,
                        look.tr("notify-update-title"),
                        look.tr("notify-update-ready-body"),
                    );
                    this.system.notify(notification, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// What the settings' row of updates says now.
    pub(crate) fn update_stand(&self) -> Stand {
        self.updates.stand(self.flow.update())
    }

    /// Tells a screen reader what the settings' row of updates says, while
    /// the settings are open: the row changes under whoever pressed it.
    fn say_the_update(&mut self, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            let look = Look::now(cx).clone();
            let said = screens::settings::update_words(self.update_stand(), &look);
            self.announce(said, cx);
        }
        cx.notify();
    }

    /// The button of the settings' row of updates: looks for a newer
    /// version, fetches the one out, or starts the app again into the one
    /// fetched.
    pub(crate) fn press_the_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.update_stand().press() {
            Some(Press::Check) => self.look_for_an_update(window, cx),
            Some(Press::Fetch) => {
                act!(cx, self.backend, AppAction::FetchUpdate);
                self.fetch_for_the_next_start(window, cx);
            }
            Some(Press::Restart) => {
                act!(cx, self.backend, AppAction::RestartToUpdate);
                tracing::info!("restarting into the update");
                self.system.restart(cx);
            }
            None => {}
        }
    }

    /// Asks whether a newer version is out because the person asked: what
    /// answers is said in the row, and what it found goes on as a check at
    /// the start does.
    fn look_for_an_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::CheckForUpdate);
        self.updates.asking = true;
        cx.notify();
        let looking = self.backend.look_for_update();
        cx.spawn_in(window, async move |this, cx| {
            let looked = looking.await.unwrap_or(Looked::Unreached);
            this.update_in(cx, |this, window, cx| {
                tracing::info!(?looked, "the update check the person asked for answered");
                this.updates.asking = false;
                this.updates.looked = Some(looked);
                if let Some(update) = looked.known() {
                    this.happened(Event::Checked(update), window, cx);
                }
                this.say_the_update(cx);
            })
            .ok();
        })
        .detach();
    }

    fn download(&mut self, then: Method, window: &mut Window, cx: &mut Context<Self>) {
        self.backend.remember_method(Some(then));
        let (progress, mut watched) = watch::channel(None);
        let fetching = self.backend.fetch_update(progress);
        self.say(Status::Downloading { percent: None }, cx);
        cx.spawn_in(window, async move |this, cx| {
            while watched.changed().await.is_ok() {
                let percent = *watched.borrow_and_update();
                let told = this.update_in(cx, |this, window, cx| {
                    this.say(Status::Downloading { percent }, cx);
                    this.happened(Event::Downloaded(percent), window, cx);
                });
                if told.is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let ready = fetching.await.unwrap_or(false);
            this.update_in(cx, |this, window, cx| {
                tracing::info!(ready, "the update was fetched");
                this.quiet(|band| band.clear_download(), cx);
                let event = if ready {
                    Event::Staged
                } else {
                    Event::UpdateFailed
                };
                this.happened(event, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn open_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stop = CancelToken::default();
        self.browser = Some(stop.clone());
        self.attempt += 1;
        let attempt = self.attempt;
        let signing_in = self.backend.sign_in_in_a_window(self.renewing, stop);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = signing_in.await;
            this.update_in(cx, |this, window, cx| {
                if this.attempt == attempt {
                    this.browser = None;
                    this.signed(outcome.ok(), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// The field of the paste screen, new and empty.
    fn paste_form(&mut self, window: &mut Window, cx: &mut Context<Self>) -> PasteForm {
        let input = cx.new(|cx| InputState::new(window, cx).masked(true));
        let watching = cx.subscribe_in(
            &input,
            window,
            |shell, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => shell.the_field_changed(window, cx),
                InputEvent::PressEnter { .. } => shell.submit_the_paste(window, cx),
                _ => {}
            },
        );
        let looking = self.backend.browsers();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(browsers) = looking.await else {
                return;
            };
            this.update(cx, |this, cx| {
                if let Some(form) = &mut this.paste {
                    form.browser = browsers
                        .last
                        .and_then(|last| browsers.found.iter().position(|name| *name == last))
                        .unwrap_or(0);
                    form.browsers = Some(browsers.found);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        PasteForm {
            input,
            revealed: false,
            judged: None,
            checking: false,
            edits: 0,
            pasting: false,
            browsers: None,
            browser: 0,
            choosing: false,
            browser_field: cx.focus_handle(),
            _watching: watching,
        }
    }

    /// Opens the list of browsers under the field, or closes it, focus
    /// back on the field.
    pub(crate) fn toggle_the_browsers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.paste {
            form.choosing = !form.choosing;
            if !form.choosing {
                window.focus(&form.browser_field, cx);
            }
            cx.notify();
        }
    }

    /// The session is said to come from the browser listed at `at`.
    pub(crate) fn choose_the_browser(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(form) = &mut self.paste {
            act!(cx, self.backend, AppAction::ChooseBrowser);
            form.browser = at;
            form.choosing = false;
            window.focus(&form.browser_field, cx);
            cx.notify();
        }
    }

    /// What is in the field is about to change by a paste.
    pub(crate) fn pasted_into_the_field(&mut self) {
        if let Some(form) = &mut self.paste {
            form.pasting = true;
        }
    }

    /// The field changed: judged at once after a paste, and otherwise once
    /// the person has stopped typing.
    fn the_field_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.paste else {
            return;
        };
        form.edits += 1;
        form.judged = None;
        let edits = form.edits;
        if std::mem::take(&mut form.pasting) {
            self.judge_the_field(cx);
            return;
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(paste::JUDGED_AFTER).await;
            this.update(cx, |shell, cx| {
                if shell.paste.as_ref().is_some_and(|form| form.edits == edits) {
                    shell.judge_the_field(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn judge_the_field(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.paste else {
            return;
        };
        let judged = paste::judge(&form.input.read(cx).value());
        form.judged = Some(judged);
        if judged == Field::Invalid {
            let said = Look::now(cx).tr("paste-hint-invalid");
            self.announce(said, cx);
        }
        cx.notify();
    }

    /// Shows or hides what is in the field.
    pub(crate) fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.paste else {
            return;
        };
        form.revealed = !form.revealed;
        let masked = !form.revealed;
        form.input
            .update(cx, |input, cx| input.set_masked(masked, window, cx));
        cx.notify();
    }

    /// Puts what is on the clipboard in the field, in place of what was.
    pub(crate) fn paste_from_the_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.system.pasted(cx) else {
            return;
        };
        let Some(form) = &mut self.paste else {
            return;
        };
        form.edits += 1;
        form.input
            .update(cx, |input, cx| input.set_value(text.trim(), window, cx));
        self.judge_the_field(cx);
    }

    /// Signs in with what is in the field, when it has the shape of a
    /// session ID. **The secret goes to the engine and nowhere else**, and
    /// the field is emptied as it goes.
    pub(crate) fn submit_the_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.paste else {
            return;
        };
        let value = form.input.read(cx).value();
        if form.checking || paste::judge(&value) != Field::Valid {
            return;
        }
        form.checking = true;
        form.judged = Some(Field::Valid);
        form.choosing = false;
        let browser = form
            .browsers
            .as_ref()
            .and_then(|found| found.get(form.browser).cloned());
        let session_id = Secret::new(value.trim().to_string());
        form.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.announce(Look::now(cx).tr("paste-checking"), cx);

        self.attempt += 1;
        let attempt = self.attempt;
        let signing_in = self.backend.sign_in_with(session_id, browser);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = signing_in.await;
            this.update_in(cx, |this, window, cx| {
                if this.attempt == attempt {
                    this.signed(outcome.ok(), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Leaves the sign-in under way: its answer no longer counts.
    pub(crate) fn leave_the_sign_in(&mut self) {
        self.attempt += 1;
    }

    fn signed(&mut self, outcome: Option<SignIn>, window: &mut Window, cx: &mut Context<Self>) {
        match outcome {
            Some(SignIn::Done(account)) => {
                self.renewing = None;
                self.browser_to_start = None;
                let named = account.named.clone();
                for other in &mut self.accounts {
                    other.active = false;
                }
                self.accounts.retain(|other| other.named.pk != named.pk);
                self.accounts.insert(0, account);
                self.decode_the_pictures(cx);
                self.read_the_pause(window, cx);
                self.find_the_scan(window, cx);
                self.happened(Event::SignedIn(named), window, cx);
            }
            Some(SignIn::GaveUp) => self.happened(Event::GaveUp, window, cx),
            Some(SignIn::Failed { why, id, until }) => {
                self.failed_until = until;
                self.details_open = false;
                self.happened(Event::Failed { why, id }, window, cx);
            }
            // The engine went away without answering.
            None => self.happened(
                Event::Failed {
                    why: Failure::Other,
                    id: String::new(),
                },
                window,
                cx,
            ),
        }
    }

    /// Shows the flow's screen: at once when it is the one shown with other
    /// numbers, and otherwise once the one shown has left.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.flow.screen();
        if *next == self.shown {
            return;
        }
        // A page of another account is another page: it comes in.
        if name(next) == name(&self.shown) && self.leaving.is_none() && !next.is_a_page() {
            self.shown = next.clone();
            cx.notify();
            return;
        }
        // The frame changes shape as the screen shown leaves; under "reduce
        // motion" at once, once it has (`enter`). **The first screen after
        // the splash is drawn in its shape**: nothing opens at a start.
        let next = next.clone();
        if self.shown != Screen::Splash && !Look::now(cx).settings.reduce_motion {
            self.aim_the_frame(&next, cx);
        }
        if self.leaving.is_some() {
            // One is on its way out already: what comes in is the newest.
            return;
        }
        let exit = Look::now(cx).moved(motion::EXIT, 0.0, 1.0).lasts;
        self.leaving = Some(Instant::now());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(exit).await;
            this.update_in(cx, |this, window, cx| this.enter(window, cx))
                .ok();
        })
        .detach();
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leaving = None;
        let before = std::mem::replace(&mut self.shown, self.flow.screen().clone());
        if before == Screen::Splash {
            self.frame = Morph::still(shape::shape_of(&self.shown));
            self.frame_since = cx.background_executor().now();
        } else {
            let shown = self.shown.clone();
            self.aim_the_frame(&shown, cx);
        }
        self.entered.set(None);
        self.scroll.set_offset(point(px(0.), px(0.)));
        tracing::info!(screen = name(&self.shown), "screen");
        self.backend.record(recorded::Event::Screen {
            screen: crate::state::telemetry::screen(&self.shown),
        });
        window.focus(&self.title, cx);
        self.paste = match self.shown {
            Screen::Paste => Some(self.paste_form(window, cx)),
            _ => None,
        };
        self.leave_settings();
        match self.shown {
            Screen::Automations => self.enter_automations(window, cx),
            _ => self.leave_automations(),
        }
        if before == Screen::Reels && self.shown != Screen::Reels {
            self.leave_reels(crate::state::reels::PauseCause::LeaveSection, window, cx);
        }
        if self.shown == Screen::Reels {
            self.enter_reels(window, cx);
        }
        if before == Screen::Home
            && self.shown != Screen::Home
            && self.home.update(cx, |home, cx| home.left(cx))
        {
            self.engine_let_go(cx);
        }
        self.menu = None;
        self.signing_out = None;
        self.settle_the_pages(window, cx);
        super::pictures::turn(cx);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(crate::state::pictures::LET_GO_AFTER)
                .await;
            this.update_in(cx, |this, window, cx| {
                // The accounts' own pictures are the shell's, on every screen.
                let kept = |path: &std::path::Path| this.pictures.contains_key(path);
                let went = super::pictures::let_go(kept, window, cx);
                tracing::debug!(went, "pictures of screens no longer shown let go of");
            })
            .ok();
        })
        .detach();

        let look = Look::now(cx).clone();
        match &self.shown {
            Screen::Welcome(account) => {
                // Said before it moves on by itself.
                let who = screens::handle(account);
                self.announce(look.tr_with("welcome", &[("account", &who)]), cx);
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(motion::WELCOME_STAYS).await;
                    this.update_in(cx, |this, window, cx| {
                        this.happened(Event::Welcomed, window, cx);
                    })
                    .ok();
                })
                .detach();
            }
            Screen::Failed { why, retry, .. } => {
                let said = screens::failure(*why, *retry, self.failed_until, &look);
                self.announce(said, cx);
            }
            _ => {}
        }
        if self.asked_to_open.is_some() {
            // Once this screen is entered, not in the middle of it.
            cx.defer_in(window, |this, window, cx| {
                this.open_what_was_asked(window, cx);
            });
        }
        cx.notify();
    }

    /// Opens what the notification pressed is about, once somebody is
    /// signed in: an automation's own page for a run of it, where its
    /// history is, and the automations for what the start said. **Never
    /// out of the editor**: what is being edited stays in front.
    fn open_what_was_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_signed_in() {
            return;
        }
        if self.automations_editing {
            self.asked_to_open = None;
            return;
        }
        if self.shown != Screen::Automations {
            // Asked again once that screen is entered.
            if matches!(
                self.asked_to_open,
                Some(system::Notice::Run { .. } | system::Notice::WhileAway)
            ) {
                self.go(Place::Automations, window, cx);
            } else {
                self.asked_to_open = None;
            }
            return;
        }
        let Some(system::Notice::Run { automation }) = self.asked_to_open.take() else {
            return;
        };
        if let Some(page) = self.automations.clone() {
            // The page moves focus to the shell's title: after this update.
            window.defer(cx, move |window, cx| {
                page.update(cx, |page, cx| {
                    page.show_the_automation(automation, window, cx);
                });
            });
        }
    }

    fn enter_automations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let shell = cx.entity().downgrade();
        let page =
            cx.new(|cx| super::automations::AutomationsPage::new(backend, shell, window, cx));
        self._automations_obs = Some(cx.observe(&page, |shell, page, cx| {
            let page = page.read(cx);
            shell.automations_editing = page.is_editing();
            shell.automations_open = page.has_an_automation_open();
            cx.notify();
        }));
        page.update(cx, |page, cx| page.load_the_automations(window, cx));
        self.automations = Some(page);
        self.automations_editing = false;
        self.automations_open = false;
    }

    fn leave_automations(&mut self) {
        self.automations = None;
        self._automations_obs = None;
        self.automations_editing = false;
        self.automations_open = false;
    }

    pub(crate) fn sync_automations_flags(&mut self, cx: &App) {
        let (editing, open) = self
            .automations
            .as_ref()
            .map(|page| {
                let page = page.read(cx);
                (page.is_editing(), page.has_an_automation_open())
            })
            .unwrap_or((false, false));
        self.automations_editing = editing;
        self.automations_open = open;
    }

    /// Where the screen shown is in its coming and going, now. Asks for the
    /// next frame for as long as it moves.
    pub(crate) fn phase(&self, window: &mut Window, cx: &Context<Self>) -> Phase {
        let look = Look::now(cx);
        let splash = self.shown == Screen::Splash;
        let (through, moved, leaving) = match self.leaving {
            Some(since) => {
                let moved = look.moved(motion::EXIT, 0.0, if splash { 0.94 } else { 1.0 });
                (since.elapsed(), moved, true)
            }
            None => {
                let enter = if matches!(self.shown, Screen::Welcome(_)) {
                    motion::WELCOME_ENTER
                } else {
                    motion::ENTER
                };
                let moved = look.moved(enter, if splash { 0.0 } else { 14.0 }, 1.0);
                let since = self.entered.get().unwrap_or_else(|| {
                    let now = Instant::now();
                    self.entered.set(Some(now));
                    now
                });
                (since.elapsed(), moved, false)
            }
        };
        let at = (through.as_secs_f32() / moved.lasts.as_secs_f32()).min(1.0);
        if at < 1.0 {
            crate::ui::frames::ask(window);
        }
        let eased = motion::ease_out(at);
        // The welcome's own coming in starts from nothing, and the splash
        // leaves whole.
        let through = if splash || matches!(self.shown, Screen::Welcome(_)) {
            0.0
        } else {
            motion::THROUGH
        };
        if leaving {
            Phase {
                presence: 1.0 - (1.0 - through) * eased,
                rise: 0.0,
                scale: 1.0 + (moved.scales - 1.0) * eased,
            }
        } else if splash {
            // The splash is what the window opens on: it does not come in.
            Phase::THERE
        } else {
            Phase {
                presence: through + (1.0 - through) * eased,
                rise: moved.travels * (1.0 - eased),
                scale: 1.0,
            }
        }
    }

    /// Tells a screen reader `said`.
    pub(crate) fn announce(&mut self, said: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.announced = said.into();
        cx.notify();
    }

    /// A read that goes through the engine's browser starts. **The band says
    /// the engine is being prepared** when nothing was answered for as long
    /// as the browser stays open idle, so it is likely starting again.
    pub(crate) fn engine_asked(&mut self, cx: &mut Context<Self>) {
        if !self.engine_is_up() {
            self.say(Status::Starting, cx);
        }
    }

    /// Whether the engine's browser answered lately enough to be up still.
    pub fn engine_is_up(&self) -> bool {
        let kept = if self.rested_since_answered {
            snob_engine::browser::IDLE_UNATTENDED
        } else {
            snob_engine::browser::IDLE
        };
        self.engine_answered.is_some_and(|at| at.elapsed() < kept)
    }

    /// A read that went through the engine's browser was answered: the
    /// browser is up, whatever the answer.
    pub(crate) fn engine_answered(&mut self, cx: &mut Context<Self>) {
        self.engine_answered = Some(Instant::now());
        self.rested_since_answered = self.rest.is_resting();
        self.quiet(|band| band.clear_kind(&Status::Starting), cx);
    }

    /// A read that asked for the engine's browser was let go of before it
    /// answered, or answered without it: the band stops saying the engine
    /// is being prepared, and nothing is learned of the browser.
    pub(crate) fn engine_let_go(&mut self, cx: &mut Context<Self>) {
        self.quiet(|band| band.clear_kind(&Status::Starting), cx);
    }

    /// Turns `status` on in the band, telling a screen reader when what the
    /// band says changed enough to be worth saying.
    fn say(&mut self, status: Status, cx: &mut Context<Self>) {
        self.quiet(|band| band.set(status), cx);
    }

    /// Changes what is on in the band. **A band that empties takes what it
    /// said back from the screen reader**, which would read it again on the
    /// way past though it is over; what something else said since stays.
    fn quiet(&mut self, change: impl FnOnce(&mut Band), cx: &mut Context<Self>) {
        let before = self.band.shown().cloned();
        change(&mut self.band);
        let now = self.band.shown().cloned();
        let line = |status: &Status, cx: &mut Context<Self>| {
            frame::status_line(status, crate::ui::now::of(cx), Look::now(cx)).1
        };
        match (&before, &now) {
            (_, Some(now)) if status::announced(before.as_ref(), Some(now)) => {
                let said = line(now, cx);
                self.announce(said, cx);
            }
            (Some(before), None) if self.announced.as_ref() == line(before, cx).as_str() => {
                self.announced = SharedString::default();
            }
            _ => {}
        }
        cx.notify();
    }

    /// Reads until when Instagram asked the account in use to wait: from its
    /// budget, with nothing sent. The band says so, and stops saying so when
    /// the time comes.
    fn read_the_pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.backend.paused_until();
        cx.spawn_in(window, async move |this, cx| {
            let until = reading.await.ok().flatten();
            let now = snob_core::clock::now();
            let wait = this
                .update_in(cx, |this, _, cx| match until {
                    Some(until) if until.get() > now.get() => {
                        this.say(Status::Paused { until }, cx);
                        Some(Duration::from_secs(
                            (until.get() - now.get()).unsigned_abs(),
                        ))
                    }
                    _ => {
                        this.quiet(Band::clear_pause, cx);
                        None
                    }
                })
                .ok()
                .flatten();
            if let Some(wait) = wait {
                cx.background_executor().timer(wait).await;
                this.update_in(cx, |this, _, cx| {
                    this.quiet(
                        |band| {
                            band.lift_pause_at(snob_core::clock::now());
                        },
                        cx,
                    );
                })
                .ok();
            }
        })
        .detach();
    }

    fn system_said(&mut self, event: system::Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            system::Event::Settings(settings) => {
                tracing::info!(
                    dark = settings.dark,
                    more_contrast = settings.more_contrast,
                    reduce_motion = settings.reduce_motion,
                    reduce_transparency = settings.reduce_transparency,
                    saving_battery = settings.saving_battery,
                    text_scale = settings.text_scale,
                    material = settings.material,
                    "the system's settings changed"
                );
                // **What was chosen over the system holds**: a theme chosen
                // is not moved by the system's.
                let now = Look::now(cx);
                let (chosen, testing) = (now.chosen.clone(), now.testing);
                self.reels_reduce_motion_changed(settings.reduce_motion, cx);
                self.stories_reduce_motion_changed(settings.reduce_motion, cx);
                self.post_reduce_motion_changed(settings.reduce_motion, cx);
                super::look::wear(Look::chosen(settings, chosen, testing), cx);
                // The system's language may be another now.
                if let Some(page) = self.settings.clone() {
                    page.update(cx, |page, cx| page.say_the_search_again(window, cx));
                }
            }
            system::Event::Sleeping => {
                tracing::info!("the system is going to sleep");
                self.pause_reels(crate::state::reels::PauseCause::Sleeping, cx);
                self.pause_stories(window, cx);
                self.pause_post(window, cx);
            }
            system::Event::Woke { slept } => {
                tracing::info!(slept_secs = slept.as_secs(), "the system woke");
                // What a clock was counted against is read again, not
                // counted on.
                self.quiet(
                    |band| {
                        band.lift_pause_at(snob_core::clock::now());
                    },
                    cx,
                );
                if self.active().is_some() {
                    self.read_the_pause(window, cx);
                }
                self.check_the_session(window, cx);
                self.read_the_scan_anew(window, cx);
                if let Some(page) = self.automations.clone() {
                    page.update(cx, |page, cx| page.refresh_from_files(window, cx));
                }
            }
            // What must not be lost is saved by the app, window or not
            // (`background::follow_sessions_ending`).
            system::Event::ShuttingDown => {
                self.pause_reels(crate::state::reels::PauseCause::ShuttingDown, cx);
                self.pause_stories(window, cx);
                self.pause_post(window, cx);
            }
            system::Event::Online(online) => {
                tracing::info!(online, "the network changed");
                if online {
                    self.quiet(Band::clear_offline, cx);
                    self.check_the_session(window, cx);
                    self.read_the_scan_anew(window, cx);
                    if let Some(page) = self.automations.clone() {
                        page.update(cx, |page, cx| page.refresh_from_files(window, cx));
                    }
                    if std::mem::take(&mut self.update_check_deferred) {
                        let checking = self.backend.check_for_update();
                        cx.spawn_in(window, async move |this, cx| {
                            let update = checking.await.unwrap_or(Update::None);
                            this.update_in(cx, |this, window, cx| {
                                tracing::info!(?update, "deferred update check answered");
                                this.happened(Event::Checked(update), window, cx);
                            })
                            .ok();
                        })
                        .detach();
                    }
                } else {
                    self.say(Status::Offline, cx);
                }
            }
            system::Event::Activate => {
                tracing::info!("brought to the front by a second start");
                Rc::clone(&self.system).bring_forward(window, cx);
                cx.activate(true);
            }
            system::Event::Opened { about, act } => {
                tracing::info!(?about, "a notification was pressed");
                match act {
                    system::Act::Reveal(path) => Rc::clone(&self.system).reveal(&path, cx),
                    system::Act::Open => {
                        Rc::clone(&self.system).bring_forward(window, cx);
                        cx.activate(true);
                        if about == system::Notice::ClientAsking {
                            self.show_clients_asking(window, cx);
                        } else {
                            self.asked_to_open = Some(about);
                            self.open_what_was_asked(window, cx);
                        }
                    }
                }
            }
            system::Event::Visible(visible) => {
                tracing::info!(visible, "the window's visibility changed");
                self.reels_window_visible(visible, cx);
                self.stories_window_visible(visible, window, cx);
                self.post_window_visible(visible, cx);
            }
            system::Event::DisplaysChanged => {
                tracing::debug!("displays or DPI changed");
                self.system.displays_changed();
                if self.system.shows_windows() {
                    super::window::clamp_to_display(window, cx);
                }
            }
            system::Event::Locked(locked) => {
                tracing::debug!(locked, "the desktop session lock changed");
                if locked {
                    self.pause_reels(crate::state::reels::PauseCause::WindowHidden, cx);
                    self.pause_stories(window, cx);
                    self.pause_post(window, cx);
                }
            }
        }
        cx.notify();
    }
}

/// Records the window opened, the displays it is shown on and the GPU it
/// is drawn with, **as numbers and closed tokens**: a GPU's names are read
/// and let go (`state::telemetry::gpu`).
fn record_what_the_window_is_on(backend: &dyn Backend, window: &Window, cx: &App) {
    backend.record(recorded::Event::Window {
        what: recorded::WindowEvent::Opened,
    });
    backend.record(crate::state::telemetry::displays(
        cx.displays().len(),
        window.scale_factor(),
        window.refresh_interval(cx),
    ));
    if let Some(gpu) = window.gpu_specs() {
        backend.record(crate::state::telemetry::gpu(
            &gpu.device_name,
            &gpu.driver_name,
            gpu.is_software_emulated,
        ));
    }
}

impl Shell {
    /// The window has stopped moving: where it is is remembered, and it is
    /// recorded as resized, or as filling the screen. Once for each place
    /// it settles in (`Settled`).
    fn window_settled(&mut self, window: &Window) {
        let placed = super::window::placement(window);
        let what = if window.is_fullscreen() {
            recorded::WindowEvent::Fullscreen
        } else if window.is_maximized() {
            recorded::WindowEvent::Maximized
        } else {
            recorded::WindowEvent::Resized
        };
        if !self.settled.anew(placed, what) {
            return;
        }
        self.backend.remember_window(placed);
        self.backend.record(recorded::Event::Window { what });
    }
}

/// How a picture came to be drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Arrival {
    /// Not asked for in a frame yet.
    Unseen,
    /// Asked for, and still being read.
    Reading,
    /// Read before the first frame that showed it: drawn at once.
    AtOnce,
    /// Read while a frame waited for it, at this moment: it comes in.
    At(Instant),
}

/// A picture the app draws: when its file was written, and how it came.
#[derive(Debug, Clone, Copy)]
struct Picture {
    kept_at: Option<SystemTime>,
    arrival: Arrival,
}

/// What a frame was drawn in, kept so a run seen ended at a later frame is
/// told with what its own last frame had.
#[derive(Debug, Clone, Copy)]
struct DrawnIn {
    display: Option<Duration>,
    active: bool,
    power: PowerMode,
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let asked = crate::ui::frames::asked(window);
        // A frame is something moving: the app wakes before it is drawn.
        self.stirred = cx.background_executor().now();
        let drawn_in = DrawnIn {
            display: window.refresh_interval(cx),
            active: window.is_window_active(),
            power: cx.power_mode(),
        };
        let frame_label = self
            .reels_frame_label(cx)
            .or_else(|| self.stories_frame_label(cx))
            .or_else(|| self.post_frame_label(cx));
        if let Some(run) = self.frames.drew_as(self.stirred, asked, frame_label) {
            let seen = match run.ended {
                Some(_) => self.drawn_in.unwrap_or(drawn_in),
                None => drawn_in,
            };
            tracing::debug!(
                target: "snob_desktop::frames",
                label = run.label,
                frames = run.frames,
                mean_ms = run.mean_ms,
                p95_ms = run.p95_ms,
                worst_ms = run.worst_ms,
                hz = run.hz,
                ended_ms_ago = run.ended.map(|gap| gap.as_secs_f32() * 1000.0),
                display = ?seen.display,
                active = seen.active,
                power = ?seen.power,
                thermal = ?cx.thermal_state(),
                "frames drawn"
            );
            if let Some(summed) = self.frames_sum.add(&run) {
                self.backend.record(summed);
            }
        }
        self.drawn_in = Some(drawn_in);
        self.watch_the_scroll(window, cx);
        self.judge_the_rest(window, cx);
        self.see_the_pictures(window, cx);
        let phase = self.phase(window, cx);
        self.glow.begin(Look::now(cx), phase.presence, window);
        let screen: AnyElement = screens::render(self, phase, window, cx);
        // Built here, as the screen is, and not inside the frame: their
        // rows are the deepest thing the app draws, and the frame's own
        // locals under them are more than the main thread's stack holds in
        // a debug build.
        let look = Look::now(cx).clone();
        let settings = screens::settings::modal(self, &look, window, cx);
        frame::render(self, screen, settings, window, cx)
    }
}
