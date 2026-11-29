//! `purge`: what of snob's files goes, or went, from this computer, and what
//! refused to. What `snob purge` prints and what an agent is handed for
//! `snob_purge`. **`removes` names paths on this computer**, so an agent is
//! never handed it, nor `watch_file`.

use serde::Serialize;

use super::schema::{self, Described, array, boolean, integer, nullable, object, string};
use super::{Carry, Document, ViewerRef, json};
use crate::watch::RunOutcome;

/// A purge: what it removes, and how it went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Purged {
    /// The one account purged; `null` is everything.
    pub account: Option<ViewerRef>,
    /// What goes, one line each, as the person reads it before the yes.
    pub removes: Vec<String>,
    /// Whether anything was removed: not in a dry run, nor with nothing
    /// stored.
    pub removed: bool,
    /// Whether a session was stored, among what goes.
    pub session: bool,
    /// The jobs stopped first.
    pub jobs_stopped: usize,
    /// Whether every one of those jobs stopped in time.
    pub jobs_settled: bool,
    /// How many things would not go; each is said as a warning.
    pub not_removed: usize,
    /// Whether the stored session is still on this computer: what a purge
    /// exists to remove.
    pub session_survived: bool,
    /// How many of the accounts `watch.toml` watches name the account
    /// purged as their viewer.
    pub watched_as_viewer: usize,
    /// Where that `watch.toml` is, when it names it.
    pub watch_file: Option<String>,
    /// The last line a person is told.
    pub text: String,
}

impl Purged {
    pub const NOTHING_STORED: &'static str = "There is nothing of snob's stored on this computer.";
    pub const DRY_RUN: &'static str = "Nothing was deleted (--dry-run).";
    pub const DONE: &'static str = "Done.";
    pub const NOT_ALL: &'static str = "Some of it could not be removed.";
}

impl Document for Purged {
    const NAME: &'static str = "purge";
    const AGENT_DROPS: &'static [&'static str] = &["removes", "watch_file"];
    /// One that did not remove it all is an error, the document its part.
    const CARRY: Carry = Carry::Partial;
    fn outcome(&self) -> RunOutcome {
        if self.not_removed > 0 || self.session_survived {
            RunOutcome::Error
        } else {
            RunOutcome::Ok
        }
    }
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Purged {
    fn schema() -> serde_json::Value {
        // Every field named: one added does not compile until it is
        // declared below.
        let _: fn(&Purged) = |Purged {
                                  account: _,
                                  removes: _,
                                  removed: _,
                                  session: _,
                                  jobs_stopped: _,
                                  jobs_settled: _,
                                  not_removed: _,
                                  session_survived: _,
                                  watched_as_viewer: _,
                                  watch_file: _,
                                  text: _,
                              }| {};
        object(&[
            ("account", nullable(schema::viewer())),
            ("removes", array(string())),
            ("removed", boolean()),
            ("session", boolean()),
            ("jobs_stopped", integer()),
            ("jobs_settled", boolean()),
            ("not_removed", integer()),
            ("session_survived", boolean()),
            ("watched_as_viewer", integer()),
            ("watch_file", nullable(string())),
            ("text", string()),
        ])
    }
}

/// Everything removed, a job stopped first.
#[cfg(any(test, feature = "samples"))]
pub fn everything() -> Purged {
    Purged {
        account: None,
        removes: vec![
            "the stored session, from the system keyring and from disk".into(),
            "/home/someone/.local/share/snob-ig".into(),
            "the job still running (j-1), stopped first".into(),
        ],
        removed: true,
        session: true,
        jobs_stopped: 1,
        jobs_settled: true,
        not_removed: 0,
        session_survived: false,
        watched_as_viewer: 0,
        watch_file: None,
        text: Purged::DONE.into(),
    }
}

/// One account's purge, which left its directory and its session behind.
#[cfg(any(test, feature = "samples"))]
pub fn one_not_all() -> Purged {
    Purged {
        account: Some(ViewerRef {
            pk: crate::Pk::new(43),
            username: Some("other".into()),
        }),
        removes: vec![
            "the stored session, from the system keyring and from disk".into(),
            "/home/someone/.local/share/snob-ig/accounts/43".into(),
            "@other from the accounts signed in here".into(),
        ],
        removed: true,
        session: true,
        jobs_stopped: 0,
        jobs_settled: true,
        not_removed: 2,
        session_survived: true,
        watched_as_viewer: 1,
        watch_file: Some("/home/someone/.config/snob-ig/watch.toml".into()),
        text: Purged::NOT_ALL.into(),
    }
}

/// With nothing stored, nothing to remove.
#[cfg(any(test, feature = "samples"))]
pub fn nothing() -> Purged {
    Purged {
        account: None,
        removes: Vec::new(),
        removed: false,
        session: false,
        jobs_stopped: 0,
        jobs_settled: true,
        not_removed: 0,
        session_survived: false,
        watched_as_viewer: 0,
        watch_file: None,
        text: Purged::NOTHING_STORED.into(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Purged::NAME, json(&everything())),
        ("purge_one_not_all", json(&one_not_all())),
        ("purge_nothing", json(&nothing())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_purge_serializes_to_the_contract_shape() {
        for (name, purged) in [
            ("purge", everything()),
            ("purge_one_not_all", one_not_all()),
            ("purge_nothing", nothing()),
        ] {
            insta::assert_snapshot!(
                name,
                serde_json::to_string_pretty(&purged.to_json()).unwrap()
            );
        }
    }

    #[test]
    fn its_schema_takes_every_sample() {
        for (name, sample) in samples() {
            assert_eq!(
                schema::accepts(&Purged::schema(), &sample),
                Ok(()),
                "{name}: {sample}"
            );
        }
    }

    /// What did not go makes it an error; so does a session left, which is
    /// what the command exists to remove.
    #[test]
    fn a_purge_that_left_something_is_an_error() {
        assert_eq!(everything().outcome(), RunOutcome::Ok);
        assert_eq!(nothing().outcome(), RunOutcome::Ok);
        assert_eq!(one_not_all().outcome(), RunOutcome::Error);
        let session_only = Purged {
            not_removed: 0,
            ..one_not_all()
        };
        assert_eq!(session_only.outcome(), RunOutcome::Error);
    }
}
