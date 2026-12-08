//! Which screen is shown, and what moves the app from one to the next: the
//! start, the two ways to sign in, the update that may come between, the
//! error, the welcome, how far a first way in has come, and once somebody
//! is signed in the sections and the settings. **A function of what happened, with no clock, no
//! window and no engine in it**, so every path of the flow is a test here
//! before it is a screen.

use std::time::Duration;

use snob_engine::accounts::login::Failure;

use snob_core::flags::{Build, Flag, Flags};
use snob_core::sets::ScanSet;

use super::profile::Side;

/// How a person chose to sign in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// In a window of snob's own browser.
    Browser,
    /// By pasting a `sessionid`.
    Paste,
}

/// An account as a screen names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub pk: snob_core::Pk,
    pub username: Option<String>,
}

/// What the app found on this computer when it started: the accounts the
/// command line signed in as are the app's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// Nobody is signed in.
    Nobody,
    /// The account in use, with a session stored.
    SignedIn(Named),
    /// The account in use, whose session is gone or no longer works.
    Expired(Named),
}

/// What is known about a newer version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    /// The check has not answered yet.
    Unknown,
    /// There is none, or the check could not be made (no network, a failure).
    None,
    /// There is one and the app replaces itself with it.
    Ready,
    /// There is one and a package manager installed the app: said in the
    /// band, never applied by the app.
    ByItsManager,
}

/// Where the update between choosing a method and using it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Updating {
    Checking,
    /// A whole number from 0 to 100, when the size is known.
    Downloading(Option<u8>),
    Restarting,
}

/// A screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Splash,
    /// "Let's get started." With an account when its session expired; with
    /// `back` when it was reached from a signed-in app to add an account.
    Start {
        expired: Option<Named>,
        back: bool,
    },
    Updating {
        then: Method,
        at: Updating,
    },
    Browser,
    Paste,
    Failed {
        why: Failure,
        /// The code the failure was logged under.
        id: String,
        /// What "Try again" goes back to.
        retry: Method,
    },
    Welcome(Named),
    Home,
    Search,
    Reels,
    Automations,
    Settings,
    /// An account's profile, the viewer's own or another's.
    Profile(Named),
    /// One of an account's lists, read as it is shown.
    People {
        owner: Named,
        side: Side,
    },
    /// A set of an account's stored scan: **read from what was stored,
    /// nothing sent**.
    Scan {
        owner: Named,
        set: ScanSet,
    },
}

impl Screen {
    /// Whether this is a screen of an app somebody is signed in to: a
    /// section, the settings, or a page opened from them.
    pub fn signed_in(&self) -> bool {
        matches!(
            self,
            Self::Home
                | Self::Search
                | Self::Reels
                | Self::Automations
                | Self::Settings
                | Self::Profile(_)
                | Self::People { .. }
                | Self::Scan { .. }
        )
    }

    /// Whether this is a page opened from another screen, which "back"
    /// returns to: a profile, a list or a scan's set.
    pub fn is_a_page(&self) -> bool {
        matches!(
            self,
            Self::Profile(_) | Self::People { .. } | Self::Scan { .. }
        )
    }
}

/// A step of a person's first way in, in its order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The start: how to sign in.
    Choose,
    /// Signing in, with the update between and a failure on the way.
    SignIn,
    /// The notice of what snob records, on Home.
    Notice,
}

/// Where a first way in stands: its step, which of how many it is, and how
/// many are behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub step: Step,
    pub at: u8,
    pub of: u8,
    pub done: u8,
}

/// The way in's progress on `screen`: only on a `first` way in, with the
/// notice as its last step while it is `notice_due`. None on the splash, on
/// an account added beside another, on a session that stopped working, and
/// once somebody signed in has nothing left to do.
pub fn onboarding(screen: &Screen, first: bool, notice_due: bool) -> Option<Progress> {
    if !first {
        return None;
    }
    let of = if notice_due { 3 } else { 2 };
    let (step, at, done) = match screen {
        Screen::Start {
            expired: None,
            back: false,
        } => (Step::Choose, 1, 0),
        Screen::Updating { .. } | Screen::Browser | Screen::Paste | Screen::Failed { .. } => {
            (Step::SignIn, 2, 1)
        }
        Screen::Welcome(_) | Screen::Home if notice_due => (Step::Notice, 3, 2),
        Screen::Welcome(_) => (Step::SignIn, 2, 2),
        _ => return None,
    };
    Some(Progress { step, at, of, done })
}

/// A section of the app, which the rail goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Home,
    Search,
    Reels,
    Automations,
}

impl Place {
    /// Every section, in the rail's order, shown or not.
    pub const ALL: [Self; 4] = [Self::Home, Self::Search, Self::Reels, Self::Automations];

    /// The sections `flags` offer, in the rail's order: the rail's buttons,
    /// the palette's commands, and what `Go` takes the app to. Search only
    /// where its flag is on; off, its screen and its look stay in place.
    pub fn shown(flags: &Flags) -> &'static [Self] {
        if flags.on(Flag::Search) {
            &Self::ALL
        } else {
            &[Self::Home, Self::Reels, Self::Automations]
        }
    }

    /// The screen of this section.
    pub fn screen(self) -> Screen {
        match self {
            Self::Home => Screen::Home,
            Self::Search => Screen::Search,
            Self::Reels => Screen::Reels,
            Self::Automations => Screen::Automations,
        }
    }

    /// The section `screen` is, when it is one.
    pub fn of(screen: &Screen) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|place| place.screen() == *screen)
    }
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The app finished loading: what it found, and the method chosen before
    /// a restart for an update, when there was one.
    Loaded {
        found: Found,
        resume: Option<Method>,
    },
    Chose(Method),
    /// The update check answered, or the app stopped waiting for it.
    Checked(Update),
    Downloaded(Option<u8>),
    /// The download is whole and checked: the app restarts.
    Staged,
    /// The update could not be fetched: the app goes on as it is.
    UpdateFailed,
    SignedIn(Named),
    /// The person closed the login window, or canceled.
    GaveUp,
    Failed {
        why: Failure,
        id: String,
    },
    Retry,
    Back,
    /// The welcome has been shown for as long as it stays.
    Welcomed,
    /// To a section of the app.
    Go(Place),
    OpenSettings,
    AddAccount,
    /// The account in use was signed out; `next` is the account now in use,
    /// when another is signed in.
    SignedOut {
        next: Option<Named>,
    },
    /// The session of the account in use stopped working.
    Expired(Named),
    /// To an account's profile, from wherever somebody signed in is.
    OpenProfile(Named),
    /// To one of an account's lists, once it may be read: **asked first
    /// when it is not the viewer's own** (`state::profile::asks_first`),
    /// and this comes only after the yes.
    OpenList {
        owner: Named,
        side: Side,
    },
    /// To a set of an account's stored scan, which sends nothing.
    OpenSet {
        owner: Named,
        set: ScanSet,
    },
}

/// Something to do beside showing a screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Give the check this long, then go on without it.
    WaitForTheCheck(Duration),
    /// Fetch the update, remembering the method for after the restart.
    Download {
        then: Method,
    },
    Restart,
    /// Open snob's browser window on the login page.
    OpenBrowser,
    /// Close it, when it is open.
    CloseBrowser,
    /// Say once that the update failed and the app goes on as it is.
    SayUpdateFailed,
    /// Forget the method remembered for after a restart.
    ForgetResume,
}

/// The most steps the way back holds; past it, the oldest is forgotten.
pub const MOST_STEPS_BACK: usize = 50;

/// How long the check is waited for once a method is chosen.
pub const CHECK_PATIENCE: Duration = Duration::from_secs(8);

/// The flow: the screen shown and what is known about an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    screen: Screen,
    update: Update,
    /// Whether an account is signed in and in use: what "back" from the
    /// start screen returns to.
    signed_in: bool,
    /// **Every screen somebody signed in went through to the one shown**,
    /// the newest last: what "back" returns to, one step at a time.
    /// Forgotten when the frame closes (an account added, signed out, or
    /// its session gone).
    trail: Vec<Screen>,
    /// The engine's flags, which decide the sections offered.
    flags: Flags,
    /// Whether the way in walked now is a first one: nobody was found signed
    /// in, or the last account was signed out. Not an account added beside
    /// another, and not a session that stopped working.
    first: bool,
}

impl Default for Flow {
    fn default() -> Self {
        Self {
            screen: Screen::Splash,
            update: Update::Unknown,
            signed_in: false,
            trail: Vec::new(),
            // What the registry ships, until the engine's are followed.
            flags: Flags::shipped(Build::Released),
            first: false,
        }
    }
}

impl Flow {
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// Whether the way in walked now is a first one, which shows how far it
    /// has come (`onboarding`).
    pub fn first(&self) -> bool {
        self.first
    }

    /// What is known about a newer version, for the band.
    pub fn update(&self) -> Update {
        self.update
    }

    /// The section the screen shown belongs to: the section itself, or for
    /// a page the screen its run of pages was opened from, when that is a
    /// section. None on the settings and on the way in.
    pub fn section(&self) -> Option<Place> {
        Place::of(&self.screen).or_else(|| {
            self.screen
                .is_a_page()
                .then(|| {
                    self.trail
                        .iter()
                        .rev()
                        .find(|screen| !screen.is_a_page())
                        .and_then(Place::of)
                })
                .flatten()
        })
    }

    /// Whether the screen shown has a step to go back to.
    pub fn can_go_back(&self) -> bool {
        self.screen.signed_in() && !self.trail.is_empty()
    }

    /// The screens gone through to the one shown, the newest last.
    pub fn trail(&self) -> &[Screen] {
        &self.trail
    }

    /// The sections offered, in the rail's order.
    pub fn offered(&self) -> &'static [Place] {
        Place::shown(&self.flags)
    }

    /// Follows the engine's `flags`: a section no longer offered leaves the
    /// way back, and when it is the screen shown, home is shown in its
    /// place. Whether the screen shown changed.
    pub fn follow_flags(&mut self, flags: Flags) -> bool {
        self.flags = flags;
        let offered = self.offered();
        let hidden =
            |screen: &Screen| Place::of(screen).is_some_and(|place| !offered.contains(&place));
        self.trail.retain(|screen| !hidden(screen));
        self.trail.dedup();
        let away = hidden(&self.screen);
        if away {
            self.screen = Screen::Home;
        }
        while self.trail.last() == Some(&self.screen) {
            self.trail.pop();
        }
        away
    }

    /// Shows `set` of the scan's results shown in its place, **with no
    /// step**: the filters' choice, which a step back to the results shows
    /// again. Whether the screen shown was a scan's set to change.
    pub fn retarget(&mut self, set: ScanSet) -> bool {
        match &mut self.screen {
            Screen::Scan { set: shown, .. } if *shown != set => {
                *shown = set;
                true
            }
            _ => false,
        }
    }

    /// `next` shown in place of the screen shown, which back returns to;
    /// nothing at all when it is the screen shown.
    fn stepped(&mut self, next: Screen) -> Option<(Screen, Vec<Effect>)> {
        if next == self.screen {
            return None;
        }
        self.trail.push(self.screen.clone());
        if self.trail.len() > MOST_STEPS_BACK {
            self.trail.remove(0);
        }
        Some((next, Vec::new()))
    }

    fn start(&self, expired: Option<Named>) -> Screen {
        Screen::Start {
            expired,
            back: self.signed_in,
        }
    }

    fn method(method: Method) -> (Screen, Vec<Effect>) {
        match method {
            Method::Browser => (Screen::Browser, vec![Effect::OpenBrowser]),
            Method::Paste => (Screen::Paste, Vec::new()),
        }
    }

    /// The screen after a method was chosen, given what the check said.
    fn after_choosing(&self, then: Method) -> (Screen, Vec<Effect>) {
        match self.update {
            Update::Unknown => (
                Screen::Updating {
                    then,
                    at: Updating::Checking,
                },
                vec![Effect::WaitForTheCheck(CHECK_PATIENCE)],
            ),
            Update::Ready => (
                Screen::Updating {
                    then,
                    at: Updating::Downloading(None),
                },
                vec![Effect::Download { then }],
            ),
            Update::None | Update::ByItsManager => Self::method(then),
        }
    }

    /// Takes `event` and answers what to do beside showing the new screen.
    /// **An event that means nothing on the screen shown changes nothing**:
    /// a late answer to a screen already left is not an error.
    pub fn on(&mut self, event: Event) -> Vec<Effect> {
        let (screen, effects) = match (&self.screen, event) {
            (Screen::Splash, Event::Loaded { found, resume }) => {
                self.first = matches!(found, Found::Nobody);
                match (found, resume) {
                    (Found::SignedIn(_), _) => {
                        self.signed_in = true;
                        (Screen::Home, vec![Effect::ForgetResume])
                    }
                    // Back from the restart an update asked for: straight to the
                    // method chosen before it, with no second check.
                    (Found::Nobody | Found::Expired(_), Some(method)) => {
                        let (screen, mut effects) = Self::method(method);
                        effects.push(Effect::ForgetResume);
                        (screen, effects)
                    }
                    (Found::Nobody, None) => (self.start(None), Vec::new()),
                    (Found::Expired(account), None) => (self.start(Some(account)), Vec::new()),
                }
            }

            // The check answers whenever it does, on whichever screen.
            (
                Screen::Updating {
                    then,
                    at: Updating::Checking,
                },
                Event::Checked(update),
            ) => {
                let then = *then;
                match update {
                    // Waited for and not answered: on without it, and a later
                    // answer is still taken for the band.
                    Update::Unknown => Self::method(then),
                    known => {
                        self.update = known;
                        self.after_choosing(then)
                    }
                }
            }
            (_, Event::Checked(update)) => {
                if update != Update::Unknown {
                    self.update = update;
                }
                return Vec::new();
            }

            (Screen::Start { .. }, Event::Chose(method)) => self.after_choosing(method),
            (Screen::Start { back: true, .. }, Event::Back) => (Screen::Home, Vec::new()),

            (
                Screen::Updating {
                    then,
                    at: Updating::Downloading(_),
                },
                Event::Downloaded(percent),
            ) => (
                Screen::Updating {
                    then: *then,
                    at: Updating::Downloading(percent),
                },
                Vec::new(),
            ),
            (
                Screen::Updating {
                    then,
                    at: Updating::Downloading(_),
                },
                Event::Staged,
            ) => (
                Screen::Updating {
                    then: *then,
                    at: Updating::Restarting,
                },
                vec![Effect::Restart],
            ),
            (Screen::Updating { then, .. }, Event::UpdateFailed) => {
                let then = *then;
                self.update = Update::None;
                let (screen, mut effects) = Self::method(then);
                effects.push(Effect::SayUpdateFailed);
                effects.push(Effect::ForgetResume);
                (screen, effects)
            }

            (Screen::Browser | Screen::Paste, Event::SignedIn(account)) => {
                self.signed_in = true;
                (Screen::Welcome(account), Vec::new())
            }
            // Signed in from somewhere else while this screen waited: the
            // command line did it.
            (Screen::Start { back: false, .. }, Event::SignedIn(account)) => {
                self.signed_in = true;
                (Screen::Welcome(account), Vec::new())
            }
            // A window closed or a login canceled is a change of mind, not a
            // failure: back to where the method was chosen.
            (Screen::Browser, Event::GaveUp | Event::Back) => {
                (self.start(None), vec![Effect::CloseBrowser])
            }
            (Screen::Paste, Event::Back) => (self.start(None), Vec::new()),
            (Screen::Browser, Event::Failed { why, id }) => (
                Screen::Failed {
                    why,
                    id,
                    retry: Method::Browser,
                },
                vec![Effect::CloseBrowser],
            ),
            (Screen::Paste, Event::Failed { why, id }) => (
                Screen::Failed {
                    why,
                    id,
                    retry: Method::Paste,
                },
                Vec::new(),
            ),

            (Screen::Failed { retry, .. }, Event::Retry) => Self::method(*retry),
            (Screen::Failed { .. }, Event::Back) => (self.start(None), Vec::new()),

            (Screen::Welcome(_), Event::Welcomed) => (Screen::Home, Vec::new()),

            // The same page again is no new page.
            (Screen::Profile(shown), Event::OpenProfile(account)) if shown.pk == account.pk => {
                return Vec::new();
            }
            (screen, Event::OpenProfile(account)) if screen.signed_in() => {
                match self.stepped(Screen::Profile(account)) {
                    Some(stepped) => stepped,
                    None => return Vec::new(),
                }
            }
            (screen, Event::OpenList { owner, side }) if screen.signed_in() => {
                match self.stepped(Screen::People { owner, side }) {
                    Some(stepped) => stepped,
                    None => return Vec::new(),
                }
            }
            (screen, Event::OpenSet { owner, set }) if screen.signed_in() => {
                match self.stepped(Screen::Scan { owner, set }) {
                    Some(stepped) => stepped,
                    None => return Vec::new(),
                }
            }
            (screen, Event::Back) if screen.signed_in() => match self.trail.pop() {
                Some(before) => (before, Vec::new()),
                // A page with nothing before it, which cannot be: home.
                None if screen.is_a_page() => (Screen::Home, Vec::new()),
                None => return Vec::new(),
            },

            (screen, Event::Go(place)) if screen.signed_in() && self.offered().contains(&place) => {
                match self.stepped(place.screen()) {
                    Some(stepped) => stepped,
                    None => return Vec::new(),
                }
            }
            (screen, Event::OpenSettings) if screen.signed_in() => {
                match self.stepped(Screen::Settings) {
                    Some(stepped) => stepped,
                    None => return Vec::new(),
                }
            }
            (screen, Event::AddAccount) if screen.signed_in() => {
                self.first = false;
                self.trail.clear();
                (self.start(None), Vec::new())
            }

            (screen, Event::SignedOut { next: Some(_) }) if screen.signed_in() => {
                self.trail.clear();
                (Screen::Home, Vec::new())
            }
            (screen, Event::SignedOut { next: None }) if screen.signed_in() => {
                self.first = true;
                self.signed_in = false;
                self.trail.clear();
                (self.start(None), Vec::new())
            }
            (screen, Event::Expired(account)) if screen.signed_in() => {
                self.first = false;
                self.signed_in = false;
                self.trail.clear();
                (self.start(Some(account)), Vec::new())
            }

            _ => return Vec::new(),
        };
        self.screen = screen;
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> Named {
        Named {
            pk: 42.into(),
            username: Some("me".into()),
        }
    }

    fn loaded(found: Found) -> Event {
        Event::Loaded {
            found,
            resume: None,
        }
    }

    fn start() -> Screen {
        Screen::Start {
            expired: None,
            back: false,
        }
    }

    /// A flow that has taken `events`, and what the last one asked for.
    fn after(events: impl IntoIterator<Item = Event>) -> (Flow, Vec<Effect>) {
        let mut flow = Flow::default();
        let mut effects = Vec::new();
        for event in events {
            effects = flow.on(event);
        }
        (flow, effects)
    }

    #[test]
    fn an_account_the_command_line_signed_in_goes_straight_home() {
        let (flow, _) = after([loaded(Found::SignedIn(me()))]);
        assert_eq!(flow.screen(), &Screen::Home);
    }

    #[test]
    fn nobody_signed_in_is_asked_how_to_start() {
        let (flow, effects) = after([loaded(Found::Nobody)]);
        assert_eq!(flow.screen(), &start());
        assert!(effects.is_empty());
    }

    #[test]
    fn an_expired_session_is_not_a_new_person() {
        let (flow, _) = after([loaded(Found::Expired(me()))]);
        assert_eq!(
            flow.screen(),
            &Screen::Start {
                expired: Some(me()),
                back: false
            }
        );
    }

    #[test]
    fn a_check_already_answered_is_never_waited_for() {
        let (flow, effects) = after([
            Event::Checked(Update::None),
            loaded(Found::Nobody),
            Event::Chose(Method::Browser),
        ]);
        assert_eq!(flow.screen(), &Screen::Browser);
        assert_eq!(effects, [Effect::OpenBrowser]);

        let (flow, effects) = after([
            loaded(Found::Nobody),
            Event::Checked(Update::None),
            Event::Chose(Method::Paste),
        ]);
        assert_eq!(flow.screen(), &Screen::Paste);
        assert!(effects.is_empty());
    }

    #[test]
    fn a_check_still_out_is_waited_for_and_then_given_up_on() {
        let (mut flow, effects) = after([loaded(Found::Nobody), Event::Chose(Method::Paste)]);
        assert_eq!(
            flow.screen(),
            &Screen::Updating {
                then: Method::Paste,
                at: Updating::Checking
            }
        );
        assert_eq!(effects, [Effect::WaitForTheCheck(CHECK_PATIENCE)]);

        // The wait ran out with no answer: on to the method, and the answer
        // that comes later still reaches the band.
        assert!(flow.on(Event::Checked(Update::Unknown)).is_empty());
        assert_eq!(flow.screen(), &Screen::Paste);
        assert_eq!(flow.update(), Update::Unknown);
        flow.on(Event::Checked(Update::ByItsManager));
        assert_eq!(flow.screen(), &Screen::Paste);
        assert_eq!(flow.update(), Update::ByItsManager);
    }

    #[test]
    fn an_update_is_fetched_then_the_app_restarts_into_the_method_chosen() {
        let (mut flow, effects) = after([
            loaded(Found::Nobody),
            Event::Chose(Method::Browser),
            Event::Checked(Update::Ready),
        ]);
        assert_eq!(
            flow.screen(),
            &Screen::Updating {
                then: Method::Browser,
                at: Updating::Downloading(None)
            }
        );
        assert_eq!(
            effects,
            [Effect::Download {
                then: Method::Browser
            }]
        );

        flow.on(Event::Downloaded(Some(63)));
        assert_eq!(
            flow.screen(),
            &Screen::Updating {
                then: Method::Browser,
                at: Updating::Downloading(Some(63))
            }
        );
        assert_eq!(flow.on(Event::Staged), [Effect::Restart]);
        assert_eq!(
            flow.screen(),
            &Screen::Updating {
                then: Method::Browser,
                at: Updating::Restarting
            }
        );

        // The app that starts after it: no start screen, no second check.
        let (flow, effects) = after([Event::Loaded {
            found: Found::Nobody,
            resume: Some(Method::Browser),
        }]);
        assert_eq!(flow.screen(), &Screen::Browser);
        assert_eq!(effects, [Effect::OpenBrowser, Effect::ForgetResume]);
    }

    #[test]
    fn an_update_a_package_manager_owns_is_never_fetched() {
        let (flow, effects) = after([
            loaded(Found::Nobody),
            Event::Checked(Update::ByItsManager),
            Event::Chose(Method::Paste),
        ]);
        assert_eq!(flow.screen(), &Screen::Paste);
        assert!(effects.is_empty());
        assert_eq!(flow.update(), Update::ByItsManager);
    }

    #[test]
    fn an_update_that_fails_is_said_once_and_the_app_goes_on() {
        let (mut flow, _) = after([
            loaded(Found::Nobody),
            Event::Checked(Update::Ready),
            Event::Chose(Method::Paste),
        ]);
        let effects = flow.on(Event::UpdateFailed);
        assert_eq!(flow.screen(), &Screen::Paste);
        assert_eq!(effects, [Effect::SayUpdateFailed, Effect::ForgetResume]);
        // Not offered again in this run.
        assert_eq!(flow.update(), Update::None);
    }

    #[test]
    fn a_sign_in_from_elsewhere_is_welcomed_unless_an_account_is_being_added() {
        let (flow, effects) = after([loaded(Found::Nobody), Event::SignedIn(me())]);
        assert_eq!(flow.screen(), &Screen::Welcome(me()));
        assert!(effects.is_empty());

        let (flow, _) = after([
            loaded(Found::SignedIn(me())),
            Event::AddAccount,
            Event::SignedIn(me()),
        ]);
        assert!(
            matches!(flow.screen(), Screen::Start { back: true, .. }),
            "{:?}",
            flow.screen()
        );
    }

    #[test]
    fn closing_the_login_window_is_no_error() {
        let (mut flow, _) = after([
            Event::Checked(Update::None),
            loaded(Found::Nobody),
            Event::Chose(Method::Browser),
        ]);
        assert_eq!(flow.on(Event::GaveUp), [Effect::CloseBrowser]);
        assert_eq!(flow.screen(), &start());
    }

    #[test]
    fn a_failure_offers_the_same_method_again_or_the_way_back() {
        for (method, opens) in [
            (Method::Browser, vec![Effect::OpenBrowser]),
            (Method::Paste, Vec::new()),
        ] {
            let failed = || {
                after([
                    Event::Checked(Update::None),
                    loaded(Found::Nobody),
                    Event::Chose(method),
                    Event::Failed {
                        why: Failure::Rejected,
                        id: "7K2Q-9FMX".into(),
                    },
                ])
                .0
            };
            let mut flow = failed();
            assert_eq!(
                flow.screen(),
                &Screen::Failed {
                    why: Failure::Rejected,
                    id: "7K2Q-9FMX".into(),
                    retry: method
                }
            );
            assert_eq!(flow.on(Event::Retry), opens);
            assert_eq!(
                flow.screen(),
                &match method {
                    Method::Browser => Screen::Browser,
                    Method::Paste => Screen::Paste,
                }
            );

            let mut flow = failed();
            flow.on(Event::Back);
            assert_eq!(flow.screen(), &start());
        }
    }

    #[test]
    fn signing_in_is_welcomed_and_then_home() {
        let (mut flow, _) = after([
            Event::Checked(Update::None),
            loaded(Found::Nobody),
            Event::Chose(Method::Paste),
            Event::SignedIn(me()),
        ]);
        assert_eq!(flow.screen(), &Screen::Welcome(me()));
        flow.on(Event::Welcomed);
        assert_eq!(flow.screen(), &Screen::Home);
    }

    #[test]
    fn adding_an_account_can_be_backed_out_of() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me())), Event::AddAccount]);
        assert_eq!(
            flow.screen(),
            &Screen::Start {
                expired: None,
                back: true
            }
        );
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &Screen::Home);
    }

    #[test]
    fn signing_out_goes_to_the_next_account_or_to_the_start() {
        let other = Named {
            pk: 9001.into(),
            username: Some("someone".into()),
        };
        let (flow, _) = after([
            loaded(Found::SignedIn(me())),
            Event::SignedOut { next: Some(other) },
        ]);
        assert_eq!(flow.screen(), &Screen::Home);

        let (flow, _) = after([
            loaded(Found::SignedIn(me())),
            Event::OpenSettings,
            Event::SignedOut { next: None },
        ]);
        assert_eq!(flow.screen(), &start());
    }

    #[test]
    fn a_session_that_stops_working_asks_that_account_to_sign_in_again() {
        let (flow, _) = after([loaded(Found::SignedIn(me())), Event::Expired(me())]);
        assert_eq!(
            flow.screen(),
            &Screen::Start {
                expired: Some(me()),
                back: false
            }
        );
    }

    #[test]
    fn the_sections_and_the_settings_are_reached_from_one_another() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        for place in [Place::Reels, Place::Automations, Place::Home] {
            flow.on(Event::OpenSettings);
            assert_eq!(flow.screen(), &Screen::Settings);
            assert!(flow.on(Event::Go(place)).is_empty());
            assert_eq!(flow.screen(), &place.screen());
            assert_eq!(Place::of(flow.screen()), Some(place));
            assert!(flow.screen().signed_in() && !flow.screen().is_a_page());
        }
        // Signing out and adding an account work from any of them.
        flow.on(Event::Go(Place::Automations));
        flow.on(Event::AddAccount);
        assert_eq!(
            flow.screen(),
            &Screen::Start {
                expired: None,
                back: true
            }
        );
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &Screen::Home);
        flow.on(Event::Go(Place::Reels));
        flow.on(Event::SignedOut { next: None });
        assert_eq!(flow.screen(), &start());
    }

    /// The flags of a development build with `on` kept for Search.
    fn search(on: bool) -> Flags {
        let mut stored = snob_core::flags::Stored::default();
        stored.turn(Flag::Search, on);
        snob_core::flags::resolve(Build::Development, &stored, &Default::default())
    }

    #[test]
    fn search_is_reached_only_where_its_flag_is_on() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        assert!(!flow.offered().contains(&Place::Search), "what ships");
        flow.on(Event::Go(Place::Search));
        assert_eq!(flow.screen(), &Screen::Home);

        assert!(!flow.follow_flags(search(true)));
        assert_eq!(flow.offered(), Place::ALL);
        flow.on(Event::Go(Place::Search));
        assert_eq!(flow.screen(), &Screen::Search);
    }

    #[test]
    fn a_section_turned_off_is_left_for_home_and_forgotten_on_the_way_back() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        flow.follow_flags(search(true));
        flow.on(Event::Go(Place::Reels));
        flow.on(Event::Go(Place::Search));
        flow.on(Event::Go(Place::Home));
        flow.on(Event::Go(Place::Search));
        assert_eq!(
            flow.trail(),
            [Screen::Home, Screen::Reels, Screen::Search, Screen::Home]
        );

        assert!(flow.follow_flags(search(false)));
        assert_eq!(flow.screen(), &Screen::Home);
        assert_eq!(flow.trail(), [Screen::Home, Screen::Reels]);
        assert!(!flow.offered().contains(&Place::Search));
        assert!(!flow.follow_flags(search(false)), "nothing more to leave");
    }

    #[test]
    fn no_section_is_reached_before_somebody_is_signed_in() {
        let (mut flow, _) = after([loaded(Found::Nobody)]);
        for event in [Event::Go(Place::Reels), Event::OpenSettings] {
            assert!(flow.on(event).is_empty());
            assert_eq!(flow.screen(), &start());
        }
        assert!(!Screen::Splash.signed_in() && !start().signed_in());
    }

    #[test]
    fn an_answer_to_a_screen_already_left_changes_nothing() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        for late in [
            Event::SignedIn(me()),
            Event::GaveUp,
            Event::Retry,
            Event::Welcomed,
            Event::Staged,
            Event::Failed {
                why: Failure::Network,
                id: String::new(),
            },
        ] {
            assert!(flow.on(late).is_empty());
            assert_eq!(flow.screen(), &Screen::Home);
        }
    }

    fn someone() -> Named {
        Named {
            pk: 9001.into(),
            username: Some("someone".into()),
        }
    }

    #[test]
    fn a_profile_and_its_lists_go_back_the_way_they_came() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        flow.on(Event::Go(Place::Reels));
        flow.on(Event::OpenProfile(me()));
        assert_eq!(flow.screen(), &Screen::Profile(me()));
        assert_eq!(flow.section(), Some(Place::Reels), "still in its section");
        assert!(flow.can_go_back());
        flow.on(Event::OpenList {
            owner: me(),
            side: Side::Following,
        });
        flow.on(Event::OpenProfile(someone()));
        assert_eq!(flow.screen(), &Screen::Profile(someone()));
        assert_eq!(flow.trail().len(), 4, "home, reels, a profile, a list");

        flow.on(Event::Back);
        assert!(matches!(flow.screen(), Screen::People { .. }));
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &Screen::Profile(me()));
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &Screen::Reels);
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &Screen::Home);
        assert!(!flow.can_go_back() && flow.trail().is_empty());
    }

    #[test]
    fn opening_a_set_of_a_scan_is_one_step_to_the_account_s_results() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me())), Event::OpenProfile(someone())]);
        let effects = flow.on(Event::OpenSet {
            owner: someone(),
            set: ScanSet::Fans,
        });
        assert!(effects.is_empty(), "nothing to do but show it: {effects:?}");
        assert_eq!(
            flow.screen(),
            &Screen::Scan {
                owner: someone(),
                set: ScanSet::Fans
            }
        );
        assert!(flow.screen().is_a_page() && flow.screen().signed_in());
        assert_eq!(flow.trail(), [Screen::Home, Screen::Profile(someone())]);
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &Screen::Profile(someone()));
    }

    #[test]
    fn choosing_a_set_in_the_panel_adds_no_step_and_a_step_back_shows_it() {
        let (mut flow, _) = after([
            loaded(Found::SignedIn(me())),
            Event::OpenProfile(someone()),
            Event::OpenSet {
                owner: someone(),
                set: ScanSet::Fans,
            },
        ]);
        let trail = flow.trail().to_vec();
        assert!(flow.retarget(ScanSet::FollowedBy));
        assert!(!flow.retarget(ScanSet::FollowedBy), "the one shown already");
        assert_eq!(flow.trail(), trail, "no step");
        let shown = Screen::Scan {
            owner: someone(),
            set: ScanSet::FollowedBy,
        };
        assert_eq!(flow.screen(), &shown);

        flow.on(Event::OpenProfile(me()));
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &shown, "the set last chosen");

        flow.on(Event::Back);
        assert!(
            !flow.retarget(ScanSet::Friends),
            "only a scan's results are retargeted"
        );
        assert_eq!(flow.screen(), &Screen::Profile(someone()));
    }

    #[test]
    fn opening_the_followers_counter_after_fans_shows_the_followers() {
        let (mut flow, _) = after([
            loaded(Found::SignedIn(me())),
            Event::OpenProfile(me()),
            Event::OpenSet {
                owner: me(),
                set: ScanSet::Fans,
            },
            Event::Back,
        ]);
        flow.on(Event::OpenList {
            owner: me(),
            side: Side::Followers,
        });
        assert_eq!(
            flow.screen(),
            &Screen::People {
                owner: me(),
                side: Side::Followers
            },
            "the list itself, never the fans shown before"
        );
        flow.on(Event::Back);
        flow.on(Event::OpenSet {
            owner: me(),
            set: ScanSet::Followers,
        });
        assert_eq!(
            flow.screen(),
            &Screen::Scan {
                owner: me(),
                set: ScanSet::Followers
            },
            "the scan's followers are a screen of their own"
        );
    }

    #[test]
    fn the_same_screen_again_is_no_new_step_and_sections_and_settings_go_back_too() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me())), Event::OpenProfile(me())]);
        flow.on(Event::OpenProfile(me()));
        assert_eq!(flow.trail(), [Screen::Home]);
        flow.on(Event::OpenProfile(someone()));
        flow.on(Event::Go(Place::Automations));
        flow.on(Event::Go(Place::Automations));
        assert_eq!(flow.screen(), &Screen::Automations);
        flow.on(Event::OpenSettings);
        flow.on(Event::OpenSettings);
        assert_eq!(flow.section(), None);
        assert!(flow.can_go_back());
        assert_eq!(
            flow.trail(),
            [
                Screen::Home,
                Screen::Profile(me()),
                Screen::Profile(someone()),
                Screen::Automations,
            ]
        );

        for before in [
            Screen::Automations,
            Screen::Profile(someone()),
            Screen::Profile(me()),
            Screen::Home,
        ] {
            flow.on(Event::Back);
            assert_eq!(flow.screen(), &before);
        }
        assert!(!flow.can_go_back());
        assert!(flow.on(Event::Back).is_empty());
        assert_eq!(flow.screen(), &Screen::Home, "nowhere further back");
    }

    #[test]
    fn a_page_belongs_to_the_section_its_pages_were_opened_from() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        flow.on(Event::Go(Place::Automations));
        flow.on(Event::OpenProfile(me()));
        flow.on(Event::OpenProfile(someone()));
        assert_eq!(flow.section(), Some(Place::Automations));
        flow.on(Event::OpenSettings);
        flow.on(Event::OpenProfile(me()));
        assert_eq!(flow.section(), None, "opened from the settings");
    }

    #[test]
    fn the_way_back_forgets_its_oldest_steps_past_its_length() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        for _ in 0..MOST_STEPS_BACK {
            flow.on(Event::Go(Place::Reels));
            flow.on(Event::Go(Place::Home));
        }
        assert_eq!(flow.trail().len(), MOST_STEPS_BACK);
        assert_eq!(flow.screen(), &Screen::Home);
    }

    #[test]
    fn no_page_is_opened_before_somebody_is_signed_in_and_signing_out_forgets_the_way() {
        let (mut flow, _) = after([loaded(Found::Nobody)]);
        assert!(flow.on(Event::OpenProfile(me())).is_empty());
        assert_eq!(flow.screen(), &start());

        let (mut flow, _) = after([loaded(Found::SignedIn(me())), Event::OpenProfile(me())]);
        assert!(Screen::Profile(me()).signed_in());
        flow.on(Event::SignedOut { next: None });
        assert_eq!(flow.screen(), &start());
        assert!(flow.trail().is_empty());
    }

    /// The way in's progress where `flow` stands, as (step, at, of, done).
    fn progress(flow: &Flow, notice_due: bool) -> Option<(Step, u8, u8, u8)> {
        onboarding(flow.screen(), flow.first(), notice_due)
            .map(|progress| (progress.step, progress.at, progress.of, progress.done))
    }

    fn failed() -> Event {
        Event::Failed {
            why: Failure::Rejected,
            id: "x".into(),
        }
    }

    #[test]
    fn a_first_way_in_counts_its_steps_up_to_the_notice() {
        let (mut flow, _) = after([Event::Checked(Update::None), loaded(Found::Nobody)]);
        assert_eq!(flow.screen(), &start());
        assert_eq!(progress(&flow, true), Some((Step::Choose, 1, 3, 0)));
        flow.on(Event::Chose(Method::Paste));
        assert_eq!(progress(&flow, true), Some((Step::SignIn, 2, 3, 1)));
        flow.on(failed());
        assert!(matches!(flow.screen(), Screen::Failed { .. }));
        assert_eq!(progress(&flow, true), Some((Step::SignIn, 2, 3, 1)));
        flow.on(Event::Retry);
        assert_eq!(progress(&flow, true), Some((Step::SignIn, 2, 3, 1)));
        flow.on(Event::SignedIn(me()));
        assert_eq!(flow.screen(), &Screen::Welcome(me()));
        assert_eq!(progress(&flow, true), Some((Step::Notice, 3, 3, 2)));
        flow.on(Event::Welcomed);
        assert_eq!(flow.screen(), &Screen::Home);
        assert_eq!(progress(&flow, true), Some((Step::Notice, 3, 3, 2)));
        assert_eq!(progress(&flow, false), None, "the notice read");
    }

    #[test]
    fn without_the_notice_the_way_in_is_two_steps() {
        let (mut flow, _) = after([Event::Checked(Update::None), loaded(Found::Nobody)]);
        assert_eq!(progress(&flow, false), Some((Step::Choose, 1, 2, 0)));
        flow.on(Event::Chose(Method::Paste));
        assert_eq!(progress(&flow, false), Some((Step::SignIn, 2, 2, 1)));
        flow.on(Event::SignedIn(me()));
        assert_eq!(progress(&flow, false), Some((Step::SignIn, 2, 2, 2)));
        flow.on(Event::Welcomed);
        assert_eq!(progress(&flow, false), None);
    }

    #[test]
    fn the_update_on_the_way_is_part_of_signing_in() {
        let (flow, _) = after([loaded(Found::Nobody), Event::Chose(Method::Browser)]);
        assert!(matches!(flow.screen(), Screen::Updating { .. }));
        assert_eq!(progress(&flow, true), Some((Step::SignIn, 2, 3, 1)));

        let (flow, _) = after([Event::Loaded {
            found: Found::Nobody,
            resume: Some(Method::Paste),
        }]);
        assert_eq!(flow.screen(), &Screen::Paste);
        assert_eq!(progress(&flow, false), Some((Step::SignIn, 2, 2, 1)));
    }

    #[test]
    fn adding_an_account_or_signing_in_again_shows_no_progress() {
        let (mut flow, _) = after([
            Event::Checked(Update::None),
            loaded(Found::SignedIn(me())),
            Event::AddAccount,
        ]);
        assert_eq!(progress(&flow, true), None);
        flow.on(Event::Chose(Method::Browser));
        assert_eq!(flow.screen(), &Screen::Browser);
        assert_eq!(progress(&flow, true), None);
        flow.on(Event::GaveUp);
        assert_eq!(progress(&flow, true), None);

        let (mut flow, _) = after([Event::Checked(Update::None), loaded(Found::Expired(me()))]);
        assert_eq!(progress(&flow, true), None);
        flow.on(Event::Chose(Method::Paste));
        assert_eq!(progress(&flow, true), None);
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &start(), "the account is not named again");
        assert_eq!(progress(&flow, true), None);

        let (flow, _) = after([loaded(Found::SignedIn(me())), Event::Expired(me())]);
        assert_eq!(progress(&flow, true), None);
    }

    #[test]
    fn signing_out_of_the_last_account_walks_the_way_in_again() {
        let (flow, _) = after([
            loaded(Found::SignedIn(me())),
            Event::SignedOut { next: None },
        ]);
        assert_eq!(progress(&flow, false), Some((Step::Choose, 1, 2, 0)));
    }

    #[test]
    fn the_splash_and_the_sections_show_no_progress() {
        assert_eq!(progress(&Flow::default(), true), None);
        let (mut flow, _) = after([
            Event::Checked(Update::None),
            loaded(Found::Nobody),
            Event::Chose(Method::Paste),
            Event::SignedIn(me()),
            Event::Welcomed,
        ]);
        assert_eq!(progress(&flow, false), None);
        flow.on(Event::Go(Place::Reels));
        assert_eq!(progress(&flow, false), None);
        flow.on(Event::OpenSettings);
        assert_eq!(progress(&flow, true), None, "only Home carries the notice");
    }

    #[test]
    fn a_way_in_that_is_not_a_first_one_says_nothing_on_any_screen() {
        let screens = [
            Screen::Splash,
            start(),
            Screen::Start {
                expired: Some(me()),
                back: false,
            },
            Screen::Start {
                expired: None,
                back: true,
            },
            Screen::Updating {
                then: Method::Paste,
                at: Updating::Checking,
            },
            Screen::Browser,
            Screen::Paste,
            Screen::Failed {
                why: Failure::Network,
                id: "x".into(),
                retry: Method::Paste,
            },
            Screen::Welcome(me()),
            Screen::Home,
        ];
        for screen in &screens {
            for due in [false, true] {
                assert_eq!(onboarding(screen, false, due), None, "{screen:?}");
            }
        }
        for screen in &screens[2..4] {
            assert_eq!(onboarding(screen, true, true), None, "{screen:?}");
        }
    }
}
