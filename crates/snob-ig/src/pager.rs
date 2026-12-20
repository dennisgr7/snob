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

pub const HARD_PAGE_CAP: u32 = 2_000;

pub(crate) const TRUNCATION_THRESHOLD: usize = 10_000;

const MAX_PAGES_WITHOUT_NEW: u32 = 3;

pub(crate) const REPEAT_LIMIT_PERCENT: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitKind {
    Dwell,
    Step,
    Sitting,
    Day,
    Reconnect,
}

pub(crate) const PAGES_AFTER_A_PAUSE: u32 = 8;

const HEARTBEAT: Duration = Duration::from_secs(10 * 60);

pub type Heartbeat<'a> = &'a dyn Fn() -> Result<bool, Box<dyn Error + Send + Sync>>;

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
    Resumed {
        slept: Duration,
    },
    Finished {
        pages: u32,
        users: usize,
        reason: StopReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning {
    SameCursorTwice,
    TwoEmptyPages,
    GoingInCircles,
    EmptyAndNoCounter,
    StoppedShort { walked: usize, declared: usize },
    ShortOfDeclared { walked: usize, declared: usize },
    Repeated { repeated: usize, received: usize },
    Limited(Limited),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limited {
    pub shown: usize,
    pub declared: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverBudget {
    #[default]
    Pause,
    Continue,
}

#[derive(Debug, Clone)]
pub struct ListRequest<'a> {
    pub pk: Pk,
    pub username: &'a str,
    pub direction: Direction,
    pub from: Option<&'a str>,
    pub estimated: Option<u64>,
    pub max_pages: Option<u32>,
    pub already_stored: usize,
    pub over_budget: OverBudget,
}

#[derive(Debug)]
pub struct WalkSummary {
    pub pages: u32,
    pub users: usize,
    pub reason: StopReason,
    pub pending_cursor: Option<String>,
    pub error: Option<IgError>,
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
    stop: Option<&'a dyn Fn() -> bool>,
    wall: fn() -> EpochMs,
    awake: fn() -> Duration,
}

enum Fetched {
    Page(FriendshipsPage),
    Slept(Duration),
}

impl<'a> ListWalker<'a> {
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

    #[must_use]
    pub fn with_heartbeat(mut self, heartbeat: Heartbeat<'a>) -> Self {
        self.heartbeat = Some(heartbeat);
        self
    }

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
        let pacer = self.client.pacer();
        pacer.begin_action();

        observe(Event::Started {
            estimated: request.estimated,
            resumed: request.from.is_some(),
        });

        let mut state = WalkState::new(&request);
        let mut opened = false;
        let mut asleep = Asleep::new((self.wall)(), (self.awake)());

        let reason = loop {
            if self.cancel().is_canceled() {
                break StopReason::Canceled;
            }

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
                    if let Err(e) = pacer.within_the_limit(wait) {
                        break self.stop_reason_for(e, &mut state);
                    }
                    if self.sleep_through_the_day(wait, &mut observe).await? {
                        break StopReason::Canceled;
                    }
                    continue;
                }
            }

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

            if state.pages > 0 {
                let step = self.slowed(self.pace.step()).await;
                if self.wait(WaitKind::Step, step, &mut observe).await {
                    break StopReason::Canceled;
                }
            }

            let fetched = match self.slept(&mut asleep) {
                Some(slept) => Ok(Fetched::Slept(slept)),
                None => {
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

            if error.reaction() == Reaction::Retry
                && let Some(slept) = self.slept(asleep)
            {
                return Ok(Fetched::Slept(slept));
            }

            if error.reaction() != Reaction::Retry || attempt >= self.pace.network_retries {
                return Err(error);
            }

            let after = self.pace.backoff(attempt);
            observe(Event::Retrying {
                attempt: attempt + 1,
                after,
                error: error.to_string(),
            });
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
                IgError::Canceled => StopReason::Canceled,
                IgError::WaitTooLong { .. } => StopReason::Canceled,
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
    cursor: Option<String>,
    pages: u32,
    users: usize,
    empty_in_a_row: u32,
    barren_in_a_row: u32,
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

fn truncated(walked: usize, declared: usize) -> bool {
    declared >= TRUNCATION_THRESHOLD || walked * 2 < declared
}

#[cfg(test)]
mod tests;
