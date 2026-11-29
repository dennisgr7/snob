//! An account as its page shows it: the `--format json` document of `snob
//! profile`, and what an agent is handed for `snob_profile`. **A part a
//! private account keeps from those who do not follow it is `null`**, which
//! is not an empty list or a zero.

use serde::Serialize;

use super::schema::{Described, array, boolean, integer, nullable, object, string, user};
use super::{Document, json};
use crate::Epoch;
use crate::model::User;

/// What the page shows. Every value is a stable token, never a sentence:
/// rewording a message cannot break this contract.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Profile {
    /// As Instagram spells it, not as it was typed.
    pub username: String,
    pub full_name: Option<String>,
    pub biography: Option<String>,
    pub external_url: Option<String>,
    pub private: bool,
    pub verified: bool,
    pub category: Option<String>,
    pub counts: Counts,
    /// How the viewer and this account stand; `null` for the viewer's own.
    pub relation: Option<Relation>,
    /// The accounts the viewer follows that follow this one; `null` for the
    /// viewer's own.
    pub followed_by: Option<FollowedBy>,
    /// `null` when the account keeps them back.
    pub highlights: Option<Vec<HighlightRow>>,
    /// How many stories are up; `null` when the account keeps them back.
    pub stories_up: Option<usize>,
    /// Whether the account keeps its highlights and stories back.
    pub hidden: bool,
    pub read_at: Epoch,
}

/// The counters the page shows, as Instagram counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub followers: Option<u64>,
    pub following: Option<u64>,
    pub posts: Option<u64>,
}

/// Which way the follows go between the viewer and the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Relation {
    pub you_follow: bool,
    pub follows_you: bool,
    /// The viewer asked and they have not answered.
    pub you_requested: bool,
    /// They asked and the viewer has not answered.
    pub they_requested: bool,
}

/// "Followed by a, b and 31 others", and as much of the list as was walked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FollowedBy {
    /// The count the page shows, which is Instagram's and not a length.
    pub count: u64,
    /// In the order the mutual tab lists them.
    pub accounts: Vec<User>,
    /// Whether `accounts` is the whole list.
    pub complete: bool,
}

/// One highlight of the tray, by its place in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HighlightRow {
    /// Counted from 1, as `snob highlights <name> <number>` takes it.
    pub number: usize,
    /// `highlight:<id>`, the tray's own spelling.
    pub id: String,
    pub title: String,
    /// The count the tray declares; the browser's tray declares none.
    pub items: Option<u64>,
    pub updated_at: Option<Epoch>,
}

impl Document for Profile {
    const NAME: &'static str = "profile";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Profile {
    fn schema() -> serde_json::Value {
        // Every field named: one added does not compile until it is
        // declared below.
        let _: fn(&Profile) = |Profile {
                                   username: _,
                                   full_name: _,
                                   biography: _,
                                   external_url: _,
                                   private: _,
                                   verified: _,
                                   category: _,
                                   counts:
                                       Counts {
                                           followers: _,
                                           following: _,
                                           posts: _,
                                       },
                                   relation: _,
                                   followed_by: _,
                                   highlights: _,
                                   stories_up: _,
                                   hidden: _,
                                   read_at: _,
                               }| {};
        let _: fn(&Relation) = |Relation {
                                    you_follow: _,
                                    follows_you: _,
                                    you_requested: _,
                                    they_requested: _,
                                }| {};
        let _: fn(&FollowedBy) = |FollowedBy {
                                      count: _,
                                      accounts: _,
                                      complete: _,
                                  }| {};
        let _: fn(&HighlightRow) = |HighlightRow {
                                        number: _,
                                        id: _,
                                        title: _,
                                        items: _,
                                        updated_at: _,
                                    }| {};
        let count = || nullable(integer());
        object(&[
            ("username", string()),
            ("full_name", nullable(string())),
            ("biography", nullable(string())),
            ("external_url", nullable(string())),
            ("private", boolean()),
            ("verified", boolean()),
            ("category", nullable(string())),
            (
                "counts",
                object(&[
                    ("followers", count()),
                    ("following", count()),
                    ("posts", count()),
                ]),
            ),
            (
                "relation",
                nullable(object(&[
                    ("you_follow", boolean()),
                    ("follows_you", boolean()),
                    ("you_requested", boolean()),
                    ("they_requested", boolean()),
                ])),
            ),
            (
                "followed_by",
                nullable(object(&[
                    ("count", integer()),
                    ("accounts", array(user())),
                    ("complete", boolean()),
                ])),
            ),
            (
                "highlights",
                nullable(array(object(&[
                    ("number", integer()),
                    ("id", string()),
                    ("title", string()),
                    ("items", count()),
                    ("updated_at", nullable(integer())),
                ]))),
            ),
            ("stories_up", count()),
            ("hidden", boolean()),
            ("read_at", integer()),
        ])
    }
}

/// Another account's profile with every part filled: a relation, a mutual
/// list walked in part, a highlight and a story up.
#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Profile {
    let friend = |pk: u64, name: &str| User {
        pk: crate::Pk::new(pk),
        username: name.into(),
        full_name: Some("Friend Name".into()),
        is_private: Some(false),
        is_verified: Some(true),
        pfp_url: Some("https://cdn.example/friend.jpg".into()),
        pfp_anonymous: None,
        you_follow: None,
        you_requested: None,
    };
    Profile {
        username: "someone".into(),
        full_name: Some("Some One".into()),
        biography: Some("first line\nsecond line".into()),
        external_url: Some("https://example.test/me".into()),
        private: true,
        verified: false,
        category: Some("Photographer".into()),
        counts: Counts {
            followers: Some(244),
            following: Some(319),
            posts: Some(0),
        },
        relation: Some(Relation {
            you_follow: true,
            follows_you: true,
            you_requested: false,
            they_requested: false,
        }),
        followed_by: Some(FollowedBy {
            count: 33,
            accounts: vec![
                friend(10, "pat"),
                friend(11, "ana"),
                friend(12, "luis"),
                friend(13, "eva"),
            ],
            complete: false,
        }),
        highlights: Some(vec![HighlightRow {
            number: 1,
            id: "highlight:1".into(),
            title: "trip".into(),
            items: Some(5),
            updated_at: Some(Epoch::new(1_773_489_600)),
        }]),
        stories_up: Some(1),
        hidden: false,
        read_at: Epoch::new(1_773_576_000),
    }
}

/// The same account, private and not followed: what it keeps back is null.
#[cfg(any(test, feature = "samples"))]
pub fn kept_back() -> Profile {
    Profile {
        highlights: None,
        stories_up: None,
        hidden: true,
        followed_by: None,
        ..populated()
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Profile::NAME, json(&populated())),
        ("profile_kept_back", json(&kept_back())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_populated_profile_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(serde_json::to_string_pretty(&populated().to_json()).unwrap());
    }

    #[test]
    fn its_schema_takes_every_sample() {
        for (_, sample) in samples() {
            assert_eq!(
                super::super::schema::accepts(&Profile::schema(), &sample),
                Ok(()),
                "{sample}"
            );
        }
    }

    /// What a private account keeps back is `null`, never an empty list or
    /// a zero, and the document says it keeps them back.
    #[test]
    fn a_part_kept_back_is_null() {
        let json = kept_back().to_json();
        assert!(json["highlights"].is_null(), "{json}");
        assert!(json["stories_up"].is_null(), "{json}");
        assert_eq!(json["hidden"], true, "{json}");
        assert_eq!(json["counts"]["followers"], 244, "{json}");
    }
}
