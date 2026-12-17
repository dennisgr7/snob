//! A post of the home feed's like, its save, its repost and their undoing, as the fake
//! judges, keeps and answers them: each body whole, as the web sent it from
//! the home feed of a cold home page (the recording of 2026-12-17), written
//! out here rather than taken from snob.

use std::collections::HashSet;

use serde_json::{Value, json};
use snob_ig::allowlist::Operation;

/// The id of the note a repost makes, invented.
const NOTE_ID: &str = "17900000000000001";

/// The tracking token the fake's home feed serves with post `pk`.
pub fn token_of(pk: u64) -> String {
    format!("fake-feed-{pk}")
}

/// What the fake keeps of a post's writes: each answered, the posts liked,
/// saved and reposted, and whether one is pushed back on.
#[derive(Debug, Default)]
pub(crate) struct Posts {
    pub(crate) writes: Vec<PostWrite>,
    pub(crate) liked: HashSet<u64>,
    pub(crate) saved: HashSet<u64>,
    pub(crate) reposted: HashSet<u64>,
    pub(crate) push_back: bool,
}

/// One post's write the fake answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostWrite {
    /// The operation, by the write it is.
    pub operation: Operation,
    /// The post, by its pk as text.
    pub media_id: String,
    /// The document's count of mutations it carried.
    pub client_mutation_id: String,
    /// Whether the app sent it rather than snob.
    pub apps: bool,
    /// Its `__crn`.
    pub route: Option<String>,
    /// Its `Referer`.
    pub referrer: String,
}

/// Why a post's write's variables are not what the web sent from the home
/// feed: a like and its undo with `include_hidden_likes_string_variant`
/// first, then one `input` of `actor_id`, `client_mutation_id`, the like's
/// `container_module` (`feed_timeline`), `media_id` and `tracking_token`;
/// a save's `input` of the two ids, its container, two nulls, the post and
/// its `nav_chain`; a repost's of the two ids, its audience, the post, its
/// style and an empty text; an unsave's and a repost's undo's of the two
/// ids and the post. Compact, in
/// that order; the actor the viewer's `av`, the count digits from 1, the
/// post one `is_a_post` knows and the token the one the feed served it
/// with. `None` for any other operation.
pub(crate) fn post_wrong(
    operation: Operation,
    variables: Option<&str>,
    av: &str,
    is_a_post: impl Fn(u64) -> bool,
) -> Option<String> {
    if !operation.write().is_some_and(|write| write.of_a_post()) {
        return None;
    }
    let variables = variables.unwrap_or_default();
    let wrong = |what: &str| {
        Some(format!(
            "{}'s {what}: {variables}",
            operation.friendly_name()
        ))
    };
    let parsed: Value = serde_json::from_str(variables).unwrap_or(Value::Null);
    let input = parsed.get("input");
    let text = |key: &str| {
        input
            .and_then(|input| input.get(key))
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let counted = text("client_mutation_id");
    if counted.is_empty()
        || counted.starts_with('0')
        || !counted.bytes().all(|b| b.is_ascii_digit())
    {
        return wrong("count is not the document's");
    }
    let media = text("media_id");
    let Some(pk) = media.parse::<u64>().ok().filter(|pk| is_a_post(*pk)) else {
        return wrong("media is no post of the feed");
    };
    let ids = format!(
        r#""actor_id":{},"client_mutation_id":{}"#,
        Value::from(av),
        Value::from(counted)
    );
    let media = format!(r#""media_id":{}"#, Value::from(media));
    let token = format!(r#""tracking_token":{}"#, Value::from(token_of(pk)));
    let expected = match operation {
        Operation::LikePost => format!(
            r#"{{"include_hidden_likes_string_variant":true,"input":{{{ids},"container_module":"feed_timeline",{media},{token}}}}}"#
        ),
        Operation::UnlikePost => format!(
            r#"{{"include_hidden_likes_string_variant":true,"input":{{{ids},{media},{token}}}}}"#
        ),
        Operation::SavePost => format!(
            r#"{{"input":{{{ids},"container_module":"feed_timeline","inventory_source":null,"logging_info_token":null,{media},"nav_chain":"PolarisFeedRoot:feedPage:1:via_cold_start"}}}}"#
        ),
        Operation::Repost => {
            format!(r#"{{"input":{{{ids},"audience":7,{media},"note_style":13,"text":""}}}}"#)
        }
        _ => format!(r#"{{"input":{{{ids},{media}}}}}"#),
    };
    (variables != expected)
        .then(|| wrong("variables are not the web's"))
        .flatten()
}

impl Posts {
    /// Writes a post's write down, and keeps the post liked, saved or
    /// reposted or not.
    pub(crate) fn written(
        &mut self,
        operation: Operation,
        variables: &Value,
        apps: bool,
        route: Option<&str>,
        referrer: &str,
    ) {
        let input = variables.get("input");
        let text = |key: &str| {
            input
                .and_then(|input| input.get(key))
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let media_id = text("media_id").unwrap_or_default();
        if let Ok(pk) = media_id.parse::<u64>() {
            match operation {
                Operation::LikePost => {
                    self.liked.insert(pk);
                }
                Operation::UnlikePost => {
                    self.liked.remove(&pk);
                }
                Operation::SavePost => {
                    self.saved.insert(pk);
                }
                Operation::Repost => {
                    self.reposted.insert(pk);
                }
                Operation::UndoRepost => {
                    self.reposted.remove(&pk);
                }
                _ => {
                    self.saved.remove(&pk);
                }
            }
        }
        self.writes.push(PostWrite {
            operation,
            media_id,
            client_mutation_id: text("client_mutation_id").unwrap_or_default(),
            apps,
            route: route.map(str::to_string),
            referrer: referrer.to_string(),
        });
    }
}

/// A post's write's answer, as the web was answered (2026-12-17): the post
/// by its id and its owner's, and for a like and its undo whether it is
/// liked now; for a repost, the note it made, naming the post by its bare
/// pk (the account and its picture left out: nothing reads them).
pub(crate) fn answer(operation: Operation, variables: &Value, owner: u64) -> Value {
    let media = variables
        .get("input")
        .and_then(|input| input.get("media_id"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let id = format!("{media}_{owner}");
    if operation == Operation::Repost {
        return json!({
            "data": { operation.root_field(): {
                "id": NOTE_ID,
                "media_id": media,
                "text": "",
                "note_style": 13,
                "audience": 7,
                "viewer_has_liked": false,
                "reactions": [],
            } },
            "extensions": { "is_final": true },
        });
    }
    let said = match operation {
        Operation::LikePost | Operation::UnlikePost => json!({
            "id": id,
            "has_liked": operation == Operation::LikePost,
            "hidden_likes_string_variant": 5,
        }),
        _ => json!({ "id": id }),
    };
    json!({
        "data": { operation.root_field(): { "media": said } },
        "extensions": { "is_final": true },
    })
}
