//! A story's like and its undo, its seen and its video's play report, as the
//! fake judges, keeps and answers them: each body whole, as the web sent it
//! from the story viewer (the recording of 2026-12-17), written out here
//! rather than taken from snob, but for the seen's keys.

use std::collections::HashSet;

use serde_json::{Value, json};
use snob_ig::allowlist::Operation;

/// What the fake keeps of a story's likes: each answered and the stories
/// liked.
#[derive(Debug, Default)]
pub(crate) struct StoryLikes {
    pub(crate) writes: Vec<StoryWrite>,
    pub(crate) liked: HashSet<String>,
    /// Every story's seen answered, in order.
    pub(crate) seens: Vec<StorySeenSent>,
    /// Every story video's play report answered, in order.
    pub(crate) reports: Vec<crate::clips::PlayReport>,
}

/// One story's seen the fake answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorySeenSent {
    /// The story, by its pk as text.
    pub media_id: String,
    /// When it says it was seen, in seconds.
    pub seen_at: i64,
    /// Its `__crn`.
    pub route: Option<String>,
    /// Its `Referer`.
    pub referrer: String,
}

/// Why a seen's variables are not what the web sent (2026-12-17): its five
/// keys in their order, compact, the reel and the owner the story's
/// owner's pk as text, the story's pk as text, when it was taken as it was,
/// and a moment of seconds near `now`. The keys are snob's to spell
/// (`no_seen.rs`); everything else is judged here.
pub(crate) fn seen_wrong(
    variables: Option<&str>,
    story: &str,
    owner: u64,
    taken_at: i64,
    now: i64,
) -> Option<String> {
    let variables = variables.unwrap_or_default();
    let parsed: Value = serde_json::from_str(variables).unwrap_or(Value::Null);
    let [reel, media, of, taken, at] = snob_ig::web::SEEN_KEYS;
    let Some(seen_at) = parsed.get(at).and_then(Value::as_i64) else {
        return Some(format!("a seen that says no moment: {variables}"));
    };
    if !(now - 600..=now + 60).contains(&seen_at) {
        return Some(format!("a seen at another moment than now: {variables}"));
    }
    let owner = Value::from(owner.to_string());
    let expected = format!(
        r#"{{"{reel}":{owner},"{media}":{},"{of}":{owner},"{taken}":{taken_at},"{at}":{seen_at}}}"#,
        Value::from(story),
    );
    (variables != expected).then(|| format!("a seen's variables are not the web's: {variables}"))
}

/// A seen's answer, as the web was answered (2026-12-17): its root and its
/// type's name, here in pieces (`no_seen.rs`).
pub(crate) fn seen_answer() -> Value {
    let typename = ["XDTMark", "SeenResponse"].concat();
    json!({
        "data": {
            Operation::StorySeen.root_field(): { "__typename": typename }
        },
        "extensions": { "is_final": true },
    })
}

/// One story's like or its undo the fake answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryWrite {
    /// The operation, by the write it is.
    pub operation: Operation,
    /// The story, by its pk as text.
    pub media_id: String,
    /// The document's count of mutations it carried.
    pub client_mutation_id: String,
    /// Its `__crn`.
    pub route: Option<String>,
    /// Its `Referer`.
    pub referrer: String,
}

/// Why a story's like's variables are not what the web sent from the story
/// viewer: one `input` of `actor_id`, `client_mutation_id` and `media_id`,
/// compact, in that order; the actor the viewer's `av`, the count digits
/// from 1. `None` for any other operation.
pub(crate) fn story_wrong(
    operation: Operation,
    variables: Option<&str>,
    av: &str,
) -> Option<String> {
    if !operation.write().is_some_and(|write| write.of_a_story()) {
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
    let text = |key: &str| {
        parsed
            .get("input")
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
    let expected = format!(
        r#"{{"input":{{"actor_id":{},"client_mutation_id":{},"media_id":{}}}}}"#,
        Value::from(av),
        Value::from(counted),
        Value::from(text("media_id")),
    );
    (variables != expected)
        .then(|| wrong("variables are not the web's"))
        .flatten()
}

/// The story a like's variables name, by its pk as text.
pub(crate) fn story_of(variables: &Value) -> String {
    variables
        .get("input")
        .and_then(|input| input.get("media_id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

impl StoryLikes {
    /// Writes a story's like down, and keeps the story liked or not.
    pub(crate) fn written(
        &mut self,
        operation: Operation,
        variables: &Value,
        route: Option<&str>,
        referrer: &str,
    ) {
        let media_id = story_of(variables);
        if operation == Operation::LikeStory {
            self.liked.insert(media_id.clone());
        } else {
            self.liked.remove(&media_id);
        }
        let counted = variables
            .get("input")
            .and_then(|input| input.get("client_mutation_id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        self.writes.push(StoryWrite {
            operation,
            media_id,
            client_mutation_id: counted,
            route: route.map(str::to_string),
            referrer: referrer.to_string(),
        });
    }
}

/// A story's like's answer, as the web was answered (2026-12-17): its root
/// and its type's name alone.
pub(crate) fn answer(operation: Operation) -> Value {
    let typename = if operation == Operation::LikeStory {
        "XIGSendStoryLikeResponsePayload"
    } else {
        "XIGUnsendStoryLikeResponsePayload"
    };
    json!({
        "data": { operation.root_field(): { "__typename": typename } },
        "extensions": { "is_final": true },
    })
}
