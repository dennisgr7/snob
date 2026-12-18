//! Paginated walk over a followers or following list, with every stop
//! condition explicit: nothing here answers a failure with `continue`.

use std::collections::HashSet;
use std::error::Error;
use std::time::Duration;

use snob_core::model::StopReason;
use snob_core::{EpochMs, Pk};

use crate::awake::Asleep;
use crate::client::{Direction, IgClient};
use crate::error::{IgError, Reaction};
use crate::model::FriendshipsPage;
use crate::pace::{CancelToken, Pace};

/// No failure may produce an endless stream of requests, whatever happens to
/// the other stop conditions.
pub const HARD_PAGE_CAP: u32 = 2_000;

/// Past this **declared** size (never the walked one), falling short reads as
/// Instagram truncating the list. A guess from unverified reports (docs/instagram.md,
/// "Known walls"), which is why both numbers are logged.
pub(crate) const TRUNCATION_THRESHOLD: usize = 10_000;

/// Pages in a row without a single new account before the list is taken to
/// be going round in circles.
const MAX_PAGES_WITHOUT_NEW: u32 = 3;

/// The share of a walk's rows, in percent, that may be accounts the same walk
/// already received before the list is not believed complete: repeats sit
/// where accounts never served would have been. The owner's number, with no
/// minimum sample.
pub(crate) const REPEAT_LIMIT_PERCENT: usize = 5;

/// The waits a walk pays. The request budget's own wait is inside the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitKind {
    /// Before the walk's first page: [`Pace::dwell`].
    Dwell,
    /// Between two pages: [`Pace::step`].
    Step,
    /// What is left of the rest a full sitting owes ([`Pace::sitting_pause`]),
    /// paid before the next page of any walk of the account.
    Sitting,
    /// The day's accounts ran out: until the last 24 hours have room for
    /// `PAGES_AFTER_A_PAUSE` more pages.
    Day,
    /// The machine slept and the network is not back yet
    /// ([`crate::pace::RECONNECT_WAITS_SECS`]).
    Reconnect,
}

/// Pages the day must have room for before a walk paused on its accounts
/// wakes up, so it does not wake for every page as the day frees up.
pub(crate) const PAGES_AFTER_A_PAUSE: u32 = 8;

/// Well inside the claim's lifetime in the engine's `store/db/snapshots.rs`, so a
/// sleeping walk is never taken for a dead one.
const HEARTBEAT: Duration = Duration::from_secs(10 * 60);

/// Called every [`HEARTBEAT`] by a walk asleep on the day's accounts: `false`
/// means the pages are no longer wanted, and the walk stops.
pub type Heartbeat<'a> = &'a dyn Fn() -> Result<bool, Box<dyn Error + Send + Sync>>;

/// What happens as the walk proceeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Started {
        estimated: Option<u64>,
        resumed: bool,
    },
    Page {
        number: u32,
        received: usize,
        added: usize,
        running_total: usize,
        /// The account's sitting as this page left it.
        sitting: snob_core::budget::Sitting,
    },
    Waiting {
        kind: WaitKind,
        duration: Duration,
    },
    Retrying {
        attempt: u32,
        after: Duration,
        error: String,
    },
    Warning(Warning),
    /// The machine slept for `slept` mid-walk; the walk reloads the page and
    /// opens the list again.
    Resumed {
        slept: Duration,
    },
    Finished {
        pages: u32,
        users: usize,
        reason: StopReason,
    },
}

/// Something the walk noticed, for the caller to word
/// (`snob-cli`'s `report::pager_warning`). All but `ShortOfDeclared` end the
/// walk as [`StopReason::Truncated`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning {
    /// The cursor came back the same as the one just sent.
    SameCursorTwice,
    TwoEmptyPages,
    /// [`MAX_PAGES_WITHOUT_NEW`] pages in a row carried only accounts already
    /// walked.
    GoingInCircles,
    /// One empty page, and no counter to tell an account with no followers
    /// from one Instagram would not serve.
    EmptyAndNoCounter,
    /// A clean end far short of what the profile declared, read by
    /// [`truncated`] as Instagram having stopped serving pages.
    StoppedShort {
        walked: usize,
        declared: usize,
    },
    /// The same shortfall, read as a counter that overstates.
    ShortOfDeclared {
        walked: usize,
        declared: usize,
    },
    /// More than [`REPEAT_LIMIT_PERCENT`] of the rows were repeats.
    Repeated {
        repeated: usize,
        received: usize,
    },
    /// A page said Instagram shows only part of the list ([`Limited`]).
    Limited(Limited),
}

/// **Instagram's own word that it shows only part of the list being walked**
/// ([`FriendshipsPage::limits`]), whatever its declared size: the walk ends
/// on that page as [`StopReason::Truncated`], with what it read. The capture
/// of 2026-11-21 recorded it once, on another account's followers, which
/// answered one page of 49 to a request for 12, with no cursor and
/// `has_more` false; whether smaller lists are capped too is not recorded,
/// so the rule holds for any size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limited {
    /// The accounts the walk had read when the page said so.
    pub shown: usize,
    /// What the profile declared, when it was read.
    pub declared: Option<u64>,
}

/// What a walk does when the day's accounts run out before the list does.
/// Pausing is the default: it is the one that cannot make things worse with
/// Instagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverBudget {
    /// Sleep until the day has room, and carry on as the same walk.
    #[default]
    Pause,
    /// Read on, bounded only by the pace and the request budget's daily bucket.
    Continue,
}

#[derive(Debug, Clone)]
pub struct ListRequest<'a> {
    pub pk: Pk,
    /// Only names the referring page. May be empty.
    pub username: &'a str,
    pub direction: Direction,
    /// Cursor to continue an interrupted walk from.
    pub from: Option<&'a str>,
    /// For progress and the completion check. Never a stop condition.
    pub estimated: Option<u64>,
    pub max_pages: Option<u32>,
    /// How many were already stored, when resuming.
    pub already_stored: usize,
    pub over_budget: OverBudget,
}

#[derive(Debug)]
pub struct WalkSummary {
    pub pages: u32,
    pub users: usize,
    pub reason: StopReason,
    /// Where it left off, if anything is left.
    pub pending_cursor: Option<String>,
    pub error: Option<IgError>,
    /// Set when a page said Instagram shows only part of the list.
    pub limited: Option<Limited>,
}

impl WalkSummary {
    pub fn is_complete(&self) -> bool {
        self.reason.yields_complete_list()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WalkError {
    #[error("the account is in cooldown for another {}", minutes(.remaining_ms))]
    Cooldown {
        until_ms: EpochMs,
        remaining_ms: i64,
    },
    #[error(transparent)]
    Budget(IgError),
    #[error("could not save the page: {0}")]
    Save(Box<dyn Error + Send + Sync>),
}

/// A remainder under a minute still says 1.
fn minutes(remaining_ms: &i64) -> String {
    match (remaining_ms / 60_000).max(1) {
        1 => "1 minute".to_string(),
        n => format!("{n} minutes"),
    }
}

pub struct ListWalker<'a> {
    client: &'a IgClient,
    pace: Pace,
    sleeps: bool,
    heartbeat: Option<Heartbeat<'a>>,
    /// Asked before every page: `true` ends the walk there, as a stop with
    /// its cursor. See [`ListWalker::with_stop`].
    stop: Option<&'a dyn Fn() -> bool>,
    /// The wall clock; the tests put one that jumps here.
    wall: fn() -> EpochMs,
    /// The clock that stands still while the machine sleeps
    /// ([`crate::awake::now`]).
    awake: fn() -> Duration,
}

enum Fetched {
    Page(FriendshipsPage),
    /// The request failed after the machine slept this long: a walk to pick
    /// up again ([`ListWalker::come_back`]), not a failure to retry.
    Slept(Duration),
}

impl<'a> ListWalker<'a> {
    /// Rate control is inside the client, and **the client decides whether
    /// the waits are real**, by the server it is pointed at: no caller can
    /// ask for a walk against Instagram with no waits.
    pub fn new(client: &'a IgClient) -> Self {
        Self {
            client,
            pace: Pace::default(),
            sleeps: client.is_live(),
            heartbeat: None,
            stop: None,
            wall: snob_core::clock::now_ms,
            awake: crate::awake::now,
        }
    }

    /// See [`Heartbeat`].
    #[must_use]
    pub fn with_heartbeat(mut self, heartbeat: Heartbeat<'a>) -> Self {
        self.heartbeat = Some(heartbeat);
        self
    }

    /// Sets what is asked before every page: `true` stops the walk as
    /// [`StopReason::Canceled`], with its cursor. For a reason outside the
    /// walk that is not the person stopping it (the battery running out under
    /// the monitor).
    #[must_use]
    pub fn with_stop(mut self, stop: &'a dyn Fn() -> bool) -> Self {
        self.stop = Some(stop);
        self
    }

    #[must_use]
    pub fn with_pace(mut self, pace: Pace) -> Self {
        self.pace = pace;
        self
    }

    fn cancel(&self) -> &CancelToken {
        self.client.pacer().cancel_token()
    }

    /// Walks the whole list, page by page. `save` receives each page as it
    /// arrives and **before any wait**, and returns how many users were new.
    pub async fn walk<S, O>(
        &self,
        request: ListRequest<'_>,
        mut save: S,
        mut observe: O,
    ) -> Result<WalkSummary, WalkError>
    where
        S: FnMut(&FriendshipsPage, u32) -> Result<usize, Box<dyn Error + Send + Sync>>,
        O: FnMut(Event),
    {
        self.check_cooldown().await?;
        // A walk is an action, and so is each sitting after its rest.
        let pacer = self.client.pacer();
        pacer.begin_action();

        observe(Event::Started {
            estimated: request.estimated,
            resumed: request.from.is_some(),
        });

        let mut state = WalkState::new(&request);
        // Opened once a walk, before its first page, and again after the
        // machine slept.
        let mut opened = false;
        let mut asleep = Asleep::new((self.wall)(), (self.awake)());

        let reason = loop {
            if self.cancel().is_canceled() {
                break StopReason::Canceled;
            }

            // Asked on every page: a cooldown another process writes while
            // this walk is in flight has to reach it. `break`, so the partial
            // keeps its cursor; `Pacer::clear` is the backstop inside the
            // client.
            if self
                .client
                .pacer()
                .cooldown_off_thread()
                .await
                .map_err(WalkError::Budget)?
                .is_some()
            {
                break StopReason::RateLimit;
            }

            if let Some(end) = state.cap_reached(&request) {
                break end;
            }

            if self.stop.is_some_and(|stop| stop()) {
                break StopReason::Canceled;
            }

            // **A rest owed is paid before the page**, whoever owes it
            // (`Pacer::rest_owed`), and before the list is opened. Never cut
            // by `--max-wait`. The loop starts over afterwards.
            if let Some((until, left)) = pacer
                .rest_owed(&self.pace, (self.wall)())
                .await
                .map_err(WalkError::Budget)?
            {
                if self.wait(WaitKind::Sitting, left, &mut observe).await {
                    break StopReason::Canceled;
                }
                pacer.rested(until).await.map_err(WalkError::Budget)?;
                pacer.begin_action();
                continue;
            }

            // The day's accounts, asked before the page: one that would go
            // over is not asked for until the day has room for a run of them.
            // Against a test server there is no day to spend.
            if self.sleeps && request.over_budget == OverBudget::Pause {
                let page = self.pace.per_page;
                if !pacer
                    .accounts_wait(page)
                    .await
                    .map_err(WalkError::Budget)?
                    .is_zero()
                {
                    let wait = pacer
                        .accounts_wait(page * PAGES_AFTER_A_PAUSE)
                        .await
                        .map_err(WalkError::Budget)?;
                    // Past the caller's limit the walk stops as at Ctrl+C.
                    if let Err(e) = pacer.within_the_limit(wait) {
                        break self.stop_reason_for(e, &mut state);
                    }
                    if self.sleep_through_the_day(wait, &mut observe).await? {
                        break StopReason::Canceled;
                    }
                    continue;
                }
            }

            // **The list is opened as a person opens it**: the app's
            // navigation (`IgClient::open_list`), then the dwell.
            if !opened {
                opened = true;
                if let Err(e) = self.client.open_list(request.username, false).await {
                    break self.stop_reason_for(e, &mut state);
                }
                let dwell = self.slowed(self.pace.dwell()).await;
                if self.wait(WaitKind::Dwell, dwell, &mut observe).await {
                    break StopReason::Canceled;
                }
            }

            // A step before every page but the first. The budget's own wait
            // is paid inside the client, after this one.
            if state.pages > 0 {
                let step = self.slowed(self.pace.step()).await;
                if self.wait(WaitKind::Step, step, &mut observe).await {
                    break StopReason::Canceled;
                }
            }

            // **A machine that slept is a walk to pick up again**: looked for
            // before every page and when one fails (`come_back`).
            let fetched = match self.slept(&mut asleep) {
                Some(slept) => Ok(Fetched::Slept(slept)),
                None => {
                    // Whoever observes the requests hears which page each is
                    // of (`crate::observe`).
                    let number = u16::try_from(state.pages + 1).unwrap_or(u16::MAX);
                    pacer.walking_page(Some(number));
                    let fetched = self
                        .fetch_page(&request, &state, &mut asleep, &mut observe)
                        .await;
                    pacer.walking_page(None);
                    fetched
                }
            };
            let page = match fetched {
                Ok(Fetched::Page(p)) => p,
                Ok(Fetched::Slept(slept)) => {
                    if let Err(e) = self.come_back(&request, slept, &mut observe).await {
                        break self.stop_reason_for(e, &mut state);
                    }
                    asleep = Asleep::new((self.wall)(), (self.awake)());
                    opened = false;
                    continue;
                }
                Err(e) => break self.stop_reason_for(e, &mut state),
            };
            let received = page.users.len();
            let added = save(&page, state.pages + 1).map_err(WalkError::Save)?;
            // Counted whether or not the walk goes on: the page that fills a
            // sitting owes its rest to whatever walks next.
            let sitting = pacer
                .page_walked(&self.pace, (self.wall)())
                .await
                .map_err(WalkError::Budget)?;

            state.pages += 1;
            state.users += added;
            observe(Event::Page {
                number: state.pages,
                received,
                added,
                running_total: state.users,
                sitting,
            });

            if let Some(end) = state.record_page(&request, received, added, &page, &mut observe) {
                break end;
            }
        };

        // The rate the repeat rule judges, logged however the walk ended.
        tracing::debug!(
            list = ?request.direction,
            pages = state.pages,
            received = state.received,
            repeated = state.repeated,
            "the rows a walk received, and how many it had received already"
        );
        let reason = state.verify_completion(reason, &request, &mut observe);

        observe(Event::Finished {
            pages: state.pages,
            users: state.users,
            reason,
        });

        Ok(WalkSummary {
            pages: state.pages,
            users: state.users,
            reason,
            pending_cursor: if reason.yields_complete_list() {
                None
            } else {
                state.cursor.clone()
            },
            error: state.error,
            limited: state.limited,
        })
    }

    /// Sleeps until the day has room, calling the heartbeat every
    /// [`HEARTBEAT`]. `true` when cut short: a stop, or the heartbeat said the
    /// walk is no longer wanted.
    ///
    /// **The wait ends at a moment on the wall clock**: the timers a sleep
    /// runs on stand still while the machine is suspended, so counted in
    /// sleeps a laptop shut overnight would wake to the whole wait again. The
    /// sleeping is counted too, as the bound against a clock set back.
    async fn sleep_through_the_day<O: FnMut(Event)>(
        &self,
        wait: Duration,
        observe: &mut O,
    ) -> Result<bool, WalkError> {
        observe(Event::Waiting {
            kind: WaitKind::Day,
            duration: wait,
        });
        let until = (self.wall)() + wait;
        let mut slept = Duration::ZERO;
        while slept < wait {
            let on_the_wall = until - (self.wall)();
            let Ok(on_the_wall) = u64::try_from(on_the_wall) else {
                break;
            };
            if on_the_wall == 0 {
                break;
            }
            let step = Duration::from_millis(on_the_wall)
                .min(wait - slept)
                .min(HEARTBEAT);
            if self.cancel().sleep_or_cancel(step).await {
                return Ok(true);
            }
            if let Some(still_wanted) = self.heartbeat
                && !still_wanted().map_err(WalkError::Save)?
            {
                return Ok(true);
            }
            slept += step;
        }
        Ok(false)
    }

    async fn check_cooldown(&self) -> Result<(), WalkError> {
        let until = self
            .client
            .pacer()
            .cooldown_off_thread()
            .await
            .map_err(WalkError::Budget)?;
        if let Some(until_ms) = until {
            let remaining_ms = until_ms - snob_core::clock::now_ms();
            return Err(WalkError::Cooldown {
                until_ms,
                remaining_ms,
            });
        }
        Ok(())
    }

    async fn fetch_page<O: FnMut(Event)>(
        &self,
        request: &ListRequest<'_>,
        state: &WalkState,
        asleep: &mut Asleep,
        observe: &mut O,
    ) -> Result<Fetched, IgError> {
        let mut attempt = 0;
        loop {
            let result = self
                .client
                .friendships_page(
                    request.pk,
                    request.username,
                    request.direction,
                    self.pace.per_page,
                    state.cursor.as_deref(),
                )
                .await;

            let error = match result {
                Ok(p) => return Ok(Fetched::Page(p)),
                Err(e) => e,
            };

            // A request that failed across a sleep failed because of it, and
            // is not one of the retries.
            if error.reaction() == Reaction::Retry
                && let Some(slept) = self.slept(asleep)
            {
                return Ok(Fetched::Slept(slept));
            }

            // `reaction()` is the single authority: it is what guarantees a
            // 429 is never retried.
            if error.reaction() != Reaction::Retry || attempt >= self.pace.network_retries {
                return Err(error);
            }

            let after = self.pace.backoff(attempt);
            observe(Event::Retrying {
                attempt: attempt + 1,
                after,
                error: error.to_string(),
            });
            // `Canceled`, not the server's error: Ctrl+C during the backoff is
            // the user stopping.
            if self.sleeps && self.cancel().sleep_or_cancel(after).await {
                return Err(IgError::Canceled);
            }
            attempt += 1;
        }
    }

    fn stop_reason_for(&self, error: IgError, state: &mut WalkState) -> StopReason {
        let reason = match error.reaction() {
            Reaction::Cooldown => StopReason::RateLimit,
            Reaction::Retry => StopReason::Network,
            Reaction::Abort => match error {
                IgError::SessionExpired
                | IgError::SignedOutHere
                | IgError::UserAgentMismatch
                | IgError::Challenge { .. }
                | IgError::Checkpoint { .. } => StopReason::SessionInvalid,
                // Ctrl+C during the budget's wait arrives as an error.
                IgError::Canceled => StopReason::Canceled,
                // A wait past the caller's limit is the caller stopping.
                IgError::WaitTooLong { .. } => StopReason::Canceled,
                // `Pacer::clear`'s backstop: throttling, the same condition
                // the mid-walk check breaks on.
                IgError::InCooldown { .. } => StopReason::RateLimit,
                _ => StopReason::Network,
            },
        };
        state.error = Some(error);
        reason
    }

    fn slept(&self, asleep: &mut Asleep) -> Option<Duration> {
        asleep.check((self.wall)(), (self.awake)())
    }

    /// Picks the walk up again after the machine slept. **As at the end of a
    /// sitting, not as after a failure**: the document the list opens over is
    /// loaded again ([`IgClient::reload`]), waiting for the network as
    /// [`crate::pace::RECONNECT_WAITS_SECS`] allows, and the list is opened
    /// again with its dwell. An error ends the walk, with its cursor.
    async fn come_back<O: FnMut(Event)>(
        &self,
        request: &ListRequest<'_>,
        slept: Duration,
        observe: &mut O,
    ) -> Result<(), IgError> {
        tracing::info!(slept = ?slept, "the machine slept during a walk; picking it up again");
        observe(Event::Resumed { slept });
        self.client.pacer().begin_action();
        let mut waits = crate::pace::RECONNECT_WAITS_SECS.into_iter();
        loop {
            let error = match self.client.reload(request.username).await {
                Ok(()) => return Ok(()),
                Err(e) => e,
            };
            let Some(after) = waits.next().filter(|_| error.reaction() == Reaction::Retry) else {
                return Err(error);
            };
            if self
                .wait(WaitKind::Reconnect, Duration::from_secs(after), observe)
                .await
            {
                return Err(IgError::Canceled);
            }
        }
    }

    async fn slowed(&self, drawn: Duration) -> Duration {
        self.client
            .pacer()
            .slowed(&self.pace, drawn, (self.wall)())
            .await
    }

    /// Returns `true` if it was canceled while waiting.
    async fn wait<O: FnMut(Event)>(
        &self,
        kind: WaitKind,
        duration: Duration,
        observe: &mut O,
    ) -> bool {
        if duration.is_zero() {
            return false;
        }
        observe(Event::Waiting { kind, duration });
        if !self.sleeps {
            return self.cancel().is_canceled();
        }
        self.cancel().sleep_or_cancel(duration).await
    }
}

struct WalkState {
    /// The cursor the next page is asked with: the one the page before
    /// handed out, or the one a resumed walk starts from.
    cursor: Option<String>,
    pages: u32,
    users: usize,
    empty_in_a_row: u32,
    barren_in_a_row: u32,
    /// Every account this walk has received, to tell a repeat. A resumed walk
    /// starts it empty.
    seen: HashSet<Pk>,
    received: usize,
    repeated: usize,
    error: Option<IgError>,
    limited: Option<Limited>,
}

impl WalkState {
    fn new(request: &ListRequest<'_>) -> Self {
        Self {
            cursor: request.from.map(str::to_string),
            pages: 0,
            users: request.already_stored,
            empty_in_a_row: 0,
            barren_in_a_row: 0,
            seen: HashSet::new(),
            received: 0,
            repeated: 0,
            error: None,
            limited: None,
        }
    }

    fn cap_reached(&self, request: &ListRequest<'_>) -> Option<StopReason> {
        if let Some(max) = request.max_pages
            && self.pages >= max
        {
            return Some(StopReason::PageLimit);
        }
        if self.pages >= HARD_PAGE_CAP {
            return Some(StopReason::Truncated);
        }
        None
    }

    fn record_page<O: FnMut(Event)>(
        &mut self,
        request: &ListRequest<'_>,
        received: usize,
        added: usize,
        page: &FriendshipsPage,
        observe: &mut O,
    ) -> Option<StopReason> {
        for user in &page.users {
            self.received += 1;
            if !self.seen.insert(user.pk) {
                self.repeated += 1;
            }
        }

        // Before the cursor: a capped page is the end of what is shown,
        // and no further page is asked for.
        if page.limits(request.direction) {
            let limited = Limited {
                shown: self.users,
                declared: request.estimated,
            };
            self.limited = Some(limited);
            observe(Event::Warning(Warning::Limited(limited)));
            return Some(StopReason::Truncated);
        }

        let next = page.next_cursor();

        let Some(next) = next else {
            return Some(StopReason::Completed);
        };

        // A cursor that comes back as the one just sent is a loop.
        if self.cursor.as_deref() == Some(next) {
            observe(Event::Warning(Warning::SameCursorTwice));
            return Some(StopReason::Truncated);
        }

        if received == 0 {
            self.empty_in_a_row += 1;
            if self.empty_in_a_row >= 2 {
                observe(Event::Warning(Warning::TwoEmptyPages));
                return Some(StopReason::Truncated);
            }
        } else {
            self.empty_in_a_row = 0;
        }

        if added == 0 {
            self.barren_in_a_row += 1;
            if self.barren_in_a_row >= MAX_PAGES_WITHOUT_NEW {
                observe(Event::Warning(Warning::GoingInCircles));
                return Some(StopReason::Truncated);
            }
        } else {
            self.barren_in_a_row = 0;
        }

        self.cursor = Some(next.to_string());
        None
    }

    /// Last filter: a clean ending far short of what was declared is probably
    /// not clean.
    fn verify_completion<O: FnMut(Event)>(
        &self,
        reason: StopReason,
        request: &ListRequest<'_>,
        observe: &mut O,
    ) -> StopReason {
        if reason != StopReason::Completed {
            return reason;
        }

        if self.repeated * 100 > self.received * REPEAT_LIMIT_PERCENT {
            observe(Event::Warning(Warning::Repeated {
                repeated: self.repeated,
                received: self.received,
            }));
            return StopReason::Truncated;
        }

        // Nothing walked and no counter: an account with no followers and an
        // Instagram that served none look the same. An empty list accepted
        // as complete makes every account followed an unfollower, so this
        // refuses.
        if request.estimated.is_none() && self.users == 0 {
            observe(Event::Warning(Warning::EmptyAndNoCounter));
            return StopReason::Truncated;
        }

        let Some(estimated) = request.estimated else {
            return reason;
        };

        let estimated = estimated as usize;
        if self.users >= estimated {
            return reason;
        }

        // More than a tenth short is more than deleted accounts account for.
        let far_short = estimated > self.users * 11 / 10;
        if !far_short {
            return reason;
        }

        if truncated(self.users, estimated) {
            observe(Event::Warning(Warning::StoppedShort {
                walked: self.users,
                declared: estimated,
            }));
            return StopReason::Truncated;
        }

        observe(Event::Warning(Warning::ShortOfDeclared {
            walked: self.users,
            declared: estimated,
        }));
        reason
    }
}

/// Which explanation for a short list to believe: a counter that overstates,
/// or Instagram having stopped serving pages. Truncated when the **declared**
/// size is past the threshold, or when the list is under half of it: deleted
/// accounts are not half of anybody's followers.
fn truncated(walked: usize, declared: usize) -> bool {
    declared >= TRUNCATION_THRESHOLD || walked * 2 < declared
}

#[cfg(test)]
mod tests;
