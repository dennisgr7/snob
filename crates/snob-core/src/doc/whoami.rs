use serde::Serialize;

use super::schema::{self, Described, boolean, integer, nullable, object, string, tokens};
use super::{Document, ViewerRef, json};
use crate::outcome::Outcome;
use crate::session::SessionOrigin;
use crate::{Epoch, Pk};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Whoami {
    pub pk: Option<Pk>,
    pub username: Option<String>,
    pub origin: Option<SessionOrigin>,
    pub storage: String,
    pub storage_path: Option<String>,
    pub created_at: Option<Epoch>,
    pub validated_at: Option<Epoch>,
    pub alive: Option<bool>,
    pub not_checked: Option<NotChecked>,
    pub cooldown_until: Option<Epoch>,
    pub error: Option<SessionError>,
    pub viewer: Option<ViewerRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotChecked {
    NoSession,
    SignedOut,
    Offline,
    Cooldown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionError {
    #[serde(serialize_with = "super::outcome_token")]
    pub code: Outcome,
    pub url: Option<String>,
    pub message: String,
}

impl Document for Whoami {
    const NAME: &'static str = "whoami";
    const AGENT_DROPS: &'static [&'static str] = &["storage_path"];

    fn outcome(&self) -> Outcome {
        self.error.as_ref().map_or(Outcome::Ok, |error| error.code)
    }

    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Whoami {
    fn schema() -> serde_json::Value {
        let _: fn(&Whoami) = |Whoami {
                                  pk: _,
                                  username: _,
                                  origin: _,
                                  storage: _,
                                  storage_path: _,
                                  created_at: _,
                                  validated_at: _,
                                  alive: _,
                                  not_checked: _,
                                  cooldown_until: _,
                                  error: _,
                                  viewer: _,
                              }| {};
        let _: fn(SessionOrigin) = |origin| match origin {
            SessionOrigin::Browser | SessionOrigin::Paste => {}
        };
        let _: fn(NotChecked) = |why| match why {
            NotChecked::NoSession
            | NotChecked::SignedOut
            | NotChecked::Offline
            | NotChecked::Cooldown => {}
        };
        let moment = || nullable(integer());
        object(&[
            ("pk", nullable(integer())),
            ("username", nullable(string())),
            (
                "origin",
                nullable(tokens(&[SessionOrigin::Browser, SessionOrigin::Paste])),
            ),
            ("storage", string()),
            ("storage_path", nullable(string())),
            ("created_at", moment()),
            ("validated_at", moment()),
            ("alive", nullable(boolean())),
            (
                "not_checked",
                nullable(tokens(&[
                    NotChecked::NoSession,
                    NotChecked::SignedOut,
                    NotChecked::Offline,
                    NotChecked::Cooldown,
                ])),
            ),
            ("cooldown_until", moment()),
            (
                "error",
                nullable(object(&[
                    ("code", tokens(&Outcome::ALL.map(Outcome::as_str))),
                    ("url", nullable(string())),
                    ("message", string()),
                ])),
            ),
            ("viewer", nullable(schema::viewer())),
        ])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub doc: Whoami,
    pub held: Option<String>,
    pub said: Option<String>,
}

impl Document for Checked {
    const NAME: &'static str = "whoami";
    const AGENT_DROPS: &'static [&'static str] = Whoami::AGENT_DROPS;

    fn outcome(&self) -> Outcome {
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
            code: Outcome::NoSession,
            url: None,
            message: "no session is stored on this computer".into(),
        }),
        viewer: Some(viewer()),
    }
}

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

    #[test]
    fn no_session_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            "whoami_no_session",
            serde_json::to_string_pretty(&no_session().to_json()).unwrap()
        );
    }

    #[test]
    fn its_schema_takes_every_sample() {
        for (_, sample) in samples() {
            assert_eq!(
                schema::accepts(&Whoami::schema(), &sample),
                Ok(()),
                "{sample}"
            );
        }
    }

    #[test]
    fn a_session_that_does_not_work_is_kept_with_its_outcome() {
        assert_eq!(alive().outcome(), Outcome::Ok);
        assert_eq!(no_session().outcome(), Outcome::NoSession);
        let held = in_a_cooldown();
        assert_eq!(held.outcome(), Outcome::Ok);
        assert_eq!(held.to_json(), held.doc.to_json());
        assert_eq!(held.to_json()["not_checked"], "cooldown");
        assert_eq!(<Checked as Document>::AGENT_DROPS, ["storage_path"]);
    }
}
