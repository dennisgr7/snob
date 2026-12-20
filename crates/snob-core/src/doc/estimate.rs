use serde::{Deserialize, Serialize};

use super::schema::{self, Described, array, boolean, integer, nullable, object, tokens};
use super::{Document, ViewerRef, json};
use crate::Epoch;
use crate::model::ListKind;
use crate::outcome::Outcome;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fate {
    ReusedUnlessMoved,
    Walked,
    Unknown,
    Refused,
    NotReached,
}

impl Fate {
    pub const fn token(self) -> &'static str {
        match self {
            Self::ReusedUnlessMoved => "reused_unless_moved",
            Self::Walked => "walked",
            Self::Unknown => "unknown",
            Self::Refused => "refused",
            Self::NotReached => "not_reached",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub least: u64,
    pub most: u64,
}

impl From<(u64, u64)> for Range {
    fn from((least, most): (u64, u64)) -> Self {
        Self { least, most }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limited {
    pub shown: u64,
    pub declared: Option<u64>,
    pub taken_at: Epoch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListCost {
    #[serde(with = "super::lists::list_kind")]
    pub list: ListKind,
    pub fate: Fate,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub taken_at: Option<Epoch>,
    #[serde(default)]
    pub to_read: u64,
    #[serde(default)]
    pub pages: Range,
    #[serde(default)]
    pub requests: Range,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub limited: Option<Limited>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cost {
    pub dry_run: bool,
    pub to_find: u64,
    pub lists: Vec<ListCost>,
    pub requests: Range,
    pub accounts: u64,
    pub seconds: Range,
    pub rest_owed_seconds: u64,
    pub unknown_pages: bool,
    pub requests_left: u64,
    pub accounts_left: u64,
    pub pauses: bool,
    pub day_waits: u64,
    pub sends_now: bool,
    pub cooldown_until: Option<Epoch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Estimate {
    #[serde(flatten)]
    pub cost: Cost,
    pub viewer: ViewerRef,
}

impl Document for Estimate {
    const NAME: &'static str = "estimate";
    fn outcome(&self) -> Outcome {
        match self.cost.cooldown_until {
            Some(_) => Outcome::RateLimited,
            None => Outcome::Ok,
        }
    }
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Estimate {
    fn schema() -> serde_json::Value {
        let _: fn(&Estimate) = |Estimate { cost: _, viewer: _ }| {};
        let _: fn(&Cost) = |Cost {
                                dry_run: _,
                                to_find: _,
                                lists: _,
                                requests: _,
                                accounts: _,
                                seconds: _,
                                rest_owed_seconds: _,
                                unknown_pages: _,
                                requests_left: _,
                                accounts_left: _,
                                pauses: _,
                                day_waits: _,
                                sends_now: _,
                                cooldown_until: _,
                            }| {};
        let _: fn(&ListCost) = |ListCost {
                                    list: _,
                                    fate: _,
                                    size: _,
                                    taken_at: _,
                                    to_read: _,
                                    pages: _,
                                    requests: _,
                                    truncated: _,
                                    limited: _,
                                }| {};
        let _: fn(&Range) = |Range { least: _, most: _ }| {};
        let _: fn(&Limited) = |Limited {
                                   shown: _,
                                   declared: _,
                                   taken_at: _,
                               }| {};
        let range = || object(&[("least", integer()), ("most", integer())]);
        let list = object(&[
            (
                "list",
                tokens(&[ListKind::Followers.as_str(), ListKind::Following.as_str()]),
            ),
            (
                "fate",
                tokens(&[
                    Fate::ReusedUnlessMoved,
                    Fate::Walked,
                    Fate::Unknown,
                    Fate::Refused,
                    Fate::NotReached,
                ]),
            ),
            ("size", nullable(integer())),
            ("taken_at", nullable(integer())),
            ("to_read", integer()),
            ("pages", range()),
            ("requests", range()),
            ("truncated", boolean()),
            (
                "limited",
                nullable(object(&[
                    ("shown", integer()),
                    ("declared", nullable(integer())),
                    ("taken_at", integer()),
                ])),
            ),
        ]);
        object(&[
            ("dry_run", boolean()),
            ("to_find", integer()),
            ("lists", array(list)),
            ("requests", range()),
            ("accounts", integer()),
            ("seconds", range()),
            ("rest_owed_seconds", integer()),
            ("unknown_pages", boolean()),
            ("requests_left", integer()),
            ("accounts_left", integer()),
            ("pauses", boolean()),
            ("day_waits", integer()),
            ("sends_now", boolean()),
            ("cooldown_until", nullable(integer())),
            ("viewer", schema::viewer()),
        ])
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Estimate {
    Estimate {
        cost: Cost {
            dry_run: true,
            to_find: 4,
            lists: vec![
                ListCost {
                    list: ListKind::Followers,
                    fate: Fate::ReusedUnlessMoved,
                    size: Some(600_000),
                    taken_at: Some(Epoch::new(1_773_583_200)),
                    to_read: 49,
                    pages: Range { least: 1, most: 1 },
                    requests: Range { least: 0, most: 3 },
                    truncated: false,
                    limited: Some(Limited {
                        shown: 49,
                        declared: Some(600_000),
                        taken_at: Epoch::new(1_773_583_200),
                    }),
                },
                ListCost {
                    list: ListKind::Following,
                    fate: Fate::Unknown,
                    size: None,
                    taken_at: None,
                    to_read: 0,
                    pages: Range { least: 1, most: 1 },
                    requests: Range { least: 3, most: 4 },
                    truncated: false,
                    limited: None,
                },
            ],
            requests: Range { least: 7, most: 11 },
            accounts: 49,
            seconds: Range {
                least: 602,
                most: 920,
            },
            rest_owed_seconds: 600,
            unknown_pages: true,
            requests_left: 180,
            accounts_left: 2_000,
            pauses: false,
            day_waits: 0,
            sends_now: false,
            cooldown_until: Some(Epoch::new(1_773_590_400)),
        },
        viewer: ViewerRef {
            pk: crate::Pk::new(7),
            username: Some("someone".into()),
        },
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![(Estimate::NAME, json(&populated()))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_estimate_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Estimate::NAME,
            serde_json::to_string_pretty(&populated().to_json()).unwrap()
        );
    }

    #[test]
    fn the_schema_takes_its_samples() {
        for (name, sample) in samples() {
            assert_eq!(
                schema::accepts(&Estimate::schema(), &sample),
                Ok(()),
                "{name}"
            );
        }
    }

    #[test]
    fn every_fate_is_written_as_its_token() {
        for fate in [
            Fate::ReusedUnlessMoved,
            Fate::Walked,
            Fate::Unknown,
            Fate::Refused,
            Fate::NotReached,
        ] {
            assert_eq!(json(&fate), serde_json::json!(fate.token()));
            let back: Fate = serde_json::from_value(json(&fate)).unwrap();
            assert_eq!(back, fate);
        }
    }

    #[test]
    fn a_jobs_cost_is_the_estimate_without_its_viewer_and_reads_back() {
        let estimate = populated();
        let mut whole = estimate.to_json();
        whole.as_object_mut().unwrap().remove("viewer");
        assert_eq!(json(&estimate.cost), whole);
        let back: Cost = serde_json::from_value(json(&estimate.cost)).unwrap();
        assert_eq!(back, estimate.cost);
    }

    #[test]
    fn a_cost_with_keys_missing_reads_back_with_their_defaults() {
        let old = serde_json::json!({
            "dry_run": true,
            "lists": [{
                "list": "following",
                "fate": "walked",
                "pages": { "least": 3, "most": 5 },
            }],
            "seconds": { "least": 10, "most": 40 },
        });
        let cost: Cost = serde_json::from_value(old).unwrap();
        assert_eq!(
            cost.seconds,
            Range {
                least: 10,
                most: 40
            }
        );
        assert_eq!(cost.rest_owed_seconds, 0);
        assert_eq!(cost.cooldown_until, None);
        assert_eq!(cost.lists[0].list, ListKind::Following);
        assert_eq!(cost.lists[0].pages, Range { least: 3, most: 5 });
        assert_eq!(cost.lists[0].limited, None);
    }

    #[test]
    fn a_cost_with_a_token_it_does_not_know_does_not_read() {
        let list = |fate: &str, pages: serde_json::Value| serde_json::json!({ "lists": [{ "list": "following", "fate": fate, "pages": pages }] });
        let whole = serde_json::json!({ "least": 1, "most": 2 });
        assert!(serde_json::from_value::<Cost>(list("walked", whole.clone())).is_ok());
        assert!(serde_json::from_value::<Cost>(list("guessed", whole)).is_err());
        let half = serde_json::json!({ "least": 1 });
        assert!(serde_json::from_value::<Cost>(list("walked", half)).is_err());
    }

    #[test]
    fn a_dry_run_in_a_cooldown_says_a_run_now_is_refused() {
        let held = populated();
        assert_eq!(held.outcome(), Outcome::RateLimited);
        let free = Estimate {
            cost: Cost {
                cooldown_until: None,
                sends_now: true,
                ..held.cost.clone()
            },
            ..held
        };
        assert_eq!(free.outcome(), Outcome::Ok);
    }
}
