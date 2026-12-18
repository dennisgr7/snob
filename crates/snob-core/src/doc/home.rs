//! The home page: the stories tray of the accounts the viewer follows
//! (`snob tray`) and the home feed's pages (`snob feed`), and what an agent
//! is handed for the same calls.
//!
//! **A `picture` and a post's item `url` are signed addresses on the CDN**,
//! which MCP's exit removes for an agent, as every document's; a ring's
//! `picture` is not handed to an agent at all, as no `pfp_url` is.

use serde::Serialize;

use super::posts::post_schema;
use super::schema::{Described, array, boolean, integer, nullable, object, string, tokens};
use super::{Document, json};
use crate::Epoch;
use crate::model::post::Post;

/// The accounts the viewer follows that have stories up, in the tray's
/// order: those with a story not seen first, as Instagram lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoriesTray {
    /// Empty when nobody the viewer follows has anything up, or none is
    /// in what was asked for (`snob tray --state`, `--name`, `--limit`).
    pub reels: Vec<TrayReel>,
    /// How many rings the tray holds, whatever was asked for.
    pub total: usize,
}

/// One account's ring in the tray.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrayReel {
    /// Counted from 1, in the tray's order.
    pub number: usize,
    /// The account's pk, as text.
    pub pk: String,
    /// `null` when the tray did not name it.
    pub username: Option<String>,
    /// Every story up is one the viewer has seen: the ring without its
    /// color.
    pub all_seen: bool,
    /// The same, as a word: `unseen` or `seen`.
    pub state: SeenState,
    /// When the newest story of the account the viewer saw was posted;
    /// `null` when they saw none. Before `latest_at` while `unseen`, and it
    /// may be before every story up now.
    pub seen_at: Option<Epoch>,
    /// When its newest story was posted.
    pub latest_at: Option<Epoch>,
    pub expiring_at: Option<Epoch>,
    /// The account's small profile picture: what the ring shows.
    pub picture: Option<String>,
    /// It holds a story for close friends.
    pub close_friends: Option<bool>,
    /// The viewer muted its stories.
    pub muted: Option<bool>,
}

/// Whether the viewer has seen what an account has up, as the tray says.
/// There is no "partly seen": the tray tells only the newest story seen
/// (`seen_at`), which was older than every story up for 23 of the 67
/// recorded rings that had a newer one (docs/instagram.md, "The home page").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SeenState {
    /// Its newest story is one the viewer has not seen: the ring with its
    /// color.
    Unseen,
    /// Every story up is one the viewer has seen.
    Seen,
}

impl SeenState {
    pub const ALL: [Self; 2] = [Self::Unseen, Self::Seen];

    /// The word, as the document writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unseen => "unseen",
            Self::Seen => "seen",
        }
    }

    /// The state `word` names, as the document writes it.
    pub fn named(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == word)
    }

    pub fn of(all_seen: bool) -> Self {
        if all_seen { Self::Seen } else { Self::Unseen }
    }
}

/// The home feed's pages read, as the home page shows them scrolled: the
/// posts of the accounts the viewer follows, newest first, and the
/// suggestions Instagram puts among them. **Ads are left out** (`ads`
/// counts them).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HomeFeed {
    /// In the feed's order, each numbered from 1.
    pub posts: Vec<FeedPost>,
    /// How many ads the pages held, left out.
    pub ads: usize,
    /// How many entries of no kind snob reads, left out.
    pub unread: usize,
    /// How many of Instagram's suggestions were left out, when asked to
    /// be (`snob feed --no-suggested`); 0 otherwise.
    pub suggested_left_out: usize,
    /// Instagram says there is more after the last page read.
    pub more: bool,
    /// How many pages were read: the first, or the one after the cursor
    /// asked, and those after it.
    pub pages: usize,
    /// The cursor to read on from (`snob feed --after`), `null` when
    /// nothing follows.
    pub next: Option<String>,
}

/// A post of the home feed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FeedPost {
    /// As every post is written (`snob posts`, `snob post`).
    pub post: Post,
    /// Instagram's suggestion, from an account the viewer does not follow:
    /// a front showing only the accounts followed leaves it out.
    pub suggested: bool,
    /// Whether the viewer follows its author, as the answer says; `null`
    /// when it does not say.
    pub following: Option<bool>,
    /// Whether the viewer has liked it, as the answer says; `null` when it
    /// does not say.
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
        // Every field named: one added does not compile until it is
        // declared below.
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
        // As in `StoriesTray`.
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

/// A tray of two: an account with a story not seen, for close friends,
/// and one whose stories are all seen, its name and picture unknown.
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

/// The populated grid's first post from an account followed, and a
/// suggestion, on one page; an ad left out, and more to come.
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
