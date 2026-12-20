use serde::Serialize;

use super::schema::{Described, array, boolean, integer, nullable, object, string, tokens, user};
use super::{Document, json};
use crate::Epoch;
use crate::model::User;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Scan {
    pub target: String,
    pub filtered: bool,
    pub counts: Counts,
    pub followed_by: Option<FollowedBy>,
    pub lists: Lists,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub followers: usize,
    pub following: usize,
    pub friends: usize,
    pub fans: usize,
    pub unfollowers: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FollowedBy {
    pub count: usize,
    pub accounts: Vec<User>,
    pub taken_at: Option<Epoch>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Lists {
    pub followers: ListSource,
    pub following: ListSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ListSource {
    pub source: Source,
    pub taken_at: Epoch,
    pub requests: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Cached,
    Fetched,
}

impl Document for Scan {
    const NAME: &'static str = "scan";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Scan {
    fn schema() -> serde_json::Value {
        let _: fn(&Scan) = |Scan {
                                target: _,
                                filtered: _,
                                counts: _,
                                followed_by: _,
                                lists: _,
                            }| {};
        let _: fn(&Counts) = |Counts {
                                  followers: _,
                                  following: _,
                                  friends: _,
                                  fans: _,
                                  unfollowers: _,
                              }| {};
        let _: fn(&FollowedBy) = |FollowedBy {
                                      count: _,
                                      accounts: _,
                                      taken_at: _,
                                  }| {};
        let _: fn(&Lists) = |Lists {
                                 followers: _,
                                 following: _,
                             }| {};
        let _: fn(&ListSource) = |ListSource {
                                      source: _,
                                      taken_at: _,
                                      requests: _,
                                  }| {};
        let list = || {
            object(&[
                ("source", tokens(&[Source::Cached, Source::Fetched])),
                ("taken_at", integer()),
                ("requests", integer()),
            ])
        };
        object(&[
            ("target", string()),
            ("filtered", boolean()),
            (
                "counts",
                object(&[
                    ("followers", integer()),
                    ("following", integer()),
                    ("friends", integer()),
                    ("fans", integer()),
                    ("unfollowers", integer()),
                ]),
            ),
            (
                "followed_by",
                nullable(object(&[
                    ("count", integer()),
                    ("accounts", array(user())),
                    ("taken_at", nullable(integer())),
                ])),
            ),
            (
                "lists",
                object(&[("followers", list()), ("following", list())]),
            ),
        ])
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Scan {
    use crate::Pk;
    Scan {
        target: "someone".into(),
        filtered: true,
        counts: Counts {
            followers: 120,
            following: 80,
            friends: 60,
            fans: 60,
            unfollowers: 20,
        },
        followed_by: Some(FollowedBy {
            count: 2,
            accounts: vec![
                User {
                    full_name: Some("Close Friend".into()),
                    is_private: Some(false),
                    is_verified: Some(true),
                    pfp_url: Some("https://scontent.cdninstagram.com/v/pfp.jpg".into()),
                    ..User::named(Pk::new(5001), "close")
                },
                User::named(Pk::new(5002), "other"),
            ],
            taken_at: Some(Epoch::new(1_773_576_000)),
        }),
        lists: Lists {
            followers: ListSource {
                source: Source::Cached,
                taken_at: Epoch::new(1_773_583_200),
                requests: 1,
            },
            following: ListSource {
                source: Source::Fetched,
                taken_at: Epoch::new(1_773_583_260),
                requests: 5,
            },
        },
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn own() -> Scan {
    Scan {
        target: "me".into(),
        filtered: false,
        followed_by: None,
        ..populated()
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![(Scan::NAME, json(&populated())), ("scan_own", json(&own()))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_populated_scan_is_pinned() {
        insta::assert_snapshot!(
            Scan::NAME,
            serde_json::to_string_pretty(&populated().to_json()).unwrap()
        );
    }

    #[test]
    fn its_schema_takes_every_sample() {
        for (_, sample) in samples() {
            assert_eq!(
                super::super::schema::accepts(&Scan::schema(), &sample),
                Ok(()),
                "{sample}"
            );
        }
    }
}
