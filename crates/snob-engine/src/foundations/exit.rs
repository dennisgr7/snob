use snob_core::EpochMs;
use snob_core::doc::error::{ErrorDoc, Reason};
use snob_core::model::StopReason;
use snob_ig::error::IgError;

use snob_core::outcome::Outcome;

pub fn code(outcome: Outcome) -> u8 {
    snob_core::doc::error::exit_number(outcome)
}

pub fn outcome_of(number: i32) -> Option<Outcome> {
    snob_core::doc::error::outcome_told(number, None)
}

pub fn outcome_told(number: i32, reason: Option<&str>) -> Option<Outcome> {
    snob_core::doc::error::outcome_told(number, reason.and_then(Reason::parse))
}

pub fn exit_number(error: &anyhow::Error) -> u8 {
    Failure::read(error).exit()
}

pub fn from_ig_error(e: &IgError) -> Outcome {
    match e {
        IgError::SessionExpired | IgError::SignedOutHere | IgError::UserAgentMismatch => {
            Outcome::NoSession
        }
        IgError::Challenge { .. } | IgError::Checkpoint { .. } => Outcome::Challenge,
        IgError::RateLimited | IgError::FeedbackRequired | IgError::InCooldown { .. } => {
            Outcome::RateLimited
        }
        IgError::Canceled => Outcome::Interrupted,
        IgError::WaitTooLong { .. } => Outcome::Interrupted,
        _ => Outcome::Error,
    }
}

pub fn for_want_of_a_network(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause.downcast_ref::<IgError>().is_some_and(|e| {
            matches!(e, IgError::Network(_) | IgError::Unreachable(_))
                && e.reaction() == snob_ig::error::Reaction::Retry
        })
    })
}

pub fn from_stop_reason(reason: StopReason) -> Outcome {
    match reason {
        StopReason::Canceled => Outcome::Interrupted,
        StopReason::RateLimit => Outcome::RateLimited,
        StopReason::SessionInvalid => Outcome::NoSession,
        StopReason::Completed
        | StopReason::PageLimit
        | StopReason::Truncated
        | StopReason::Network => Outcome::Error,
    }
}

pub fn from_chain(error: &anyhow::Error) -> Option<Outcome> {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<ExitError>())
        .map(|e| e.code)
}

pub fn exit_code_for(error: &anyhow::Error) -> Outcome {
    if let Some(code) = from_chain(error) {
        return code;
    }

    error
        .chain()
        .find_map(|cause| {
            cause
                .downcast_ref::<IgError>()
                .or_else(|| {
                    cause
                        .downcast_ref::<snob_ig::login::LoginError>()
                        .and_then(|e| e.as_instagram())
                })
                .map(from_ig_error)
        })
        .unwrap_or(Outcome::Error)
}

#[derive(Debug)]
pub struct ExitError {
    pub code: Outcome,
    message: String,
    hint: Option<String>,
    reason: Option<&'static str>,
    cooldown_until: Option<EpochMs>,
    retry_at: Option<EpochMs>,
    url: Option<String>,
}

impl ExitError {
    pub fn new(code: Outcome, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
            reason: None,
            cooldown_until: None,
            retry_at: None,
            url: None,
        }
    }

    #[must_use]
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn hint(&self) -> Option<&str> {
        self.hint.as_deref()
    }

    #[must_use]
    pub fn with_reason(mut self, reason: &'static str) -> Self {
        debug_assert!(
            Reason::parse(reason).is_some(),
            "{reason} is no token of Reason"
        );
        self.reason = Some(reason);
        self
    }

    pub fn reason(&self) -> Option<&'static str> {
        self.reason
    }

    #[must_use]
    pub fn with_cooldown_until(mut self, until: EpochMs) -> Self {
        self.cooldown_until = Some(until);
        self
    }

    pub fn cooldown_until(&self) -> Option<EpochMs> {
        self.cooldown_until
    }

    #[must_use]
    pub fn with_retry_at(mut self, at: EpochMs) -> Self {
        self.retry_at = Some(at);
        self
    }

    pub fn retry_at(&self) -> Option<EpochMs> {
        self.retry_at
    }

    #[must_use]
    pub fn map_text(&self, f: impl Fn(&str) -> String) -> Self {
        Self {
            code: self.code,
            message: f(&self.message),
            hint: self.hint.as_deref().map(&f),
            reason: self.reason,
            cooldown_until: self.cooldown_until,
            retry_at: self.retry_at,
            url: self.url.clone(),
        }
    }
}

impl std::fmt::Display for ExitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExitError {}

pub struct Failure {
    pub doc: Box<ErrorDoc>,
    source: anyhow::Error,
}

impl Failure {
    pub fn of(error: anyhow::Error) -> Self {
        Self {
            doc: Box::new(Self::read(&error)),
            source: error,
        }
    }

    pub fn read(error: &anyhow::Error) -> ErrorDoc {
        let instagram = error.chain().find_map(|c| c.downcast_ref::<IgError>());
        let ours = error.chain().find_map(|c| c.downcast_ref::<ExitError>());
        let mut chain = error.chain().map(|cause| filtered(&cause.to_string()));
        let message = chain.next().unwrap_or_default();
        let causes = chain.collect();
        let cooldown_until = ours
            .and_then(ExitError::cooldown_until)
            .or(match instagram {
                Some(IgError::InCooldown { until_ms }) => Some(*until_ms),
                _ => None,
            })
            .map(EpochMs::to_epoch);
        let reason = ours
            .and_then(ExitError::reason)
            .and_then(Reason::parse)
            .or(match instagram {
                Some(IgError::WaitTooLong { .. }) => Some(Reason::BudgetWait),
                Some(IgError::NotFound { what: Some(_) }) => Some(Reason::NoSuchAccount),
                Some(IgError::BrowserOnly { .. }) => Some(Reason::BrowserOnly),
                _ => None,
            });
        ErrorDoc {
            code: exit_code_for(error),
            message,
            causes,
            hint: ours.and_then(ExitError::hint).map(filtered),
            url: ours
                .and_then(ExitError::url)
                .map(str::to_string)
                .or_else(|| {
                    instagram
                        .and_then(IgError::challenge_url)
                        .map(str::to_string)
                }),
            cooldown_until,
            retry_at: ours
                .and_then(ExitError::retry_at)
                .map(EpochMs::to_epoch_not_before),
            reason,
        }
    }

    pub fn interrupted() -> Self {
        Self::of(ExitError::new(Outcome::Interrupted, "stopped; nothing more was sent").into())
    }

    pub fn kind(&self) -> Outcome {
        self.doc.code
    }

    pub fn reason(&self) -> Option<Reason> {
        self.doc.reason
    }

    pub fn error(&self) -> &anyhow::Error {
        &self.source
    }

    pub fn into_error(self) -> anyhow::Error {
        self.source
    }
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self::of(error)
    }
}

impl From<ExitError> for Failure {
    fn from(error: ExitError) -> Self {
        Self::of(error.into())
    }
}

impl std::fmt::Debug for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Failure")
            .field("doc", &self.doc)
            .field("source", &self.source)
            .finish()
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.source, f)
    }
}

fn filtered(text: &str) -> String {
    text.split('\n')
        .map(snob_core::model::printable)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::outcome::{Outcome, RecordedOutcome};

    #[test]
    fn every_exit_code_reads_back_from_the_token_it_writes() {
        assert_eq!(Outcome::ALL.len(), 6, "a code was added or dropped");
        for code in Outcome::ALL {
            assert_eq!(
                Outcome::from_token(code.as_str()),
                Some(code),
                "{code:?} writes {:?} and does not read back from it",
                code.as_str()
            );
            assert_eq!(
                RecordedOutcome::from(code),
                code,
                "{code:?} records an outcome that is not its own"
            );
        }

        let mut outcomes: Vec<&str> = Outcome::ALL.iter().map(|c| c.as_str()).collect();
        outcomes.sort_unstable();
        outcomes.dedup();
        assert_eq!(
            outcomes.len(),
            Outcome::ALL.len(),
            "two codes share one outcome"
        );

        assert_eq!(
            Outcome::from_token("rate-limited"),
            None,
            "a spelling this build does not write is not an outcome it knows"
        );
    }

    #[test]
    fn every_code_has_a_stable_token() {
        let codes = [
            (Outcome::Ok, "ok"),
            (Outcome::Error, "error"),
            (Outcome::NoSession, "no_session"),
            (Outcome::Challenge, "challenge"),
            (Outcome::RateLimited, "rate_limited"),
            (Outcome::Interrupted, "interrupted"),
        ];
        let mut seen = std::collections::HashSet::new();
        for (code, token) in codes {
            assert_eq!(code.as_str(), token);
            assert!(seen.insert(token), "{token} is used twice");
        }
    }

    #[test]
    fn every_outcome_exits_with_its_documented_number() {
        let numbers: Vec<u8> = Outcome::ALL.into_iter().map(code).collect();
        assert_eq!(numbers, [0, 1, 3, 4, 5, 130]);
    }

    #[test]
    fn a_refused_result_keeps_the_documented_codes() {
        assert_eq!(from_stop_reason(StopReason::Canceled), Outcome::Interrupted);
        assert_eq!(
            from_stop_reason(StopReason::RateLimit),
            Outcome::RateLimited
        );
        assert_eq!(
            from_stop_reason(StopReason::SessionInvalid),
            Outcome::NoSession
        );
        assert_eq!(from_stop_reason(StopReason::PageLimit), Outcome::Error);
    }

    #[test]
    fn a_cancellation_is_the_users_code_whichever_path_it_arrives_by() {
        assert_eq!(from_ig_error(&IgError::Canceled), Outcome::Interrupted);
        assert_eq!(from_stop_reason(StopReason::Canceled), Outcome::Interrupted);
    }

    #[test]
    fn what_instagram_said_decides_the_code() {
        assert_eq!(from_ig_error(&IgError::SessionExpired), Outcome::NoSession);
        assert_eq!(from_ig_error(&IgError::SignedOutHere), Outcome::NoSession);
        assert_eq!(
            from_ig_error(&IgError::Checkpoint { url: None }),
            Outcome::Challenge
        );
        assert_eq!(from_ig_error(&IgError::RateLimited), Outcome::RateLimited);
        assert_eq!(
            from_ig_error(&IgError::Decode("not json".into())),
            Outcome::Error
        );
    }

    #[test]
    fn the_code_survives_an_anyhow_chain() {
        let error: anyhow::Error =
            ExitError::new(Outcome::RateLimited, "refused for the test").into();
        assert_eq!(from_chain(&error), Some(Outcome::RateLimited));

        let wrapped = error.context("while doing something else");
        assert_eq!(from_chain(&wrapped), Some(Outcome::RateLimited));
    }

    #[test]
    fn an_ordinary_error_carries_no_code() {
        assert_eq!(from_chain(&anyhow::anyhow!("plain")), None);
    }

    #[test]
    fn a_failure_reads_its_code_reason_and_hint_from_the_chain() {
        let error: anyhow::Error = ExitError::new(Outcome::Error, "held\x1b[2K")
            .with_reason("busy")
            .with_hint("wait")
            .with_retry_at(EpochMs::new(1_500))
            .into();
        let failure = Failure::of(error.context("while opening"));
        assert_eq!(failure.kind(), Outcome::Error);
        assert_eq!(failure.reason(), Some(Reason::Busy));
        assert_eq!(failure.doc.message, "while opening");
        assert_eq!(failure.doc.causes, ["held[2K"]);
        assert_eq!(failure.doc.hint.as_deref(), Some("wait"));
        assert_eq!(failure.doc.retry_at, Some(snob_core::Epoch::new(2)));
        assert_eq!(failure.doc.cooldown_until, None);
    }

    #[test]
    fn reading_a_chain_by_reference_is_the_failures_document() {
        let error = || {
            anyhow::Error::new(IgError::WaitTooLong {
                wait: std::time::Duration::from_secs(9),
                limit: std::time::Duration::from_secs(1),
            })
            .context("could not read followers")
        };
        let read = Failure::read(&error());
        assert_eq!(read, *Failure::of(error()).doc);
        assert_eq!(read.causes.len(), 1);
        assert_eq!(read.reason, Some(Reason::BudgetWait));
    }

    #[test]
    fn a_failure_takes_the_reason_what_instagram_said_implies() {
        let waited = Failure::of(
            IgError::WaitTooLong {
                wait: std::time::Duration::from_secs(9),
                limit: std::time::Duration::from_secs(1),
            }
            .into(),
        );
        assert_eq!(waited.kind(), Outcome::Interrupted);
        assert_eq!(waited.reason(), Some(Reason::BudgetWait));

        let missing = Failure::of(
            IgError::NotFound {
                what: Some("someone".into()),
            }
            .into(),
        );
        assert_eq!(missing.reason(), Some(Reason::NoSuchAccount));

        let held = Failure::of(
            IgError::InCooldown {
                until_ms: EpochMs::new(4_000),
            }
            .into(),
        );
        assert_eq!(held.kind(), Outcome::RateLimited);
        assert_eq!(held.doc.cooldown_until, Some(snob_core::Epoch::new(4)));

        let plain = Failure::of(anyhow::anyhow!("plain"));
        assert_eq!((plain.kind(), plain.reason()), (Outcome::Error, None));
        assert_eq!(plain.into_error().to_string(), "plain");
    }
}
