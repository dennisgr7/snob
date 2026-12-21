use std::time::Duration;

use snob_engine::accounts::login::Failure;

use snob_core::flags::{Build, Flag, Flags};
use snob_core::sets::ScanSet;

use super::profile::Side;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Browser,
    Paste,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub pk: snob_core::Pk,
    pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Nobody,
    SignedIn(Named),
    Expired(Named),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    Unknown,
    None,
    Ready,
    OnAsk,
    ByItsManager,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Updating {
    Checking,
    Downloading(Option<u8>),
    Restarting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Splash,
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
        id: String,
        retry: Method,
    },
    Welcome(Named),
    Home,
    Search,
    Reels,
    Automations,
    Profile(Named),
    People {
        owner: Named,
        side: Side,
    },
    Scan {
        owner: Named,
        set: ScanSet,
    },
}

impl Screen {
    pub fn signing_in(&self) -> bool {
        matches!(
            self,
            Self::Start { .. } | Self::Browser | Self::Paste | Self::Failed { .. }
        )
    }

    pub fn signed_in(&self) -> bool {
        matches!(
            self,
            Self::Home
                | Self::Search
                | Self::Reels
                | Self::Automations
                | Self::Profile(_)
                | Self::People { .. }
                | Self::Scan { .. }
        )
    }

    pub fn is_a_page(&self) -> bool {
        matches!(
            self,
            Self::Profile(_) | Self::People { .. } | Self::Scan { .. }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Home,
    Search,
    Reels,
    Automations,
}

impl Place {
    pub const ALL: [Self; 4] = [Self::Home, Self::Search, Self::Reels, Self::Automations];

    pub fn shown(flags: &Flags) -> &'static [Self] {
        if flags.on(Flag::Search) {
            &Self::ALL
        } else {
            &[Self::Home, Self::Reels, Self::Automations]
        }
    }

    pub fn screen(self) -> Screen {
        match self {
            Self::Home => Screen::Home,
            Self::Search => Screen::Search,
            Self::Reels => Screen::Reels,
            Self::Automations => Screen::Automations,
        }
    }

    pub fn of(screen: &Screen) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|place| place.screen() == *screen)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Loaded {
        found: Found,
        resume: Option<Method>,
    },
    Chose(Method),
    Checked(Update),
    Downloaded(Option<u8>),
    Staged,
    UpdateFailed,
    SignedIn(Named),
    GaveUp,
    Failed {
        why: Failure,
        id: String,
    },
    Retry,
    Back,
    Forward,
    Welcomed,
    Go(Place),
    AddAccount,
    SignedOut {
        next: Option<Named>,
    },
    Expired(Named),
    Resumed,
    OpenProfile(Named),
    OpenList {
        owner: Named,
        side: Side,
    },
    OpenSet {
        owner: Named,
        set: ScanSet,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    WaitForTheCheck(Duration),
    Download { then: Method },
    Restart,
    OpenBrowser,
    CloseBrowser,
    SayUpdateFailed,
    ForgetResume,
}

pub const MOST_STEPS_BACK: usize = 50;

pub const CHECK_PATIENCE: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    screen: Screen,
    update: Update,
    signed_in: bool,
    trail: Vec<Screen>,
    ahead: Vec<Screen>,
    flags: Flags,
}

impl Default for Flow {
    fn default() -> Self {
        Self {
            screen: Screen::Splash,
            update: Update::Unknown,
            signed_in: false,
            trail: Vec::new(),
            ahead: Vec::new(),
            flags: Flags::shipped(Build::Released),
        }
    }
}

impl Flow {
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    pub fn update(&self) -> Update {
        self.update
    }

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

    pub fn can_go_back(&self) -> bool {
        self.screen.signed_in() && !self.trail.is_empty()
    }

    pub fn trail(&self) -> &[Screen] {
        &self.trail
    }

    pub fn can_go_forward(&self) -> bool {
        self.screen.signed_in() && !self.ahead.is_empty()
    }

    pub fn ahead(&self) -> &[Screen] {
        &self.ahead
    }

    pub fn way_here(&self) -> Vec<Screen> {
        if !self.screen.signed_in() {
            return Vec::new();
        }
        let mut way = self.trail.clone();
        way.push(self.screen.clone());
        way
    }

    pub fn come_back(&mut self, way: Vec<Screen>) -> bool {
        if self.screen != Screen::Home || !self.trail.is_empty() {
            return false;
        }
        let offered = self.offered();
        let mut way: Vec<Screen> = way
            .into_iter()
            .filter(|screen| match Place::of(screen) {
                Some(place) => offered.contains(&place),
                None => matches!(screen, Screen::Profile(_) | Screen::Scan { .. }),
            })
            .collect();
        way.dedup();
        let Some(screen) = way.pop() else {
            return false;
        };
        self.screen = screen;
        self.trail = way;
        true
    }

    pub fn offered(&self) -> &'static [Place] {
        Place::shown(&self.flags)
    }

    pub fn follow_flags(&mut self, flags: Flags) -> bool {
        self.flags = flags;
        let offered = self.offered();
        let hidden =
            |screen: &Screen| Place::of(screen).is_some_and(|place| !offered.contains(&place));
        self.trail.retain(|screen| !hidden(screen));
        self.trail.dedup();
        self.ahead.retain(|screen| !hidden(screen));
        self.ahead.dedup();
        let away = hidden(&self.screen);
        if away {
            self.screen = Screen::Home;
            self.trail.clear();
            self.ahead.clear();
        }
        while self.trail.last() == Some(&self.screen) {
            self.trail.pop();
        }
        while self.ahead.last() == Some(&self.screen) {
            self.ahead.pop();
        }
        away
    }

    pub fn retarget(&mut self, set: ScanSet) -> bool {
        match &mut self.screen {
            Screen::Scan { set: shown, .. } if *shown != set => {
                *shown = set;
                true
            }
            _ => false,
        }
    }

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
            Update::None | Update::OnAsk | Update::ByItsManager => Self::method(then),
        }
    }

    pub fn on(&mut self, event: Event) -> Vec<Effect> {
        let along = matches!(event, Event::Back | Event::Forward);
        let (screen, effects) = match (&self.screen, event) {
            (Screen::Splash, Event::Loaded { found, resume }) => match (found, resume) {
                (Found::SignedIn(_), _) => {
                    self.signed_in = true;
                    (Screen::Home, vec![Effect::ForgetResume])
                }
                (Found::Nobody | Found::Expired(_), Some(method)) => {
                    let (screen, mut effects) = Self::method(method);
                    effects.push(Effect::ForgetResume);
                    (screen, effects)
                }
                (Found::Nobody, None) => (self.start(None), Vec::new()),
                (Found::Expired(account), None) => (self.start(Some(account)), Vec::new()),
            },

            (
                Screen::Updating {
                    then,
                    at: Updating::Checking,
                },
                Event::Checked(update),
            ) => {
                let then = *then;
                match update {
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
            (Screen::Start { .. }, Event::Resumed) => {
                self.signed_in = true;
                self.trail.clear();
                (Screen::Home, Vec::new())
            }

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

            (Screen::Browser | Screen::Paste, Event::SignedIn(_)) if self.signed_in => {
                (Screen::Home, Vec::new())
            }
            (Screen::Browser | Screen::Paste, Event::SignedIn(account)) => {
                self.signed_in = true;
                (Screen::Welcome(account), Vec::new())
            }
            (Screen::Start { back: false, .. }, Event::SignedIn(account)) => {
                self.signed_in = true;
                (Screen::Welcome(account), Vec::new())
            }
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
            (Screen::Failed { .. }, Event::Chose(method)) => Self::method(method),
            (Screen::Failed { .. }, Event::Back) => (self.start(None), Vec::new()),

            (Screen::Welcome(_), Event::Welcomed) => (Screen::Home, Vec::new()),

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
                Some(before) => {
                    self.ahead.push(screen.clone());
                    (before, Vec::new())
                }
                None if screen.is_a_page() => {
                    self.ahead.push(screen.clone());
                    (Screen::Home, Vec::new())
                }
                None => return Vec::new(),
            },
            (screen, Event::Forward) if screen.signed_in() => {
                let Some(next) = self.ahead.pop() else {
                    return Vec::new();
                };
                self.trail.push(screen.clone());
                (next, Vec::new())
            }

            (screen, Event::Go(place)) if screen.signed_in() && self.offered().contains(&place) => {
                if place.screen() == self.screen {
                    return Vec::new();
                }
                self.trail.clear();
                (place.screen(), Vec::new())
            }
            (screen, Event::AddAccount) if screen.signed_in() => {
                self.trail.clear();
                (self.start(None), Vec::new())
            }

            (screen, Event::SignedOut { next: Some(_) }) if screen.signed_in() => {
                self.trail.clear();
                (Screen::Home, Vec::new())
            }
            (screen, Event::SignedOut { next: None }) if screen.signed_in() => {
                self.signed_in = false;
                self.trail.clear();
                (self.start(None), Vec::new())
            }
            (screen, Event::Expired(account)) if screen.signed_in() => {
                self.signed_in = false;
                self.trail.clear();
                (self.start(Some(account)), Vec::new())
            }

            _ => return Vec::new(),
        };
        if !along {
            self.ahead.clear();
        }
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
    fn an_account_added_goes_home_without_a_welcome() {
        let (flow, _) = after([
            Event::Checked(Update::None),
            loaded(Found::SignedIn(me())),
            Event::AddAccount,
            Event::Chose(Method::Paste),
            Event::SignedIn(me()),
        ]);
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
            Event::Go(Place::Reels),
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
    fn the_sections_are_reached_from_one_another() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        for place in [Place::Reels, Place::Automations, Place::Home] {
            assert!(flow.on(Event::Go(place)).is_empty());
            assert_eq!(flow.screen(), &place.screen());
            assert_eq!(Place::of(flow.screen()), Some(place));
            assert!(flow.screen().signed_in() && !flow.screen().is_a_page());
        }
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

    fn search(on: bool) -> Flags {
        let mut stored = snob_core::flags::Stored::default();
        stored.turn(Flag::Search, on);
        snob_core::flags::resolve(Build::Development, &stored, &Default::default())
    }

    #[test]
    fn search_is_reached_only_where_its_flag_is_on() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        assert_eq!(flow.offered(), Place::ALL, "what ships");
        assert!(!flow.follow_flags(search(false)));
        assert!(!flow.offered().contains(&Place::Search));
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
        flow.on(Event::Go(Place::Search));
        flow.on(Event::OpenProfile(me()));
        flow.on(Event::OpenProfile(someone()));
        assert_eq!(flow.trail(), [Screen::Search, Screen::Profile(me())]);

        assert!(
            !flow.follow_flags(search(false)),
            "a profile is not the section"
        );
        assert_eq!(flow.screen(), &Screen::Profile(someone()));
        assert_eq!(flow.trail(), [Screen::Profile(me())]);
        assert!(!flow.offered().contains(&Place::Search));

        flow.follow_flags(search(true));
        flow.on(Event::Go(Place::Search));
        assert!(flow.follow_flags(search(false)), "left for home");
        assert_eq!(flow.screen(), &Screen::Home);
        assert!(flow.trail().is_empty());
    }

    #[test]
    fn no_section_is_reached_before_somebody_is_signed_in() {
        let (mut flow, _) = after([loaded(Found::Nobody)]);
        assert!(flow.on(Event::Go(Place::Reels)).is_empty());
        assert_eq!(flow.screen(), &start());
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
        assert_eq!(flow.trail().len(), 3, "reels, a profile, a list");

        flow.on(Event::Back);
        assert!(matches!(flow.screen(), Screen::People { .. }));
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &Screen::Profile(me()));
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &Screen::Reels);
        assert!(!flow.can_go_back() && flow.trail().is_empty());
    }

    #[test]
    fn a_step_back_can_be_taken_forward_until_another_way_is_taken() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me())), Event::OpenProfile(me())]);
        flow.on(Event::OpenProfile(someone()));
        assert!(!flow.can_go_forward());
        assert!(flow.on(Event::Forward).is_empty());
        flow.on(Event::Back);
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &Screen::Home);
        assert_eq!(flow.ahead().len(), 2);
        flow.on(Event::Forward);
        assert_eq!(flow.screen(), &Screen::Profile(me()));
        flow.on(Event::Forward);
        assert_eq!(flow.screen(), &Screen::Profile(someone()));
        assert_eq!(flow.trail(), [Screen::Home, Screen::Profile(me())]);
        assert!(!flow.can_go_forward());

        flow.on(Event::Back);
        flow.on(Event::Go(Place::Reels));
        assert!(!flow.can_go_forward(), "a section starts the way anew");
        flow.on(Event::OpenProfile(someone()));
        flow.on(Event::Back);
        flow.on(Event::SignedOut { next: None });
        assert!(flow.ahead().is_empty());
    }

    #[test]
    fn a_window_opened_again_comes_back_to_the_way_left_but_not_to_a_list() {
        let (mut left, _) = after([loaded(Found::SignedIn(me()))]);
        left.on(Event::Go(Place::Reels));
        left.on(Event::OpenProfile(someone()));
        left.on(Event::OpenList {
            owner: someone(),
            side: Side::Followers,
        });
        let way = left.way_here();
        assert_eq!(way.len(), 3);

        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        assert!(flow.come_back(way.clone()));
        assert_eq!(flow.screen(), &Screen::Profile(someone()));
        assert_eq!(flow.trail(), [Screen::Reels]);
        assert!(!flow.come_back(way), "once, from Home");

        let (mut nobody, _) = after([loaded(Found::Nobody)]);
        assert!(nobody.way_here().is_empty());
        assert!(!nobody.come_back(vec![Screen::Reels]));
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        assert!(!flow.come_back(Vec::new()));
        assert_eq!(flow.screen(), &Screen::Home);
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
    fn the_same_screen_again_is_no_new_step_and_a_section_starts_the_way_back_anew() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me())), Event::OpenProfile(me())]);
        flow.on(Event::OpenProfile(me()));
        assert_eq!(flow.trail(), [Screen::Home]);
        flow.on(Event::OpenProfile(someone()));
        assert_eq!(flow.trail(), [Screen::Home, Screen::Profile(me())]);
        flow.on(Event::Back);
        assert_eq!(flow.screen(), &Screen::Profile(me()));

        flow.on(Event::OpenProfile(someone()));
        flow.on(Event::Go(Place::Automations));
        assert!(flow.on(Event::Go(Place::Automations)).is_empty());
        assert_eq!(flow.screen(), &Screen::Automations);
        assert_eq!(flow.section(), Some(Place::Automations));
        assert!(!flow.can_go_back(), "a section is a root of its own");
        assert!(flow.trail().is_empty());
        assert!(flow.on(Event::Back).is_empty());
        assert_eq!(flow.screen(), &Screen::Automations, "nowhere further back");
    }

    #[test]
    fn a_page_belongs_to_the_section_its_pages_were_opened_from() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        flow.on(Event::Go(Place::Automations));
        flow.on(Event::OpenProfile(me()));
        flow.on(Event::OpenProfile(someone()));
        assert_eq!(flow.section(), Some(Place::Automations));
    }

    #[test]
    fn the_way_back_forgets_its_oldest_steps_past_its_length() {
        let (mut flow, _) = after([loaded(Found::SignedIn(me()))]);
        for at in 0..MOST_STEPS_BACK * 2 {
            let who = if at % 2 == 0 { me() } else { someone() };
            flow.on(Event::OpenProfile(who));
        }
        assert_eq!(flow.trail().len(), MOST_STEPS_BACK);
        assert_eq!(flow.screen(), &Screen::Profile(someone()));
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

    fn failed() -> Event {
        Event::Failed {
            why: Failure::Rejected,
            id: "x".into(),
        }
    }

    #[test]
    fn a_failed_sign_in_can_turn_to_the_other_way_in() {
        let (mut flow, _) = after([
            Event::Checked(Update::None),
            loaded(Found::Nobody),
            Event::Chose(Method::Paste),
        ]);
        flow.on(failed());
        assert_eq!(
            flow.on(Event::Chose(Method::Browser)),
            vec![Effect::OpenBrowser]
        );
        assert_eq!(flow.screen(), &Screen::Browser);
    }
}
