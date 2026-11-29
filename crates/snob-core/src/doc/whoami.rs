//! `whoami`: whose session is stored here and whether Instagram still takes
//! it. The `--json` object of `snob whoami` and what an agent is handed for
//! `snob_whoami`, less where the session file is. **A session that does not
//! work is an answer, not a failure**: its `error` says why, and the
//! document is kept whatever its outcome.

use serde::Serialize;

use super::writes::ViewerRef;
use super::{Document, json};
use crate::session::SessionOrigin;
use crate::watch::RunOutcome;
use crate::{Epoch, Pk};

/// Whose session is stored here, and what Instagram said of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Whoami {
    /// The account the session is of; `null` with none stored.
    pub pk: Option<Pk>,
    pub username: Option<String>,
    /// Where the session came from.
    pub origin: Option<SessionOrigin>,
    /// Where it is kept: `keyring` or `file`.
    pub storage: String,
    /// The file it is kept in, when it is one. Never handed to an agent.
    pub storage_path: Option<String>,
    pub created_at: Option<Epoch>,
    /// When Instagram last took it.
    pub validated_at: Option<Epoch>,
    /// Whether Instagram took it now; `null` when it was not asked.
    pub alive: Option<bool>,
    /// Why it was not asked, when it was not.
    pub not_checked: Option<NotChecked>,
    /// When the cooldown that kept it from being asked ends.
    pub cooldown_until: Option<Epoch>,
    /// Why it does not work, when it does not.
    pub error: Option<SessionError>,
    /// The account this run acts as, whether or not it has a session.
    pub viewer: Option<ViewerRef>,
}

/// Why a session was not asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotChecked {
    /// None is stored.
    NoSession,
    /// The one stored was signed out on this computer, which sends nothing as it.
    SignedOut,
    /// Asked not to.
    Offline,
    /// The account is in a cooldown.
    Cooldown,
}

/// Why a session does not work: the outcome, the address Instagram asks
/// for the account to be verified at, and a sentence for a person, which
/// nothing may branch on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionError {
    #[serde(serialize_with = "super::outcome_token")]
    pub code: RunOutcome,
    pub url: Option<String>,
    pub message: String,
}

impl Document for Whoami {
    const NAME: &'static str = "whoami";
    const AGENT_DROPS: &'static [&'static str] = &["storage_path"];

    fn outcome(&self) -> RunOutcome {
        self.error
            .as_ref()
            .map_or(RunOutcome::Ok, |error| error.code)
    }

    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// A [`Whoami`], with what a person is told beside it and the contract does
/// not carry: the cooldown that kept the session from being asked about, and
/// what Instagram said when it refused it.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub doc: Whoami,
    /// The cooldown, as a sentence (`the account is in cooldown until ...`).
    pub held: Option<String>,
    /// What Instagram said of a session it refused.
    pub said: Option<String>,
}

impl Document for Checked {
    const NAME: &'static str = "whoami";
    const AGENT_DROPS: &'static [&'static str] = Whoami::AGENT_DROPS;

    fn outcome(&self) -> RunOutcome {
        self.doc.outcome()
    }

    fn to_json(&self) -> serde_json::Value {
        self.doc.to_json()
    }
}

#[cfg(any(test, feature = "samples"))]
fn viewer() -> ViewerRef {
    ViewerRef {
        pk: Pk::new(42),
        username: Some("me".into()),
    }
}

/// A session Instagram took when asked, kept in a file.
#[cfg(any(test, feature = "samples"))]
pub fn alive() -> Whoami {
    Whoami {
        pk: Some(Pk::new(42)),
        username: Some("me".into()),
        origin: Some(SessionOrigin::Browser),
        storage: "file".into(),
        storage_path: Some("/home/me/.local/share/snob-ig/accounts/42/session.json".into()),
        created_at: Some(Epoch::new(1_773_500_000)),
        validated_at: Some(Epoch::new(1_773_583_200)),
        alive: Some(true),
        not_checked: None,
        cooldown_until: None,
        error: None,
        viewer: Some(viewer()),
    }
}

/// No session stored for the account the run acts as.
#[cfg(any(test, feature = "samples"))]
pub fn no_session() -> Whoami {
    Whoami {
        pk: None,
        username: None,
        origin: None,
        storage: "keyring".into(),
        storage_path: None,
        created_at: None,
        validated_at: None,
        alive: Some(false),
        not_checked: Some(NotChecked::NoSession),
        cooldown_until: None,
        error: Some(SessionError {
            code: RunOutcome::NoSession,
            url: None,
            message: "no session is stored on this computer".into(),
        }),
        viewer: Some(viewer()),
    }
}

/// A session not asked about in a cooldown, with the sentence a person is
/// told of it.
#[cfg(any(test, feature = "samples"))]
pub fn in_a_cooldown() -> Checked {
    Checked {
        doc: Whoami {
            validated_at: Some(Epoch::new(1_773_500_000)),
            alive: None,
            not_checked: Some(NotChecked::Cooldown),
            cooldown_until: Some(Epoch::new(1_773_590_400)),
            ..alive()
        },
        held: Some("the account is in cooldown until 2026-03-15 16:00".into()),
        said: None,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Whoami::NAME, json(&alive())),
        ("whoami_no_session", json(&no_session())),
        ("whoami_cooldown", Checked::to_json(&in_a_cooldown())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_that_works_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Whoami::NAME,
            serde_json::to_string_pretty(&alive().to_json()).unwrap()
        );
    }

    /// **`error.url` is `null` with no session**, as it is for a session
    /// signed out here: one shape for every `error`.
    #[test]
    fn no_session_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            "whoami_no_session",
            serde_json::to_string_pretty(&no_session().to_json()).unwrap()
        );
    }

    #[test]
    fn a_session_that_does_not_work_is_kept_with_its_outcome() {
        assert_eq!(alive().outcome(), RunOutcome::Ok);
        assert_eq!(no_session().outcome(), RunOutcome::NoSession);
        let held = in_a_cooldown();
        assert_eq!(held.outcome(), RunOutcome::Ok);
        assert_eq!(held.to_json(), held.doc.to_json());
        assert_eq!(held.to_json()["not_checked"], "cooldown");
        assert_eq!(<Checked as Document>::AGENT_DROPS, ["storage_path"]);
    }
}
