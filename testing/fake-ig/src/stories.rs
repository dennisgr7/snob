use std::collections::HashSet;

use serde_json::{Value, json};
use snob_ig::allowlist::Operation;

#[derive(Debug, Default)]
pub(crate) struct StoryLikes {
    pub(crate) writes: Vec<StoryWrite>,
    pub(crate) liked: HashSet<String>,
    pub(crate) seens: Vec<StorySeenSent>,
    pub(crate) reports: Vec<crate::clips::PlayReport>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorySeenSent {
    pub media_id: String,
    pub seen_at: i64,
    pub route: Option<String>,
    pub referrer: String,
}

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

pub(crate) fn seen_answer() -> Value {
    let typename = ["XDTMark", "SeenResponse"].concat();
    json!({
        "data": {
            Operation::StorySeen.root_field(): { "__typename": typename }
        },
        "extensions": { "is_final": true },
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryWrite {
    pub operation: Operation,
    pub media_id: String,
    pub client_mutation_id: String,
    pub route: Option<String>,
    pub referrer: String,
}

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

pub(crate) fn story_of(variables: &Value) -> String {
    variables
        .get("input")
        .and_then(|input| input.get("media_id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

impl StoryLikes {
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
