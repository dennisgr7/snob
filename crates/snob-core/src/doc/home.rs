use serde::Serialize;

use super::posts::post_schema;
use super::schema::{Described, array, boolean, integer, nullable, object, string, tokens};
use super::{Document, json};
use crate::Epoch;
use crate::model::post::Post;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoriesTray {
    pub reels: Vec<TrayReel>,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrayReel {
    pub number: usize,
    pub pk: String,
    pub username: Option<String>,
    pub all_seen: bool,
    pub state: SeenState,
    pub seen_at: Option<Epoch>,
    pub latest_at: Option<Epoch>,
    pub expiring_at: Option<Epoch>,
    pub picture: Option<String>,
    pub close_friends: Option<bool>,
    pub muted: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SeenState {
    Unseen,
    Seen,
}

impl SeenState {
    pub const ALL: [Self; 2] = [Self::Unseen, Self::Seen];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unseen => "unseen",
            Self::Seen => "seen",
        }
    }

    pub fn named(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == word)
    }

    pub fn of(all_seen: bool) -> Self {
        if all_seen { Self::Seen } else { Self::Unseen }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HomeFeed {
    pub posts: Vec<FeedPost>,
    pub ads: usize,
    pub unread: usize,
    pub suggested_left_out: usize,
    pub more: bool,
    pub pages: usize,
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedPost {
    pub post: Post,
    pub suggested: bool,
    pub following: Option<bool>,
    pub liked: Option<bool>,
}

impl Document for StoriesTray {
    const NAME: &'static str = "stories_tray";
    const AGENT_DROPS: &'static [&'static str] = &["reels.picture"];
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Document for HomeFeed {
    const NAME: &'static str = "home_feed";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for StoriesTray {
    fn schema() -> serde_json::Value {
        let _: fn(&StoriesTray) = |StoriesTray { reels: _, total: _ }| {};
        let _: fn(&TrayReel) = |TrayReel {
                                    number: _,
                                    pk: _,
                                    username: _,
                                    all_seen: _,
                                    state: _,
                                    seen_at: _,
                                    latest_at: _,
                                    expiring_at: _,
                                    picture: _,
                                    close_friends: _,
                                    muted: _,
                                }| {};
        object(&[
            (
                "reels",
                array(object(&[
                    ("number", integer()),
                    ("pk", string()),
                    ("username", nullable(string())),
                    ("all_seen", boolean()),
                    ("state", tokens(&SeenState::ALL)),
                    ("seen_at", nullable(integer())),
                    ("latest_at", nullable(integer())),
                    ("expiring_at", nullable(integer())),
                    ("picture", nullable(string())),
                    ("close_friends", nullable(boolean())),
                    ("muted", nullable(boolean())),
                ])),
            ),
            ("total", integer()),
        ])
    }
}

impl Described for HomeFeed {
    fn schema() -> serde_json::Value {
        let _: fn(&HomeFeed) = |HomeFeed {
                                    posts: _,
                                    ads: _,
                                    unread: _,
                                    suggested_left_out: _,
                                    more: _,
                                    pages: _,
                                    next: _,
                                }| {};
        let _: fn(&FeedPost) = |FeedPost {
                                    post: _,
                                    suggested: _,
                                    following: _,
                                    liked: _,
                                }| {};
        object(&[
            (
                "posts",
                array(object(&[
                    ("post", post_schema()),
                    ("suggested", boolean()),
                    ("following", nullable(boolean())),
                    ("liked", nullable(boolean())),
                ])),
            ),
            ("ads", integer()),
            ("unread", integer()),
            ("suggested_left_out", integer()),
            ("more", boolean()),
            ("pages", integer()),
            ("next", nullable(string())),
        ])
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn stories_tray() -> StoriesTray {
    StoriesTray {
        reels: vec![
            TrayReel {
                number: 1,
                pk: "1000000001".into(),
                username: Some("someone".into()),
                all_seen: false,
                state: SeenState::Unseen,
                seen_at: Some(Epoch::new(1_795_200_000)),
                latest_at: Some(Epoch::new(1_795_290_000)),
                expiring_at: Some(Epoch::new(1_795_376_400)),
                picture: Some("https://cdn.example/someone.jpg".into()),
                close_friends: Some(true),
                muted: Some(false),
            },
            TrayReel {
                number: 2,
                pk: "1000000002".into(),
                username: None,
                all_seen: true,
                state: SeenState::Seen,
                seen_at: Some(Epoch::new(1_795_280_000)),
                latest_at: Some(Epoch::new(1_795_280_000)),
                expiring_at: None,
                picture: None,
                close_friends: None,
                muted: None,
            },
        ],
        total: 2,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn home_feed() -> HomeFeed {
    let super::posts::Grid::Shown(grid) = super::posts::populated_grid() else {
        unreachable!("the populated grid is shown");
    };
    let mut suggested = grid.posts[0].clone();
    suggested.number = Some(2);
    suggested.owner = "stranger".into();
    suggested.owner_pk = Some("1000000009".into());
    HomeFeed {
        posts: vec![
            FeedPost {
                post: grid.posts[0].clone(),
                suggested: false,
                following: Some(true),
                liked: Some(false),
            },
            FeedPost {
                post: suggested,
                suggested: true,
                following: None,
                liked: None,
            },
        ],
        ads: 1,
        unread: 0,
        suggested_left_out: 0,
        more: true,
        pages: 1,
        next: Some("KCEAexamplecursor".into()),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (StoriesTray::NAME, json(&stories_tray())),
        (
            "stories_tray_empty",
            json(&StoriesTray {
                reels: Vec::new(),
                total: 0,
            }),
        ),
        (HomeFeed::NAME, json(&home_feed())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stories_tray_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            StoriesTray::NAME,
            serde_json::to_string_pretty(&stories_tray().to_json()).unwrap()
        );
    }

    #[test]
    fn a_home_feed_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            HomeFeed::NAME,
            serde_json::to_string_pretty(&home_feed().to_json()).unwrap()
        );
    }

    #[test]
    fn each_schema_takes_its_samples() {
        use super::super::schema::accepts;
        for (name, sample) in samples() {
            let schema = match name {
                "stories_tray" | "stories_tray_empty" => StoriesTray::schema(),
                "home_feed" => HomeFeed::schema(),
                other => panic!("{other} has no schema"),
            };
            assert_eq!(accepts(&schema, &sample), Ok(()), "{name}");
        }
    }
}
