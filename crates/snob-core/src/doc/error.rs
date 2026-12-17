//! A failure as every front reads it: the outcome it exits with, the finer
//! token a program tells it apart by ([`Reason`]), and what a person reads.

use serde::{Deserialize, Serialize};

use super::{Document, json};
use crate::Epoch;
use crate::outcome::Outcome;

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
    /// A target that cannot be an Instagram username.
    NotAUsername,
    /// A change of a development flag, in a build whose flags are fixed.
    FlagsFixed,
    /// An account shown to anybody signed out and to nobody signed in as
    /// the viewer: it blocks the viewer.
    BlocksViewer,
    /// A change of the desktop app's settings on a computer without the
    /// app.
    AppNotInstalled,
    /// A read only snob's browser makes, in a run without it
    /// (`SNOB_NO_BROWSER`): nothing was sent.
    BrowserOnly,
    /// An agent's call of an action the person blocked in what agents may
    /// do: nothing was sent.
    BlockedForAgents,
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
            Self::NotAUsername => "not_a_username",
            Self::FlagsFixed => "flags_fixed",
            Self::BlocksViewer => "blocks_viewer",
            Self::AppNotInstalled => "app_not_installed",
            Self::BrowserOnly => "browser_only",
            Self::BlockedForAgents => "blocked_for_agents",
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
    pub code: Outcome,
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

impl ErrorDoc {
    /// The number the process exits with.
    pub const fn exit(&self) -> u8 {
        exit_number(self.code)
    }

    /// The object a command prints as the last line of its standard error
    /// when its result would have been JSON: the failure with the number it
    /// exits with, beside the account it acted as (`viewer`, `null` when
    /// none is known).
    pub fn printed(&self, viewer: serde_json::Value) -> serde_json::Value {
        let mut error = json(self);
        if let Some(fields) = error.as_object_mut() {
            fields.insert("exit".into(), self.exit().into());
        }
        json(&serde_json::json!({ "viewer": viewer, "error": error }))
    }
}

/// An agent is told an `ErrorDoc` only through snob-mcp's
/// `answer::from_error_doc`, never as a document beside its outcome, which
/// the default `Carry::Beside` would make of it.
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

/// The number a process exits with for `outcome`, as the README's table
/// gives it.
pub const fn exit_number(outcome: Outcome) -> u8 {
    match outcome {
        Outcome::Ok => 0,
        Outcome::Error => 1,
        Outcome::NoSession => 3,
        Outcome::Challenge => 4,
        Outcome::RateLimited => 5,
        // 128 + SIGINT, the shell convention.
        Outcome::Interrupted => 130,
    }
}

/// A failure with every field but `url` filled: a walk refused in a
/// cooldown, met while reading followers.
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

    /// The object a command prints for a failure, pinned whole: its keys
    /// are the contract a script reads.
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
