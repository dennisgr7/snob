use serde::Serialize;

use super::schema::{
    Described, array, boolean, integer, nullable, number, object, object_with, string, tokens,
};
use super::{Document, json};
use crate::model::post::{
    AccountRef, BestTracks, LikedBy, Music, Place, Post, PostComment, PostItem, RepliesOf,
};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Grid {
    Shown(Shown),
    Hidden(Hidden),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    pub username: String,
    pub tab: &'static str,
    pub declared_posts: Option<u64>,
    pub more: bool,
    pub pages_read: u32,
    pub until: Option<Until>,
    pub posts: Vec<Post>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Until {
    pub reached: bool,
    pub code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hidden {
    pub username: String,
    pub posts: NotShown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct NotShown;

impl Grid {
    pub fn hidden(username: impl Into<String>) -> Self {
        Self::Hidden(Hidden {
            username: username.into(),
            posts: NotShown,
        })
    }
}

impl Document for Grid {
    const NAME: &'static str = "grid";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GridPost {
    pub username: String,
    pub post: Post,
}

impl Document for GridPost {
    const NAME: &'static str = "grid_post";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostPage {
    pub post: Post,
    pub comments: Vec<PostComment>,
    pub more_comments: bool,
    // contract: absent unless the read named comments to read the replies
    // of; then one entry per comment named, `found: false` for a comment
    // Instagram answered nothing of this post's for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replies_of: Option<Vec<RepliesOf>>,
}

impl Document for PostPage {
    const NAME: &'static str = "post";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Grid {
    fn schema() -> serde_json::Value {
        let _: fn(&Shown) = |Shown {
                                 username: _,
                                 tab: _,
                                 declared_posts: _,
                                 more: _,
                                 pages_read: _,
                                 until: _,
                                 posts: _,
                             }| {};
        let _: fn(&Until) = |Until {
                                 reached: _,
                                 code: _,
                             }| {};
        let _: fn(&Hidden) = |Hidden {
                                  username: _,
                                  posts: _,
                              }| {};
        object_with(
            &[
                ("username", string()),
                ("posts", nullable(array(post_schema()))),
            ],
            &[
                ("tab", tokens(&["posts", "reels", "tagged", "reposts"])),
                ("declared_posts", nullable(integer())),
                ("more", boolean()),
                ("pages_read", integer()),
                (
                    "until",
                    nullable(object(&[
                        ("reached", boolean()),
                        ("code", nullable(string())),
                    ])),
                ),
            ],
        )
    }
}

impl Described for GridPost {
    fn schema() -> serde_json::Value {
        let _: fn(&GridPost) = |GridPost {
                                    username: _,
                                    post: _,
                                }| {};
        object(&[("username", string()), ("post", post_schema())])
    }
}

impl Described for PostPage {
    fn schema() -> serde_json::Value {
        let _: fn(&PostPage) = |PostPage {
                                    post: _,
                                    comments: _,
                                    more_comments: _,
                                    replies_of: _,
                                }| {};
        let _: fn(&RepliesOf) = |RepliesOf {
                                     comment_pk: _,
                                     found: _,
                                     count: _,
                                     more: _,
                                     replies: _,
                                 }| {};
        object_with(
            &[
                ("post", post_schema()),
                (
                    "comments",
                    array(comment(array(comment(replies_of_a_reply())))),
                ),
                ("more_comments", boolean()),
            ],
            &[(
                "replies_of",
                array(object(&[
                    ("comment_pk", string()),
                    ("found", boolean()),
                    ("count", nullable(integer())),
                    ("more", boolean()),
                    ("replies", array(comment(replies_of_a_reply()))),
                ])),
            )],
        )
    }
}

fn replies_of_a_reply() -> serde_json::Value {
    serde_json::json!({ "type": "array" })
}

fn comment(shown_replies: serde_json::Value) -> serde_json::Value {
    let _: fn(&PostComment) = |PostComment {
                                   author: _,
                                   text: _,
                                   created_at: _,
                                   likes: _,
                                   replies: _,
                                   shown_replies: _,
                                   pk: _,
                                   author_pk: _,
                                   more_replies: _,
                                   edited: _,
                               }| {};
    object(&[
        ("author", string()),
        ("text", string()),
        ("created_at", integer()),
        ("likes", integer()),
        ("replies", integer()),
        ("shown_replies", shown_replies),
        ("pk", nullable(string())),
        ("author_pk", nullable(string())),
        ("more_replies", nullable(boolean())),
        ("edited", nullable(boolean())),
    ])
}

pub(super) fn post_schema() -> serde_json::Value {
    let _: fn(&Post) = |Post {
                            pk: _,
                            code: _,
                            url: _,
                            owner: _,
                            kind: _,
                            taken_at: _,
                            caption: _,
                            location: _,
                            likes: _,
                            liked_by: _,
                            comments: _,
                            plays: _,
                            views: _,
                            tagged: _,
                            mentions: _,
                            with: _,
                            items: _,
                            number: _,
                            owner_pk: _,
                            tagged_accounts: _,
                            with_accounts: _,
                            likers_known: _,
                            likes_hidden: _,
                            reposts: _,
                            shares: _,
                            plays_instagram: _,
                            plays_facebook: _,
                            duration: _,
                            music: _,
                            place: _,
                            pinned: _,
                            paid_partnership: _,
                            caption_edited: _,
                            notes: _,
                            ai_label: _,
                        }| {};
    let _: fn(&AccountRef) = |AccountRef { pk: _, username: _ }| {};
    let _: fn(&LikedBy) = |LikedBy { name: _, others: _ }| {};
    let _: fn(&Music) = |Music {
                             kind: _,
                             title: _,
                             artist: _,
                             artist_username: _,
                         }| {};
    let _: fn(&Place) = |Place {
                             pk: _,
                             name: _,
                             lat: _,
                             lng: _,
                         }| {};
    let _: fn(&PostItem) = |PostItem {
                                number: _,
                                kind: _,
                                width: _,
                                height: _,
                                url: _,
                                pk: _,
                                alt: _,
                                duration: _,
                                best: _,
                            }| {};
    let _: fn(&BestTracks) = |BestTracks {
                                  width: _,
                                  height: _,
                                  codec: _,
                                  bytes: _,
                                  video_url: _,
                                  audio_url: _,
                              }| {};
    let account = || object(&[("pk", nullable(string())), ("username", string())]);
    let item = object(&[
        ("number", integer()),
        ("kind", string()),
        ("width", nullable(integer())),
        ("height", nullable(integer())),
        ("url", nullable(string())),
        ("pk", nullable(string())),
        ("alt", nullable(string())),
        ("duration", nullable(number())),
        (
            "best",
            nullable(object(&[
                ("width", nullable(integer())),
                ("height", nullable(integer())),
                ("codec", nullable(string())),
                ("bytes", nullable(integer())),
                ("video_url", string()),
                ("audio_url", nullable(string())),
            ])),
        ),
    ]);
    object_with(
        &[
            ("pk", string()),
            ("code", string()),
            ("url", string()),
            ("owner", string()),
            ("kind", string()),
            ("taken_at", integer()),
            ("caption", string()),
            ("location", nullable(string())),
            ("likes", nullable(integer())),
            (
                "liked_by",
                nullable(object(&[
                    ("name", string()),
                    ("others", nullable(integer())),
                ])),
            ),
            ("comments", nullable(integer())),
            ("plays", nullable(integer())),
            ("views", nullable(integer())),
            ("tagged", array(string())),
            ("mentions", array(string())),
            ("with", array(string())),
            ("items", array(item)),
            ("owner_pk", nullable(string())),
            ("tagged_accounts", array(account())),
            ("with_accounts", array(account())),
            ("likers_known", array(account())),
            ("likes_hidden", boolean()),
            ("reposts", nullable(integer())),
            ("shares", nullable(integer())),
            ("plays_instagram", nullable(integer())),
            ("plays_facebook", nullable(integer())),
            ("duration", nullable(number())),
            (
                "music",
                nullable(object(&[
                    ("kind", string()),
                    ("title", nullable(string())),
                    ("artist", nullable(string())),
                    ("artist_username", nullable(string())),
                ])),
            ),
            (
                "place",
                nullable(object(&[
                    ("pk", nullable(string())),
                    ("name", nullable(string())),
                    ("lat", nullable(number())),
                    ("lng", nullable(number())),
                ])),
            ),
            ("pinned", boolean()),
            ("paid_partnership", boolean()),
            ("caption_edited", boolean()),
            ("ai_label", nullable(string())),
        ],
        &[("number", integer()), ("notes", array(string()))],
    )
}

#[cfg(any(test, feature = "samples"))]
pub fn populated_grid() -> Grid {
    use crate::model::post::{AccountRef, LikedBy, Music, Place, PostItem};
    let account = |pk: Option<&str>, username: &str| AccountRef {
        pk: pk.map(str::to_string),
        username: username.into(),
    };
    let reel = Post {
        pk: "3995556159532654737".into(),
        code: "DdzEShhEWCR".into(),
        url: "https://www.instagram.com/reel/DdzEShhEWCR/".into(),
        owner: "someone".into(),
        kind: "reel".into(),
        taken_at: 1_790_510_400,
        caption: "sun\nwith @friend".into(),
        location: Some("A beach".into()),
        likes: Some(10),
        liked_by: Some(LikedBy {
            name: "close".into(),
            others: Some(9),
        }),
        comments: Some(2),
        plays: Some(100),
        views: None,
        tagged: vec!["tagged".into()],
        mentions: vec!["friend".into()],
        with: vec!["partner".into()],
        items: vec![PostItem {
            number: 1,
            kind: "video".into(),
            width: Some(1080),
            height: Some(1920),
            url: Some("https://cdn.example/2.mp4".into()),
            pk: Some("3995556159532654737".into()),
            alt: None,
            duration: Some(42.5),
            best: None,
        }],
        number: Some(1),
        owner_pk: Some("42".into()),
        tagged_accounts: vec![account(Some("7"), "tagged")],
        with_accounts: vec![account(Some("8"), "partner")],
        likers_known: vec![account(None, "close")],
        likes_hidden: false,
        reposts: Some(4),
        shares: Some(6),
        plays_instagram: Some(90),
        plays_facebook: Some(10),
        duration: Some(42.5),
        music: Some(Music {
            kind: "original".into(),
            title: Some("Original audio".into()),
            artist: Some("someone".into()),
            artist_username: Some("someone".into()),
        }),
        place: Some(Place {
            pk: Some("100".into()),
            name: Some("A beach".into()),
            lat: Some(40.4168),
            lng: Some(-3.7038),
        }),
        pinned: true,
        paid_partnership: true,
        caption_edited: false,
        notes: Vec::new(),
        ai_label: Some("AI_CREATED".into()),
    };
    Grid::Shown(Shown {
        username: "someone".into(),
        tab: "reels",
        declared_posts: Some(12),
        more: true,
        pages_read: 2,
        until: Some(Until {
            reached: true,
            code: Some("DdzEShhEWCR".into()),
        }),
        posts: vec![reel],
    })
}

#[cfg(any(test, feature = "samples"))]
pub fn populated_post_page() -> PostPage {
    let Grid::Shown(grid) = populated_grid() else {
        unreachable!("the populated grid is shown");
    };
    let mut post = grid.posts[0].clone();
    post.number = None;
    let reply = PostComment {
        author: "replier".into(),
        text: "a reply".into(),
        created_at: 1_790_510_500,
        likes: 0,
        replies: 0,
        shown_replies: Vec::new(),
        pk: Some("18000000000000002".into()),
        author_pk: Some("2".into()),
        more_replies: None,
        edited: None,
    };
    let comment = PostComment {
        author: "commenter".into(),
        text: "a comment".into(),
        created_at: 1_790_510_450,
        likes: 7,
        replies: 3,
        shown_replies: vec![reply.clone()],
        pk: Some("18000000000000001".into()),
        author_pk: Some("1".into()),
        more_replies: Some(true),
        edited: Some(false),
    };
    PostPage {
        post,
        comments: vec![comment],
        more_comments: true,
        replies_of: Some(vec![
            RepliesOf {
                comment_pk: "18000000000000001".into(),
                found: true,
                count: Some(3),
                more: true,
                replies: vec![reply],
            },
            RepliesOf {
                comment_pk: "18000000000000009".into(),
                found: false,
                count: None,
                more: false,
                replies: Vec::new(),
            },
        ]),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn populated_grid_post() -> GridPost {
    let Grid::Shown(grid) = populated_grid() else {
        unreachable!("the populated grid is shown");
    };
    GridPost {
        username: grid.username,
        post: grid.posts[0].clone(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Grid::NAME, json(&populated_grid())),
        ("grid_hidden", json(&Grid::hidden("someone"))),
        (GridPost::NAME, json(&populated_grid_post())),
        (PostPage::NAME, json(&populated_post_page())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_populated_grid_serializes_to_the_contract_shape() {
        let json = serde_json::to_string_pretty(&populated_grid().to_json()).unwrap();
        insta::assert_snapshot!(json);
    }

    #[test]
    fn each_schema_takes_its_samples() {
        use super::super::schema::accepts;
        for (name, sample) in samples() {
            let schema = match name {
                "grid" | "grid_hidden" => Grid::schema(),
                "grid_post" => GridPost::schema(),
                "post" => PostPage::schema(),
                other => panic!("{other} has no schema"),
            };
            assert_eq!(accepts(&schema, &sample), Ok(()), "{name}");
        }
    }

    #[test]
    fn a_post_of_a_grid_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            GridPost::NAME,
            serde_json::to_string_pretty(&populated_grid_post().to_json()).unwrap()
        );
    }

    #[test]
    fn a_populated_post_page_serializes_to_the_contract_shape() {
        let json = serde_json::to_string_pretty(&populated_post_page().to_json()).unwrap();
        insta::assert_snapshot!(json);
    }

    #[test]
    fn a_hidden_grid_is_its_name_and_null_posts() {
        assert_eq!(
            serde_json::to_string(&Grid::hidden("someone").to_json()).unwrap(),
            r#"{"posts":null,"username":"someone"}"#
        );
    }

    #[test]
    fn replies_of_is_absent_unless_comments_were_named() {
        let page = PostPage {
            replies_of: None,
            ..populated_post_page()
        };
        let json = page.to_json();
        assert!(json.get("replies_of").is_none(), "{json}");
        assert_eq!(json["more_comments"], true);
        let named = PostPage {
            replies_of: Some(Vec::new()),
            ..populated_post_page()
        };
        assert_eq!(named.to_json()["replies_of"], serde_json::json!([]));
    }
}
