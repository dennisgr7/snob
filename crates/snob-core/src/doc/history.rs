use serde::Serialize;

use super::schema::{Described, array, boolean, integer, nullable, object, string, tokens, user};
use super::{Document, json};
use crate::model::scans::{
    ListRead, Moved, ScanChanges, ScanCounts, ScannedAccount, StoredScan, UnfinishedRead,
};
use crate::model::{ListKind, User};
use crate::{Epoch, Pk};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Capture {
    pub id: u64,
    #[serde(with = "super::lists::list_kind")]
    pub list: ListKind,
    pub taken_at: Option<Epoch>,
    pub started_at: Epoch,
    pub source: String,
    pub accounts: u64,
    pub declared: Option<u64>,
    pub complete: bool,
    pub stopped: Option<String>,
    pub limited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Captures(pub Vec<Capture>);

impl Document for Captures {
    const NAME: &'static str = "captures";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Captures {
    fn schema() -> serde_json::Value {
        let _: fn(&Capture) = |Capture {
                                   id: _,
                                   list: _,
                                   taken_at: _,
                                   started_at: _,
                                   source: _,
                                   accounts: _,
                                   declared: _,
                                   complete: _,
                                   stopped: _,
                                   limited: _,
                               }| {};
        array(object(&[
            ("id", integer()),
            ("list", list()),
            ("taken_at", nullable(integer())),
            ("started_at", integer()),
            ("source", string()),
            ("accounts", integer()),
            ("declared", nullable(integer())),
            ("complete", boolean()),
            ("stopped", nullable(string())),
            ("limited", boolean()),
        ]))
    }
}

fn list() -> serde_json::Value {
    tokens(&["followers", "following"])
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Changes {
    pub account: String,
    pub lists: Vec<ListChanges>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListChanges {
    #[serde(with = "super::lists::list_kind")]
    pub list: ListKind,
    pub from: Option<CaptureRef>,
    pub to: Option<CaptureRef>,
    pub gained: Vec<User>,
    pub lost: Vec<User>,
    pub renamed: Vec<Renamed>,
    pub oldest_instead: Option<CaptureRef>,
    pub alone: Option<Alone>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CaptureRef {
    pub id: i64,
    pub taken_at: Option<Epoch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Renamed {
    pub pk: Pk,
    pub from: String,
    pub to: String,
    pub at: Epoch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Alone {
    pub id: i64,
    pub taken_at: Option<Epoch>,
    pub missing: Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    Later,
    Earlier,
}

impl Document for Changes {
    const NAME: &'static str = "changes";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Changes {
    fn schema() -> serde_json::Value {
        let _: fn(&Changes) = |Changes {
                                   account: _,
                                   lists: _,
                               }| {};
        let _: fn(&ListChanges) = |ListChanges {
                                       list: _,
                                       from: _,
                                       to: _,
                                       gained: _,
                                       lost: _,
                                       renamed: _,
                                       oldest_instead: _,
                                       alone: _,
                                   }| {};
        let _: fn(&CaptureRef) = |CaptureRef { id: _, taken_at: _ }| {};
        let _: fn(&Renamed) = |Renamed {
                                   pk: _,
                                   from: _,
                                   to: _,
                                   at: _,
                               }| {};
        let _: fn(&Alone) = |Alone {
                                 id: _,
                                 taken_at: _,
                                 missing: _,
                             }| {};
        let capture = || object(&[("id", integer()), ("taken_at", nullable(integer()))]);
        object(&[
            ("account", string()),
            (
                "lists",
                array(object(&[
                    ("list", list()),
                    ("from", nullable(capture())),
                    ("to", nullable(capture())),
                    ("gained", array(user())),
                    ("lost", array(user())),
                    (
                        "renamed",
                        array(object(&[
                            ("pk", integer()),
                            ("from", string()),
                            ("to", string()),
                            ("at", integer()),
                        ])),
                    ),
                    ("oldest_instead", nullable(capture())),
                    (
                        "alone",
                        nullable(object(&[
                            ("id", integer()),
                            ("taken_at", nullable(integer())),
                            ("missing", tokens(&[Missing::Later, Missing::Earlier])),
                        ])),
                    ),
                ])),
            ),
        ])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Scans(pub Vec<StoredScan>);

impl Document for Scans {
    const NAME: &'static str = "scans";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Scans {
    fn schema() -> serde_json::Value {
        let _: fn(&StoredScan) = |StoredScan {
                                      account: _,
                                      own: _,
                                      followers: _,
                                      following: _,
                                      one_moment: _,
                                      crossed_at: _,
                                      counts: _,
                                      changes: _,
                                      unfinished: _,
                                  }| {};
        let _: fn(&ScannedAccount) = |ScannedAccount { pk: _, username: _ }| {};
        let _: fn(&ListRead) = |ListRead {
                                    taken_at: _,
                                    count: _,
                                }| {};
        let _: fn(&ScanCounts) = |ScanCounts {
                                      followers: _,
                                      following: _,
                                      friends: _,
                                      fans: _,
                                      unfollowers: _,
                                  }| {};
        let _: fn(&ScanChanges) = |ScanChanges {
                                       followers: _,
                                       following: _,
                                   }| {};
        let _: fn(&Moved) = |Moved { gained: _, lost: _ }| {};
        let _: fn(&UnfinishedRead) = |UnfinishedRead {
                                          list: _,
                                          taken_at: _,
                                          stopped_by: _,
                                          limited: _,
                                      }| {};
        let read = || nullable(object(&[("taken_at", integer()), ("count", integer())]));
        let moved = || object(&[("gained", integer()), ("lost", integer())]);
        array(object(&[
            (
                "account",
                object(&[("pk", integer()), ("username", nullable(string()))]),
            ),
            ("own", boolean()),
            ("followers", read()),
            ("following", read()),
            ("one_moment", boolean()),
            ("crossed_at", nullable(integer())),
            (
                "counts",
                nullable(object(&[
                    ("followers", integer()),
                    ("following", integer()),
                    ("friends", integer()),
                    ("fans", integer()),
                    ("unfollowers", integer()),
                ])),
            ),
            (
                "changes",
                nullable(object(&[("followers", moved()), ("following", moved())])),
            ),
            (
                "unfinished",
                array(object(&[
                    ("list", string()),
                    ("taken_at", integer()),
                    ("stopped_by", nullable(string())),
                    ("limited", boolean()),
                ])),
            ),
        ]))
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn captures() -> Captures {
    Captures(vec![
        Capture {
            id: 41,
            list: ListKind::Followers,
            taken_at: Some(Epoch::new(1_773_660_600)),
            started_at: Epoch::new(1_773_660_000),
            source: "live".into(),
            accounts: 49,
            declared: Some(600_000),
            complete: false,
            stopped: Some("truncated".into()),
            limited: true,
        },
        Capture {
            id: 40,
            list: ListKind::Followers,
            taken_at: Some(Epoch::new(1_773_576_400)),
            started_at: Epoch::new(1_773_576_000),
            source: "live".into(),
            accounts: 120,
            declared: Some(120),
            complete: true,
            stopped: Some("completed".into()),
            limited: false,
        },
        Capture {
            id: 39,
            list: ListKind::Following,
            taken_at: None,
            started_at: Epoch::new(1_773_500_000),
            source: "live".into(),
            accounts: 0,
            declared: None,
            complete: false,
            stopped: None,
            limited: false,
        },
    ])
}

#[cfg(any(test, feature = "samples"))]
pub fn changes() -> Changes {
    let oldest = CaptureRef {
        id: 12,
        taken_at: Some(Epoch::new(1_773_400_000)),
    };
    Changes {
        account: "@someone".into(),
        lists: vec![
            ListChanges {
                list: ListKind::Followers,
                from: Some(oldest),
                to: Some(CaptureRef {
                    id: 40,
                    taken_at: Some(Epoch::new(1_773_576_400)),
                }),
                gained: vec![User {
                    full_name: Some("New One".into()),
                    is_private: Some(true),
                    ..User::named(Pk::new(5003), "newcomer")
                }],
                lost: vec![User::named(Pk::new(5002), "other")],
                renamed: vec![Renamed {
                    pk: Pk::new(5001),
                    from: "close".into(),
                    to: "closer".into(),
                    at: Epoch::new(1_773_500_000),
                }],
                oldest_instead: Some(oldest),
                alone: None,
            },
            ListChanges {
                list: ListKind::Following,
                from: None,
                to: None,
                gained: Vec::new(),
                lost: Vec::new(),
                renamed: Vec::new(),
                oldest_instead: None,
                alone: Some(Alone {
                    id: 39,
                    taken_at: Some(Epoch::new(1_773_576_500)),
                    missing: Missing::Later,
                }),
            },
        ],
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn scans() -> Scans {
    Scans(vec![
        StoredScan {
            account: ScannedAccount {
                pk: Pk::new(42),
                username: Some("me".into()),
            },
            own: true,
            followers: Some(ListRead {
                taken_at: 1_773_576_000,
                count: 1_204,
            }),
            following: Some(ListRead {
                taken_at: 1_773_576_300,
                count: 380,
            }),
            one_moment: true,
            crossed_at: Some(1_773_576_400),
            counts: Some(ScanCounts {
                followers: 1_204,
                following: 380,
                friends: 120,
                fans: 1_084,
                unfollowers: 260,
            }),
            changes: Some(ScanChanges {
                followers: Moved { gained: 2, lost: 1 },
                following: Moved { gained: 1, lost: 0 },
            }),
            unfinished: vec![UnfinishedRead {
                list: "following".into(),
                taken_at: 1_773_660_600,
                stopped_by: Some("truncated".into()),
                limited: true,
            }],
        },
        StoredScan {
            account: ScannedAccount {
                pk: Pk::new(9001),
                username: None,
            },
            own: false,
            followers: Some(ListRead {
                taken_at: 1_773_400_000,
                count: 9_870,
            }),
            following: None,
            one_moment: false,
            crossed_at: None,
            counts: None,
            changes: None,
            unfinished: Vec::new(),
        },
    ])
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Captures::NAME, json(&captures())),
        (Changes::NAME, json(&changes())),
        (Scans::NAME, json(&scans())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_captures_are_pinned() {
        insta::assert_snapshot!(
            Captures::NAME,
            serde_json::to_string_pretty(&captures().to_json()).unwrap()
        );
    }

    #[test]
    fn the_changes_are_pinned() {
        insta::assert_snapshot!(
            Changes::NAME,
            serde_json::to_string_pretty(&changes().to_json()).unwrap()
        );
    }

    #[test]
    fn the_scans_are_pinned() {
        insta::assert_snapshot!(
            Scans::NAME,
            serde_json::to_string_pretty(&scans().to_json()).unwrap()
        );
    }

    #[test]
    fn each_schema_takes_its_samples() {
        use super::super::schema::accepts;
        assert_eq!(accepts(&Captures::schema(), &captures().to_json()), Ok(()));
        assert_eq!(accepts(&Changes::schema(), &changes().to_json()), Ok(()));
        assert_eq!(accepts(&Scans::schema(), &scans().to_json()), Ok(()));
    }
}
