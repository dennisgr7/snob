use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use snob_core::EpochMs;
use snob_core::budget::{AnswerTime, RateBudget, RateBudgetError, Sitting, SittingRule, SlowRule};

use crate::error::IgError;
use crate::observe::Observer;

pub const PRESSED_WRITE_WAIT: Duration = Duration::from_secs(30);

pub const ACCOUNTS_PER_PAGE: u32 = 12;

pub const ACCOUNTS_PER_PAGE_FEWEST: u32 = 8;

pub const STEP_MS: (u64, u64) = (1_000, 3_000);

pub const COMMENT_STEP_MS: (u64, u64) = (2_000, 5_000);

pub const DWELL_MS: (u64, u64) = (1_500, 4_000);

pub const PAGES_PER_SITTING: u32 = 40;

pub const SITTING_PAUSE_MS: (u64, u64) = (300_000, 900_000);

pub const RECONNECT_WAITS_SECS: [u64; 5] = [5, 10, 20, 40, 60];

const SLOW_FACTOR: u32 = 2;

const SLOW_SAMPLES: usize = 5;

const SLOW_WINDOW: Duration = Duration::from_secs(10 * 60);

const SLOW_CEILING: Duration = Duration::from_secs(60);

const ANSWERS_KEPT: usize = 8;

#[derive(Debug, Clone, Copy)]
pub struct Pace {
    pub per_page: u32,
    pub step_ms: (u64, u64),
    pub dwell_ms: (u64, u64),
    pub sitting_pause_ms: (u64, u64),
    pub pages_per_sitting: u32,
    pub slow: SlowRule,
    pub network_retries: u32,
    pub backoff_base_ms: u64,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            per_page: ACCOUNTS_PER_PAGE,
            step_ms: STEP_MS,
            dwell_ms: DWELL_MS,
            sitting_pause_ms: SITTING_PAUSE_MS,
            pages_per_sitting: PAGES_PER_SITTING,
            slow: SlowRule {
                factor: SLOW_FACTOR,
                samples: SLOW_SAMPLES,
                window: SLOW_WINDOW,
                ceiling: SLOW_CEILING,
            },
            network_retries: 3,
            backoff_base_ms: 2_000,
        }
    }
}

impl Pace {
    pub fn for_comments() -> Self {
        Self {
            step_ms: COMMENT_STEP_MS,
            ..Self::default()
        }
    }
}

impl Pace {
    pub fn third_party() -> Self {
        Self {
            network_retries: 2,
            backoff_base_ms: 3_000,
            ..Self::default()
        }
    }

    pub fn step(&self) -> Duration {
        jitter(self.step_ms)
    }

    pub fn dwell(&self) -> Duration {
        jitter(self.dwell_ms)
    }

    pub fn sitting_pause(&self) -> Duration {
        jitter(self.sitting_pause_ms)
    }

    fn sitting_rule(&self) -> SittingRule {
        SittingRule {
            pages: self.pages_per_sitting.max(1),
            rest: self.sitting_pause(),
            idle: self.longest_rest(),
        }
    }

    fn longest_rest(&self) -> Duration {
        Duration::from_millis(self.sitting_pause_ms.0.max(self.sitting_pause_ms.1))
    }

    pub(crate) fn backoff(&self, attempt: u32) -> Duration {
        let base = self.backoff_base_ms.saturating_mul(1u64 << attempt.min(6));
        Duration::from_millis(base)
    }
}

fn jitter((min, max): (u64, u64)) -> Duration {
    if max <= min {
        return Duration::from_millis(min);
    }
    Duration::from_millis(fastrand::u64(min..=max))
}

fn budget_error(error: RateBudgetError) -> IgError {
    IgError::Budget(error.to_string())
}

pub struct Pacer {
    budget: Arc<dyn RateBudget>,
    cancel: CancelToken,
    announce: Option<Arc<dyn Fn(Duration) + Send + Sync>>,
    spent: AtomicU32,
    sitting: std::sync::Mutex<Option<Sitting>>,
    actions: AtomicU32,
    max_wait: Option<Duration>,
    sleeps: bool,
    answers: std::sync::Mutex<std::collections::VecDeque<AnswerTime>>,
    observer: Option<Arc<dyn Observer>>,
    page: AtomicU32,
}

const NO_PAGE: u32 = u32::MAX;

impl Pacer {
    pub fn new(budget: Arc<dyn RateBudget>) -> Self {
        Self {
            budget,
            cancel: CancelToken::default(),
            announce: None,
            spent: AtomicU32::new(0),
            sitting: std::sync::Mutex::new(None),
            actions: AtomicU32::new(0),
            max_wait: None,
            sleeps: true,
            answers: std::sync::Mutex::new(std::collections::VecDeque::new()),
            observer: None,
            page: AtomicU32::new(NO_PAGE),
        }
    }

    #[must_use]
    pub fn observed_by(mut self, observer: Arc<dyn Observer>) -> Self {
        self.observer = Some(observer);
        self
    }

    pub fn observer(&self) -> Option<&Arc<dyn Observer>> {
        self.observer.as_ref()
    }

    pub fn walking_page(&self, page: Option<u16>) {
        self.page
            .store(page.map_or(NO_PAGE, u32::from), Ordering::Relaxed);
    }

    pub fn page(&self) -> Option<u16> {
        u16::try_from(self.page.load(Ordering::Relaxed)).ok()
    }

    pub fn begin_action(&self) {
        self.actions.fetch_add(1, Ordering::Relaxed);
    }

    pub fn actions(&self) -> u32 {
        self.actions.load(Ordering::Relaxed)
    }

    pub async fn page_walked(&self, pace: &Pace, at: EpochMs) -> Result<Sitting, IgError> {
        let rule = pace.sitting_rule();
        if self.budget.keeps_sitting() {
            return self
                .off_thread(move |budget| budget.sitting_page(at, rule))
                .await;
        }
        let mut sitting = self.sitting.lock().unwrap_or_else(|e| e.into_inner());
        let after = Sitting::after_page(*sitting, at, rule);
        *sitting = Some(after);
        Ok(after)
    }

    pub async fn rest_owed(
        &self,
        pace: &Pace,
        now: EpochMs,
    ) -> Result<Option<(EpochMs, Duration)>, IgError> {
        let until = if self.budget.keeps_sitting() {
            self.off_thread(move |budget| budget.rest_owed(now)).await?
        } else {
            self.sitting
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .and_then(|s| s.rest_owed(now))
        };
        Ok(until.map(|until| {
            let left = u64::try_from(until - now).unwrap_or(0);
            (until, Duration::from_millis(left).min(pace.longest_rest()))
        }))
    }

    pub async fn rested(&self, until: EpochMs) -> Result<(), IgError> {
        if self.budget.keeps_sitting() {
            return self.off_thread(move |budget| budget.rest_paid(until)).await;
        }
        let mut sitting = self.sitting.lock().unwrap_or_else(|e| e.into_inner());
        *sitting = sitting.map(|s| s.rested(until));
        Ok(())
    }

    pub async fn answered(&self, answer: AnswerTime) {
        {
            let mut kept = self.answers.lock().unwrap_or_else(|e| e.into_inner());
            if kept.len() == ANSWERS_KEPT {
                kept.pop_front();
            }
            kept.push_back(answer.clone());
        }
        if self.budget.keeps_answers()
            && let Err(e) = self
                .off_thread(move |budget| budget.answer_timed(&answer))
                .await
        {
            tracing::debug!(error = %e, "could not write down how long an answer took");
        }
    }

    pub fn latest_answers(&self) -> Vec<AnswerTime> {
        self.answers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    pub async fn slowed(&self, pace: &Pace, drawn: Duration, now: EpochMs) -> Duration {
        let rule = pace.slow;
        if rule.factor == 0 {
            return drawn;
        }
        let since = rule.since(now);
        let recent = if self.budget.keeps_answers() {
            let samples = rule.samples;
            match self
                .off_thread(move |budget| budget.recent_waits(since, samples))
                .await
            {
                Ok(recent) => recent,
                Err(e) => {
                    tracing::debug!(error = %e, "could not read how long the latest answers took");
                    return drawn;
                }
            }
        } else {
            self.latest_answers()
                .iter()
                .rev()
                .filter(|a| a.healthy() && a.at > since)
                .map(|a| a.waited)
                .take(rule.samples)
                .collect()
        };
        let wait = rule.lengthen(drawn, &recent);
        if wait > drawn {
            tracing::info!(
                median_ms = rule
                    .floor(&recent)
                    .map_or(0, |f| f.as_millis() / u128::from(rule.factor)),
                drawn_ms = drawn.as_millis(),
                wait_ms = wait.as_millis(),
                "Instagram is answering slowly; waiting longer before the next request"
            );
        }
        wait
    }

    pub fn spent(&self) -> u32 {
        self.spent.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn with_cancel(mut self, cancel: CancelToken) -> Self {
        self.cancel = cancel;
        self
    }

    #[must_use]
    pub fn waiting_at_most(mut self, limit: Option<Duration>) -> Self {
        self.max_wait = limit;
        self
    }

    #[must_use]
    pub(crate) fn with_sleeps(mut self, sleeps: bool) -> Self {
        self.sleeps = sleeps;
        self
    }

    pub fn max_wait(&self) -> Option<Duration> {
        self.max_wait
    }

    pub(crate) fn within_the_limit(&self, wait: Duration) -> Result<(), IgError> {
        match self.max_wait {
            Some(limit) if wait > limit => {
                self.cancel.cancel();
                Err(IgError::WaitTooLong { wait, limit })
            }
            _ => Ok(()),
        }
    }

    #[must_use]
    pub fn announcing(mut self, announce: Arc<dyn Fn(Duration) + Send + Sync>) -> Self {
        self.announce = Some(announce);
        self
    }

    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn unlimited() -> Self {
        Self::new(Arc::new(snob_core::budget::UnlimitedRateBudget))
    }

    pub fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }

    pub fn cooldown(&self) -> Result<Option<EpochMs>, IgError> {
        self.budget.cooldown().map_err(budget_error)
    }

    pub fn brake(&self) -> Result<Option<snob_core::budget::Brake>, IgError> {
        self.budget.brake().map_err(budget_error)
    }

    pub fn start_cooldown(&self, reason: &str, minimum: Duration) -> Result<EpochMs, IgError> {
        self.budget
            .start_cooldown(reason, minimum)
            .map_err(budget_error)
    }

    pub(crate) async fn cooldown_off_thread(&self) -> Result<Option<EpochMs>, IgError> {
        self.off_thread(|budget| budget.cooldown()).await
    }

    pub async fn accounts_wait(&self, accounts: u32) -> Result<Duration, IgError> {
        self.off_thread(move |budget| budget.accounts_wait(accounts))
            .await
    }

    pub async fn spend_accounts(&self, accounts: u32) -> Result<(), IgError> {
        self.off_thread(move |budget| budget.spend_accounts(accounts))
            .await
    }

    pub fn accounts_left(&self) -> Result<u32, IgError> {
        self.budget.accounts_left().map_err(budget_error)
    }

    async fn charge(&self, write: bool) -> Result<Duration, IgError> {
        self.off_thread(move |budget| {
            if write {
                budget.reserve_write()
            } else {
                budget.reserve()
            }
        })
        .await
    }

    async fn off_thread<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&dyn RateBudget) -> Result<T, RateBudgetError> + Send + 'static,
    ) -> Result<T, IgError> {
        let budget = Arc::clone(&self.budget);
        tokio::task::spawn_blocking(move || ask(budget.as_ref()))
            .await
            .map_err(|e| IgError::Budget(format!("the budget task failed: {e}")))?
            .map_err(budget_error)
    }

    pub(crate) async fn clear_to_send(&self) -> Result<(), IgError> {
        self.clear(false, true).await
    }

    pub(crate) async fn pay_for_sent(&self) -> Result<(), IgError> {
        self.clear(false, false).await
    }

    pub(crate) async fn clear_to_send_write(&self) -> Result<(), IgError> {
        self.clear(true, true).await
    }

    pub(crate) async fn clear_to_send_pressed_write(&self, limit: Duration) -> Result<(), IgError> {
        if self.cancel.is_canceled() {
            return Err(IgError::Canceled);
        }
        if let Some(until_ms) = self.cooldown_off_thread().await? {
            return Err(IgError::InCooldown { until_ms });
        }
        let owed = self.off_thread(|budget| budget.write_wait()).await?;
        if owed > limit {
            return Err(IgError::WaitTooLong { wait: owed, limit });
        }
        self.clear_to_send_write().await
    }

    pub(crate) async fn rested_for_a_write(&self) -> Result<(), IgError> {
        if self.cancel.is_canceled() {
            return Err(IgError::Canceled);
        }
        if let Some(until_ms) = self.cooldown_off_thread().await? {
            return Err(IgError::InCooldown { until_ms });
        }
        let owed = self.off_thread(|budget| budget.write_wait()).await?;
        if owed.is_zero() {
            return Ok(());
        }
        self.within_the_limit(owed)?;
        self.announce(owed);
        if self.sleeps && self.cancel.sleep_or_cancel(owed).await {
            return Err(IgError::Canceled);
        }
        Ok(())
    }

    pub async fn clear_for_the_person(&self) -> Result<(), IgError> {
        if self.cancel.is_canceled() {
            return Err(IgError::Canceled);
        }
        if let Some(until_ms) = self.cooldown_off_thread().await? {
            return Err(IgError::InCooldown { until_ms });
        }
        Ok(())
    }

    fn announce(&self, owed: Duration) {
        if let Some(announce) = &self.announce {
            announce(owed);
        }
        if let Some(observer) = &self.observer {
            observer.waited(owed);
        }
    }

    async fn clear(&self, write: bool, limited: bool) -> Result<(), IgError> {
        if self.cancel.is_canceled() {
            return Err(IgError::Canceled);
        }

        if let Some(until_ms) = self.cooldown_off_thread().await? {
            return Err(IgError::InCooldown { until_ms });
        }

        if limited && self.max_wait.is_some() {
            let owed = self
                .off_thread(move |budget| {
                    if write {
                        budget.write_wait()
                    } else {
                        budget.read_wait()
                    }
                })
                .await?;
            self.within_the_limit(owed)?;
        }

        let owed = self.charge(write).await?;
        self.spent.fetch_add(1, Ordering::Relaxed);

        if owed.is_zero() {
            return Ok(());
        }
        self.announce(owed);
        if self.sleeps && self.cancel.sleep_or_cancel(owed).await {
            return Err(IgError::Canceled);
        }
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct CancelToken {
    own: Arc<Asked>,
    above: Arc<[Arc<Asked>]>,
}

#[derive(Default)]
struct Asked {
    flag: AtomicBool,
    notify: tokio::sync::Notify,
}

impl CancelToken {
    pub fn cancel(&self) {
        self.own.flag.store(true, Ordering::Release);
        self.own.notify.notify_waiters();
    }

    #[must_use]
    pub fn child(&self) -> Self {
        Self {
            own: Arc::default(),
            above: std::iter::once(&self.own)
                .chain(self.above.iter())
                .cloned()
                .collect(),
        }
    }

    fn asked(&self) -> impl Iterator<Item = &Arc<Asked>> {
        std::iter::once(&self.own).chain(self.above.iter())
    }

    pub fn is_canceled(&self) -> bool {
        self.asked().any(|asked| asked.flag.load(Ordering::Acquire))
    }

    pub async fn canceled(&self) {
        loop {
            let mut pending: Vec<_> = self
                .asked()
                .map(|asked| Box::pin(asked.notify.notified()))
                .collect();
            if self.is_canceled() {
                return;
            }
            std::future::poll_fn(|cx| {
                let mut woken = false;
                for notified in &mut pending {
                    woken |= notified.as_mut().poll(cx).is_ready();
                }
                if woken {
                    std::task::Poll::Ready(())
                } else {
                    std::task::Poll::Pending
                }
            })
            .await;
        }
    }

    pub async fn sleep_or_cancel(&self, duration: Duration) -> bool {
        if self.is_canceled() {
            return true;
        }
        tokio::select! {
            biased;
            () = self.canceled() => true,
            _ = tokio::time::sleep(duration) => false,
        }
    }
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct KeptSitting {
    sitting: std::sync::Mutex<Option<Sitting>>,
}

#[cfg(test)]
impl KeptSitting {
    pub(crate) fn sitting(&self) -> Option<Sitting> {
        *self.sitting.lock().unwrap()
    }
}

#[cfg(test)]
impl RateBudget for KeptSitting {
    fn reserve(&self) -> Result<Duration, RateBudgetError> {
        Ok(Duration::ZERO)
    }
    fn reserve_write(&self) -> Result<Duration, RateBudgetError> {
        Ok(Duration::ZERO)
    }
    fn cooldown(&self) -> Result<Option<EpochMs>, RateBudgetError> {
        Ok(None)
    }
    fn start_cooldown(
        &self,
        _reason: &str,
        _minimum: Duration,
    ) -> Result<EpochMs, RateBudgetError> {
        Ok(EpochMs::new(0))
    }
    fn keeps_sitting(&self) -> bool {
        true
    }
    fn sitting_page(&self, at: EpochMs, rule: SittingRule) -> Result<Sitting, RateBudgetError> {
        let mut sitting = self.sitting.lock().unwrap();
        let after = Sitting::after_page(*sitting, at, rule);
        *sitting = Some(after);
        Ok(after)
    }
    fn rest_owed(&self, now: EpochMs) -> Result<Option<EpochMs>, RateBudgetError> {
        Ok(self.sitting().and_then(|s| s.rest_owed(now)))
    }
    fn rest_paid(&self, until: EpochMs) -> Result<(), RateBudgetError> {
        let mut sitting = self.sitting.lock().unwrap();
        *sitting = sitting.map(|s| s.rested(until));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timed(at: EpochMs, status: u16, waited_ms: u64) -> AnswerTime {
        AnswerTime {
            at,
            operation: "followers".to_string(),
            status,
            waited: Duration::from_millis(waited_ms),
            load: None,
            via: snob_core::budget::Via::Browser,
        }
    }

    struct KeptAnswers(Vec<Duration>);

    impl RateBudget for KeptAnswers {
        fn reserve(&self) -> Result<Duration, RateBudgetError> {
            Ok(Duration::ZERO)
        }
        fn reserve_write(&self) -> Result<Duration, RateBudgetError> {
            Ok(Duration::ZERO)
        }
        fn cooldown(&self) -> Result<Option<EpochMs>, RateBudgetError> {
            Ok(None)
        }
        fn start_cooldown(&self, _: &str, _: Duration) -> Result<EpochMs, RateBudgetError> {
            Ok(EpochMs::new(0))
        }
        fn keeps_answers(&self) -> bool {
            true
        }
        fn recent_waits(&self, _: EpochMs, n: usize) -> Result<Vec<Duration>, RateBudgetError> {
            Ok(self.0.iter().take(n).copied().collect())
        }
    }

    #[tokio::test]
    async fn the_answers_the_budget_keeps_slow_a_new_pacer() {
        let slow = [4_000, 3_500, 3_800].map(Duration::from_millis).to_vec();
        let pacer = Pacer::new(Arc::new(KeptAnswers(slow)));
        let drawn = Duration::from_millis(1_500);
        let wait = pacer
            .slowed(&Pace::default(), drawn, EpochMs::new(1_700_000_000_000))
            .await;
        assert_eq!(wait, Duration::from_millis(7_600));
    }

    #[tokio::test]
    async fn the_process_counts_only_healthy_answers_inside_the_window() {
        let pacer = Pacer::unlimited();
        let now = EpochMs::new(1_700_000_000_000);
        let long_ago = now - Duration::from_secs(20 * 60);
        for _ in 0..3 {
            pacer.answered(timed(long_ago, 200, 9_000)).await;
        }
        for _ in 0..2 {
            pacer.answered(timed(now, 200, 5_000)).await;
            pacer.answered(timed(now, 429, 10)).await;
        }
        let drawn = Duration::from_millis(1_500);
        assert_eq!(pacer.slowed(&Pace::default(), drawn, now).await, drawn);

        pacer.answered(timed(now, 200, 5_000)).await;
        assert_eq!(
            pacer.slowed(&Pace::default(), drawn, now).await,
            Duration::from_secs(10)
        );
    }

    #[tokio::test]
    async fn the_process_keeps_the_latest_answers() {
        let pacer = Pacer::unlimited();
        for ms in 0..20 {
            pacer
                .answered(timed(EpochMs::new(ms), 200, ms as u64))
                .await;
        }
        let kept: Vec<_> = pacer
            .latest_answers()
            .iter()
            .map(|a| a.waited.as_millis())
            .collect();
        assert_eq!(kept, (12..20).collect::<Vec<u128>>());
    }

    #[test]
    fn the_slow_rule_is_the_documented_one() {
        let slow = Pace::default().slow;
        assert_eq!(slow.factor, 2);
        assert_eq!(slow.samples, 5);
        assert_eq!(slow.window, Duration::from_secs(600));
        assert_eq!(slow.ceiling, Duration::from_secs(60));
        assert!(slow.window < Duration::from_millis(SITTING_PAUSE_MS.1));
    }

    #[derive(Default)]
    struct Rationing {
        charged: AtomicU32,
    }

    impl RateBudget for Rationing {
        fn reserve(&self) -> Result<Duration, RateBudgetError> {
            self.charged.fetch_add(1, Ordering::Relaxed);
            Ok(Duration::from_secs(900))
        }
        fn reserve_write(&self) -> Result<Duration, RateBudgetError> {
            self.reserve()
        }
        fn read_wait(&self) -> Result<Duration, RateBudgetError> {
            Ok(Duration::from_secs(900))
        }
        fn write_wait(&self) -> Result<Duration, RateBudgetError> {
            Ok(Duration::from_secs(900))
        }
        fn cooldown(&self) -> Result<Option<EpochMs>, RateBudgetError> {
            Ok(None)
        }
        fn start_cooldown(
            &self,
            _reason: &str,
            _minimum: Duration,
        ) -> Result<EpochMs, RateBudgetError> {
            Ok(EpochMs::new(0))
        }
    }

    #[tokio::test]
    async fn a_wait_past_the_limit_is_refused_before_anything_is_charged() {
        let budget = Arc::new(Rationing::default());
        let limited = || Pacer::new(budget.clone()).waiting_at_most(Some(Duration::from_secs(60)));

        let (read, write, rested) = (limited(), limited(), limited());
        for refused in [
            read.clear_to_send().await,
            write.clear_to_send_write().await,
            rested.rested_for_a_write().await,
        ] {
            assert!(
                matches!(refused, Err(IgError::WaitTooLong { .. })),
                "{refused:?}"
            );
        }
        assert_eq!(budget.charged.load(Ordering::Relaxed), 0);
        assert_eq!(read.spent(), 0);

        assert!(read.cancel_token().is_canceled());
        assert!(matches!(read.clear_to_send().await, Err(IgError::Canceled)));

        let sent = Pacer::new(budget.clone()).waiting_at_most(Some(Duration::from_secs(60)));
        let paid = tokio::time::timeout(Duration::from_millis(50), sent.pay_for_sent()).await;
        assert!(
            paid.is_err(),
            "it waits for the charge rather than refusing"
        );
        assert_eq!(budget.charged.load(Ordering::Relaxed), 1);

        let generous = Pacer::new(budget).waiting_at_most(Some(Duration::from_secs(3600)));
        assert!(generous.within_the_limit(Duration::from_secs(900)).is_ok());
        assert!(Pacer::unlimited().within_the_limit(Duration::MAX).is_ok());
    }

    #[test]
    fn jitter_lands_inside_the_range() {
        for _ in 0..200 {
            let d = jitter((500, 2_000)).as_millis() as u64;
            assert!((500..=2_000).contains(&d), "{d} is out of range");
        }
    }

    #[test]
    fn a_degenerate_range_does_not_panic() {
        assert_eq!(jitter((0, 0)), Duration::ZERO);
        assert_eq!(jitter((100, 100)), Duration::from_millis(100));
        assert_eq!(jitter((100, 50)), Duration::from_millis(100));
    }

    #[test]
    fn the_default_pace_is_the_documented_one() {
        assert_eq!(STEP_MS, (1_000, 3_000), "one to three seconds a page");
        assert_eq!(
            COMMENT_STEP_MS,
            (2_000, 5_000),
            "two to five seconds a page of comments"
        );
        assert_eq!(
            DWELL_MS,
            (1_500, 4_000),
            "a second and a half to four before a list"
        );
        assert_eq!(PAGES_PER_SITTING, 40, "about 480 accounts a sitting");
        assert_eq!(
            SITTING_PAUSE_MS,
            (300_000, 900_000),
            "five to fifteen minutes of rest"
        );
        assert_eq!(
            ACCOUNTS_PER_PAGE_FEWEST, 8,
            "the fewest accounts of a page that still counts as a full one"
        );
        assert_eq!(SLOW_FACTOR, 2, "at least twice the median answer time");
        assert_eq!(SLOW_SAMPLES, 5, "median over the latest five answers");
        assert_eq!(
            SLOW_WINDOW,
            Duration::from_secs(600),
            "ten-minute rolling window for slow answers"
        );
        assert_eq!(
            SLOW_CEILING,
            Duration::from_secs(60),
            "slow-answer floor caps at sixty seconds"
        );
        assert_eq!(
            RECONNECT_WAITS_SECS,
            [5, 10, 20, 40, 60],
            "two and a quarter minutes waiting for the network after sleep"
        );

        let p = Pace::default();
        assert_eq!(p.per_page, 12);
        assert_eq!(p.step_ms, STEP_MS);
        assert_eq!(p.dwell_ms, DWELL_MS);
        assert_eq!(p.sitting_pause_ms, SITTING_PAUSE_MS);
        assert_eq!(p.pages_per_sitting, PAGES_PER_SITTING);
        assert_eq!(p.slow.factor, SLOW_FACTOR);
        assert_eq!(p.slow.samples, SLOW_SAMPLES);
        assert_eq!(p.slow.window, SLOW_WINDOW);
        assert_eq!(p.slow.ceiling, SLOW_CEILING);
        assert_eq!(p.network_retries, 3);
        assert_eq!(p.backoff_base_ms, 2_000);
    }

    #[test]
    fn the_third_party_pace_differs_only_in_its_retries() {
        let own = Pace::default();
        let other = Pace::third_party();

        assert_eq!(other.per_page, own.per_page);
        assert_eq!(other.step_ms, own.step_ms);
        assert_eq!(other.dwell_ms, own.dwell_ms);
        assert_eq!(other.sitting_pause_ms, own.sitting_pause_ms);
        assert_eq!(other.pages_per_sitting, own.pages_per_sitting);

        assert_eq!(other.network_retries, 2);
        assert_eq!(other.backoff_base_ms, 3_000);
    }

    #[test]
    fn the_waits_land_inside_their_ranges() {
        let p = Pace::default();
        for _ in 0..200 {
            let step = p.step().as_millis() as u64;
            assert!((1_000..=3_000).contains(&step), "{step}");
            let dwell = p.dwell().as_millis() as u64;
            assert!((1_500..=4_000).contains(&dwell), "{dwell}");
            let rest = p.sitting_pause().as_millis() as u64;
            assert!((300_000..=900_000).contains(&rest), "{rest}");
        }
    }

    #[tokio::test]
    async fn a_sitting_fills_at_its_fortieth_page_and_starts_over_after_its_rest() {
        let pacer = Pacer::unlimited();
        let pace = Pace::default();
        let at = EpochMs::new(1_800_000_000_000);
        for _ in 1..PAGES_PER_SITTING {
            pacer.page_walked(&pace, at).await.unwrap();
        }
        assert_eq!(
            pacer.rest_owed(&pace, at).await.unwrap(),
            None,
            "mid-sitting"
        );

        pacer.page_walked(&pace, at).await.unwrap();
        let (until, left) = pacer.rest_owed(&pace, at).await.unwrap().expect("full");
        assert!(
            (300_000..=900_000).contains(&(left.as_millis() as u64)),
            "{left:?}"
        );
        pacer.page_walked(&pace, at).await.unwrap();
        assert_eq!(
            pacer.rest_owed(&pace, at).await.unwrap().map(|o| o.0),
            Some(until),
            "and it stays owed until paid"
        );

        pacer.rested(until).await.unwrap();
        assert_eq!(pacer.rest_owed(&pace, at).await.unwrap(), None);
        pacer.page_walked(&pace, at).await.unwrap();
        assert_eq!(
            pacer.rest_owed(&pace, at).await.unwrap(),
            None,
            "a new sitting"
        );
    }

    #[tokio::test]
    async fn a_rest_owed_by_an_earlier_run_is_paid_before_the_next_page() {
        let budget = Arc::new(KeptSitting::default());
        let pace = Pace::default();
        let at = EpochMs::new(1_800_000_000_000);

        let earlier = Pacer::new(budget.clone());
        for _ in 0..PAGES_PER_SITTING {
            earlier.page_walked(&pace, at).await.unwrap();
        }
        drop(earlier);

        let next = Pacer::new(budget.clone());
        let minute_later = at + Duration::from_secs(60);
        let (until, left) = next
            .rest_owed(&pace, minute_later)
            .await
            .unwrap()
            .expect("the rest is the account's, not the run's");
        assert_eq!(Some(until), budget.sitting().unwrap().rest_until);
        assert_eq!(left, Duration::from_millis((until - minute_later) as u64));
        assert!(
            left <= Duration::from_secs(14 * 60),
            "a minute of it is gone"
        );

        next.rested(until).await.unwrap();
        assert_eq!(budget.sitting().unwrap().pages, 0);
        assert_eq!(next.rest_owed(&pace, minute_later).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_rest_owed_is_never_longer_than_the_longest_rest() {
        let budget = Arc::new(KeptSitting::default());
        let pacer = Pacer::new(budget.clone());
        let pace = Pace::default();
        let at = EpochMs::new(1_800_000_000_000);
        for _ in 0..PAGES_PER_SITTING {
            pacer.page_walked(&pace, at).await.unwrap();
        }
        let set_back = at - Duration::from_secs(86_400);
        let (_, left) = pacer.rest_owed(&pace, set_back).await.unwrap().unwrap();
        assert_eq!(left, Duration::from_millis(SITTING_PAUSE_MS.1));
    }

    #[tokio::test]
    async fn actions_are_counted_apart_from_requests() {
        let pacer = Pacer::unlimited();
        assert_eq!(pacer.actions(), 0);
        pacer.clear_to_send().await.unwrap();
        pacer.clear_to_send().await.unwrap();
        assert_eq!(pacer.actions(), 0, "requests begin no action");

        pacer.begin_action();
        assert_eq!(pacer.actions(), 1);
        assert_eq!(pacer.spent(), 2, "and an action spends nothing");
    }

    #[test]
    fn the_backoff_grows_and_does_not_overflow() {
        let p = Pace::default();
        assert_eq!(p.backoff(0), Duration::from_millis(2_000));
        assert_eq!(p.backoff(1), Duration::from_millis(4_000));
        assert_eq!(p.backoff(2), Duration::from_millis(8_000));
        assert!(p.backoff(99) <= Duration::from_millis(2_000 * 64));
    }

    #[tokio::test]
    async fn canceling_interrupts_a_long_wait() {
        let c = CancelToken::default();
        let copy = c.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            copy.cancel();
        });

        let start = std::time::Instant::now();
        let canceled = c.sleep_or_cancel(Duration::from_secs(30)).await;
        assert!(canceled);
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the wait was not interrupted"
        );
    }

    #[tokio::test]
    async fn without_cancellation_the_wait_finishes_on_its_own() {
        let c = CancelToken::default();
        assert!(!c.sleep_or_cancel(Duration::from_millis(1)).await);
    }

    #[tokio::test]
    async fn canceling_before_waiting_is_still_noticed() {
        let c = CancelToken::default();
        c.cancel();
        assert!(c.sleep_or_cancel(Duration::from_secs(30)).await);
    }

    #[tokio::test]
    async fn canceling_one_run_leaves_the_next_and_the_process_running() {
        let process = CancelToken::default();
        let first = process.child();
        let second = process.child();

        first.cancel();

        assert!(first.is_canceled());
        assert!(first.sleep_or_cancel(Duration::from_secs(30)).await);
        assert!(!second.is_canceled());
        assert!(!process.is_canceled());
        assert!(!second.sleep_or_cancel(Duration::from_millis(1)).await);
    }

    #[tokio::test]
    async fn the_process_stopping_interrupts_every_run_under_it() {
        let process = CancelToken::default();
        let run = process.child();
        let step = run.child();
        let copy = process.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            copy.cancel();
        });

        let start = std::time::Instant::now();
        assert!(step.sleep_or_cancel(Duration::from_secs(30)).await);
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "the wait was not interrupted"
        );
        assert!(run.is_canceled());
    }

    #[tokio::test]
    async fn a_canceled_run_is_not_cleared_to_send() {
        let pacer = Pacer::unlimited();
        pacer
            .clear_to_send()
            .await
            .expect("nothing is canceled yet");
        assert_eq!(pacer.spent(), 1);

        pacer.cancel_token().cancel();

        let error = pacer.clear_to_send().await.unwrap_err();
        assert!(matches!(error, IgError::Canceled));
        assert_eq!(
            pacer.spent(),
            1,
            "a request that is refused is not charged for"
        );
    }

    use RateBudgetError;

    struct Owing {
        reserved: AtomicU32,
    }

    impl RateBudget for Owing {
        fn reserve(&self) -> Result<Duration, RateBudgetError> {
            self.reserved.fetch_add(1, Ordering::Relaxed);
            Ok(Duration::from_secs(3_600))
        }

        fn reserve_write(&self) -> Result<Duration, RateBudgetError> {
            self.reserved.fetch_add(1, Ordering::Relaxed);
            Ok(Duration::from_secs(3_600))
        }

        fn read_wait(&self) -> Result<Duration, RateBudgetError> {
            Ok(Duration::from_secs(3_600))
        }

        fn write_wait(&self) -> Result<Duration, RateBudgetError> {
            Ok(Duration::from_secs(3_600))
        }

        fn cooldown(&self) -> Result<Option<EpochMs>, RateBudgetError> {
            Ok(None)
        }

        fn start_cooldown(&self, _: &str, _: Duration) -> Result<EpochMs, RateBudgetError> {
            Ok(EpochMs::new(0))
        }
    }

    #[tokio::test]
    async fn the_persons_pace_charges_nothing_and_waits_for_nothing() {
        let budget = Arc::new(Owing {
            reserved: AtomicU32::new(0),
        });
        let pacer = Pacer::new(Arc::clone(&budget) as Arc<dyn RateBudget>)
            .waiting_at_most(Some(Duration::from_secs(1)));
        let cleared = tokio::time::timeout(Duration::from_secs(5), async {
            for _ in 0..50 {
                pacer.clear_for_the_person().await?;
            }
            Ok::<(), IgError>(())
        })
        .await
        .expect("the person's pace waits for nothing");
        cleared.expect("an hour owed and a minute's limit refuse none of it");
        assert_eq!(budget.reserved.load(Ordering::Relaxed), 0);
        assert_eq!(pacer.spent(), 0);
        assert!(!pacer.cancel_token().is_canceled());
    }

    #[tokio::test]
    async fn the_persons_pace_stops_in_a_cooldown_and_after_a_cancel() {
        let until_ms = EpochMs::new(1_722_700_000_000);
        let budget = Arc::new(Cooling {
            until_ms,
            reserved: AtomicU32::new(0),
        });
        let pacer = Pacer::new(Arc::clone(&budget) as Arc<dyn RateBudget>);
        let error = pacer.clear_for_the_person().await.unwrap_err();
        assert!(
            matches!(error, IgError::InCooldown { until_ms: u } if u == until_ms),
            "{error:?}"
        );
        assert_eq!(budget.reserved.load(Ordering::Relaxed), 0);

        let pacer = Pacer::unlimited();
        pacer
            .clear_for_the_person()
            .await
            .expect("nothing stops it");
        pacer.cancel_token().cancel();
        let error = pacer.clear_for_the_person().await.unwrap_err();
        assert!(matches!(error, IgError::Canceled), "{error:?}");
    }

    struct Cooling {
        until_ms: EpochMs,
        reserved: AtomicU32,
    }

    impl RateBudget for Cooling {
        fn reserve(&self) -> Result<Duration, RateBudgetError> {
            self.reserved.fetch_add(1, Ordering::Relaxed);
            Ok(Duration::ZERO)
        }

        fn reserve_write(&self) -> Result<Duration, RateBudgetError> {
            self.reserved.fetch_add(1, Ordering::Relaxed);
            Ok(Duration::ZERO)
        }

        fn cooldown(&self) -> Result<Option<EpochMs>, RateBudgetError> {
            Ok(Some(self.until_ms))
        }

        fn start_cooldown(
            &self,
            _reason: &str,
            _minimum: Duration,
        ) -> Result<EpochMs, RateBudgetError> {
            Ok(self.until_ms)
        }
    }

    #[tokio::test]
    async fn nothing_is_cleared_to_send_during_a_cooldown() {
        let until_ms = EpochMs::new(1_722_700_000_000);
        let budget = Arc::new(Cooling {
            until_ms,
            reserved: AtomicU32::new(0),
        });
        let pacer = Pacer::new(Arc::clone(&budget) as Arc<dyn RateBudget>);

        let error = pacer.clear_to_send().await.unwrap_err();
        assert!(
            matches!(error, IgError::InCooldown { until_ms: u } if u == until_ms),
            "a read during a cooldown answers InCooldown, carrying when it lifts: {error:?}"
        );

        let error = pacer.clear_to_send_write().await.unwrap_err();
        assert!(matches!(
            error,
            IgError::InCooldown { until_ms: u } if u == until_ms
        ));

        assert_eq!(
            budget.reserved.load(Ordering::Relaxed),
            0,
            "the refusal comes before the reservation, so neither bucket was charged"
        );
        assert_eq!(pacer.spent(), 0, "and nothing refused is reported as spent");
    }
}
