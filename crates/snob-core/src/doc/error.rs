//! A failure as every front reads it: the outcome it exits with, the finer
//! token a program tells it apart by ([`Reason`]), and what a person reads.

use serde::{Deserialize, Serialize};

use super::Sample;
use crate::Epoch;
use crate::watch::RunOutcome;

/// The finer token beside an outcome: a script or an agent tells one refusal
/// from another with the same exit status by it. **A token, once written, is
/// never renamed**; a new one is added at the end.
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
    /// A yes given for another account, or another call.
    NotForThisCall,
    /// The engine was opened with no binary to start, and this needs one.
    NoHelper,
    /// The engine of this process was already opened another way.
    EngineOpen,
    /// The account changed between the question and the read.
    AccountMoved,
    /// A download that kept some of its files and not all.
    NotAllSaved,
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
    ];

    /// The token, as the JSON failure's `reason` writes it.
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
        }
    }

    /// The reason `token` names; `None` for one this build does not write.
    pub fn parse(token: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|reason| reason.as_str() == token)
    }
}

/// A failure, as the JSON failure object carries it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ErrorDoc {
    /// The outcome, by its token.
    #[serde(serialize_with = "super::outcome_token")]
    pub code: RunOutcome,
    /// What went wrong, the outermost sentence of the chain.
    pub message: String,
    /// What it came of, outermost first.
    pub causes: Vec<String>,
    pub hint: Option<String>,
    /// Where Instagram asks for the account to be verified.
    pub url: Option<String>,
    pub cooldown_until: Option<Epoch>,
    /// When the refusal stops applying, for one that is no cooldown.
    pub retry_at: Option<Epoch>,
    pub reason: Option<Reason>,
}

pub fn samples() -> Vec<Sample> {
    Vec::new()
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

    /// The tokens written before this list existed, in the order the
    /// contract lists them.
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
    fn an_error_prints_its_outcome_and_reason_as_tokens() {
        let doc = ErrorDoc {
            code: RunOutcome::Interrupted,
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
