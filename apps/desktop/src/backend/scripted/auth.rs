//! Scripted accounts, sessions, sign-in, sign-out and pause state.

use std::sync::Arc;

use snob_core::flags::Flags;
use snob_core::secret::Secret;
use snob_core::{Epoch, Pk};
use snob_engine::api::CancelToken;

use super::{Asked, Script, Scripted, State};
use crate::backend::reels::Reels as _;
use crate::backend::{
    Account, Answer, AuthBackend, Browsers, Loaded, SessionCheck, SessionChecked, SignIn, answered,
};
use crate::state::flow::{Found, Method, Named};

/// What a sign-in that ended well leaves signed in.
fn signed_in(state: &mut State, outcome: &SignIn) {
    if let SignIn::Done(account) = outcome {
        state.expired = None;
        for other in &mut state.accounts {
            other.active = false;
        }
        state.accounts.retain(|a| a.named.pk != account.named.pk);
        state.accounts.insert(0, account.clone());
    }
}

impl Scripted {
    /// How many times the session was asked about.
    pub fn session_checks(&self) -> usize {
        self.state().session_checks
    }

    /// How many of those checks were a window's opening, which starts the
    /// account's browser.
    pub fn browser_starts(&self) -> usize {
        self.state().browser_starts
    }

    /// The browser the last paste was said to come from.
    pub fn sent_as(&self) -> Option<String> {
        self.state().sent_as.clone()
    }

    /// Whether the window login in flight was told to stop.
    pub fn window_was_stopped(&self) -> bool {
        self.state()
            .window
            .as_ref()
            .is_some_and(CancelToken::is_canceled)
    }
}

impl Script<'_> {
    pub fn accounts(&mut self, accounts: Vec<Account>) -> &mut Self {
        self.0.accounts = accounts;
        self
    }

    /// The account in use, as one whose session stopped working.
    pub fn expired(&mut self, account: Named) -> &mut Self {
        self.0.expired = Some(account);
        self
    }

    /// The browsers found installed, and the one chosen the last time.
    pub fn browsers(&mut self, found: &[&str], last: Option<&str>) -> &mut Self {
        self.0.browsers = Browsers {
            found: found.iter().map(|name| (*name).to_string()).collect(),
            last: last.map(str::to_string),
        };
        self
    }

    /// The next check of the session finds this account's dead.
    pub fn session_dies(&mut self, account: Named) -> &mut Self {
        self.0.dies = Some(account);
        self
    }

    /// Whether the browser a window's opening starts answers its check from
    /// now on: it does unless told otherwise, and a later check never
    /// reaches it.
    pub fn browser_answers(&mut self, answers: bool) -> &mut Self {
        self.0.browser_answers = answers;
        self
    }

    /// From now on a sign-out signs nobody out, under this code, as when
    /// the account's jobs could not be stopped.
    pub fn sign_out_fails(&mut self, code: &str) -> &mut Self {
        self.0.sign_out_fails = Some(code.to_string());
        self
    }

    /// How the next sign-in ends.
    pub fn sign_in(&mut self, outcome: SignIn) -> &mut Self {
        self.0.sign_in = outcome;
        self
    }

    pub fn paused_until(&mut self, until: Option<Epoch>) -> &mut Self {
        self.0.paused_until = until;
        self
    }

    /// The method chosen before the restart this start comes after.
    pub fn resume(&mut self, method: Method) -> &mut Self {
        self.0.resume = Some(method);
        self
    }

    /// The engine's flags from the next load on.
    pub fn flags(&mut self, flags: Flags) -> &mut Self {
        self.0.flags = flags;
        self
    }
}

impl AuthBackend for Scripted {
    fn load(&self) -> Answer<Loaded> {
        self.answer(Asked::Load, |state| Loaded {
            found: match (&state.expired, state.accounts.first()) {
                (Some(expired), _) => Found::Expired(expired.clone()),
                (None, Some(active)) => Found::SignedIn(active.named.clone()),
                (None, None) => Found::Nobody,
            },
            accounts: state.accounts.clone(),
            crash: state.crash.clone(),
            resume: state.resume,
            introduced: state.introduced.clone(),
            filters_open: state.filters_open,
            reels_muted: state.reels_muted,
            stories_advance: state.stories_advance,
            flags: state.flags,
        })
    }

    // Not among what was asked, as the session's check is not.
    fn browsers(&self) -> Answer<Browsers> {
        answered(self.state().browsers.clone())
    }

    fn sign_in_with(&self, session_id: Secret, browser: Option<String>) -> Answer<SignIn> {
        self.state().cursors.clear();
        let expected = session_id.expose() == self.state().session_id;
        self.state().sent_as = browser;
        self.answer(Asked::SignInWith { expected }, |state| {
            let outcome = state.sign_in.clone();
            signed_in(state, &outcome);
            outcome
        })
    }

    fn sign_in_in_a_window(&self, renewing: Option<Pk>, stop: CancelToken) -> Answer<SignIn> {
        self.state().cursors.clear();
        self.state().window = Some(stop.clone());
        self.answer(Asked::SignInInAWindow { renewing }, move |state| {
            if stop.is_canceled() {
                return SignIn::GaveUp;
            }
            let outcome = state.sign_in.clone();
            signed_in(state, &outcome);
            outcome
        })
    }

    fn sign_out(&self, pk: Pk) -> Answer<Result<Vec<Account>, String>> {
        self.state().cursors.clear();
        let reels = Arc::clone(&self.state().reels);
        reels.leave();
        self.answer(Asked::SignOut(pk), move |state| {
            if let Some(code) = &state.sign_out_fails {
                return Err(code.clone());
            }
            state.accounts.retain(|account| account.named.pk != pk);
            if let Some(first) = state.accounts.first_mut() {
                first.active = true;
            }
            Ok(state.accounts.clone())
        })
    }

    fn switch_to(&self, pk: Pk) -> Answer<Vec<Account>> {
        self.state().cursors.clear();
        let reels = Arc::clone(&self.state().reels);
        reels.leave();
        self.answer(Asked::SwitchTo(pk), move |state| {
            if state.accounts.iter().any(|account| account.named.pk == pk) {
                for account in &mut state.accounts {
                    account.active = account.named.pk == pk;
                }
                state.accounts.sort_by_key(|account| !account.active);
            }
            state.accounts.clone()
        })
    }

    fn paused_until(&self) -> Answer<Option<Epoch>> {
        self.answer(Asked::PausedUntil, |state| state.paused_until)
    }

    // Not among what was asked: a view may ask it at any time, and a test
    // counts it apart (`session_checks`).
    fn expired_session(&self, check: SessionCheck) -> Answer<SessionChecked> {
        let mut state = self.state();
        state.session_checks += 1;
        if check == SessionCheck::Opening {
            state.browser_starts += 1;
        }
        answered(if let Some(dead) = state.dies.take() {
            state.expired = Some(dead.clone());
            SessionChecked::Expired(dead)
        } else if check == SessionCheck::Opening && state.browser_answers {
            SessionChecked::BrowserAnswered
        } else {
            SessionChecked::NoBrowserAnswer
        })
    }

    fn remember_method(&self, method: Option<Method>) {
        let mut state = self.state();
        state.asked.push(Asked::RememberMethod(method));
        state.resume = method;
    }
}
