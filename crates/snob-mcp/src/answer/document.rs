//! The one exit of a use case's document to an agent: its JSON, less the keys
//! an agent is never handed and **every address off instagram.com but an
//! account's own link, and every `pfp_url`, at any depth** (as every content
//! tool's answer always was, `answer::for_an_agent`), made printable, laid
//! out in its tool's shape, and carried with `exit` and the agent's hint, or
//! as an error's `partial`, when its outcome is not ok.
//!
//! The strip of Meta's media hosts ([`strip`]) runs again where every answer
//! leaves the server (`lib.rs`, `saying`), so no tool, moved onto a use case
//! or not, hands an agent a picture's address.

use serde_json::{Value, json};
use snob_core::doc::Document;
use snob_core::doc::error::Reason;
use snob_core::doc::schema::Described;
use snob_engine::api::Carry;
use snob_engine::foundations::exit::ExitError;

use super::Answer;
use crate::exit::ExitCode;

/// How a tool lays a document out for an agent, chosen where the tool is
/// planned (`tools::case::new`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// The document as it is.
    Whole,
    /// A list handed back a page at a time: the array under `rows`, or the
    /// document itself when it is one (`None`), from `offset`, at most
    /// `limit` in all, each item cut to what identifies it when `brief`.
    Paged {
        rows: Option<&'static str>,
        offset: usize,
        limit: Option<usize>,
        brief: bool,
    },
    /// A document nothing pages, held to what one answer carries.
    Bounded(Bound),
}

/// Which document [`Shape::Bounded`] holds to one answer, as its tool
/// always has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// A post's comments and replies.
    Post,
    /// What moved between two captures.
    Changes,
    /// A scan's accounts that follow the account read.
    Scan,
}

/// The key no agent is handed on any object: an account's picture's
/// address.
const PFP_URL: &str = "pfp_url";

/// The hosts Meta serves Instagram's pictures and videos from, and every
/// host under them: `fbsbx.com` serves pictures of posts, reels and
/// comments too (`browser::headless::guard`).
const CDN_HOSTS: [&str; 3] = ["cdninstagram.com", "fbcdn.net", "fbsbx.com"];

/// Which addresses off instagram.com a document hands an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Addresses {
    /// None but an account's own link (`external_url`): **the default**,
    /// what every content tool's answer has always held to.
    OwnLinkOnly,
    /// Every one but those on Meta's media hosts ([`strip`]): for a
    /// document that names an address the person chose, as a webhook's.
    Chosen,
}

/// `out` as an agent is handed it, in its tool's `shape`.
pub fn document<D: Document>(out: &D, shape: &Shape, addresses: Addresses) -> Answer {
    pictured(out, shape, addresses, Vec::new())
}

/// [`document`] with the small pictures read beside `out`
/// (`media::small_pictures`), which become the answer's images: those of
/// the rows on the page it hands back, never an address.
pub fn pictured<D: Document>(
    out: &D,
    shape: &Shape,
    addresses: Addresses,
    pictures: Vec<Value>,
) -> Answer {
    told_with(
        out.to_json(),
        Told {
            drops: D::AGENT_DROPS,
            outcome: out.outcome(),
            reason: out.reason(),
            carry: D::CARRY,
            name: D::NAME,
            addresses,
        },
        out.said(),
        shape,
        pictures,
    )
}

/// What [`told`] needs of a document besides its JSON.
#[derive(Debug, Clone, Copy)]
pub struct Told {
    pub drops: &'static [&'static str],
    pub outcome: ExitCode,
    pub reason: Option<Reason>,
    pub carry: Carry,
    pub name: &'static str,
    pub addresses: Addresses,
}

/// A document's JSON as an agent is handed it: [`document`] for a value
/// already written out (a sample).
#[cfg(test)]
pub fn told(json: Value, about: Told, shape: &Shape) -> Answer {
    told_with(json, about, None, shape, Vec::new())
}

/// `said` is the document's own sentence for an outcome that is not ok
/// (`Document::said`), which a `partial`'s error says in place of the
/// general one.
fn told_with(
    json: Value,
    about: Told,
    said: Option<String>,
    shape: &Shape,
    pictures: Vec<Value>,
) -> Answer {
    let mut json = json;
    if let Some(fields) = json.as_object_mut() {
        for key in about.drops {
            fields.remove(*key);
        }
    }
    let json = match about.addresses {
        Addresses::OwnLinkOnly => super::left_out_everywhere(None, json),
        Addresses::Chosen => json,
    };
    let json = super::cleaned(strip(json));
    if about.outcome != ExitCode::Ok && about.carry == Carry::Partial {
        let said = said.unwrap_or_else(|| format!("{} did not finish", about.name));
        let failure = ExitError::new(about.outcome, said);
        let mut told = super::from_error(&failure.into(), &[], Some(json));
        // The finer code, as `from_error` tells a refusal with this reason:
        // its hint gives way to the sign-in's and the push-back's.
        if let Some(reason) = about.reason
            && let Some(error) = told.body.get_mut("error").and_then(Value::as_object_mut)
        {
            error.insert("code".into(), reason.as_str().into());
            error.insert("reason".into(), reason.as_str().into());
            if !matches!(about.outcome, ExitCode::NoSession | ExitCode::RateLimited)
                && let Some(hint) = hint_for(reason)
            {
                error.insert("hint".into(), hint.into());
            }
        }
        return told;
    }
    let mut answer = laid_out(json, shape, pictures);
    if about.outcome != ExitCode::Ok {
        answer.body = super::status_result(answer.body, about.outcome).body;
        if let Some(hint) = about.reason.and_then(hint_for)
            && let Some(fields) = answer.body.as_object_mut()
        {
            fields.entry("hint").or_insert(Value::String(hint));
        }
    }
    answer
}

/// The hint an agent is told for `reason`, in place of the command's own
/// (`answer::agent_hint`).
fn hint_for(reason: Reason) -> Option<String> {
    super::agent_hint(reason.as_str()).map(str::to_string)
}

/// `pictures` go with the shapes that show them: a document handed back
/// whole, a page of rows, and a post.
fn laid_out(json: Value, shape: &Shape, pictures: Vec<Value>) -> Answer {
    match *shape {
        Shape::Whole if pictures.is_empty() => whole(json),
        Shape::Whole => super::media_document(json, pictures, false, false),
        Shape::Paged {
            rows: Some(rows),
            offset,
            limit,
            brief,
        } => super::paged_object_list(json, rows, offset, limit, brief, true, pictures, false),
        Shape::Paged {
            rows: None,
            offset,
            limit,
            ..
        } => match json {
            Value::Array(items) => super::paged_array(&items, offset, limit, true),
            other => whole(other),
        },
        Shape::Bounded(Bound::Post) => super::media_document(json, pictures, false, true),
        Shape::Bounded(Bound::Changes) => super::changes_result(json),
        Shape::Bounded(Bound::Scan) => super::scan_result(json, &[]),
    }
}

fn whole(body: Value) -> Answer {
    Answer {
        failed: false,
        body,
        whole: None,
        pictures: Vec::new(),
    }
}

/// The `outputSchema` of a tool that answers with the document `D` whole: `D`
/// as [`told`] and [`strip`] hand it to an agent, with the `exit`, `hint` and
/// `warnings` a call may add beside it, or one of the answers any call may get
/// instead, a refusal or a failure (`{exit, error}`) and the question the
/// chat route asks (`confirmation_required`). The protocol has a tool that
/// declares one answer only what it says.
pub fn schema<D: Described>() -> Value {
    let mut told = D::schema();
    // A document that is one of several shapes is each of them as handed.
    let shapes: Vec<&mut Value> = match told.get_mut("anyOf") {
        Some(Value::Array(shapes)) => shapes.iter_mut().collect(),
        _ => vec![&mut told],
    };
    for shape in shapes {
        let Some(fields) = shape.as_object_mut() else {
            continue;
        };
        for key in D::AGENT_DROPS {
            leave_out(fields, key);
        }
        if let Some(Value::Object(properties)) = fields.get_mut("properties") {
            properties.insert("exit".into(), json!({ "type": "string" }));
            properties.insert("hint".into(), json!({ "type": "string" }));
            properties.insert(
                "warnings".into(),
                json!({ "type": "array", "items": { "type": "string" } }),
            );
        }
    }
    json!({
        "type": "object",
        "anyOf": [as_handed(told), failed(), asking()],
    })
}

/// A refusal or a failure (`answer::from_error`, `lib.rs`'s `refusal`).
fn failed() -> Value {
    json!({
        "type": "object",
        "properties": {
            "exit": { "type": "string" },
            "error": {
                "type": "object",
                "properties": {
                    "code": { "type": "string" },
                    "message": { "type": "string" },
                    "hint": { "type": "string" },
                },
                "required": ["code", "message"],
            },
        },
        "required": ["error"],
    })
}

/// The question a call asks in the chat (`lib.rs`, `in_the_chat`).
fn asking() -> Value {
    json!({
        "type": "object",
        "properties": {
            "status": { "const": "confirmation_required" },
            "done": { "const": false },
            "question": { "type": "string" },
            "confirmation": { "type": "string" },
            "expires_at": { "type": "string" },
            "previous": { "type": ["string", "null"] },
        },
        "required": ["status", "done", "question", "confirmation"],
    })
}

/// A document's schema as an agent's answer carries it, at every depth: no
/// `pfp_url`; any string may be `null`, as [`strip`] and every address left
/// out make one; and keys beside the declared ones, which a call adds.
fn as_handed(schema: Value) -> Value {
    let Value::Object(mut fields) = schema else {
        return schema;
    };
    fields.remove("additionalProperties");
    leave_out(&mut fields, PFP_URL);
    let strings = match fields.get("type") {
        Some(Value::String(kind)) => kind == "string",
        Some(Value::Array(kinds)) => kinds.iter().any(|kind| kind == "string"),
        _ => false,
    };
    if strings {
        let mut kinds = match fields.remove("type") {
            Some(Value::Array(kinds)) => kinds,
            Some(kind) => vec![kind],
            None => Vec::new(),
        };
        if !kinds.iter().any(|kind| kind == "null") {
            kinds.push("null".into());
        }
        fields.insert("type".into(), Value::Array(kinds));
        if let Some(Value::Array(words)) = fields.get_mut("enum")
            && !words.contains(&Value::Null)
        {
            words.push(Value::Null);
        }
    }
    if let Some(Value::Object(properties)) = fields.get_mut("properties") {
        for property in properties.values_mut() {
            *property = as_handed(property.take());
        }
    }
    if let Some(items) = fields.get_mut("items") {
        *items = as_handed(items.take());
    }
    if let Some(Value::Array(any)) = fields.get_mut("anyOf") {
        for one in any.iter_mut() {
            *one = as_handed(one.take());
        }
    }
    Value::Object(fields)
}

/// `key` taken out of what an object schema declares and requires.
fn leave_out(fields: &mut serde_json::Map<String, Value>, key: &str) {
    if let Some(Value::Object(properties)) = fields.get_mut("properties") {
        properties.remove(key);
    }
    if let Some(Value::Array(required)) = fields.get_mut("required") {
        required.retain(|name| name != key);
    }
}

/// `value` with every `pfp_url` key taken out, at any depth, every string
/// that is an address on Meta's media hosts made null, and every such
/// address inside a sentence left out ([`without_addresses`]). **For every
/// answer**: no tool can choose a weaker one.
pub fn strip(value: Value) -> Value {
    match value {
        Value::String(text) if on_the_cdn(&text) => Value::Null,
        Value::String(text) if text.contains("://") => Value::String(without_addresses(&text)),
        Value::Array(items) => Value::Array(items.into_iter().map(strip).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .filter(|(key, _)| key != PFP_URL)
                .map(|(key, value)| (key, strip(value)))
                .collect(),
        ),
        other => other,
    }
}

/// `line` with every word in it that is an address on Meta's media hosts
/// left out: for sentences, such as what the engine warned of, not values.
pub fn without_addresses(line: &str) -> String {
    line.split(' ')
        .map(|word| {
            let bare = word.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | '"' | '\''));
            if on_the_cdn(bare) {
                word.replace(bare, "<address>")
            } else {
                word.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `text` is an address on one of [`CDN_HOSTS`].
pub fn on_the_cdn(text: &str) -> bool {
    let Ok(address) = url::Url::parse(text) else {
        return false;
    };
    address.host_str().is_some_and(|host| {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        CDN_HOSTS
            .iter()
            .any(|cdn| host == *cdn || host.ends_with(&format!(".{cdn}")))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_address_on_the_cdn_is_nulled_and_a_pfp_url_removed_at_any_depth() {
        let stripped = strip(json!({
            "pfp_url": "https://x.test/a.jpg",
            "nested": [{"pfp_url": "a", "url": "https://scontent-mad1-1.cdninstagram.com/v/a.jpg?oe=1"}],
            "video": "https://video.xx.fbcdn.net/b.mp4",
            "upper": "https://SCONTENT.CDNINSTAGRAM.COM./c.jpg",
            "fbsbx": "https://lookaside.fbsbx.com/p.jpg",
            "sentence": "could not save https://cdn.fbsbx.com/a.jpg, kept the rest",
            "page": "https://www.instagram.com/p/abc/",
            "own": "https://example.com/my-site",
            "lookalike": "https://cdninstagram.com.evil.test/x",
            "said": "not an address",
        }));
        assert_eq!(
            stripped,
            json!({
                "nested": [{"url": null}],
                "video": null,
                "upper": null,
                "fbsbx": null,
                "sentence": "could not save <address>, kept the rest",
                "page": "https://www.instagram.com/p/abc/",
                "own": "https://example.com/my-site",
                "lookalike": "https://cdninstagram.com.evil.test/x",
                "said": "not an address",
            })
        );
    }

    #[test]
    fn a_warning_keeps_its_words_and_loses_its_addresses() {
        assert_eq!(
            without_addresses(
                "could not save (https://scontent.cdninstagram.com/a.jpg), kept 2 of 3"
            ),
            "could not save (<address>), kept 2 of 3"
        );
        assert_eq!(without_addresses("nothing to hide"), "nothing to hide");
    }

    fn about(outcome: ExitCode, reason: Option<Reason>, carry: Carry) -> Told {
        Told {
            drops: &["storage_path"],
            outcome,
            reason,
            carry,
            name: "probe",
            addresses: Addresses::OwnLinkOnly,
        }
    }

    #[test]
    fn a_document_keeps_no_address_off_instagram_but_its_own_link_unless_it_names_chosen_ones() {
        let json = json!({
            "external_url": "https://example.com/mine",
            "thumb": "https://elsewhere.example/a.jpg",
            "page": "https://www.instagram.com/p/abc/",
            "webhook": {"url": "https://n8n.local/hook"},
        });
        let strict = told(
            json.clone(),
            about(ExitCode::Ok, None, Carry::Beside),
            &Shape::Whole,
        );
        assert_eq!(
            strict.body,
            json!({
                "external_url": "https://example.com/mine",
                "thumb": null,
                "page": "https://www.instagram.com/p/abc/",
                "webhook": {"url": null},
            })
        );
        let chosen = told(
            json.clone(),
            Told {
                addresses: Addresses::Chosen,
                ..about(ExitCode::Ok, None, Carry::Beside)
            },
            &Shape::Whole,
        );
        assert_eq!(chosen.body, json);
    }

    #[test]
    fn a_document_that_ended_otherwise_says_its_exit_beside_it() {
        let told = told(
            json!({"storage_path": "C:/Users/me", "alive": false, "error": {"code": "no_session"}}),
            about(ExitCode::NoSession, None, Carry::Beside),
            &Shape::Whole,
        );
        assert!(!told.failed, "a document is an answer, not a failure");
        assert_eq!(told.body["exit"], "no_session");
        assert!(told.body.get("storage_path").is_none());
        assert_eq!(told.body["error"]["hint"], super::super::SIGN_IN);

        let busy = told_busy();
        assert!(
            busy.body["hint"]
                .as_str()
                .is_some_and(|hint| hint.contains("one runs at a time")),
            "{}",
            busy.body
        );

        // In a cooldown, the reason's own hint, never the push-back's.
        let waited = super::told(
            json!({"done": false}),
            about(
                ExitCode::RateLimited,
                Some(Reason::BudgetWait),
                Carry::Beside,
            ),
            &Shape::Whole,
        );
        assert_eq!(waited.body["exit"], "rate_limited");
        assert!(
            waited.body["hint"]
                .as_str()
                .is_some_and(|hint| hint.contains("request budget")),
            "{}",
            waited.body
        );
    }

    fn told_busy() -> Answer {
        told(
            json!({"done": false}),
            about(ExitCode::Error, Some(Reason::Busy), Carry::Beside),
            &Shape::Whole,
        )
    }

    #[test]
    fn a_document_carried_as_partial_is_the_errors_partial() {
        let told = told(
            json!({"saved": ["a.jpg"], "pfp_url": "https://x/y"}),
            about(ExitCode::Error, Some(Reason::NotAllSaved), Carry::Partial),
            &Shape::Whole,
        );
        assert!(told.failed);
        assert_eq!(told.body["exit"], "error");
        assert_eq!(told.body["error"]["code"], "not_all_saved");
        assert_eq!(told.body["error"]["reason"], "not_all_saved");
        let busy = super::told(
            json!({"done": false}),
            about(ExitCode::Error, Some(Reason::Busy), Carry::Partial),
            &Shape::Whole,
        );
        assert!(
            busy.body["error"]["hint"]
                .as_str()
                .is_some_and(|hint| hint.contains("one runs at a time")),
            "{}",
            busy.body
        );
        assert_eq!(told.body["error"]["partial"], json!({"saved": ["a.jpg"]}));
    }

    #[test]
    fn a_paged_document_is_handed_back_a_page_at_a_time_with_the_rest_held() {
        let rows: Vec<Value> = (0..300).map(|n| json!({"pk": n})).collect();
        let shape = Shape::Paged {
            rows: Some("rows"),
            offset: 0,
            limit: None,
            brief: false,
        };
        let told = told(
            json!({"rows": rows, "of": "me"}),
            about(ExitCode::Ok, None, Carry::Beside),
            &shape,
        );
        assert_eq!(told.body["total"], 300);
        assert_eq!(told.body["of"], "me");
        assert!(told.body["next_offset"].is_u64());
        assert_eq!(told.whole.expect("the rest is held").items.len(), 300);
    }
}
