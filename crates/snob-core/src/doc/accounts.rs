use serde::Serialize;

use super::schema::{self, Described, array, boolean, integer, nullable, object, string, tokens};
use super::{Document, ViewerRef, json};
use crate::{Epoch, Pk};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Accounts {
    pub active: Option<Pk>,
    pub accounts: Vec<AccountRow>,
    pub viewer: Option<ViewerRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountRow {
    pub pk: Pk,
    pub username: String,
    pub active: bool,
    pub session: Option<Kept>,
    pub last_used: Option<Epoch>,
    pub access: Access,
    pub note: Option<String>,
}

pub const NOT_ALLOWED: &str = "The person has not allowed agents to use this account: they allow it \
     in snob, under Settings, Agents (MCP), Permissions, Accounts to expose, or by running \
     \"snob mcp settings --expose-account <username or pk>\" in a terminal.";

pub fn left_alone_line(left_alone: &[Pk]) -> String {
    let named: Vec<String> = left_alone.iter().map(Pk::to_string).collect();
    format!("Left alone ({}): {NOT_ALLOWED}", named.join(", "))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Allowed,
    NotAllowed,
}

impl Access {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::NotAllowed => "not_allowed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    Keyring,
    File,
    Unreadable,
}

impl Kept {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Keyring => "keyring",
            Self::File => "file",
            Self::Unreadable => "unreadable",
        }
    }

    pub fn parse(token: &str) -> Option<Self> {
        [Self::Keyring, Self::File, Self::Unreadable]
            .into_iter()
            .find(|kept| kept.as_str() == token)
    }
}

impl Document for Accounts {
    const NAME: &'static str = "accounts";

    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Accounts {
    fn schema() -> serde_json::Value {
        let _: fn(&Accounts) = |Accounts {
                                    active: _,
                                    accounts: _,
                                    viewer: _,
                                }| {};
        let _: fn(&AccountRow) = |AccountRow {
                                      pk: _,
                                      username: _,
                                      active: _,
                                      session: _,
                                      last_used: _,
                                      access: _,
                                      note: _,
                                  }| {};
        let _: fn(Access) = |access| match access {
            Access::Allowed | Access::NotAllowed => {}
        };
        let _: fn(Kept) = |kept| match kept {
            Kept::Keyring | Kept::File | Kept::Unreadable => {}
        };
        object(&[
            ("active", nullable(integer())),
            (
                "accounts",
                array(object(&[
                    ("pk", integer()),
                    ("username", string()),
                    ("active", boolean()),
                    (
                        "session",
                        nullable(tokens(&[Kept::Keyring, Kept::File, Kept::Unreadable])),
                    ),
                    ("last_used", nullable(integer())),
                    ("access", tokens(&[Access::Allowed, Access::NotAllowed])),
                    ("note", nullable(string())),
                ])),
            ),
            ("viewer", nullable(schema::viewer())),
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Used {
    pub active: ViewerRef,
    pub previous: Option<ViewerRef>,
    pub has_session: bool,
    pub text: String,
}

impl Document for Used {
    const NAME: &'static str = "account_use";

    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Used {
    fn schema() -> serde_json::Value {
        let _: fn(&Used) = |Used {
                                active: _,
                                previous: _,
                                has_session: _,
                                text: _,
                            }| {};
        object(&[
            ("active", schema::viewer()),
            ("previous", nullable(schema::viewer())),
            ("has_session", boolean()),
            ("text", string()),
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignedIn {
    pub account: ViewerRef,
    pub check: Checked,
    pub held_until: Option<Epoch>,
    pub kept: Kept,
    pub accounts: usize,
    pub previous: Option<ViewerRef>,
    pub stays_signed_in: Option<ViewerRef>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Checked {
    Confirmed,
    Unconfirmed,
    Skipped,
}

impl Document for SignedIn {
    const NAME: &'static str = "login";

    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for SignedIn {
    fn schema() -> serde_json::Value {
        let _: fn(&SignedIn) = |SignedIn {
                                    account: _,
                                    check: _,
                                    held_until: _,
                                    kept: _,
                                    accounts: _,
                                    previous: _,
                                    stays_signed_in: _,
                                    text: _,
                                }| {};
        let _: fn(Checked) = |checked| match checked {
            Checked::Confirmed | Checked::Unconfirmed | Checked::Skipped => {}
        };
        object(&[
            ("account", schema::viewer()),
            (
                "check",
                tokens(&[Checked::Confirmed, Checked::Unconfirmed, Checked::Skipped]),
            ),
            ("held_until", nullable(integer())),
            (
                "kept",
                tokens(&[Kept::Keyring, Kept::File, Kept::Unreadable]),
            ),
            ("accounts", integer()),
            ("previous", nullable(schema::viewer())),
            ("stays_signed_in", nullable(schema::viewer())),
            ("text", string()),
        ])
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn listed() -> Accounts {
    Accounts {
        active: Some(Pk::new(42)),
        accounts: vec![
            AccountRow {
                pk: Pk::new(42),
                username: "me".into(),
                active: true,
                session: Some(Kept::File),
                last_used: Some(Epoch::new(1_790_000_000)),
                access: Access::Allowed,
                note: None,
            },
            AccountRow {
                pk: Pk::new(7),
                username: String::new(),
                active: false,
                session: None,
                last_used: None,
                access: Access::NotAllowed,
                note: Some(NOT_ALLOWED.into()),
            },
        ],
        viewer: Some(ViewerRef {
            pk: Pk::new(42),
            username: Some("me".into()),
        }),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn used() -> Used {
    Used {
        active: ViewerRef {
            pk: Pk::new(7),
            username: Some("other".into()),
        },
        previous: Some(ViewerRef {
            pk: Pk::new(42),
            username: Some("me".into()),
        }),
        has_session: false,
        text: "Active account: @other (was @me)\n@other has no session stored here; sign in as \
               it with \"snob login --account 7\""
            .into(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn signed_in() -> SignedIn {
    SignedIn {
        account: ViewerRef {
            pk: Pk::new(7),
            username: Some("other".into()),
        },
        check: Checked::Confirmed,
        held_until: None,
        kept: Kept::Keyring,
        accounts: 2,
        previous: Some(ViewerRef {
            pk: Pk::new(42),
            username: Some("me".into()),
        }),
        stays_signed_in: None,
        text: "Session stored for @other in the system keyring.\nActive account: @other (was @me)"
            .into(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Accounts::NAME, json(&listed())),
        (Used::NAME, json(&used())),
        (SignedIn::NAME, json(&signed_in())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accounts_serialize_to_the_contract_shape() {
        insta::assert_snapshot!(
            Accounts::NAME,
            serde_json::to_string_pretty(&listed().to_json()).unwrap()
        );
    }

    #[test]
    fn a_use_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Used::NAME,
            serde_json::to_string_pretty(&used().to_json()).unwrap()
        );
    }

    #[test]
    fn a_sign_in_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            SignedIn::NAME,
            serde_json::to_string_pretty(&signed_in().to_json()).unwrap()
        );
    }

    #[test]
    fn its_schema_takes_every_sample() {
        assert_eq!(
            schema::accepts(&Accounts::schema(), &json(&listed())),
            Ok(())
        );
        assert_eq!(schema::accepts(&Used::schema(), &json(&used())), Ok(()));
        assert_eq!(
            schema::accepts(&SignedIn::schema(), &json(&signed_in())),
            Ok(())
        );
    }

    #[test]
    fn where_a_session_is_kept_reads_back_from_its_token() {
        for kept in [Kept::Keyring, Kept::File, Kept::Unreadable] {
            assert_eq!(Kept::parse(kept.as_str()), Some(kept));
            assert_eq!(json(&kept), serde_json::json!(kept.as_str()));
        }
        assert_eq!(Kept::parse("elsewhere"), None);
    }
}
