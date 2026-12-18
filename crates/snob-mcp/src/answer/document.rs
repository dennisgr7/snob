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

use rmcp::ErrorData as McpError;
use rmcp::model::{ContentBlock, ResourceContents};
use serde_json::{Value, json};
use snob_core::doc::Document;
use snob_core::doc::error::Reason;
use snob_core::doc::schema::Described;
use snob_engine::api::Carry;
use snob_engine::foundations::exit::ExitError;

use super::Answer;
use snob_core::outcome::Outcome;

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
    pub outcome: Outcome,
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
    for path in about.drops {
        drop_at(&mut json, &path.split('.').collect::<Vec<_>>());
    }
    let json = match about.addresses {
        Addresses::OwnLinkOnly => super::left_out_everywhere(None, json),
        Addresses::Chosen => json,
    };
    let json = super::cleaned(strip(json));
    if about.outcome != Outcome::Ok && about.carry == Carry::Partial {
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
            if !matches!(about.outcome, Outcome::NoSession | Outcome::RateLimited)
                && let Some(hint) = hint_for(reason)
            {
                error.insert("hint".into(), hint.into());
            }
        }
        return told;
    }
    let mut answer = laid_out(json, shape, pictures);
    if about.outcome != Outcome::Ok {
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
        for path in D::AGENT_DROPS {
            leave_out_at(shape, &path.split('.').collect::<Vec<_>>());
        }
        let Some(fields) = shape.as_object_mut() else {
            continue;
        };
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

/// The key `path` ends in taken out of `json`, the keys before it walked
/// down and every array on the way walked through: `reels.picture` is each
/// reel's `picture` (`Document::AGENT_DROPS`).
fn drop_at(json: &mut Value, path: &[&str]) {
    match (json, path) {
        (Value::Array(items), _) => items.iter_mut().for_each(|item| drop_at(item, path)),
        (Value::Object(fields), [key]) => {
            fields.remove(*key);
        }
        (Value::Object(fields), [key, rest @ ..]) => {
            if let Some(inner) = fields.get_mut(*key) {
                drop_at(inner, rest);
            }
        }
        _ => {}
    }
}

/// [`drop_at`] for a document's schema.
fn leave_out_at(schema: &mut Value, path: &[&str]) {
    let Value::Object(fields) = schema else {
        return;
    };
    if let Some(items) = fields.get_mut("items") {
        return leave_out_at(items, path);
    }
    match path {
        [key] => leave_out(fields, key),
        [key, rest @ ..] => {
            if let Some(Value::Object(properties)) = fields.get_mut("properties")
                && let Some(inner) = properties.get_mut(*key)
            {
                leave_out_at(inner, rest);
            }
        }
        [] => {}
    }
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

/// The keys whose text a person wrote on Instagram or named something with.
/// No word of it is a path on this computer, so one shaped like a path stays
/// as it was written; an address on Meta's media hosts is still left out.
const THEIR_WORDS: [&str; 8] = [
    "artist",
    "biography",
    "caption",
    "category",
    "full_name",
    "location",
    "name",
    "title",
];

/// The key a comment's words are under, and the one beside it that tells a
/// comment from snob's own `text` (a switch of accounts, a purge).
const COMMENT: (&str, &str) = ("text", "author");

/// `value` with every `pfp_url` key taken out, at any depth, every string
/// that is an address on Meta's media hosts made null, and every such
/// address or local filesystem path inside a sentence left out
/// ([`strip_text`]), but for a path-shaped word in a person's own words
/// ([`THEIR_WORDS`]). **For every answer**: no tool can choose a weaker one.
pub fn strip(value: Value) -> Value {
    match value {
        Value::String(text) if on_the_cdn(&text) => Value::Null,
        Value::String(text) => Value::String(strip_text(&text)),
        Value::Array(items) => Value::Array(items.into_iter().map(strip).collect()),
        Value::Object(fields) => {
            let comment = fields.contains_key(COMMENT.1);
            Value::Object(
                fields
                    .into_iter()
                    .filter(|(key, _)| key != PFP_URL)
                    .map(|(key, value)| {
                        let theirs =
                            THEIR_WORDS.contains(&key.as_str()) || (comment && key == COMMENT.0);
                        let value = if theirs {
                            strip_theirs(value)
                        } else {
                            strip(value)
                        };
                        (key, value)
                    })
                    .collect(),
            )
        }
        other => other,
    }
}

/// [`strip`] for what is under one of [`THEIR_WORDS`]: a string of it, or
/// each string of a list of them.
fn strip_theirs(value: Value) -> Value {
    match value {
        Value::String(text) if on_the_cdn(&text) => Value::Null,
        Value::String(text) => Value::String(left_out(&text, false)),
        Value::Array(items) => Value::Array(items.into_iter().map(strip_theirs).collect()),
        other => strip(other),
    }
}

/// The one function every channel that carries text to a model goes through
/// (results, JSON-RPC errors, progress messages, and resources): strips every
/// address on Meta's media hosts and every local filesystem path while
/// preserving whitespace and surrounding punctuation.
pub fn strip_text(text: &str) -> String {
    left_out(text, true)
}

/// `text` without its addresses on Meta's media hosts and, when `paths`,
/// without its local filesystem paths.
fn left_out(text: &str, paths: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let ws = rest
            .char_indices()
            .take_while(|(_, c)| c.is_whitespace())
            .last()
            .map_or(0, |(idx, c)| idx + c.len_utf8());
        if ws > 0 {
            out.push_str(&rest[..ws]);
            at += ws;
            continue;
        }
        let end = rest
            .char_indices()
            .find(|(_, c)| c.is_whitespace())
            .map_or(rest.len(), |(idx, _)| idx);
        let word = &rest[..end];
        let bare = word.trim_matches(|c: char| {
            matches!(
                c,
                '(' | ')' | ',' | ';' | '"' | '\'' | '[' | ']' | '<' | '>'
            )
        });
        let bare = bare.trim_end_matches(':');
        if !bare.is_empty() && on_the_cdn(bare) {
            out.push_str(&word.replace(bare, "<address>"));
        } else if paths && !bare.is_empty() && is_local_path(bare) {
            out.push_str(&word.replace(bare, "<path>"));
        } else {
            out.push_str(word);
        }
        at += end;
    }
    out
}

/// `line` with every word in it that is an address on Meta's media hosts
/// left out: delegates to [`strip_text`] so whitespace of any kind splits
/// words and local paths are never left in sentences either.
pub fn without_addresses(line: &str) -> String {
    strip_text(line)
}

/// Builds a JSON-RPC internal error whose message and optional data pass
/// through [`strip_text`] / [`strip`].
pub fn internal_error(message: impl AsRef<str>, data: Option<Value>) -> McpError {
    McpError::internal_error(strip_text(message.as_ref()), data.map(strip))
}

/// Builds a JSON-RPC invalid-params error whose message and optional data
/// pass through [`strip_text`] / [`strip`].
pub fn invalid_params(message: impl AsRef<str>, data: Option<Value>) -> McpError {
    McpError::invalid_params(strip_text(message.as_ref()), data.map(strip))
}

/// Builds a model-visible text block whose text passes through [`strip_text`].
pub fn text_block(text: impl AsRef<str>) -> ContentBlock {
    ContentBlock::text(strip_text(text.as_ref()))
}

/// A result's JSON as the text block beside it, through [`strip`]: it knows
/// whose words each field holds, where [`text_block`] reads the JSON as one
/// sentence and would cut it at a path-shaped word of a caption.
pub fn body_block(body: &Value) -> ContentBlock {
    ContentBlock::text(strip(body.clone()).to_string())
}

/// Strips addresses and paths from a progress notification's message.
pub fn progress_message(message: impl AsRef<str>) -> String {
    strip_text(message.as_ref())
}

/// Builds a text resource whose body passes through [`strip_text`].
pub fn resource_text(text: impl AsRef<str>, uri: impl Into<String>) -> ResourceContents {
    ResourceContents::text(strip_text(text.as_ref()), uri)
}

/// Top-level Unix directories that identify a local filesystem path when a
/// word begins with one of them.
const UNIX_PATH_ROOTS: [&str; 18] = [
    "/Users/",
    "/home/",
    "/root/",
    "/tmp/",
    "/var/",
    "/private/",
    "/etc/",
    "/opt/",
    "/srv/",
    "/mnt/",
    "/media/",
    "/Volumes/",
    "/Library/",
    "/Applications/",
    "/run/",
    "/proc/",
    "/sys/",
    "/dev/",
];

/// Whether `token` looks like a local filesystem path on Windows, macOS or
/// Linux (or a `file://` URI).
fn is_local_path(token: &str) -> bool {
    if token.starts_with("file://") {
        return true;
    }
    if token.contains("://") {
        return false;
    }
    if token.starts_with(r"\\?\") || token.starts_with(r"\\.\") {
        return true;
    }
    let bytes = token.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        return true;
    }
    if bytes.len() >= 4
        && bytes[0] == b'\\'
        && bytes[1] == b'\\'
        && bytes[2].is_ascii_alphanumeric()
        && token[2..].contains('\\')
    {
        return true;
    }
    if (token.starts_with("~/") || token.starts_with(r"~\")) && token.len() >= 3 {
        return true;
    }
    UNIX_PATH_ROOTS.iter().any(|root| token.starts_with(root))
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

    #[test]
    fn a_local_path_and_an_address_are_left_out_of_any_sentence_a_model_reads() {
        let cdn = "https://scontent.cdninstagram.com/a.jpg";
        for (said, kept) in [
            (
                r"snob could not be run: C:\Users\Ana\AppData\snob.exe: not found".to_string(),
                "snob could not be run: <path>: not found",
            ),
            (
                "failed (/Users/ana/Library/snob/db.sqlite), then stopped".to_string(),
                "failed (<path>), then stopped",
            ),
            (
                "read /home/ana/.config/snob\nand ~/Downloads/x.jpg".to_string(),
                "read <path>\nand <path>",
            ),
            (
                format!("saved {cdn}\tto \"file:///tmp/a.jpg\""),
                "saved <address>\tto \"<path>\"",
            ),
            (
                r"\\?\C:\Users\Ana and \\host\share\a.txt".to_string(),
                "<path> and <path>",
            ),
            (
                "an account at /an/odd/place and https://example.com/a/b stay".to_string(),
                "an account at /an/odd/place and https://example.com/a/b stay",
            ),
        ] {
            assert_eq!(strip_text(&said), kept);
        }
    }

    #[test]
    fn a_persons_words_keep_a_word_shaped_like_a_path_and_snobs_own_do_not() {
        let cdn = "https://scontent.cdninstagram.com/a.jpg";
        let theirs = format!("cd ~/projects && ls /tmp/x, see {cdn}");
        let kept = "cd ~/projects && ls /tmp/x, see <address>";
        let body = json!({
            "caption": theirs,
            "biography": "/home/ana is where the heart is",
            "full_name": "C:/Users",
            "title": cdn,
            "highlights": [{ "title": "~/trips" }],
            "comments": [{
                "author": "someone",
                "text": "mine is at /etc/hosts",
                "shown_replies": [{ "author": "other", "text": "~/same" }],
            }],
            "text": "Removed /home/ana/.local/share/snob-ig",
            "error": { "message": r"could not read C:\Users\Ana\snob.db" },
        });
        let stripped = json!({
            "caption": kept,
            "biography": "/home/ana is where the heart is",
            "full_name": "C:/Users",
            "title": null,
            "highlights": [{ "title": "~/trips" }],
            "comments": [{
                "author": "someone",
                "text": "mine is at /etc/hosts",
                "shown_replies": [{ "author": "other", "text": "~/same" }],
            }],
            "text": "Removed <path>",
            "error": { "message": "could not read <path>" },
        });
        assert_eq!(strip(body.clone()), stripped);
        assert_eq!(
            strip(stripped.clone()),
            stripped,
            "said twice, it is the same"
        );

        let ContentBlock::Text(block) = body_block(&body) else {
            panic!("not text");
        };
        let read: Value = serde_json::from_str(&block.text).expect("still JSON");
        assert_eq!(read, stripped);
    }

    #[test]
    fn every_builder_of_a_channel_to_the_model_strips_what_it_says() {
        let said = r"at C:\Users\Ana\x.db and https://video.xx.fbcdn.net/b.mp4";
        let left = "at <path> and <address>";
        assert_eq!(internal_error(said, None).message, left);
        assert_eq!(invalid_params(said, None).message, left);
        let data = internal_error("x", Some(json!({ "in": said }))).data;
        assert_eq!(data, Some(json!({ "in": left })));
        assert_eq!(progress_message(said), left);
        let ContentBlock::Text(block) = text_block(said) else {
            panic!("not text");
        };
        assert_eq!(block.text, left);
        let ResourceContents::TextResourceContents { text, uri, .. } =
            resource_text(said, "ui://snob/card/x")
        else {
            panic!("not text");
        };
        assert_eq!((text.as_str(), uri.as_str()), (left, "ui://snob/card/x"));
    }

    /// The tray and the feed, their addresses on Meta's CDN as Instagram
    /// hands them: none reaches an agent, nor a ring's `picture` key, at
    /// any depth of the answer or its schema.
    #[test]
    fn the_tray_and_the_feed_reach_an_agent_without_their_cdn_addresses() {
        use snob_core::doc::home::{self, HomeFeed, StoriesTray};

        const CDN: &str = "https://scontent-mad1-1.cdninstagram.com/v/t51.2885-15/";
        fn on_the_cdn(value: Value) -> Value {
            let text = value.to_string().replace("https://cdn.example/", CDN);
            serde_json::from_str(&text).unwrap()
        }
        fn handed(json: Value, drops: &'static [&'static str]) -> String {
            let about = Told {
                drops,
                ..about(Outcome::Ok, None, Carry::Beside)
            };
            told(json, about, &Shape::Whole).body.to_string()
        }

        let tray = on_the_cdn(home::stories_tray().to_json());
        assert!(tray.to_string().contains(CDN), "{tray}");
        let body = handed(tray, StoriesTray::AGENT_DROPS);
        assert!(
            !body.contains("cdninstagram") && !body.contains("picture"),
            "{body}"
        );
        assert!(body.contains("\"username\":\"someone\""), "{body}");
        let declared = schema::<StoriesTray>().to_string();
        assert!(!declared.contains("picture"), "{declared}");

        let feed = on_the_cdn(home::home_feed().to_json());
        assert!(feed.to_string().contains(CDN), "{feed}");
        let body = handed(feed, HomeFeed::AGENT_DROPS);
        assert!(!body.contains("cdninstagram"), "{body}");
        assert!(body.contains("/reel/"), "the post's own link stays: {body}");
    }

    fn about(outcome: Outcome, reason: Option<Reason>, carry: Carry) -> Told {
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
            about(Outcome::Ok, None, Carry::Beside),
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
                ..about(Outcome::Ok, None, Carry::Beside)
            },
            &Shape::Whole,
        );
        assert_eq!(chosen.body, json);
    }

    #[test]
    fn a_document_that_ended_otherwise_says_its_exit_beside_it() {
        let told = told(
            json!({"storage_path": "C:/Users/me", "alive": false, "error": {"code": "no_session"}}),
            about(Outcome::NoSession, None, Carry::Beside),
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
                Outcome::RateLimited,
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
            about(Outcome::Error, Some(Reason::Busy), Carry::Beside),
            &Shape::Whole,
        )
    }

    #[test]
    fn a_document_carried_as_partial_is_the_errors_partial() {
        let told = told(
            json!({"saved": ["a.jpg"], "pfp_url": "https://x/y"}),
            about(Outcome::Error, Some(Reason::NotAllSaved), Carry::Partial),
            &Shape::Whole,
        );
        assert!(told.failed);
        assert_eq!(told.body["exit"], "error");
        assert_eq!(told.body["error"]["code"], "not_all_saved");
        assert_eq!(told.body["error"]["reason"], "not_all_saved");
        let busy = super::told(
            json!({"done": false}),
            about(Outcome::Error, Some(Reason::Busy), Carry::Partial),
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
            about(Outcome::Ok, None, Carry::Beside),
            &shape,
        );
        assert_eq!(told.body["total"], 300);
        assert_eq!(told.body["of"], "me");
        assert!(told.body["next_offset"].is_u64());
        assert_eq!(told.whole.expect("the rest is held").items.len(), 300);
    }
}
