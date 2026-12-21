use serde::{Deserialize, Serialize};

use super::{Document, json};
use crate::Epoch;
use crate::outcome::Outcome;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Busy,
    McpWriteCap,
    WalkedElsewhere,
    NothingStored,
    StoredMoments,
    DifferentMoments,
    BudgetWait,
    ConsentRequired,
    Declined,
    NoSuchAccount,
    NoSuchSnapshot,
    NotDelivered,
    NotThisAccount,
    TooManyJobs,
    JobStopping,
    NoSuchJob,
    RefusedArgv,
    ListLimited,
    NotAReel,
    NotForThisCall,
    NoHelper,
    EngineOpen,
    AccountMoved,
    NotAllSaved,
    NotAUsername,
    FlagsFixed,
    BlocksViewer,
    AppNotInstalled,
    BrowserOnly,
    BlockedForAgents,
    Usage,
}

impl Reason {
    pub const ALL: &[Reason] = &[
        Self::Busy,
        Self::McpWriteCap,
        Self::WalkedElsewhere,
        Self::NothingStored,
        Self::StoredMoments,
        Self::DifferentMoments,
        Self::BudgetWait,
        Self::ConsentRequired,
        Self::Declined,
        Self::NoSuchAccount,
        Self::NoSuchSnapshot,
        Self::NotDelivered,
        Self::NotThisAccount,
        Self::TooManyJobs,
        Self::JobStopping,
        Self::NoSuchJob,
        Self::RefusedArgv,
        Self::ListLimited,
        Self::NotAReel,
        Self::NotForThisCall,
        Self::NoHelper,
        Self::EngineOpen,
        Self::AccountMoved,
        Self::NotAllSaved,
        Self::NotAUsername,
        Self::FlagsFixed,
        Self::BlocksViewer,
        Self::AppNotInstalled,
        Self::BrowserOnly,
        Self::BlockedForAgents,
        Self::Usage,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::McpWriteCap => "mcp_write_cap",
            Self::WalkedElsewhere => "walked_elsewhere",
            Self::NothingStored => "nothing_stored",
            Self::StoredMoments => "stored_moments",
            Self::DifferentMoments => "different_moments",
            Self::BudgetWait => "budget_wait",
            Self::ConsentRequired => "consent_required",
            Self::Declined => "declined",
            Self::NoSuchAccount => "no_such_account",
            Self::NoSuchSnapshot => "no_such_snapshot",
            Self::NotDelivered => "not_delivered",
            Self::NotThisAccount => "not_this_account",
            Self::TooManyJobs => "too_many_jobs",
            Self::JobStopping => "job_stopping",
            Self::NoSuchJob => "no_such_job",
            Self::RefusedArgv => "refused_argv",
            Self::ListLimited => "list_limited",
            Self::NotAReel => "not_a_reel",
            Self::NotForThisCall => "not_for_this_call",
            Self::NoHelper => "no_helper",
            Self::EngineOpen => "engine_open",
            Self::AccountMoved => "account_moved",
            Self::NotAllSaved => "not_all_saved",
            Self::NotAUsername => "not_a_username",
            Self::FlagsFixed => "flags_fixed",
            Self::BlocksViewer => "blocks_viewer",
            Self::AppNotInstalled => "app_not_installed",
            Self::BrowserOnly => "browser_only",
            Self::BlockedForAgents => "blocked_for_agents",
            Self::Usage => "usage",
        }
    }

    pub fn parse(token: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|reason| reason.as_str() == token)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ErrorDoc {
    #[serde(serialize_with = "super::outcome_token")]
    pub code: Outcome,
    pub message: String,
    pub causes: Vec<String>,
    pub hint: Option<String>,
    pub url: Option<String>,
    pub cooldown_until: Option<Epoch>,
    pub retry_at: Option<Epoch>,
    pub reason: Option<Reason>,
}

impl ErrorDoc {
    pub const fn exit(&self) -> u8 {
        exit_number_of(self.code, self.reason)
    }

    pub fn printed(&self, viewer: serde_json::Value) -> serde_json::Value {
        let mut error = json(self);
        if let Some(fields) = error.as_object_mut() {
            fields.insert("exit".into(), self.exit().into());
        }
        json(&serde_json::json!({ "viewer": viewer, "error": error }))
    }
}

impl Document for ErrorDoc {
    const NAME: &'static str = "error";

    fn outcome(&self) -> Outcome {
        self.code
    }

    fn reason(&self) -> Option<Reason> {
        self.reason
    }

    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

pub const fn exit_number(outcome: Outcome) -> u8 {
    match outcome {
        Outcome::Ok => 0,
        Outcome::Error => 1,
        Outcome::NoSession => 3,
        Outcome::Challenge => 4,
        Outcome::RateLimited => 5,
        Outcome::Interrupted => 130,
    }
}

pub const NEEDS_YES: u8 = 6;

pub const USAGE: u8 = 2;

pub const fn exit_number_of(outcome: Outcome, reason: Option<Reason>) -> u8 {
    match reason {
        Some(Reason::Usage) => USAGE,
        Some(Reason::ConsentRequired) => NEEDS_YES,
        Some(Reason::BudgetWait) => exit_number(Outcome::RateLimited),
        _ => exit_number(outcome),
    }
}

pub fn outcome_told(number: i32, reason: Option<Reason>) -> Option<Outcome> {
    match reason {
        Some(Reason::ConsentRequired | Reason::BudgetWait) => Some(Outcome::Interrupted),
        _ if number == i32::from(NEEDS_YES) => Some(Outcome::Interrupted),
        _ => Outcome::ALL
            .into_iter()
            .find(|outcome| i32::from(exit_number(*outcome)) == number),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn sample() -> ErrorDoc {
    ErrorDoc {
        code: Outcome::RateLimited,
        message: "could not read followers".into(),
        causes: vec!["the walk stopped because the account is in cooldown".into()],
        hint: Some("try again after the cooldown lifts".into()),
        url: None,
        cooldown_until: Some(Epoch::new(1_773_583_200)),
        retry_at: Some(Epoch::new(1_773_583_200)),
        reason: Some(Reason::WalkedElsewhere),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![(ErrorDoc::NAME, json(&sample()))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_reads_back_from_its_token_and_through_serde() {
        let mut tokens: Vec<&str> = Reason::ALL.iter().map(|r| r.as_str()).collect();
        for reason in Reason::ALL {
            assert_eq!(Reason::parse(reason.as_str()), Some(*reason));
            let written = serde_json::to_value(reason).unwrap();
            assert_eq!(written, serde_json::Value::from(reason.as_str()));
            assert_eq!(serde_json::from_value::<Reason>(written).unwrap(), *reason);
        }
        tokens.sort_unstable();
        tokens.dedup();
        assert_eq!(tokens.len(), Reason::ALL.len(), "two reasons share a token");
        assert_eq!(Reason::parse("rate_limited"), None);
    }

    #[test]
    fn the_tokens_already_written_are_kept() {
        let before: Vec<&str> = Reason::ALL[..19].iter().map(|r| r.as_str()).collect();
        assert_eq!(
            before,
            [
                "busy",
                "mcp_write_cap",
                "walked_elsewhere",
                "nothing_stored",
                "stored_moments",
                "different_moments",
                "budget_wait",
                "consent_required",
                "declined",
                "no_such_account",
                "no_such_snapshot",
                "not_delivered",
                "not_this_account",
                "too_many_jobs",
                "job_stopping",
                "no_such_job",
                "refused_argv",
                "list_limited",
                "not_a_reel",
            ]
        );
    }

    #[test]
    fn a_populated_error_object_serializes_to_the_contract_shape() {
        let viewer = serde_json::json!({ "pk": 42, "username": "me" });
        insta::assert_snapshot!(
            ErrorDoc::NAME,
            serde_json::to_string_pretty(&sample().printed(viewer)).unwrap()
        );
    }

    #[test]
    fn every_outcome_exits_with_its_documented_number() {
        let numbers: Vec<u8> = Outcome::ALL.into_iter().map(exit_number).collect();
        assert_eq!(numbers, [0, 1, 3, 4, 5, 130]);
    }

    #[test]
    fn a_refusal_for_want_of_a_yes_or_of_patience_has_a_number_of_its_own() {
        let stopped = |reason| exit_number_of(Outcome::Interrupted, reason);
        assert_eq!(stopped(None), 130, "stopped by the person");
        assert_eq!(stopped(Some(Reason::Declined)), 130, "the person said no");
        assert_eq!(
            stopped(Some(Reason::ConsentRequired)),
            6,
            "-y would have done it"
        );
        assert_eq!(
            stopped(Some(Reason::BudgetWait)),
            5,
            "--max-wait ran out: wait"
        );
        assert_eq!(exit_number_of(Outcome::Error, Some(Reason::Busy)), 1);
        assert_eq!(exit_number_of(Outcome::Error, Some(Reason::Usage)), 2);
    }

    #[test]
    fn a_number_read_back_with_its_reason_is_the_outcome_it_was_told_as() {
        for reason in [Reason::ConsentRequired, Reason::BudgetWait] {
            let number = i32::from(exit_number_of(Outcome::Interrupted, Some(reason)));
            assert_eq!(
                outcome_told(number, Some(reason)),
                Some(Outcome::Interrupted)
            );
        }
        assert_eq!(outcome_told(6, None), Some(Outcome::Interrupted));
        assert_eq!(outcome_told(5, None), Some(Outcome::RateLimited));
        for outcome in Outcome::ALL {
            let number = i32::from(exit_number(outcome));
            assert_eq!(outcome_told(number, None), Some(outcome));
        }
        assert_eq!(outcome_told(42, None), None);
    }

    #[test]
    fn an_error_prints_its_outcome_and_reason_as_tokens() {
        let doc = ErrorDoc {
            code: Outcome::Interrupted,
            message: "nothing was done".into(),
            causes: vec![],
            hint: None,
            url: None,
            cooldown_until: None,
            retry_at: Some(Epoch::new(1_700_000_000)),
            reason: Some(Reason::ConsentRequired),
        };
        assert_eq!(
            super::super::json(&doc),
            serde_json::json!({
                "code": "interrupted",
                "message": "nothing was done",
                "causes": [],
                "hint": null,
                "url": null,
                "cooldown_until": null,
                "retry_at": 1_700_000_000,
                "reason": "consent_required",
            })
        );
    }
}
