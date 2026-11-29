//! A profile's grid or tab, and a post with its comments: the `--format json`
//! documents of `snob posts` and `snob post`, and what an agent is handed for
//! `snob_posts` and `snob_post`. **The posts of an account the viewer is not
//! shown are `null`**, which is not an empty grid.

use serde::Serialize;

use super::{Document, json};
use crate::model::post::{Post, PostComment, RepliesOf};

/// A grid or a tab as far as it was read, or the account's name alone when
/// it is private and the viewer does not follow it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Grid {
    Shown(Shown),
    Hidden(Hidden),
}

/// The posts read, and how the read went.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    /// As Instagram spells it, not as it was typed.
    pub username: String,
    /// `posts`, `reels`, `tagged` or `reposts`.
    pub tab: &'static str,
    /// The count the profile shows of its grid; `null` for another tab,
    /// which no counter counts.
    pub declared_posts: Option<u64>,
    /// Whether the grid goes on past what was read.
    pub more: bool,
    /// How many pages were asked for, one request each, the profile's own
    /// reads apart.
    pub pages_read: u32,
    /// `null` unless the read was asked to stop at posts already had.
    pub until: Option<Until>,
    /// In the grid's order, each with its number in it.
    pub posts: Vec<Post>,
}

/// Whether a read asked to stop at posts already had got to one of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Until {
    pub reached: bool,
    /// The code of the post it stopped at; `null` when none was reached.
    pub code: Option<String>,
}

/// An account the viewer is not shown the posts of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hidden {
    pub username: String,
    pub posts: NotShown,
}

/// Posts kept back, written as `null`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct NotShown;

impl Grid {
    /// The document of `username`'s posts, which the viewer is not shown.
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

/// One post as it was opened: the post, the comments read and, for the
/// comments named by their pk, their threads.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PostPage {
    pub post: Post,
    /// In the order they were read, the replies shown under each.
    pub comments: Vec<PostComment>,
    /// Whether there are pages of comments past those read.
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

/// A reel of a reels tab read up to a post asked for, with every key of a
/// post filled.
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

/// The reel of [`populated_grid`] opened alone, with a comment whose thread
/// was read and one named that Instagram answered nothing for.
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
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Grid::NAME, json(&populated_grid())),
        ("grid_hidden", json(&Grid::hidden("someone"))),
        (PostPage::NAME, json(&populated_post_page())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Copied from the command line's
    /// `posts::tests::a_populated_grid_serializes_to_the_contract_shape`,
    /// byte for byte.
    #[test]
    fn a_populated_grid_serializes_to_the_contract_shape() {
        let json = serde_json::to_string_pretty(&populated_grid().to_json()).unwrap();
        insta::assert_snapshot!(json);
    }

    #[test]
    fn a_populated_post_page_serializes_to_the_contract_shape() {
        let json = serde_json::to_string_pretty(&populated_post_page().to_json()).unwrap();
        insta::assert_snapshot!(json);
    }

    /// The posts of an account the viewer is not shown are `null`, and
    /// nothing is said of a read that did not happen.
    #[test]
    fn a_hidden_grid_is_its_name_and_null_posts() {
        assert_eq!(
            serde_json::to_string(&Grid::hidden("someone").to_json()).unwrap(),
            r#"{"posts":null,"username":"someone"}"#
        );
    }

    /// `replies_of` is there only for a read that named comments.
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
