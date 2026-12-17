//! A story's like and its undo, as the fake judges, keeps and answers them:
//! each body whole, as the web sent it from the story viewer (the recording
//! of 2026-12-17), written out here rather than taken from snob.

use std::collections::HashSet;

use serde_json::{Value, json};
use snob_ig::allowlist::Operation;

/// What the fake keeps of a story's likes: each answered and the stories
/// liked.
#[derive(Debug, Default)]
pub(crate) struct StoryLikes {
    pub(crate) writes: Vec<StoryWrite>,
    pub(crate) liked: HashSet<String>,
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
