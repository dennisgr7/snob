use std::time::Duration;

use crate::{EpochMs, Pk};

pub const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(2 * 3600);

pub const ACTION_BLOCK_COOLDOWN: Duration = Duration::from_secs(12 * 3600);

pub const CHALLENGE_COOLDOWN: Duration = Duration::from_secs(30 * 60);

pub trait RateBudget: Send + Sync {
    fn reserve(&self) -> Result<Duration, RateBudgetError>;

    fn reserve_write(&self) -> Result<Duration, RateBudgetError>;

    fn write_wait(&self) -> Result<Duration, RateBudgetError> {
        Ok(Duration::ZERO)
    }

    fn read_wait(&self) -> Result<Duration, RateBudgetError> {
        Ok(Duration::ZERO)
    }

    fn cooldown(&self) -> Result<Option<EpochMs>, RateBudgetError>;

    fn start_cooldown(&self, reason: &str, minimum: Duration) -> Result<EpochMs, RateBudgetError>;

    fn accounts_wait(&self, accounts: u32) -> Result<Duration, RateBudgetError> {
        let _ = accounts;
        Ok(Duration::ZERO)
    }

    fn spend_accounts(&self, accounts: u32) -> Result<(), RateBudgetError> {
        let _ = accounts;
        Ok(())
    }

    fn accounts_left(&self) -> Result<u32, RateBudgetError> {
        Ok(u32::MAX)
    }

    fn brake(&self) -> Result<Option<Brake>, RateBudgetError> {
        Ok(None)
    }

    fn keeps_sitting(&self) -> bool {
        false
    }

    fn sitting_page(&self, at: EpochMs, rule: SittingRule) -> Result<Sitting, RateBudgetError> {
        Ok(Sitting::after_page(None, at, rule))
    }

    fn rest_owed(&self, now: EpochMs) -> Result<Option<EpochMs>, RateBudgetError> {
        let _ = now;
        Ok(None)
    }

    fn rest_paid(&self, until: EpochMs) -> Result<(), RateBudgetError> {
        let _ = until;
        Ok(())
    }

    fn keeps_answers(&self) -> bool {
        false
    }

    fn answer_timed(&self, answer: &AnswerTime) -> Result<(), RateBudgetError> {
        let _ = answer;
        Ok(())
    }

    fn recent_waits(&self, since: EpochMs, n: usize) -> Result<Vec<Duration>, RateBudgetError> {
        let _ = (since, n);
        Ok(Vec::new())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Browser,
    Direct,
}

impl Via {
    pub fn as_str(self) -> &'static str {
        match self {
            Via::Browser => "browser",
            Via::Direct => "direct",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "browser" => Some(Via::Browser),
            "direct" => Some(Via::Direct),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerTime {
    pub at: EpochMs,
    pub operation: String,
    pub status: u16,
    pub waited: Duration,
    pub load: Option<String>,
    pub via: Via,
}

impl AnswerTime {
    pub fn healthy(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlowRule {
    pub factor: u32,
    pub samples: usize,
    pub window: Duration,
    pub ceiling: Duration,
}

impl SlowRule {
    pub const OFF: SlowRule = SlowRule {
        factor: 0,
        samples: 0,
        window: Duration::ZERO,
        ceiling: Duration::ZERO,
    };

    pub fn since(&self, now: EpochMs) -> EpochMs {
        now - self.window
    }

    pub fn least(&self) -> usize {
        self.samples / 2 + 1
    }

    pub fn floor(&self, recent: &[Duration]) -> Option<Duration> {
        if self.factor == 0 || self.samples == 0 {
            return None;
        }
        let mut latest: Vec<Duration> = recent.iter().take(self.samples).copied().collect();
        if latest.len() < self.least() {
            return None;
        }
        latest.sort_unstable();
        let median = latest[latest.len() / 2];
        Some(median.saturating_mul(self.factor).min(self.ceiling))
    }

    pub fn lengthen(&self, drawn: Duration, recent: &[Duration]) -> Duration {
        self.floor(recent).map_or(drawn, |floor| floor.max(drawn))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sitting {
    pub pages: u32,
    pub last_page_at: EpochMs,
    pub rest_until: Option<EpochMs>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SittingRule {
    pub pages: u32,
    pub rest: Duration,
    pub idle: Duration,
}

impl Sitting {
    pub fn after_page(before: Option<Sitting>, at: EpochMs, rule: SittingRule) -> Sitting {
        let idle = i64::try_from(rule.idle.as_millis()).unwrap_or(i64::MAX);
        let (pages, owed) = match before {
            None => (0, None),
            Some(s) => match s.rest_until {
                Some(until) if at >= until => (0, None),
                Some(until) => (s.pages, Some(until)),
                None if at - s.last_page_at > idle => (0, None),
                None => (s.pages, None),
            },
        };
        let pages = pages.saturating_add(1);
        let rest_until = owed.or_else(|| (pages >= rule.pages.max(1)).then(|| at + rule.rest));
        Sitting {
            pages,
            last_page_at: at,
            rest_until,
        }
    }

    pub fn rest_owed(&self, now: EpochMs) -> Option<EpochMs> {
        self.rest_until.filter(|until| *until > now)
    }

    #[must_use]
    pub fn rested(self, until: EpochMs) -> Sitting {
        if self.rest_until == Some(until) {
            Sitting {
                pages: 0,
                rest_until: None,
                ..self
            }
        } else {
            self
        }
    }

    pub fn pages_at(&self, now: EpochMs, idle: Duration) -> u32 {
        let rule = SittingRule {
            pages: u32::MAX,
            rest: Duration::ZERO,
            idle,
        };
        Self::after_page(Some(*self), now, rule).pages - 1
    }
}

pub const COMMON_BRAKE_WINDOW: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushBack {
    pub pk: Pk,
    pub at: EpochMs,
    pub until: EpochMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brake {
    pub until: EpochMs,
    pub accounts: Vec<Pk>,
}

pub fn common_brake(pushbacks: &[PushBack], now: EpochMs) -> Option<Brake> {
    let window = COMMON_BRAKE_WINDOW.as_millis() as i64;
    let mut sorted: Vec<&PushBack> = pushbacks.iter().collect();
    sorted.sort_by_key(|p| p.at);

    let mut brake: Option<Brake> = None;
    for (i, a) in sorted.iter().enumerate() {
        for b in sorted[i + 1..].iter().take_while(|b| b.at - a.at < window) {
            let until = a.until.max(b.until);
            if a.pk == b.pk || until <= now {
                continue;
            }
            let brake = brake.get_or_insert(Brake {
                until,
                accounts: Vec::new(),
            });
            brake.until = brake.until.max(until);
            for pk in [a.pk, b.pk] {
                if !brake.accounts.contains(&pk) {
                    brake.accounts.push(pk);
                }
            }
        }
    }
    brake
}

const ACCOUNTS_PER_DAY: u32 = 2_000;

const ACCOUNTS_PER_DAY_AFTER_PUSH_BACK: u32 = 1_000;

const PUSH_BACK_MEMORY: Duration = Duration::from_secs(7 * 24 * 3600);

pub fn accounts_per_day(last_push_back: Option<EpochMs>, now: EpochMs) -> u32 {
    match last_push_back {
        Some(at) if now - at < PUSH_BACK_MEMORY.as_millis() as i64 => {
            ACCOUNTS_PER_DAY_AFTER_PUSH_BACK
        }
        _ => ACCOUNTS_PER_DAY,
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct RateBudgetError(pub String);

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub struct UnlimitedRateBudget;

#[cfg(any(test, feature = "fixtures"))]
impl RateBudget for UnlimitedRateBudget {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;

    fn pushed(pk: u64, at_min: i64, for_min: i64) -> PushBack {
        PushBack {
            pk: Pk::new(pk),
            at: EpochMs::new(at_min * MINUTE),
            until: EpochMs::new((at_min + for_min) * MINUTE),
        }
    }

    const SLOW: SlowRule = SlowRule {
        factor: 2,
        samples: 5,
        window: Duration::from_secs(600),
        ceiling: Duration::from_secs(60),
    };

    fn ms(values: &[u64]) -> Vec<Duration> {
        values.iter().map(|v| Duration::from_millis(*v)).collect()
    }

    #[test]
    fn no_answers_set_no_floor() {
        assert_eq!(SLOW.floor(&[]), None);
    }

    #[test]
    fn fewer_answers_than_a_majority_set_no_floor() {
        assert_eq!(SLOW.floor(&ms(&[4_000, 4_000])), None);
    }

    #[test]
    fn the_floor_is_twice_the_median_of_the_latest_five() {
        let recent = ms(&[3_000, 200, 2_500, 2_800, 250, 9_000, 9_000]);
        assert_eq!(SLOW.floor(&recent), Some(Duration::from_millis(5_000)));
    }

    #[test]
    fn one_slow_answer_among_fast_ones_does_not_lengthen_a_step() {
        let recent = ms(&[300, 280, 5_000, 310, 290]);
        let drawn = Duration::from_millis(1_200);
        assert_eq!(SLOW.lengthen(drawn, &recent), drawn);
    }

    #[test]
    fn fast_answers_leave_the_drawn_wait_alone() {
        let recent = ms(&[400, 450, 380, 420, 410]);
        for drawn in [1_000, 2_000, 3_000].map(Duration::from_millis) {
            assert_eq!(SLOW.lengthen(drawn, &recent), drawn);
        }
    }

    #[test]
    fn slow_answers_lengthen_the_wait_up_to_the_ceiling() {
        let drawn = Duration::from_millis(1_500);
        let slow = ms(&[3_000, 3_200, 2_900]);
        assert_eq!(SLOW.lengthen(drawn, &slow), Duration::from_millis(6_000));
        let stuck = ms(&[45_000, 50_000, 47_000]);
        assert_eq!(SLOW.lengthen(drawn, &stuck), Duration::from_secs(60));
    }

    #[test]
    fn a_wait_is_never_shortened() {
        let drawn = Duration::from_secs(4);
        let recent = ms(&[1_100, 1_000, 1_200, 900, 1_000]);
        assert_eq!(SLOW.floor(&recent), Some(Duration::from_millis(2_000)));
        assert_eq!(SLOW.lengthen(drawn, &recent), drawn);
    }

    #[test]
    fn the_rule_turned_off_sets_no_floor() {
        assert_eq!(SlowRule::OFF.floor(&ms(&[9_000, 9_000, 9_000])), None);
    }

    #[test]
    fn an_answer_is_healthy_only_when_it_is_a_2xx() {
        let answer = |status| AnswerTime {
            at: EpochMs::new(0),
            operation: "followers".to_string(),
            status,
            waited: Duration::ZERO,
            load: None,
            via: Via::Browser,
        };
        assert!(answer(200).healthy());
        assert!(!answer(429).healthy());
        assert!(!answer(302).healthy());
    }

    #[test]
    fn via_round_trips_through_its_name() {
        for via in [Via::Browser, Via::Direct] {
            assert_eq!(Via::parse(via.as_str()), Some(via));
        }
        assert_eq!(Via::parse("carrier pigeon"), None);
    }

    #[test]
    fn two_push_backs_on_one_account_are_no_brake() {
        let now = EpochMs::new(1_000 * MINUTE);
        let pushbacks = [pushed(1, 990, 120), pushed(1, 995, 240)];
        assert_eq!(common_brake(&pushbacks, now), None);
    }

    #[test]
    fn two_accounts_an_hour_and_a_minute_apart_are_no_brake() {
        let now = EpochMs::new(1_000 * MINUTE);
        let pushbacks = [pushed(1, 900, 240), pushed(2, 961, 240)];
        assert_eq!(common_brake(&pushbacks, now), None);
    }

    #[test]
    fn a_brake_that_has_ended_is_none() {
        let now = EpochMs::new(1_000 * MINUTE);
        let pushbacks = [pushed(1, 700, 120), pushed(2, 730, 180)];
        assert_eq!(common_brake(&pushbacks, now), None);
    }

    #[test]
    fn two_accounts_within_the_hour_stop_until_the_longer_cooldown() {
        let now = EpochMs::new(1_000 * MINUTE);
        let pushbacks = [pushed(2, 990, 720), pushed(1, 960, 120)];
        assert_eq!(
            common_brake(&pushbacks, now),
            Some(Brake {
                until: EpochMs::new((990 + 720) * MINUTE),
                accounts: vec![Pk::new(1), Pk::new(2)],
            })
        );
    }

    #[test]
    fn the_window_is_the_documented_one() {
        assert_eq!(COMMON_BRAKE_WINDOW, Duration::from_secs(3600));
    }

    #[test]
    fn the_account_ceiling_halves_for_a_week_after_a_push_back() {
        let now = EpochMs::new(10 * 86_400_000);
        let day = 86_400_000_i64;
        assert_eq!(accounts_per_day(None, now), 2_000);
        assert_eq!(
            accounts_per_day(Some(EpochMs::new(now.get() - day)), now),
            1_000
        );
        assert_eq!(
            accounts_per_day(Some(EpochMs::new(now.get() - 7 * day + 1)), now),
            1_000
        );
        assert_eq!(
            accounts_per_day(Some(EpochMs::new(now.get() - 7 * day)), now),
            2_000
        );
    }

    const RULE: SittingRule = SittingRule {
        pages: 3,
        rest: Duration::from_secs(600),
        idle: Duration::from_secs(900),
    };

    fn walked(before: Option<Sitting>, from: i64, pages: i64) -> Sitting {
        let mut sitting = before;
        for n in 0..pages {
            sitting = Some(Sitting::after_page(
                sitting,
                EpochMs::new(from + n * 1_000),
                RULE,
            ));
        }
        sitting.expect("at least one page")
    }

    #[test]
    fn the_page_that_fills_a_sitting_owes_its_rest() {
        let two = walked(None, 0, 2);
        assert_eq!((two.pages, two.rest_until), (2, None));

        let full = walked(Some(two), 2_000, 1);
        assert_eq!(full.pages, 3);
        assert_eq!(full.rest_until, Some(EpochMs::new(2_000 + 600_000)));
        assert_eq!(
            full.rest_owed(EpochMs::new(3_000)),
            Some(EpochMs::new(602_000))
        );

        let unwaited = walked(Some(full), 3_000, 1);
        assert_eq!(unwaited.pages, 4, "a page walked anyway still counts");
        assert_eq!(
            unwaited.rest_until, full.rest_until,
            "and owes the same rest"
        );
    }

    #[test]
    fn a_rest_ended_or_paid_starts_the_sitting_again() {
        let full = walked(None, 0, 3);
        let until = full.rest_until.expect("full");
        assert_eq!(full.rest_owed(until), None, "a rest has ended at its end");

        let after = Sitting::after_page(Some(full), until, RULE);
        assert_eq!((after.pages, after.rest_until), (1, None));

        let paid = full.rested(until);
        assert_eq!((paid.pages, paid.rest_until), (0, None));
        let after = Sitting::after_page(Some(paid), EpochMs::new(3_000), RULE);
        assert_eq!(after.pages, 1);

        let other = full.rested(EpochMs::new(until.get() + 1));
        assert_eq!(other, full, "another rest is not this one paid");
    }

    #[test]
    fn a_sitting_left_alone_past_the_longest_rest_ends() {
        let two = walked(None, 0, 2);
        let soon = Sitting::after_page(Some(two), EpochMs::new(1_000 + 900_000), RULE);
        assert_eq!(
            soon.pages, 3,
            "fifteen minutes to the millisecond is not past"
        );

        let late = Sitting::after_page(Some(two), EpochMs::new(1_000 + 900_001), RULE);
        assert_eq!((late.pages, late.rest_until), (1, None));

        let back = Sitting::after_page(Some(two), EpochMs::new(-50_000), RULE);
        assert_eq!(back.pages, 3, "a clock set back rests sooner, not later");

        assert_eq!(two.pages_at(EpochMs::new(2_000), RULE.idle), 2);
        assert_eq!(two.pages_at(EpochMs::new(1_000 + 900_001), RULE.idle), 0);
    }

    #[test]
    fn a_sitting_of_no_pages_is_one_of_one() {
        let rule = SittingRule { pages: 0, ..RULE };
        let first = Sitting::after_page(None, EpochMs::new(0), rule);
        assert_eq!(first.rest_until, Some(EpochMs::new(600_000)));
    }

    #[test]
    fn the_cooldowns_are_the_documented_ones() {
        assert_eq!(RATE_LIMIT_COOLDOWN, Duration::from_secs(2 * 3600));
        assert_eq!(ACTION_BLOCK_COOLDOWN, Duration::from_secs(12 * 3600));
        assert_eq!(CHALLENGE_COOLDOWN, Duration::from_secs(30 * 60));
        assert!(
            ACTION_BLOCK_COOLDOWN > RATE_LIMIT_COOLDOWN,
            "an action block is not a throttle and must not be treated as the lighter one"
        );
    }
}
