//! Signing an account out of this computer, and what was left behind: what
//! `snob logout` says and what an agent is handed for `snob_logout` and
//! `snob_logout_all`. **`text` is what the tool always answered**, kept
//! beside the facts it says.

use serde::Serialize;

use super::schema::{Described, array, boolean, integer, object, string};
use super::{Document, json};
use crate::Pk;

/// The accounts signed out, and what of them went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignedOut {
    /// The accounts signed out, by pk.
    pub accounts: Vec<Pk>,
    /// Whether every browser profile here went, not only those of the
    /// accounts signed out.
    pub every_profile: bool,
    /// Whether any of them had a session stored, which went.
    pub had_session: bool,
    /// Whether a browser profile was removed.
    pub profiles_deleted: bool,
    /// Their jobs, stopped first.
    pub jobs_stopped: usize,
    /// Whether every one of those jobs stopped in time.
    pub jobs_settled: bool,
    /// The lines a person is told, one a line.
    pub text: String,
    /// The accounts an agent's sign-out of every account left alone, since
    /// the person has not allowed agents to use them; empty otherwise.
    pub left_alone: Vec<Pk>,
}

impl SignedOut {
    pub const NOTHING_ALLOWED: &'static str = "Nothing was signed out: the person has not allowed agents to use any account signed in here.";

    /// What a person is told of a sign-out: the session, then the profiles.
    pub fn said(had_session: bool, profiles_deleted: bool, every_profile: bool) -> String {
        let mut lines = vec![if had_session {
            "Session deleted."
        } else {
            "There was no session stored."
        }];
        if profiles_deleted {
            lines.push(if every_profile {
                "Browser profiles deleted."
            } else {
                "Browser profile deleted."
            });
        }
        lines.join("\n")
    }

    /// This sign-out of the accounts agents may use, with `left_alone` (the
    /// ones the person has not allowed) said and kept apart.
    #[must_use]
    pub fn leaving_alone(mut self, left_alone: Vec<Pk>) -> Self {
        if !left_alone.is_empty() {
            self.text = format!(
                "{}\n{}",
                self.text,
                super::accounts::left_alone_line(&left_alone)
            );
        }
        self.left_alone = left_alone;
        self
    }
}

impl Document for SignedOut {
    const NAME: &'static str = "sign_out";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for SignedOut {
    fn schema() -> serde_json::Value {
        // Every field named: one added does not compile until it is
        // declared below.
        let _: fn(&SignedOut) = |SignedOut {
                                     accounts: _,
                                     every_profile: _,
                                     had_session: _,
                                     profiles_deleted: _,
                                     jobs_stopped: _,
                                     jobs_settled: _,
                                     text: _,
                                     left_alone: _,
                                 }| {};
        object(&[
            ("accounts", array(integer())),
            ("every_profile", boolean()),
            ("had_session", boolean()),
            ("profiles_deleted", boolean()),
            ("jobs_stopped", integer()),
            ("jobs_settled", boolean()),
            ("text", string()),
            ("left_alone", array(integer())),
        ])
    }
}

/// One account signed out, its session and its profile gone, after a job
/// of its was stopped.
#[cfg(any(test, feature = "samples"))]
pub fn one() -> SignedOut {
    SignedOut {
        accounts: vec![Pk::new(42)],
        every_profile: false,
        had_session: true,
        profiles_deleted: true,
        jobs_stopped: 1,
        jobs_settled: true,
        text: SignedOut::said(true, true, false),
        left_alone: Vec::new(),
    }
}

/// Every account signed out where none had a session left, a job late.
#[cfg(any(test, feature = "samples"))]
pub fn every() -> SignedOut {
    SignedOut {
        accounts: vec![Pk::new(42), Pk::new(43)],
        every_profile: true,
        had_session: false,
        profiles_deleted: false,
        jobs_stopped: 0,
        jobs_settled: false,
        text: SignedOut::said(false, false, true),
        left_alone: Vec::new(),
    }
    .leaving_alone(vec![Pk::new(44)])
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (SignedOut::NAME, json(&one())),
        ("sign_out_every", json(&every())),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::schema;
    use super::*;

    #[test]
    fn a_sign_out_serializes_to_the_contract_shape() {
        for (name, signed_out) in [("sign_out", one()), ("sign_out_every", every())] {
            insta::assert_snapshot!(
                name,
                serde_json::to_string_pretty(&signed_out.to_json()).unwrap()
            );
        }
    }

    #[test]
    fn its_schema_takes_every_sample() {
        for (name, sample) in samples() {
            assert_eq!(
                schema::accepts(&SignedOut::schema(), &sample),
                Ok(()),
                "{name}: {sample}"
            );
        }
    }

    /// The words the command line printed and the tool answered, line for
    /// line.
    #[test]
    fn a_sign_out_is_said_in_its_lines() {
        assert_eq!(
            SignedOut::said(true, true, false),
            "Session deleted.\nBrowser profile deleted."
        );
        assert_eq!(
            SignedOut::said(true, true, true),
            "Session deleted.\nBrowser profiles deleted."
        );
        assert_eq!(
            SignedOut::said(false, false, true),
            "There was no session stored."
        );
    }
}
