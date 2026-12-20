use serde_json::Value;
use snob_core::Pk;

use crate::allowlist::Operation;
use crate::shortcode::{CommentPk, MediaPk};

pub const LONGEST_CURSOR: usize = 4 * 1024;

pub const MOST_COMMENTS: usize = 64;

pub const LONGEST_TEXT: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentsCursor(String);

impl CommentsCursor {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommentsHeader {
    pub pk: Option<MediaPk>,
    pub comment_count: Option<u64>,
    pub comments_disabled: Option<bool>,
}

impl CommentsHeader {
    pub fn read(body: &str) -> Option<Self> {
        Self::of(&serde_json::from_str(body).ok()?)
    }

    pub fn of(answer: &Value) -> Option<Self> {
        let media = answer
            .get("data")?
            .get(Operation::ReelCommentsHeader.root_field())?;
        if !media.is_object() {
            return None;
        }
        Some(Self {
            pk: digits(media.get("pk")).map(MediaPk::new),
            comment_count: media.get("comment_count").and_then(Value::as_u64),
            comments_disabled: media.get("comments_disabled").and_then(Value::as_bool),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Commenter {
    pub pk: Option<Pk>,
    pub username: Option<String>,
    pub is_verified: Option<bool>,
    pub profile_pic_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayComment {
    pub pk: CommentPk,
    pub text: Option<String>,
    pub created_at: Option<i64>,
    pub user: Option<Commenter>,
    pub likes: Option<u64>,
    pub child_comment_count: Option<u64>,
    pub parent: Option<CommentPk>,
    pub is_edited: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentsPage {
    pub comments: Vec<RelayComment>,
    pub end_cursor: Option<CommentsCursor>,
    pub has_next_page: bool,
    pub left_out: usize,
}

impl CommentsPage {
    pub fn read_comments(body: &str) -> Option<Self> {
        Self::comments_of(&serde_json::from_str(body).ok()?)
    }

    pub fn comments_of(answer: &Value) -> Option<Self> {
        let connection = answer
            .get("data")?
            .get(Operation::ReelComments.root_field())?
            .get("comments_connection")?;
        Self::connection(connection)
    }

    #[cfg(test)]
    fn read_replies(body: &str) -> Option<Self> {
        Self::replies_of(&serde_json::from_str(body).ok()?)
    }

    pub fn replies_of(answer: &Value) -> Option<Self> {
        let connection = answer
            .get("data")?
            .get(Operation::ReelReplies.root_field())?
            .get("child_comments_connection")?;
        Self::connection(connection)
    }

    fn connection(connection: &Value) -> Option<Self> {
        let edges = connection.get("edges")?.as_array()?;
        let page_info = connection.get("page_info");
        let end_cursor = page_info
            .and_then(|info| info.get("end_cursor"))
            .and_then(Value::as_str)
            .filter(|cursor| !cursor.is_empty() && cursor.len() <= LONGEST_CURSOR)
            .map(|cursor| CommentsCursor(cursor.to_string()));
        let has_next_page = page_info
            .and_then(|info| info.get("has_next_page"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut comments: Vec<RelayComment> = Vec::new();
        let mut left_out = edges.len().saturating_sub(MOST_COMMENTS);
        for edge in edges.iter().take(MOST_COMMENTS) {
            match edge.get("node").and_then(comment_of) {
                Some(comment) if !comments.iter().any(|kept| kept.pk == comment.pk) => {
                    comments.push(comment);
                }
                _ => left_out += 1,
            }
        }
        Some(Self {
            comments,
            end_cursor,
            has_next_page,
            left_out,
        })
    }
}

fn comment_of(node: &Value) -> Option<RelayComment> {
    let pk = digits(node.get("pk")).and_then(|pk| CommentPk::parse(&pk.to_string()))?;
    let text = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .map(|text| text.chars().take(LONGEST_TEXT).collect::<String>())
    };
    let user = node
        .get("user")
        .filter(|user| user.is_object())
        .map(|user| {
            let address = user
                .get("profile_pic_url")
                .and_then(Value::as_str)
                .filter(|url| url.len() <= LONGEST_CURSOR)
                .map(str::to_string);
            Commenter {
                pk: digits(user.get("pk")).map(Pk::new),
                username: user
                    .get("username")
                    .and_then(Value::as_str)
                    .filter(|name| name.len() <= 64)
                    .map(str::to_string),
                is_verified: user.get("is_verified").and_then(Value::as_bool),
                profile_pic_url: address,
            }
        });
    Some(RelayComment {
        pk,
        text: text(node.get("text")),
        created_at: node.get("created_at").and_then(Value::as_i64),
        user,
        likes: node.get("comment_like_count").and_then(Value::as_u64),
        child_comment_count: node.get("child_comment_count").and_then(Value::as_u64),
        parent: digits(node.get("parent_comment_id"))
            .and_then(|pk| CommentPk::parse(&pk.to_string())),
        is_edited: node.get("is_edited").and_then(Value::as_bool),
    })
}

fn digits(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::String(text) => {
            (!text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit()))
                .then(|| text.parse().ok())
                .flatten()
        }
        Value::Number(number) => number.as_u64(),
        _ => None,
    }
    .filter(|pk| *pk != 0)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn node(pk: &str, text: &str, replies: Value) -> Value {
        json!({
            "user": {
                "is_verified": false, "id": "4000000001", "pk": "4000000001",
                "is_unpublished": false, "profile_pic_url": "https://scontent.cdninstagram.com/v/a.jpg",
                "username": "someone", "fbid_v2": "17841400000000001",
            },
            "pk": pk, "created_at": 1_790_000_000, "is_covered": false, "is_pinned": null,
            "has_liked_comment": false, "child_comment_count": replies, "parent_comment_id": null,
            "restricted_status": null, "text": text, "giphy_media_info": null,
            "has_translation": false, "is_edited": true, "fallback_user_info": null,
            "comment_like_count": 7, "id": pk, "__typename": "XDTCommentDict",
        })
    }

    fn page(nodes: Vec<Value>, cursor: Value, next: bool) -> Value {
        let edges: Vec<Value> = nodes
            .into_iter()
            .map(|node| json!({ "node": node, "cursor": null }))
            .collect();
        json!({ "data": { "comments_media": {
            "__typename": "XDTMediaDict",
            "comments_connection": {
                "boosted_fb_comment_count": null,
                "edges": edges,
                "geoblocked_comment_notices": [],
                "page_info": { "end_cursor": cursor, "has_next_page": next,
                               "start_cursor": null, "has_previous_page": false },
            },
            "id": "3100000000000000001_4000000001",
        }}, "extensions": { "is_final": true }})
    }

    #[test]
    fn a_page_of_comments_reads_as_the_reels_surface_answers_it() {
        let cursor = r#"{"cached_comments_cursor":"17900000000000001","bifilter_token":"KA=="}"#;
        let answer = page(
            vec![
                node("17900000000000001", "first", json!(3)),
                node("17900000000000002", "second", json!(0)),
            ],
            json!(cursor),
            true,
        );
        let read = CommentsPage::read_comments(&answer.to_string()).unwrap();
        assert_eq!(read.comments.len(), 2);
        let first = &read.comments[0];
        assert_eq!(first.pk, CommentPk::new(17_900_000_000_000_001));
        assert_eq!(first.text.as_deref(), Some("first"));
        assert_eq!(first.child_comment_count, Some(3));
        assert_eq!(first.likes, Some(7));
        assert_eq!(first.is_edited, Some(true));
        let user = first.user.as_ref().unwrap();
        assert_eq!(user.username.as_deref(), Some("someone"));
        assert_eq!(user.pk, Some(Pk::new(4_000_000_001)));
        assert_eq!(read.end_cursor.unwrap().as_str(), cursor, "byte for byte");
        assert!(read.has_next_page);
        assert!(CommentsPage::read_replies(&answer.to_string()).is_none());
    }

    #[test]
    fn a_threads_replies_read_under_their_own_root() {
        let mut reply = node("17900000000000009", "a reply", Value::Null);
        reply["parent_comment_id"] = json!("17900000000000001");
        let answer = json!({ "data": { "fetch__XIGComment": {
            "child_comments_connection": {
                "edges": [{ "node": reply, "cursor": null }],
                "page_info": { "end_cursor": "AQHTinvented", "has_next_page": true,
                               "has_previous_page": false, "start_cursor": null },
            },
            "id": "17900000000000001",
        }}});
        let read = CommentsPage::read_replies(&answer.to_string()).unwrap();
        assert_eq!(read.comments.len(), 1);
        assert_eq!(
            read.comments[0].parent,
            Some(CommentPk::new(17_900_000_000_000_001))
        );
        assert_eq!(read.comments[0].child_comment_count, None);
        assert!(read.has_next_page);
        assert!(CommentsPage::read_comments(&answer.to_string()).is_none());
    }

    #[test]
    fn a_node_with_no_pk_or_a_pk_twice_is_left_out() {
        let answer = page(
            vec![
                node("17900000000000001", "kept", json!(0)),
                node("17900000000000001", "again", json!(0)),
                node("", "no pk", json!(0)),
                node("0", "zero", json!(0)),
                node("not digits", "words", json!(0)),
                json!("a string"),
            ],
            Value::Null,
            false,
        );
        let read = CommentsPage::comments_of(&answer).unwrap();
        assert_eq!(read.comments.len(), 1);
        assert_eq!(read.left_out, 5);
        assert!(read.end_cursor.is_none());
        assert!(!read.has_next_page);
    }

    #[test]
    fn a_page_is_read_as_far_as_its_bound() {
        let nodes = (0..MOST_COMMENTS + 5)
            .map(|n| {
                node(
                    &format!("{}", 17_900_000_000_000_000u64 + n as u64 + 1),
                    "x",
                    json!(0),
                )
            })
            .collect();
        let read = CommentsPage::comments_of(&page(nodes, json!("c"), true)).unwrap();
        assert_eq!(read.comments.len(), MOST_COMMENTS);
        assert_eq!(read.left_out, 5);
        let long = "c".repeat(LONGEST_CURSOR + 1);
        let read = CommentsPage::comments_of(&page(Vec::new(), json!(long), true)).unwrap();
        assert!(read.end_cursor.is_none(), "a cursor past the bound is none");
    }

    #[test]
    fn the_header_says_how_many_comments_the_reel_has() {
        let answer = json!({ "data": { "fetch__XDTMediaDict": {
            "pk": "3100000000000000001", "comment_count": 42, "commenting_disabled_for_viewer": null,
            "product_type": "clips", "user": { "pk": "4000000001", "id": "4000000001" },
            "code": "DAbCdEfGhIj", "comments_disabled": null,
            "crosspost_metadata": { "is_feed_feedback_aggregated": null },
            "fb_comment_count": 0, "id": "3100000000000000001_4000000001",
        }}});
        let header = CommentsHeader::read(&answer.to_string()).unwrap();
        assert_eq!(header.pk, Some(MediaPk::new(3_100_000_000_000_000_001)));
        assert_eq!(header.comment_count, Some(42));
        assert_eq!(header.comments_disabled, None);
        assert!(CommentsHeader::read(r#"{"data":{"fetch__XDTMediaDict":null}}"#).is_none());
    }

    proptest::proptest! {
        #[test]
        fn a_comments_answer_is_read_without_a_panic(text in ".{0,512}") {
            let _ = CommentsHeader::read(&text);
            let _ = CommentsPage::read_comments(&text);
            let _ = CommentsPage::read_replies(&text);
        }

        #[test]
        fn a_shaped_answer_is_read_within_its_bounds(
            pks in proptest::collection::vec(proptest::option::of("[0-9a-z]{0,22}"), 0..80),
            texts in proptest::collection::vec(".{0,40}", 0..80),
            cursor in proptest::option::of(".{0,64}"),
            next in proptest::bool::ANY,
        ) {
            let nodes = pks
                .iter()
                .zip(texts.iter().chain(std::iter::repeat(&String::new())))
                .map(|(pk, text)| match pk {
                    Some(pk) => node(pk, text, json!(1)),
                    None => json!(null),
                })
                .collect();
            let cursor = cursor.map_or(Value::Null, Value::from);
            let read = CommentsPage::comments_of(&page(nodes, cursor, next)).unwrap();
            proptest::prop_assert!(read.comments.len() <= MOST_COMMENTS);
            proptest::prop_assert_eq!(read.comments.len() + read.left_out, pks.len());
            let mut seen = std::collections::HashSet::new();
            for comment in &read.comments {
                proptest::prop_assert!(seen.insert(comment.pk), "a pk twice");
                proptest::prop_assert!(comment.pk.get() != 0);
            }
        }
    }
}
