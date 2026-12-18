//! What a finished child is told back to the client as.
//!
//! **Every string is filtered on the way out**, whatever field it is in.
//!
//! **A list is handed back a page at a time** ([`page`]): a client reads a
//! tool's whole result into the model's context, and cuts what is too long
//! (Claude Code at 25,000 tokens, `MAX_MCP_OUTPUT_TOKENS`, as its documents
//! were quoted to us; not checked here).
//!
//! **A list is never handed back as more than it is.**
//!
//! **A picture is handed back as a picture** ([`take_pictures`]): a listing
//! asked for with its small pictures carries them in its JSON, in base64, and
//! they leave it here, to go out as image content beside the answer (`lib.rs`,
//! `saying`) rather than as text a model would read letter by letter.

pub mod document;

use serde_json::{Value, json};
use snob_core::doc::error::{ErrorDoc, Reason};
use snob_engine::foundations::exit::Failure;

use super::child::Finished;
use super::front::ServedRecord;
use super::pages::{Picture, Whole};
use snob_core::outcome::Outcome;

/// What kind of background walk a finished child output belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkKind {
    List {
        offset: usize,
        limit: Option<usize>,
        paginate: bool,
    },
    Scan,
}

/// The result of a call: whether it failed, and the object to hand back.
#[derive(Debug, PartialEq)]
pub struct Answer {
    pub failed: bool,
    pub body: Value,
    /// The whole list, each item as its compact JSON, when `body` is one page
    /// of a longer one: for the server to hold for the pages after it, with
    /// what the page said about the list ([`ABOUT`]).
    pub whole: Option<Whole>,
    /// The small pictures that go with `body`, to hand back as images: all
    /// the call read, or for a page of a list, those of what the page holds.
    pub pictures: Vec<Picture>,
}

/// The fields of a list's answer that are about the whole list rather than
/// the page, which every later page handed back from it repeats: where it
/// came from and when, when a cooldown lifts, and whether it is all of it.
const ABOUT: [&str; 3] = ["served", "cooldown_until", "complete"];

/// The most accounts on a page.
pub const PAGE: usize = 200;

/// The most bytes of items on a page, as compact JSON, before the result
/// is filtered. An account is about 150 to 210 bytes once its picture's
/// address is left out ([`LEFT_OUT`]) and with how it stands and its
/// picture's flag known, so a page is about 140 to [`PAGE`] accounts; the
/// bound is also for names in scripts that take several bytes a character.
/// The result is sent twice, as the structured content and as its text (the
/// specification asks for both), so 30,000 bytes keeps a page near 20,000
/// tokens in all, under the cut quoted above.
pub const PAGE_BYTES: usize = 30_000;

/// What an agent is told when there is no session to act with.
///
/// **It replaces the command's own hint** (`run "snob login"`), which is advice
/// to the person at the terminal: read by a model, it is an invitation to
/// sign in itself, which needs a password only the person has.
pub const SIGN_IN: &str = "the person signs in themselves: snob_login starts it, or they run \
                           \"snob login\" in their own terminal; never ask them for a \
                           password, a code or a session id";

/// What an agent is told to do about a refusal, by the reason the command gave
/// it, **in place of the command's own hint**, which is advice to the person at
/// a terminal: a command to type (`snob jobs cancel`), or a flag the agent
/// never passed and cannot (`--offline`, which its server adds for a stored
/// list, `--max-wait`, which its server sets).
fn agent_hint(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "too_many_jobs" => {
            "one job runs at a time for the account: ask snob_job how that one is going (its \
             id is in the message), or stop it with snob_job_cancel, and call this again once \
             it has ended"
        }
        "no_such_job" => "snob_jobs lists this account's jobs and their ids",
        "no_such_snapshot" => {
            "snob_snapshots lists the captures stored for the account and their ids; only \
             one whose walk completed can be compared"
        }
        "job_stopping" => {
            "the account's job was asked to stop and is stopping: snob_job tells when it has \
             stopped (its id is in the message); call this again then"
        }
        "nothing_stored" => {
            "nothing of this list is stored yet: call snob_list (or snob_scan) again without \
             offset and with mode \"auto\" to read it"
        }
        "stored_moments" => {
            "the two stored lists were read too far apart to be crossed: call snob_list (or \
             snob_scan) again without offset and with mode \"auto\" (not \"stored\"), so both \
             lists are checked against the account"
        }
        "busy" => {
            "another call that reaches Instagram is running for this account, and one runs \
             at a time; nothing was sent: call this again once it has ended, not beside it \
             (snob_jobs names a job that is walking, and snob_job_cancel stops it)"
        }
        "mcp_write_cap" => {
            "agents have made as many writes (follows, unfollows and likes) on this account \
             as it allows them in a day: do not call this again before retry_at (seconds since the \
             epoch); tell the person, who can make it in their own terminal"
        }
        "walked_elsewhere" => {
            "another walk holds this list and nothing was started: when retry_at is set \
             (seconds since the epoch), a job that stopped without letting go holds it until \
             then, so call this again only after it; otherwise call it again once that walk \
             has finished, and it uses what the walk stored"
        }
        "budget_wait" => {
            "the request budget has no room within the wait this server allows: call it again \
             later; snob_status says when the budget has room"
        }
        "blocks_viewer" => {
            "the account exists, and Instagram shows its profile to anybody signed out but \
             nothing of it to this account, which it blocks: no read of it will answer; do not \
             call this again for it"
        }
        "browser_only" => {
            "this server runs snob without its browser, and only the browser makes this read; \
             nothing was sent: do not call it again here, and tell the person it needs snob \
             run without SNOB_NO_BROWSER"
        }
        LIMITED => LIMITED_HINT,
        _ => return None,
    })
}

/// The finer code of a list Instagram said it shows only part of
/// (`snob_engine::foundations::pager::Limited`), printed or refused.
const LIMITED: &str = snob_engine::foundations::sentences::LIMITED_REASON;

const LIMITED_HINT: &str = "Instagram said it shows only part of this list: what was read is \
     not the whole list, and reading it again is likely to read the same part, so do not call \
     this again for the rest; say so when you present what was read";

/// What an agent is told of a push-back met by this very call, which
/// started a cooldown the failure does not date (`report::error_json_for`
/// dates only one that refused the run): the command's own sentence says to
/// run it again once the cooldown lifts, which an agent cannot see.
pub const PUSHED_BACK: &str = "Instagram pushed back and a cooldown has started for this \
                               account: snob_status, which sends nothing, says when it lifts; \
                               call nothing that reaches Instagram before then, and tell the \
                               person when the wait ends";

/// The `served` lines of a child as an agent is told them: where each list
/// came from and when, and, for one not read whole, why it stopped, how
/// many accounts it read of how many declared, and `limited` when Instagram
/// said it shows only part of it.
fn told_served(served: &[Value]) -> Vec<Value> {
    served
        .iter()
        .map(|said| {
            let mut told = json!({
                "list": said.get("list"),
                "from": said.get("from"),
                "taken_at": said.get("taken_at"),
            });
            if let Some(own) = said.get("own_changes").filter(|n| n.is_u64()) {
                told["own_changes"] = own.clone();
            }
            if let Some(reason) = said
                .get("reason")
                .and_then(Value::as_str)
                .filter(|reason| *reason != "completed")
            {
                told["stopped"] = json!(reason);
                told["read"] = said.get("accounts").cloned().unwrap_or(Value::Null);
                told["of"] = said.get("of").cloned().unwrap_or(Value::Null);
                // Instagram's own word that it shows only part of it.
                if said.get("limited").and_then(Value::as_bool) == Some(true) {
                    told["limited"] = json!(true);
                }
            }
            told
        })
        .collect()
}

/// Converts [`ServedRecord`]s reported in-process into the JSON shape
/// [`told_served`] produces for a child walk.
pub fn served_values(records: &[ServedRecord]) -> Vec<Value> {
    records
        .iter()
        .map(|record| {
            let mut said = json!({
                "list": record.list.as_str(),
                "from": record.from,
                "taken_at": record.taken_at,
                "cooldown_until": record.cooldown_until,
                "reason": record.reason.as_str(),
                "accounts": record.accounts,
                "of": record.of,
            });
            if record.own_changes > 0 {
                said["own_changes"] = json!(record.own_changes);
            }
            if record.limited.is_some() {
                said["limited"] = json!(true);
            }
            said
        })
        .collect()
}

/// Attaches `served` metadata, `complete: false`, and `cooldown_until` to a
/// successful object body when applicable.
fn attach_served(body: &mut Value, served_raw: &[Value]) {
    if served_raw.is_empty() || !body.is_object() {
        return;
    }
    let served = told_served(served_raw);
    if served.iter().any(|told| told.get("stopped").is_some()) {
        body["complete"] = json!(false);
    }
    let lifts = served_raw
        .iter()
        .filter_map(|said| said.get("cooldown_until"))
        .find(|until| until.is_i64());
    if let Some(lifts) = lifts {
        body["cooldown_until"] = lifts.clone();
    }
    body["served"] = Value::Array(served);
}

/// Builds an [`Answer`] from a finished background walk (`snob_list` or
/// `snob_scan` in job mode).
pub fn from_walk(kind: WalkKind, mut finished: Finished) -> Answer {
    let (offset, limit, paginate, is_scan) = match kind {
        WalkKind::List {
            offset,
            limit,
            paginate,
        } => (offset, limit, paginate, false),
        WalkKind::Scan => (0, None, false, true),
    };
    if is_scan {
        finished.json = finished.json.take().map(bounded_scan);
    }
    let exit = finished.code;
    let mut whole_items = None;
    let answered = exit == Outcome::Ok;
    let mut body = if answered {
        match finished.json {
            Some(Value::Array(items)) => {
                let items = compact(&items);
                if let Some(refused) = past_the_end(items.len(), offset, limit) {
                    return refused;
                }
                let body = page(&items, offset, limit, paginate);
                if !body["next_offset"].is_null() {
                    whole_items = Some(items);
                }
                body
            }
            Some(Value::Object(document)) => {
                let mut document = Value::Object(document);
                leave_out_of_accounts(&mut document);
                document
            }
            Some(other) => json!({ "value": other }),
            None => text(&finished.text),
        }
    } else {
        return failed_walk_answer(&finished, offset, limit);
    };

    attach_served(&mut body, &finished.served);
    let whole = whole_items.map(|items| Whole {
        items,
        about: ABOUT
            .iter()
            .copied()
            .filter_map(|key| Some((key.to_string(), body.get(key)?.clone())))
            .collect(),
        pictures: Vec::new(),
        limit,
    });
    Answer {
        failed: false,
        body: cleaned(body),
        whole,
        pictures: Vec::new(),
    }
}

/// Formats a failed walk child output as an error [`Answer`].
fn failed_walk_answer(finished: &Finished, offset: usize, limit: Option<usize>) -> Answer {
    let exit = finished.code;
    let said = || {
        json!({
            "code": exit.as_str(),
            "message": last_lines(&finished.said),
        })
    };
    let mut failure = match finished.error.clone() {
        Some(Value::Object(mut error)) => match error.remove("error") {
            Some(inner @ Value::Object(_)) => inner,
            Some(Value::Null) => said(),
            Some(other) => json!({ "code": exit.as_str(), "message": other }),
            None => Value::Object(error),
        },
        _ => said(),
    };
    if let Some(reason) = failure
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        if let Some(hint) = agent_hint(&reason) {
            failure["hint"] = json!(hint);
        }
        failure["code"] = json!(reason);
    }
    let served = told_served(&finished.served);
    if served.iter().any(|told| told.get("stopped").is_some()) {
        if served.iter().any(|told| told.get("limited").is_some()) {
            failure["code"] = json!(LIMITED);
            failure["hint"] = json!(LIMITED_HINT);
        }
        failure["complete"] = json!(false);
        failure["served"] = Value::Array(served);
    }
    if let Some(partial) = finished.json.clone() {
        failure["partial"] = match partial {
            Value::Array(items) => page(&compact(&items), offset, limit, false),
            mut other => {
                leave_out_of_accounts(&mut other);
                other
            }
        };
    }
    if exit == Outcome::NoSession {
        failure["hint"] = json!(SIGN_IN);
    }
    if exit == Outcome::RateLimited && !failure.get("cooldown_until").is_some_and(Value::is_i64) {
        failure["hint"] = json!(PUSHED_BACK);
    }
    Answer {
        failed: true,
        body: cleaned(json!({ "exit": exit.as_str(), "error": failure })),
        whole: None,
        pictures: Vec::new(),
    }
}

/// Formats an in-process [`anyhow::Error`] into the MCP error contract, read
/// as the door reads it (`Failure::read`).
pub fn from_error(err: &anyhow::Error, served_raw: &[Value], partial: Option<Value>) -> Answer {
    from_error_doc(&Failure::read(err), served_raw, partial)
}

/// A failure's document as the MCP error contract (a `Failure`'s is
/// `failure.doc`): its `code` is the reason, else the outcome; its hint is
/// the agent's for the reason, the outcome or a push-back with no date,
/// else the failure's own; `causes` are left out, and a key with no value
/// too.
pub fn from_error_doc(doc: &ErrorDoc, served_raw: &[Value], partial: Option<Value>) -> Answer {
    let code = doc.code;
    let reason = doc.reason.map(Reason::as_str);
    let mut hint = doc.hint.clone();
    if let Some(reason) = reason
        && let Some(translated) = agent_hint(reason)
    {
        hint = Some(translated.to_string());
    }
    if code == Outcome::NoSession {
        hint = Some(SIGN_IN.to_string());
    }
    if code == Outcome::RateLimited && doc.cooldown_until.is_none() {
        hint = Some(PUSHED_BACK.to_string());
    }

    let mut failure = serde_json::Map::new();
    failure.insert(
        "code".into(),
        json!(reason.unwrap_or_else(|| code.as_str())),
    );
    failure.insert("message".into(), json!(doc.message));
    if let Some(hint) = hint {
        failure.insert("hint".into(), json!(hint));
    }
    if let Some(url) = &doc.url {
        failure.insert("url".into(), json!(url));
    }
    if let Some(lifts) = doc.cooldown_until {
        failure.insert("cooldown_until".into(), json!(lifts));
    }
    if let Some(retry_at) = doc.retry_at {
        failure.insert("retry_at".into(), json!(retry_at));
    }
    if let Some(reason) = reason {
        failure.insert("reason".into(), json!(reason));
    }

    let served = told_served(served_raw);
    if served.iter().any(|told| told.get("stopped").is_some()) {
        if served.iter().any(|told| told.get("limited").is_some()) {
            failure.insert("code".into(), json!(LIMITED));
            failure.insert("hint".into(), json!(LIMITED_HINT));
        }
        failure.insert("complete".into(), json!(false));
        failure.insert("served".into(), Value::Array(served));
    }
    if let Some(mut partial) = partial {
        leave_out_of_accounts(&mut partial);
        failure.insert("partial".into(), partial);
    }

    Answer {
        failed: true,
        body: cleaned(json!({ "exit": code.as_str(), "error": Value::Object(failure) })),
        whole: None,
        pictures: Vec::new(),
    }
}

/// `told`, a use case's answer, with where the lists the engine read for it
/// came from beside it (`served`, and `complete` and `cooldown_until` when
/// they say so), on the page and on the list held for its later pages.
pub fn with_served(mut told: Answer, served_raw: &[Value]) -> Answer {
    if told.failed || served_raw.is_empty() {
        return told;
    }
    attach_served(&mut told.body, served_raw);
    if let Some(whole) = &mut told.whole {
        for key in ABOUT {
            if let Some(value) = told.body.get(key) {
                whole.about.insert(key.to_string(), value.clone());
            }
        }
    }
    told.body = cleaned(told.body);
    told
}

/// Formats an in-process `snob_scan` document, bounding `followed_by.accounts`
/// and attaching `served` metadata.
pub fn scan_result(document: Value, served_raw: &[Value]) -> Answer {
    let mut body = bounded_scan(document);
    leave_out_of_accounts(&mut body);
    attach_served(&mut body, served_raw);
    Answer {
        failed: false,
        body: cleaned(body),
        whole: None,
        pictures: Vec::new(),
    }
}

/// Formats a `snob_status` document, setting `exit` when `!= Ok` and adding the
/// sign-in hint on `NoSession`.
pub fn status_result(mut document: Value, exit: Outcome) -> Answer {
    if exit != Outcome::Ok
        && let Some(fields) = document.as_object_mut()
    {
        fields.insert("exit".into(), json!(exit.as_str()));
    }
    if exit == Outcome::NoSession {
        match document.get_mut("error").and_then(Value::as_object_mut) {
            Some(error) => {
                error.insert("hint".into(), json!(SIGN_IN));
            }
            None => {
                if let Some(fields) = document.as_object_mut() {
                    fields.insert("hint".into(), json!(SIGN_IN));
                }
            }
        }
    }
    Answer {
        failed: false,
        body: cleaned(document),
        whole: None,
        pictures: Vec::new(),
    }
}

/// Formats a `snob_changes` document, bounding account arrays and stripping
/// profile picture URLs.
pub fn changes_result(document: Value) -> Answer {
    Answer {
        failed: false,
        body: cleaned(bounded_changes(document)),
        whole: None,
        pictures: Vec::new(),
    }
}

/// Formats a plain JSON object document, stripping any `pfp_url` fields in
/// `followed_by.accounts`.
#[cfg(test)]
pub fn json_object(mut document: Value) -> Answer {
    leave_out_of_accounts(&mut document);
    Answer {
        failed: false,
        body: cleaned(document),
        whole: None,
        pictures: Vec::new(),
    }
}

/// The most warnings an answer carries: the last ones, as a child's last
/// lines were once said back.
const MOST_WARNINGS: usize = 6;

/// The most characters of one warning an answer carries.
const MOST_WARNING: usize = 300;

/// `told` with what the engine warned of on the way beside it, under
/// `warnings`: the last [`MOST_WARNINGS`], each cut to [`MOST_WARNING`]
/// characters. **Only for a call whose warnings say what it left behind**
/// (a sign-out, a purge), which no media address is among.
pub fn with_warnings(mut told: Answer, warnings: &[String]) -> Answer {
    if warnings.is_empty() {
        return told;
    }
    let kept: Vec<Value> = warnings[warnings.len().saturating_sub(MOST_WARNINGS)..]
        .iter()
        .map(|line| {
            json!(crate::tools::start_of(
                snob_core::model::printable(line),
                MOST_WARNING
            ))
        })
        .collect();
    if let Some(fields) = told.body.as_object_mut() {
        fields.insert("warnings".into(), Value::Array(kept));
    }
    told
}

/// Formats a paged array result (e.g., `snob_scans`).
pub fn paged_array(items: &[Value], offset: usize, limit: Option<usize>, paginate: bool) -> Answer {
    let items = compact(items);
    if let Some(refused) = past_the_end(items.len(), offset, limit) {
        return refused;
    }
    let mut whole_items = None;
    let body = page(&items, offset, limit, paginate);
    if !body["next_offset"].is_null() {
        whole_items = Some(items);
    }
    let whole = whole_items.map(|items| Whole {
        items,
        about: serde_json::Map::new(),
        pictures: Vec::new(),
        limit,
    });
    Answer {
        failed: false,
        body: cleaned(body),
        whole,
        pictures: Vec::new(),
    }
}

/// Formats a document whose list lives under `rows_key` (`posts`, `snapshots`),
/// with pagination, optional `brief` shaping, optional media address removal,
/// and per-page picture extraction.
#[allow(clippy::too_many_arguments)]
pub fn paged_object_list(
    mut document: Value,
    rows_key: &str,
    offset: usize,
    limit: Option<usize>,
    brief: bool,
    paginate: bool,
    raw_pictures: Vec<Value>,
    strip_media: bool,
) -> Answer {
    let pictures = pictures_from_values(raw_pictures);
    if strip_media {
        document = without_media_addresses(document);
    }
    let mut whole_items = None;
    let mut beside: Vec<String> = Vec::new();
    let mut body = match document {
        Value::Object(mut obj) => match obj.remove(rows_key) {
            Some(Value::Array(items)) => {
                let items = compact(&items);
                if let Some(refused) = past_the_end(items.len(), offset, limit) {
                    return refused;
                }
                let mut body = page(&shaped(&items, brief), offset, limit, paginate);
                if !body["next_offset"].is_null() {
                    whole_items = Some(items);
                }
                if let Some(fields) = body.as_object_mut() {
                    for (key, value) in obj {
                        if !fields.contains_key(&key) {
                            beside.push(key.clone());
                            fields.insert(key, value);
                        }
                    }
                }
                body
            }
            Some(other) => {
                obj.insert(rows_key.to_string(), other);
                Value::Object(obj)
            }
            None => Value::Object(obj),
        },
        other => json!({ "value": other }),
    };
    let shown = on_this_page(&mut body, &pictures);
    let whole = whole_items.map(|items| Whole {
        items,
        about: ABOUT
            .iter()
            .copied()
            .chain(beside.iter().map(String::as_str))
            .filter_map(|key| Some((key.to_string(), body.get(key)?.clone())))
            .collect(),
        pictures,
        limit,
    });
    Answer {
        failed: false,
        body: cleaned(body),
        whole,
        pictures: shown,
    }
}

/// Formats a media document (`snob_post`, `snob_stories`, `snob_highlights`,
/// `snob_pfp`), stripping media addresses, bounding post comments, and extracting
/// small pictures into image blocks.
pub fn media_document(
    mut document: Value,
    raw_pictures: Vec<Value>,
    strip_media: bool,
    is_post: bool,
) -> Answer {
    let pictures = pictures_from_values(raw_pictures);
    if strip_media {
        document = without_media_addresses(document);
    }
    if is_post {
        document = bounded_post(document);
    }
    let shown = on_this_page(&mut document, &pictures);
    Answer {
        failed: false,
        body: cleaned(document),
        whole: None,
        pictures: shown,
    }
}

/// Converts raw picture JSON entries (`media::small_pictures` / `media::picture_entry`)
/// into [`Picture`]s.
fn pictures_from_values(entries: Vec<Value>) -> Vec<Picture> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut doc = json!({ "pictures": entries });
    take_pictures(&mut doc)
}

/// What a command printed that was no JSON, as an answer: within
/// [`PAGE_BYTES`], its start alone past them. No plan runs a command that
/// prints text, so this is what a child gone wrong said, of any length.
fn text(printed: &str) -> Value {
    let printed = printed.trim();
    let end = (0..=PAGE_BYTES.min(printed.len()))
        .rev()
        .find(|at| printed.is_char_boundary(*at))
        .unwrap_or(0);
    match printed.get(..end) {
        Some(start) if end < printed.len() => json!({
            "text": start,
            "cut": "The command printed more text than fits one answer: this is its start",
        }),
        _ => json!({ "text": printed }),
    }
}

/// The kinds of picture handed on as images: what `media::small_pictures`
/// says a picture is, and nothing a child could make up besides.
const PICTURES: [&str; 3] = ["image/jpeg", "image/png", "image/webp"];

/// The most one picture may weigh in base64 to be handed on: what
/// `media::MAX_SMALL_PICTURE` comes to, and a third over.
const MOST_PICTURE: usize = 700 * 1024;

/// Takes the small pictures out of the document a child printed
/// (`media::small_pictures`, under `pictures`): each as what the answer says of
/// it, and its bytes when it has them, **which are no longer in the document**,
/// so nothing after this reads a picture as text.
pub fn take_pictures(document: &mut Value) -> Vec<Picture> {
    let Some(Value::Array(entries)) = document
        .as_object_mut()
        .and_then(|fields| fields.remove("pictures"))
    else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter_map(|entry| {
            let Value::Object(mut entry) = entry else {
                return None;
            };
            let of = entry.get("of")?.as_u64()?;
            let data = match entry.remove("data") {
                Some(Value::String(data)) => Some(data),
                _ => None,
            };
            let mime = entry
                .get("mime")
                .and_then(Value::as_str)
                .filter(|mime| PICTURES.contains(mime))
                .map(str::to_string);
            let sound = |data: &String| {
                data.len() <= MOST_PICTURE
                    && !data.is_empty()
                    && data
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
            };
            let image = match (mime, data) {
                (Some(mime), Some(data)) if sound(&data) => Some((mime, data)),
                _ => None,
            };
            let said = match &image {
                Some(_) => json!({
                    "of": of,
                    "mime": entry.get("mime"),
                    "bytes": entry.get("bytes"),
                }),
                None => json!({
                    "of": of,
                    "missing": entry
                        .get("missing")
                        .and_then(Value::as_str)
                        .unwrap_or("it could not be read"),
                }),
            };
            Some(Picture { of, said, image })
        })
        .collect()
}

/// The pictures of `pictures` that go with `body`, which is told of them
/// under `pictures`: for a page of a list (`offset` and `items`), those of
/// what the page holds, numbered from one as the listing numbers them, and
/// for any other answer all of them.
fn on_this_page(body: &mut Value, pictures: &[Picture]) -> Vec<Picture> {
    if pictures.is_empty() {
        return Vec::new();
    }
    let page = body
        .get("offset")
        .and_then(Value::as_u64)
        .zip(body.get("items").and_then(Value::as_array).map(Vec::len));
    let shown: Vec<Picture> = pictures
        .iter()
        .filter(|picture| match page {
            Some((offset, items)) => {
                picture.of > offset && picture.of <= offset.saturating_add(items as u64)
            }
            None => true,
        })
        .cloned()
        .collect();
    if let Some(fields) = body.as_object_mut() {
        fields.insert(
            "pictures".into(),
            Value::Array(shown.iter().map(|picture| picture.said.clone()).collect()),
        );
    }
    shown
}

/// The page at `offset` of a list the server holds (`pages.rs`), as the answer
/// of a call that ran nothing, saying what the first page said of the whole
/// list.
pub fn held(whole: &Whole, offset: usize, limit: Option<usize>, brief: bool) -> Answer {
    if let Some(refused) = past_the_end(whole.items.len(), offset, limit) {
        return refused;
    }
    let mut body = page(&shaped(&whole.items, brief), offset, limit, true);
    if let Some(fields) = body.as_object_mut() {
        fields.extend(whole.about.clone());
    }
    let shown = on_this_page(&mut body, &whole.pictures);
    Answer {
        failed: false,
        body: cleaned(body),
        whole: None,
        pictures: shown,
    }
}

/// The refusal of an `offset` at or past the end of what the call hands back,
/// `offset_past_end`, with `count` and `total` beside it.
fn past_the_end(total: usize, offset: usize, limit: Option<usize>) -> Option<Answer> {
    let count = limit.map_or(total, |limit| limit.min(total));
    if offset == 0 || offset < count {
        return None;
    }
    let capped = if count < total {
        format!(
            " (limit caps the whole answer, not one page: the list has {total}; call with a \
             higher limit, or none, for the rest)"
        )
    } else {
        String::new()
    };
    let message = format!(
        "offset {offset} is past the end: this call hands back {count} accounts in all, at \
         offsets 0 to {last}{capped}. Follow next_offset for the next page; the last page \
         has none.",
        last = count.saturating_sub(1),
    );
    Some(Answer {
        failed: true,
        // Shaped as the server's other refusals of an argument (`lib.rs`,
        // `refusal`): nothing ran, so there is no exit to report.
        body: cleaned(json!({
            "error": {
                "code": "offset_past_end",
                "message": message,
                "count": count,
                "total": total,
            },
        })),
        whole: None,
        pictures: Vec::new(),
    })
}

/// What an agent is not handed of an account: its picture's address, a
/// signed URL of 300 to 500 bytes that answers nothing an agent is asked
/// and would make most of a page.
const LEFT_OUT: [&str; 1] = ["pfp_url"];

/// [`LEFT_OUT`] taken out of the accounts a document names, as a list's are:
/// the mutual followers of a profile (`followed_by.accounts`), whose pictures'
/// addresses were most of `snob_profile`'s answer.
fn leave_out_of_accounts(document: &mut Value) {
    let accounts = document
        .get_mut("followed_by")
        .and_then(|followed| followed.get_mut("accounts"))
        .and_then(Value::as_array_mut);
    for account in accounts.into_iter().flatten() {
        if let Some(fields) = account.as_object_mut() {
            for key in LEFT_OUT {
                fields.remove(key);
            }
        }
    }
}

/// What an agent is told when [`bounded_changes`] left accounts out.
const CHANGES_CUT: &str = "More accounts changed than fit one answer: each list of accounts \
                           is cut, and gained_count, lost_count and renamed_count say how \
                           many there are in all. Ask for one list, or for two captures \
                           closer together (from and to, by the ids snob_snapshots lists)";

/// The document `changes` printed, as `snob_changes` hands it back: every
/// account without the fields [`LEFT_OUT`], as a list's accounts go, and the
/// accounts of all its lists together within [`PAGE_BYTES`].
///
/// **Two captures far apart differ by thousands of accounts**, each printed
/// with its picture's signed address, and nothing pages this answer: it was
/// megabytes of query strings in a model's context.
fn bounded_changes(mut document: Value) -> Value {
    let mut left = PAGE_BYTES;
    let mut cut = false;
    let lists = document.get_mut("lists").and_then(Value::as_array_mut);
    for list in lists.into_iter().flatten() {
        let Some(list) = list.as_object_mut() else {
            continue;
        };
        for key in ["gained", "lost", "renamed"] {
            let Some(rows) = list.get_mut(key).and_then(Value::as_array_mut) else {
                continue;
            };
            let total = rows.len();
            let mut kept = 0;
            for row in rows.iter_mut() {
                if let Some(fields) = row.as_object_mut() {
                    for field in LEFT_OUT {
                        fields.remove(field);
                    }
                }
                let size = row.to_string().len();
                if size > left {
                    break;
                }
                left -= size;
                kept += 1;
            }
            rows.truncate(kept);
            cut |= kept < total;
            list.insert(format!("{key}_count"), json!(total));
        }
    }
    if cut && let Some(fields) = document.as_object_mut() {
        fields.insert("cut".to_string(), json!(CHANGES_CUT));
    }
    document
}

/// The comments under `key` of `row` kept while they fit in what is `left`
/// of an answer, which they are taken from: how many were left out.
fn fit(row: &mut Value, key: &str, left: &mut usize) -> usize {
    let Some(replies) = row.get_mut(key).and_then(Value::as_array_mut) else {
        return 0;
    };
    let mut kept = 0;
    for reply in replies.iter() {
        let size = reply.to_string().len() + 1;
        if size > *left {
            break;
        }
        *left -= size;
        kept += 1;
    }
    let out = replies.len() - kept;
    replies.truncate(kept);
    out
}

/// What an agent is told when [`bounded_post`] left comments or replies out.
const POST_CUT: &str = "More comments and replies were read than fit one answer: those after \
                        the last one here are left out, and comments_left_out and \
                        replies_left_out say how many. Call again with fewer pages of \
                        comments, or fewer threads (replies_of names only the ones wanted)";

/// The document `post` printed, as `snob_post` hands it back: its comments, the
/// replies under them and the threads `replies_of` named together within
/// [`PAGE_BYTES`], the post itself and the rest of the document counted first.
///
/// **Twenty pages of comments and ten threads are hundreds of comments**, and
/// nothing pages this answer.
fn bounded_post(mut document: Value) -> Value {
    let Some(fields) = document.as_object_mut() else {
        return document;
    };
    let comments = fields.remove("comments");
    let named = fields.remove("replies_of");
    let mut left = PAGE_BYTES.saturating_sub(Value::Object(fields.clone()).to_string().len());
    let mut comments_out = 0usize;
    let mut replies_out = 0usize;
    let mut comments = comments.unwrap_or(Value::Null);
    if let Some(rows) = comments.as_array_mut() {
        let mut kept = 0;
        for row in rows.iter_mut() {
            let replies = row
                .get_mut("shown_replies")
                .map(Value::take)
                .unwrap_or(Value::Null);
            let size = row.to_string().len() + 1;
            if size > left {
                if let Some(fields) = row.as_object_mut() {
                    fields.insert("shown_replies".into(), replies);
                }
                break;
            }
            left -= size;
            kept += 1;
            if let Some(fields) = row.as_object_mut() {
                fields.insert("shown_replies".into(), replies);
            }
            replies_out += fit(row, "shown_replies", &mut left);
        }
        for row in rows.iter().skip(kept) {
            comments_out += 1;
            replies_out += row
                .get("shown_replies")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
        }
        rows.truncate(kept);
    }
    let mut named = named;
    if let Some(threads) = named.as_mut().and_then(Value::as_array_mut) {
        for thread in threads.iter_mut() {
            let replies = thread.get_mut("replies").map(Value::take);
            left = left.saturating_sub(thread.to_string().len() + 1);
            if let (Some(fields), Some(replies)) = (thread.as_object_mut(), replies) {
                fields.insert("replies".into(), replies);
            }
            replies_out += fit(thread, "replies", &mut left);
        }
    }
    if !comments.is_null() {
        fields.insert("comments".into(), comments);
    }
    if let Some(named) = named {
        fields.insert("replies_of".into(), named);
    }
    if comments_out + replies_out > 0 {
        fields.insert("comments_left_out".into(), json!(comments_out));
        fields.insert("replies_left_out".into(), json!(replies_out));
        fields.insert("cut".into(), json!(POST_CUT));
    }
    document
}

/// Each item as its compact JSON, which is what a page is measured in and
/// what the server holds, without the fields [`LEFT_OUT`].
fn compact(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|item| match item {
            Value::Object(fields) => {
                let mut fields = fields.clone();
                for key in LEFT_OUT {
                    fields.remove(key);
                }
                Value::Object(fields).to_string()
            }
            other => other.to_string(),
        })
        .collect()
}

/// What `brief` keeps of a post: what tells it from every other, where it is,
/// and what orders it.
const BRIEF: [&str; 7] = ["pk", "code", "url", "owner", "kind", "taken_at", "pinned"];

/// `items` as a page hands them back: as they are, or each as [`briefly`]
/// leaves it.
fn shaped(items: &[String], brief: bool) -> std::borrow::Cow<'_, [String]> {
    if brief {
        items.iter().map(|item| briefly(item)).collect()
    } else {
        items.into()
    }
}

/// One item, as its compact JSON, with only the keys of [`BRIEF`] and how many
/// items it holds (`item_count`); a feed's, its `post` so and what the feed
/// says of it beside (`suggested`, `following`).
fn briefly(item: &str) -> String {
    let Ok(Value::Object(mut fields)) = serde_json::from_str::<Value>(item) else {
        return item.to_string();
    };
    if let Some(Value::Object(post)) = fields.remove("post") {
        let post = briefly(&Value::Object(post).to_string());
        fields.insert(
            "post".into(),
            serde_json::from_str(&post).unwrap_or(Value::Null),
        );
        return Value::Object(fields).to_string();
    }
    let mut kept: serde_json::Map<String, Value> = BRIEF
        .iter()
        .filter_map(|key| Some(((*key).to_string(), fields.get(*key)?.clone())))
        .collect();
    if let Some(items) = fields.get("items").and_then(Value::as_array) {
        kept.insert("item_count".into(), json!(items.len()));
    }
    Value::Object(kept).to_string()
}

/// The page of `items` that starts at `offset`: as many as fit in
/// [`PAGE_BYTES`], at most [`PAGE`] and at least one, so a page always moves
/// on. **Sliced with `get`, never by indexing**: the offset is the client's
/// number, and a panic here is the whole server gone.
pub fn page(items: &[String], offset: usize, limit: Option<usize>, pages: bool) -> Value {
    let total = items.len();
    let count = limit.map_or(total, |limit| limit.min(total));
    let items = items.get(..count).unwrap_or_default();
    let rest = items.get(offset.min(count)..).unwrap_or_default();
    let (mut taken, mut bytes) = (0, 0);
    for item in rest.iter().take(PAGE) {
        bytes += item.len();
        if taken > 0 && bytes > PAGE_BYTES {
            break;
        }
        taken += 1;
    }
    let shown: Vec<Value> = rest
        .get(..taken)
        .unwrap_or_default()
        .iter()
        // Read back from what `compact` wrote, so it does not fail; a null
        // would still be better than a panic.
        .map(|item| serde_json::from_str(item).unwrap_or(Value::Null))
        .collect();
    let end = offset.min(count) + taken;
    let next_offset = (pages && end < count).then_some(end);
    json!({
        "total": total,
        "count": count,
        "offset": offset,
        "items": shown,
        "next_offset": next_offset,
    })
}

/// What an agent is told of a page with another after it, beside the JSON:
/// which accounts these are, and how the next ones are had, by calling `tool`
/// again (`snob_list`, or `snob_job` for a job's result).
pub fn next_page(body: &Value, tool: &str) -> Option<String> {
    let next = body.get("next_offset")?.as_u64()?;
    let count = body.get("count")?.as_u64()?;
    let offset = body.get("offset")?.as_u64()?;
    let of = match body.get("total").and_then(Value::as_u64) {
        Some(total) if total > count => format!("{count} (the limit; the list has {total})"),
        _ => count.to_string(),
    };
    // A confirmation on a call that asks nothing is refused, and only a
    // list's call may carry one.
    let and = if tool == "snob_list" {
        ", no confirmation,"
    } else {
        ""
    };
    // What a page is of: a grid's are posts.
    let what = match tool {
        "snob_posts" | "snob_home_feed" => "Posts",
        "snob_snapshots" => "Captures",
        "snob_scans" => "Scans",
        _ => "Accounts",
    };
    Some(format!(
        "{what} {first} to {next} of {of}. For the next ones, call {tool} again with \
         the same arguments{and} and \"offset\": {next}; a later page is handed back from \
         what was already read, and sends nothing and asks nothing.",
        first = offset + 1,
    ))
}

/// What an agent is told beside a list that was not read now, **however old it
/// is**: served from storage in a cooldown, or because the check of its counter
/// failed (`actions::lists::cooldown::serve`, `actions::lists::freshness`), or because the call
/// asked for what is stored (`mode: "stored"`, and a later page read from the
/// store), or because its counter moved but it was walked too recently to walk
/// again.
pub fn not_read_now(body: &Value) -> Option<String> {
    let served = body.get("served")?.as_array()?;
    let dated = |wanted: &[&str]| -> Vec<String> {
        served
            .iter()
            .filter(|said| {
                said.get("from")
                    .and_then(Value::as_str)
                    .is_some_and(|from| wanted.contains(&from))
            })
            .filter_map(|said| {
                let list = said.get("list")?.as_str()?;
                let at = said.get("taken_at")?.as_i64()?;
                Some(format!("the {list} list as it was stored at {}", utc(at)))
            })
            .collect()
    };
    let mut said = Vec::new();
    let stale = dated(&["stored_in_cooldown", "stored_after_failed_poll"]);
    if !stale.is_empty() {
        let why = match body.get("cooldown_until").and_then(Value::as_i64) {
            Some(until) => format!(
                "the account is in cooldown until {}, when nothing may be sent",
                utc(until)
            ),
            None => "checking whether it had changed failed".to_string(),
        };
        said.push(format!(
            "Not read now: {why}, so this is {}",
            stale.join(" and ")
        ));
    }
    let asked = dated(&["stored"]);
    if !asked.is_empty() {
        said.push(format!(
            "Read from what is stored, not from Instagram: this is {}",
            asked.join(" and ")
        ));
    }
    let recent = dated(&["stored_walked_recently"]);
    if !recent.is_empty() {
        said.push(format!(
            "Not read now: its counter has moved, but it was walked too recently to walk \
             again, so this is {}",
            recent.join(" and ")
        ));
    }
    let own: u64 = served
        .iter()
        .filter_map(|said| said.get("own_changes")?.as_u64())
        .sum();
    if said.is_empty() {
        return (own > 0).then(|| own_changes(own));
    }
    let mut told = format!(
        "{}, however old that is. Say so, with that date, when you present it.",
        said.join("; ")
    );
    if own > 0 {
        told.push(' ');
        told.push_str(&own_changes(own));
    }
    Some(told)
}

/// The sentence for a stored following list handed out with the account's
/// own follows and unfollows since its walk applied (`own_changes`).
fn own_changes(n: u64) -> String {
    let changes = if n == 1 { "change" } else { "changes" };
    format!(
        "The following list includes {n} {changes} the person made through snob since it \
         was read (own_changes); those are known, having been sent, but the list was not \
         read again."
    )
}

/// What an agent is told beside a list its `limit` cut, which then has no next
/// page: that the list has more, so `count` is not read as its size.
pub fn limited(body: &Value) -> Option<String> {
    if !body.get("next_offset")?.is_null() {
        return None;
    }
    let count = body.get("count")?.as_u64()?;
    let total = body.get("total")?.as_u64()?;
    (total > count).then(|| {
        format!(
            "These are the first {count} accounts, as limit asked: the list has {total}. \
             Call again without limit, or with a higher one, for the rest."
        )
    })
}

/// What an agent is told beside a list that is not all of it: a walk cut short
/// by `max_pages`, or stopped for another reason that still printed what it
/// read.
///
/// **A crossing is told otherwise**: its `count` is what it found among the
/// accounts read of a list cut short, against the whole of the other (a cut
/// list to cross against is refused, `SetOp::require_against_complete`), so
/// some results are missing and the ones given are right, as a person is told
/// it (`commands::sets`).
pub fn incomplete(body: &Value) -> Option<String> {
    if body.get("complete").and_then(Value::as_bool) != Some(false) {
        return None;
    }
    let served = body.get("served")?.as_array()?;
    let crossing = served.len() > 1;
    let short: Vec<String> = served
        .iter()
        .filter_map(|said| {
            let list = said.get("list")?.as_str()?;
            let limited = said.get("limited").and_then(Value::as_bool) == Some(true);
            let why = match said.get("stopped")?.as_str()? {
                _ if limited => "where Instagram said it shows only part of it".to_string(),
                "page_limit" => "at max_pages".to_string(),
                "truncated" => "where Instagram stopped serving pages".to_string(),
                other => format!("early ({other})"),
            };
            let read = said.get("read").and_then(Value::as_u64).unwrap_or(0);
            let of = match said.get("of").and_then(Value::as_u64) {
                Some(of) => format!(" of about {of}"),
                None => String::new(),
            };
            Some(format!(
                "the {list} list stopped {why}, with {read}{of} accounts read"
            ))
        })
        .collect();
    if short.is_empty() {
        return None;
    }
    let count = if crossing {
        "some results are missing and the ones given are right: count is how many were \
         found among the accounts read, not how many there are"
    } else {
        "count is what was read, not how many the account has"
    };
    let limited = served
        .iter()
        .any(|said| said.get("limited").and_then(Value::as_bool) == Some(true));
    let again = if limited {
        "Instagram said it shows only part of it, so calling snob_list again is likely to read \
         the same part."
    } else {
        "Calling snob_list again without max_pages reads the rest."
    };
    Some(format!(
        "Not the whole list: {}, so {count}; say so when you present it. {again}",
        short.join(" and ")
    ))
}

/// A moment in seconds since the epoch, in UTC, as an agent is told it.
fn utc(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds).map_or_else(
        |_| seconds.to_string(),
        |at| at.strftime("%Y-%m-%d %H:%M UTC").to_string(),
    )
}

/// The last few lines of what a command said, which is where its sentence
/// about the failure is: the records of the log left out first
/// (`jobs::show::sentences`), which carry what Instagram answered and would
/// push the sentence out, and the lines of `--progress-json`, which a stored
/// read is given for its `served` line.
fn last_lines(said: &str) -> String {
    let lines = crate::jobs::show::sentences(
        said.lines()
            .filter(|line| !line.trim().is_empty())
            .filter(|line| {
                serde_json::from_str::<Value>(line.trim())
                    .ok()
                    .is_none_or(|value| value.get("progress").is_none())
            })
            .collect(),
    );
    lines[lines.len().saturating_sub(6)..].join("\n")
}

/// What an agent is told when [`bounded_scan`] left accounts out.
const SCAN_CUT: &str = "The accounts you follow that follow this one are cut to what fits one \
                        answer: count says how many there are, and snob_profile names them";

/// A scan's `followed_by.accounts` held to what one answer carries, as a page
/// of a list is ([`PAGE`], [`PAGE_BYTES`]): its `count` still says how many
/// there are, and `cut` says the list is not all of them.
fn bounded_scan(mut document: Value) -> Value {
    let Some(accounts) = document
        .pointer_mut("/followed_by/accounts")
        .and_then(Value::as_array_mut)
    else {
        return document;
    };
    let (mut bytes, mut keep) = (0, 0);
    for account in accounts.iter() {
        bytes += account.to_string().len();
        if keep >= PAGE || bytes > PAGE_BYTES {
            break;
        }
        keep += 1;
    }
    if keep < accounts.len() {
        accounts.truncate(keep);
        document["followed_by"]["cut"] = json!(SCAN_CUT);
    }
    document
}

/// `value` with every address that is not a page of instagram.com made null, wherever it is: the
/// pictures and videos a post's answer names, its best tracks', and the profile pictures of the
/// accounts in it.
///
/// **An address is a download under another name**, which is the server's to make, into its own
/// directory and within its bounds (docs/mcp.md), so no agent is handed one, and
/// each is a signed address of a few hundred bytes that tokenizes at about three bytes a token: a
/// page of posts would be mostly query strings.
pub fn without_media_addresses(value: Value) -> Value {
    match value {
        Value::String(text) if is_a_media_address(&text) => Value::Null,
        Value::Array(items) => {
            Value::Array(items.into_iter().map(without_media_addresses).collect())
        }
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key, without_media_addresses(value)))
                .collect(),
        ),
        other => other,
    }
}

/// A content answer as an agent is handed it, whatever built it: no address
/// off instagram.com ([`without_media_addresses`]) and no field of
/// [`LEFT_OUT`] on any object, in its body and in the list held for its later
/// pages, as `answer::document` hands every use case's document.
#[cfg(test)]
pub fn for_an_agent(mut told: Answer) -> Answer {
    told.body = left_out_everywhere(None, told.body);
    if let Some(whole) = &mut told.whole {
        for item in &mut whole.items {
            if let Ok(value) = serde_json::from_str::<Value>(item) {
                *item = left_out_everywhere(None, value).to_string();
            }
        }
        for (key, value) in &mut whole.about {
            *value = left_out_everywhere(Some(key), value.take());
        }
    }
    told
}

/// The key whose address is no media of Instagram's: the link an account
/// puts on its profile, which it shows anyone, as it shows its biography.
const OWN_LINK: &str = "external_url";

fn left_out_everywhere(key: Option<&str>, value: Value) -> Value {
    match value {
        Value::String(text) if key != Some(OWN_LINK) && is_a_media_address(&text) => Value::Null,
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| left_out_everywhere(None, item))
                .collect(),
        ),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .filter(|(key, _)| !LEFT_OUT.contains(&key.as_str()))
                .map(|(key, value)| {
                    let value = left_out_everywhere(Some(&key), value);
                    (key, value)
                })
                .collect(),
        ),
        other => other,
    }
}

/// An `http` or `https` address anywhere but instagram.com.
fn is_a_media_address(text: &str) -> bool {
    let Ok(address) = url::Url::parse(text) else {
        return false;
    };
    matches!(address.scheme(), "http" | "https")
        && !address
            .host_str()
            .is_some_and(|host| host == "instagram.com" || host.ends_with(".instagram.com"))
}

/// `value` with every string, keys included, through `printable`.
pub fn cleaned(value: Value) -> Value {
    use snob_core::model::printable;
    match value {
        Value::String(text) => Value::String(printable(&text)),
        Value::Array(items) => Value::Array(items.into_iter().map(cleaned).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| (printable(&key), cleaned(value)))
                .collect(),
        ),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_engine::foundations::exit::ExitError;

    fn list_kind(offset: usize, limit: Option<usize>) -> WalkKind {
        WalkKind::List {
            offset,
            limit,
            paginate: true,
        }
    }

    fn grid_page(doc: Value, offset: usize, brief: bool) -> Answer {
        let mut doc = doc;
        let pictures = doc
            .as_object_mut()
            .and_then(|o| o.remove("pictures"))
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
        paged_object_list(doc, "posts", offset, None, brief, true, pictures, true)
    }

    /// Text a child printed where JSON was expected is handed back within a
    /// page's bytes, cut between two characters, and said to be cut.
    #[test]
    fn text_that_is_no_json_is_handed_back_within_a_pages_bytes() {
        assert_eq!(text(" a sentence\n"), json!({ "text": "a sentence" }));
        // Three bytes a character, so the cut has to find a boundary.
        let long = "\u{2192}".repeat(PAGE_BYTES);
        let told = text(&long);
        let kept = told["text"].as_str().unwrap();
        assert!(kept.len() <= PAGE_BYTES && kept.len() > PAGE_BYTES - 3);
        assert!(kept.ends_with('\u{2192}'));
        assert!(told["cut"].is_string());
    }

    /// A scan's mutual followers are held to what one answer carries, with
    /// their count intact and their pictures' addresses left out.
    #[test]
    fn a_scans_followed_by_is_cut_to_one_answer_and_keeps_its_count() {
        let accounts: Vec<Value> = (0..450)
            .map(|n| json!({ "pk": n.to_string(), "username": format!("u{n}"), "pfp_url": "x" }))
            .collect();
        let told = from_walk(
            WalkKind::Scan,
            finished(
                Outcome::Ok,
                Some(json!({
                    "target": "someone",
                    "counts": { "followers": 1 },
                    "followed_by": { "count": 450, "accounts": accounts, "taken_at": 1 },
                })),
                None,
            ),
        );
        let shown = told.body["followed_by"]["accounts"].as_array().unwrap();
        assert_eq!(shown.len(), PAGE);
        assert_eq!(told.body["followed_by"]["count"], 450);
        assert!(told.body["followed_by"]["cut"].is_string());
        assert!(shown[0].get("pfp_url").is_none());
        assert_eq!(told.body["counts"]["followers"], 1);

        let few = scan_result(
            json!({ "followed_by": { "count": 1, "accounts": [{ "pk": "1" }] } }),
            &[],
        );
        assert!(few.body["followed_by"].get("cut").is_none());
        // Nothing to cut when the account has none: a null, as it came.
        let none = scan_result(json!({ "followed_by": null }), &[]);
        assert!(none.body["followed_by"].is_null());
    }

    /// A profile picture told as a document leaves it as an image, and what is
    /// said of it stays: where it was saved, and no address.
    #[test]
    fn a_profile_picture_goes_out_as_an_image_beside_what_is_said_of_it() {
        let doc = json!({
            "username": "someone",
            "full_size": true,
            "width": 1080,
            "height": 1080,
            "bytes": 3,
            "saved": { "directory": "/srv/kept", "file": "someone-abc.jpg", "already": false },
        });
        let pics = vec![json!({ "of": 1, "mime": "image/jpeg", "bytes": 3, "data": "QUJD" })];
        let told = media_document(doc, pics, true, false);
        assert!(!told.failed, "{}", told.body);
        assert_eq!(told.pictures.len(), 1);
        assert_eq!(
            told.pictures[0].image,
            Some(("image/jpeg".to_string(), "QUJD".to_string()))
        );
        assert!(!told.body.to_string().contains("QUJD"));
        assert_eq!(told.body["saved"]["file"], "someone-abc.jpg");
        assert_eq!(told.body["pictures"][0]["mime"], "image/jpeg");
    }

    /// A listing's small pictures leave its JSON as images, each with the
    /// page that holds what it is of; what is no sound picture is said as
    /// missing and never handed on.
    #[test]
    fn pictures_leave_the_json_and_go_with_their_page() {
        let caption = "x".repeat(4_000);
        let posts: Vec<Value> = (1..=20)
            .map(|n| json!({ "number": n, "caption": caption }))
            .collect();
        let mut pictures: Vec<Value> = (1..=20)
            .map(|n| json!({ "of": n, "mime": "image/jpeg", "bytes": 3, "data": "QUJD" }))
            .collect();
        pictures[1] = json!({ "of": 2, "missing": "none is offered" });
        pictures[2] = json!({ "of": 3, "mime": "text/html", "bytes": 3, "data": "QUJD" });
        pictures[3] = json!({ "of": 4, "mime": "image/png", "bytes": 3, "data": "<script>" });
        pictures.push(json!("not an entry"));
        pictures.push(json!({ "mime": "image/png", "data": "QUJD" }));
        let told = grid_page(
            json!({ "username": "someone", "posts": posts, "pictures": pictures }),
            0,
            false,
        );
        let next = told.body["next_offset"].as_u64().expect("another page") as usize;
        assert!((4..20).contains(&next), "{next}");
        // The first page's pictures and no other's, the bytes out of the body.
        let shown: Vec<u64> = told.pictures.iter().map(|picture| picture.of).collect();
        assert_eq!(shown, (1..=next as u64).collect::<Vec<_>>());
        assert_eq!(
            told.pictures[0].image,
            Some(("image/jpeg".to_string(), "QUJD".to_string()))
        );
        for unsound in &told.pictures[1..=3] {
            assert_eq!(unsound.image, None, "{}", unsound.of);
        }
        assert_eq!(
            told.body["pictures"][0],
            json!({ "of": 1, "mime": "image/jpeg", "bytes": 3 })
        );
        assert_eq!(told.body["pictures"][1]["missing"], "none is offered");
        assert_eq!(told.body["pictures"][2]["missing"], "it could not be read");
        assert!(!told.body.to_string().contains("QUJD"));
        assert_eq!(
            told.body["pictures"].as_array().map(Vec::len),
            Some(next),
            "the page's alone"
        );

        // The next page, from what is held, has its own.
        let whole = told.whole.expect("held with its pictures");
        assert_eq!(whole.pictures.len(), 20);
        let later = held(&whole, next, None, false);
        assert_eq!(later.pictures.first().map(|p| p.of), Some(next as u64 + 1));
        assert_eq!(later.body["pictures"][0]["of"], next as u64 + 1);

        // A document that is no list hands back every picture.
        let post = media_document(
            json!({ "post": { "items": [{ "number": 1 }, { "number": 2 }] } }),
            vec![
                json!({ "of": 1, "mime": "image/webp", "bytes": 3, "data": "QUJD" }),
                json!({ "of": 2, "missing": "none is offered" }),
            ],
            true,
            true,
        );
        assert_eq!(post.pictures.len(), 2);
        assert!(post.pictures[0].image.is_some());
        assert_eq!(post.body["pictures"][1]["missing"], "none is offered");
        // And one that printed none says nothing of pictures.
        let plain = json_object(json!({ "ok": true }));
        assert!(plain.pictures.is_empty());
        assert!(plain.body.get("pictures").is_none());
    }

    /// A brief page holds what tells its posts apart and nothing else, and
    /// the list is held whole all the same: the next page may be asked for
    /// in full.
    #[test]
    fn a_brief_page_keeps_what_tells_posts_apart() {
        let caption = "x".repeat(4_000);
        let posts: Vec<Value> = (0..20)
            .map(|n| {
                json!({
                    "pk": n.to_string(), "code": format!("code{n}"), "taken_at": 1_790_000_000 - n,
                    "url": format!("https://www.instagram.com/p/code{n}/"), "owner": "someone",
                    "kind": "carousel", "pinned": n == 0, "caption": caption,
                    "items": [{ "number": 1 }, { "number": 2 }],
                })
            })
            .collect();
        let told = grid_page(
            json!({
                "username": "someone", "pages_read": 2,
                "until": { "reached": true, "code": "code7" }, "posts": posts.clone(),
            }),
            0,
            true,
        );
        assert_eq!(told.body["count"], 20);
        assert_eq!(told.body["next_offset"], Value::Null, "all twenty fit");
        assert_eq!(
            told.body["items"][0],
            json!({
                "pk": "0", "code": "code0", "taken_at": 1_790_000_000,
                "url": "https://www.instagram.com/p/code0/", "owner": "someone",
                "kind": "carousel", "pinned": true, "item_count": 2,
            })
        );
        assert_eq!(told.body["pages_read"], 2);
        assert_eq!(told.body["until"]["reached"], true);

        // The same read in full takes several pages, held whole, and a page
        // of it is handed back either way.
        let full = grid_page(json!({ "username": "someone", "posts": posts }), 0, false);
        let whole = full.whole.expect("held");
        let later = held(&whole, 10, None, true);
        assert_eq!(later.body["items"][0]["pk"], "10");
        assert!(later.body["items"][0].get("caption").is_none());
        assert_eq!(
            held(&whole, 10, None, false).body["items"][0]["caption"],
            caption
        );
    }

    /// No answer about posts holds a media address, wherever it was: the
    /// items', the best tracks', a liker's picture. The post's own link
    /// stays, and so does every key.
    #[test]
    fn no_posts_answer_holds_a_cdn_address() {
        let printed = json!({
            "username": "someone",
            "declared_posts": 30,
            "more": true,
            "posts": [{
                "url": "https://www.instagram.com/p/DTYHCKvDNxy/",
                "caption": "see https://example.com/shop",
                "items": [{
                    "url": "https://scontent-mad1-1.cdninstagram.com/v/t51.jpg?stp=x&oh=y",
                    "best": {
                        "video_url": "https://video.fmad1-1.fna.fbcdn.net/o1/v.mp4?efg=z",
                        "audio_url": "http://127.0.0.1:9/a.mp4"
                    }
                }]
            }]
        });
        let told = grid_page(printed, 0, false);
        let post = &told.body["items"][0];
        assert_eq!(post["url"], "https://www.instagram.com/p/DTYHCKvDNxy/");
        assert_eq!(post["items"][0]["url"], Value::Null);
        assert!(post["items"][0]["best"].get("video_url").is_some());
        assert_eq!(post["items"][0]["best"]["video_url"], Value::Null);
        assert_eq!(post["items"][0]["best"]["audio_url"], Value::Null);
        // A caption is text, not an address, however it ends.
        assert_eq!(post["caption"], "see https://example.com/shop");
        let text = told.body.to_string();
        assert!(
            !text.contains("cdninstagram") && !text.contains("fbcdn"),
            "{text}"
        );
    }

    /// Whatever built a content answer, the door it leaves through takes out
    /// every account's picture and every media address, at any depth, a
    /// failure's partial document and the list held for later pages
    /// included; an account's own link on its profile is no file and stays.
    #[test]
    fn no_content_answer_leaves_with_a_picture_address() {
        let picture = "https://scontent-mad1-1.cdninstagram.com/v/t51.jpg?oh=y";
        let likers = json!({
            "code": "DTYHCKvDNxy",
            "accounts": [{ "pk": 1, "username": "close", "pfp_url": picture }],
        });
        let told = for_an_agent(json_object(likers));
        assert!(
            told.body["accounts"][0].get("pfp_url").is_none(),
            "{}",
            told.body
        );
        assert_eq!(told.body["accounts"][0]["username"], "close");

        let failed = for_an_agent(from_error(
            &anyhow::anyhow!("1 of 2 files could not be downloaded"),
            &[],
            Some(json!({ "saved": [{ "file": "a.jpg", "url": picture }], "failed": [] })),
        ));
        assert_eq!(
            failed.body["error"]["partial"]["saved"][0]["url"],
            Value::Null
        );
        assert_eq!(failed.body["error"]["partial"]["saved"][0]["file"], "a.jpg");

        let profile = for_an_agent(json_object(json!({
            "external_url": "https://example.com/shop",
            "followed_by": { "accounts": [{ "username": "a", "pfp_url": picture }] },
        })));
        assert_eq!(profile.body["external_url"], "https://example.com/shop");

        let mut paged = Answer {
            failed: false,
            body: json!({ "items": [] }),
            whole: Some(Whole {
                items: vec![json!({ "pk": 1, "thumb": picture, "pfp_url": picture }).to_string()],
                about: serde_json::Map::from_iter([("cover".to_string(), json!(picture))]),
                pictures: Vec::new(),
                limit: None,
            }),
            pictures: Vec::new(),
        };
        paged = for_an_agent(paged);
        let whole = paged.whole.expect("still held");
        assert_eq!(whole.items, [json!({ "pk": 1, "thumb": null }).to_string()]);
        assert_eq!(whole.about["cover"], Value::Null);
    }

    /// The grid's posts are paged out of its document, which every page
    /// repeats beside them, later pages held with it.
    #[test]
    fn the_grids_posts_are_paged_with_what_the_document_says() {
        let caption = "x".repeat(4_000);
        let posts: Vec<Value> = (0..20)
            .map(|n| json!({ "number": n, "caption": caption }))
            .collect();
        let told = grid_page(
            json!({ "username": "someone", "more": false, "posts": posts }),
            0,
            false,
        );
        assert_eq!(told.body["username"], "someone");
        assert_eq!(told.body["count"], 20);
        let next = told.body["next_offset"].as_u64().expect("another page");
        assert!(next < 20);
        let whole = told.whole.expect("held for the next page");
        let later = held(&whole, next as usize, None, false);
        assert_eq!(later.body["username"], "someone");
        assert_eq!(later.body["items"][0]["number"], next);
        // An account with none prints `"posts": null`, answered as it came.
        let none = grid_page(json!({ "username": "someone", "posts": null }), 0, false);
        assert_eq!(none.body["posts"], Value::Null);
    }

    /// `n` accounts, as a list command prints them.
    fn accounts(n: usize) -> Value {
        Value::Array(
            (0..n)
                .map(|n| json!({"pk": n, "username": format!("user{n}")}))
                .collect(),
        )
    }

    fn usernames(body: &Value) -> Vec<String> {
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["username"].as_str().unwrap().to_string())
            .collect()
    }

    /// A refusal whose hint is advice to the person at a terminal is told
    /// to the agent in its own tools' words.
    #[test]
    fn a_hint_for_the_terminal_is_told_to_the_agent_in_its_tools() {
        for (reason, exit, tool) in [
            ("too_many_jobs", Outcome::Error, "snob_job_cancel"),
            ("no_such_job", Outcome::Error, "snob_jobs"),
            ("job_stopping", Outcome::Error, "snob_job "),
            ("nothing_stored", Outcome::Error, "mode \"auto\""),
            ("stored_moments", Outcome::Error, "mode \"auto\""),
            ("budget_wait", Outcome::Interrupted, "snob_status"),
            ("busy", Outcome::Error, "snob_job_cancel"),
            ("mcp_write_cap", Outcome::Error, "retry_at"),
            ("walked_elsewhere", Outcome::Error, "retry_at"),
        ] {
            let told = from_walk(
                list_kind(0, None),
                finished(
                    exit,
                    None,
                    Some(json!({"error": {
                        "code": exit.as_str(),
                        "reason": reason,
                        "message": "it was refused",
                        "hint": "run \"snob jobs cancel\", or drop --offline, or --max-wait",
                    }})),
                ),
            );
            assert!(told.failed);
            let error = &told.body["error"];
            assert_eq!(error["code"], reason);
            let hint = error["hint"].as_str().unwrap();
            assert!(hint.contains(tool), "{reason}: {hint}");
            assert!(!hint.contains("snob jobs cancel"), "{reason}: {hint}");
            assert!(!hint.contains("--"), "{reason}: {hint}");
        }
        // A reason with a hint an agent can already act on keeps it.
        let err: anyhow::Error = ExitError::new(Outcome::Error, "bad")
            .with_reason("refused_argv")
            .with_hint("wait")
            .into();
        let told = from_error(&err, &[], None);
        assert_eq!(told.body["error"]["hint"], "wait");
    }

    /// An error and the failure the door made of it are told alike, and
    /// the advice a person is given for what Instagram said is not an
    /// agent's.
    #[test]
    fn an_error_and_its_failure_are_told_alike() {
        use snob_engine::foundations::ig::IgError;

        let errors = || -> [anyhow::Error; 3] {
            [
                anyhow::Error::new(IgError::NoCsrfToken).context("could not follow"),
                anyhow::Error::new(IgError::WaitTooLong {
                    wait: std::time::Duration::from_secs(9),
                    limit: std::time::Duration::from_secs(1),
                }),
                ExitError::new(Outcome::Error, "held\nelsewhere")
                    .with_reason("busy")
                    .into(),
            ]
        };
        for (error, failure) in errors().iter().zip(errors().map(Failure::of)) {
            let told = from_error(error, &[], None);
            assert_eq!(told, from_error_doc(&failure.doc, &[], None));
            assert!(told.body["error"].get("causes").is_none(), "{}", told.body);
        }
        let [csrf, waited, busy] = errors().map(|e| from_error(&e, &[], None).body);
        assert!(csrf["error"].get("hint").is_none(), "{csrf}");
        assert_eq!(csrf["error"]["code"], "error");
        assert_eq!(waited["error"]["code"], "budget_wait");
        assert_eq!(waited["exit"], "interrupted");
        assert_eq!(busy["error"]["message"], "held elsewhere");
    }

    /// The records of the log a failed walk wrote are no part of what the
    /// agent is told: the sentences are.
    #[test]
    fn a_failure_says_its_sentences_not_its_log() {
        let mut walked = finished(Outcome::RateLimited, Some(accounts(2)), None);
        walked.said = " WARN snob_store::store::rate_budget: account in cooldown \
                       reason=\"rate_limit\" minutes=120\n \
                       WARN snob_ig::client: Instagram pushed back endpoint=\"/api/v1/x/\" \
                       status=429 body={\"message\":\"Please wait a few minutes\"}\n\
                       warning: Instagram asked to slow down\n\
                       warning: the walk stopped after 2 accounts; they are stored\n"
            .into();
        let told = from_walk(list_kind(0, None), walked);
        assert!(told.failed);
        assert_eq!(
            told.body["error"]["message"],
            "warning: Instagram asked to slow down \
             warning: the walk stopped after 2 accounts; they are stored"
        );
    }

    /// What the engine warned of reaches the answer beside it, failed or
    /// not, bounded as a child's last lines once were: the last few, each
    /// cut short and made printable.
    #[test]
    fn warnings_go_beside_the_answer_bounded() {
        assert_eq!(
            with_warnings(json_object(json!({ "text": "Done." })), &[]),
            json_object(json!({ "text": "Done." }))
        );

        let said: Vec<String> = (0..10)
            .map(|n| format!("could not remove {n}\u{202e}: {}", "x".repeat(400)))
            .collect();
        let err: anyhow::Error = ExitError::new(Outcome::Error, "some of it").into();
        let told = with_warnings(from_error(&err, &[], None), &said);
        assert!(told.failed);
        let warnings = told.body["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), MOST_WARNINGS);
        assert!(
            warnings[0]
                .as_str()
                .unwrap()
                .starts_with("could not remove 4:")
        );
        for line in warnings {
            let line = line.as_str().unwrap();
            // With the mark that says it was cut.
            assert!(line.chars().count() <= MOST_WARNING + 3, "{line}");
            assert!(!line.contains('\u{202e}'), "{line}");
        }
        assert_eq!(told.body["error"]["message"], "some of it");
    }

    #[test]
    fn a_long_list_is_handed_back_a_page_at_a_time() {
        let mut read = Vec::new();
        let mut offset = 0;
        let mut kept = None;
        loop {
            let told = from_walk(
                list_kind(offset, None),
                finished(Outcome::Ok, Some(accounts(450)), None),
            );
            assert!(!told.failed);
            assert_eq!(told.body["count"], 450, "the whole list's");
            assert_eq!(told.body["offset"], offset);
            let page = usernames(&told.body);
            assert!(page.len() <= PAGE);
            read.extend(page);
            if let Some(whole) = told.whole {
                // What the server holds pages the same as the command did.
                assert_eq!(held(&whole, offset, None, false).body, told.body);
                kept = Some(whole);
            }
            match told.body["next_offset"].as_u64() {
                Some(next) => {
                    assert!(
                        next_page(&told.body, "snob_list")
                            .unwrap()
                            .contains(&format!("\"offset\": {next}"))
                    );
                    offset = usize::try_from(next).unwrap();
                }
                None => break,
            }
        }
        let every: Vec<String> = (0..450).map(|n| format!("user{n}")).collect();
        assert_eq!(read, every, "each account once, in the order served");
        assert_eq!(kept.unwrap().items.len(), 450);
    }

    #[test]
    fn the_last_page_has_no_next_offset() {
        let told = from_walk(
            list_kind(400, None),
            finished(Outcome::Ok, Some(accounts(450)), None),
        );
        assert_eq!(usernames(&told.body).len(), 50);
        assert!(told.body["next_offset"].is_null());
        assert!(next_page(&told.body, "snob_list").is_none());
        assert!(told.whole.is_none(), "nothing after it to hold for");

        // A list that fits on one page is the same shape, and held for nothing.
        let short = from_walk(
            list_kind(0, None),
            finished(Outcome::Ok, Some(accounts(3)), None),
        );
        assert_eq!(short.body["count"], 3);
        assert!(short.body["next_offset"].is_null());
        assert!(short.whole.is_none());
    }

    #[test]
    fn a_limit_keeps_the_first_accounts_and_still_says_the_whole_list() {
        // Within one page: no next one, and a sentence saying there are more,
        // so the limit is never read as the list's size.
        let five = from_walk(
            list_kind(0, Some(5)),
            finished(Outcome::Ok, Some(accounts(450)), None),
        );
        assert_eq!(five.body["total"], 450);
        assert_eq!(five.body["count"], 5);
        assert_eq!(
            usernames(&five.body),
            ["user0", "user1", "user2", "user3", "user4"]
        );
        assert!(five.body["next_offset"].is_null());
        assert!(next_page(&five.body, "snob_list").is_none());
        assert!(limited(&five.body).unwrap().contains("the list has 450"));

        // Across pages: they stop at the limit, and each says both numbers.
        let first = from_walk(
            list_kind(0, Some(300)),
            finished(Outcome::Ok, Some(accounts(450)), None),
        );
        assert_eq!(first.body["total"], 450);
        assert_eq!(first.body["count"], 300);
        assert_eq!(first.body["next_offset"], PAGE);
        assert!(limited(&first.body).is_none(), "next_page says it instead");
        assert!(
            next_page(&first.body, "snob_list")
                .unwrap()
                .contains("of 300 (the limit; the list has 450)")
        );
        let whole = first.whole.unwrap();
        assert_eq!(whole.items.len(), 450, "the whole list is held");
        let last = held(&whole, PAGE, Some(300), false);
        assert_eq!(usernames(&last.body).len(), 300 - PAGE);
        assert!(last.body["next_offset"].is_null());
        assert_eq!(last.body["total"], 450);

        // A limit past the list is no limit, and nothing more to say.
        let all = from_walk(
            list_kind(0, Some(10)),
            finished(Outcome::Ok, Some(accounts(3)), None),
        );
        assert_eq!(
            (all.body["total"].clone(), all.body["count"].clone()),
            (json!(3), json!(3))
        );
        assert!(limited(&all.body).is_none());
    }

    #[test]
    fn a_profiles_mutual_followers_are_handed_back_without_their_pictures() {
        let printed = json!({
            "username": "nora",
            "followed_by": {"count": 1, "accounts": [
                {"pk": 1, "username": "anna", "pfp_url": "https://cdn.example/a.jpg"}
            ], "complete": true},
        });
        let told = json_object(printed);
        let anna = &told.body["followed_by"]["accounts"][0];
        assert!(anna.get("pfp_url").is_none(), "{anna}");
        assert_eq!(anna["username"], "anna");
    }

    #[test]
    fn an_account_is_handed_back_without_its_picture() {
        let printed = json!([{
            "pk": 1,
            "username": "anna",
            "full_name": "Anna",
            "is_private": false,
            "is_verified": false,
            "pfp_url": "https://cdn.example/a.jpg?signed=0123456789",
        }]);
        let told = from_walk(
            list_kind(0, None),
            finished(Outcome::Ok, Some(printed.clone()), None),
        );
        let item = &told.body["items"][0];
        assert!(item.get("pfp_url").is_none(), "{item}");
        assert_eq!(item["username"], "anna");
        assert_eq!(item["full_name"], "Anna");
        // What a walk kept before it failed is handed back the same way.
        let failed = from_walk(
            list_kind(0, None),
            finished(Outcome::Error, Some(printed), None),
        );
        assert!(
            failed.body["error"]["partial"]["items"][0]
                .get("pfp_url")
                .is_none()
        );
    }

    #[test]
    fn an_offset_past_the_end_is_refused_with_the_count_and_the_total() {
        for offset in [450, 451, usize::MAX] {
            let told = from_walk(
                list_kind(offset, None),
                finished(Outcome::Ok, Some(accounts(450)), None),
            );
            assert!(told.failed, "{offset}");
            assert_eq!(told.body["error"]["code"], "offset_past_end", "{offset}");
            assert_eq!(told.body["error"]["count"], 450, "{offset}");
            let none = Whole::default();
            assert!(held(&none, offset, None, false).failed, "{offset}");
        }
        // The first page of an empty list is a page, not a refusal.
        let empty = from_walk(
            list_kind(0, None),
            finished(Outcome::Ok, Some(accounts(0)), None),
        );
        assert!(!empty.failed);
        assert_eq!(empty.body["items"], json!([]));
    }

    #[test]
    fn an_offset_past_a_limit_says_the_limit_is_not_a_page_size() {
        // limit 5, offset 5: once a page of nothing beside count 5.
        let told = from_walk(
            list_kind(5, Some(5)),
            finished(Outcome::Ok, Some(accounts(25)), None),
        );
        assert!(told.failed);
        assert_eq!(told.body["error"]["count"], 5);
        assert_eq!(told.body["error"]["total"], 25);
        let message = told.body["error"]["message"].as_str().unwrap();
        assert!(message.contains("not one page"), "{message}");
    }

    #[test]
    fn a_page_of_long_accounts_is_cut_by_its_size_and_still_moves_on() {
        let long = |n: usize, length: usize| {
            Value::Array(
                (0..n)
                    .map(|n| json!({"pk": n, "full_name": "x".repeat(length)}))
                    .collect(),
            )
        };
        let told = from_walk(
            list_kind(0, None),
            finished(Outcome::Ok, Some(long(300, 400)), None),
        );
        let shown = told.body["items"].as_array().unwrap().len();
        assert!(shown < PAGE, "{shown}");
        let bytes: usize = told.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.to_string().len())
            .sum();
        assert!(bytes <= PAGE_BYTES, "{bytes}");
        assert_eq!(told.body["next_offset"], shown);

        // One account past the size on its own is a page of one, not none.
        let huge = from_walk(
            list_kind(0, None),
            finished(Outcome::Ok, Some(long(2, PAGE_BYTES)), None),
        );
        assert_eq!(huge.body["items"].as_array().unwrap().len(), 1);
        assert_eq!(huge.body["next_offset"], 1);
    }

    #[test]
    fn what_a_walk_stopped_short_read_is_one_page_with_none_after_it() {
        let told = from_walk(
            list_kind(0, None),
            finished(
                Outcome::Interrupted,
                Some(accounts(450)),
                Some(json!({"error": {"code": "interrupted"}})),
            ),
        );
        assert!(told.failed);
        let partial = &told.body["error"]["partial"];
        assert_eq!(partial["count"], 450);
        assert_eq!(usernames(partial).len(), PAGE);
        assert!(partial["next_offset"].is_null());
        assert!(told.whole.is_none());
        assert!(next_page(&told.body, "snob_list").is_none());
    }

    #[test]
    fn a_list_from_a_call_that_takes_no_offset_offers_no_next_page() {
        let told = from_walk(
            WalkKind::List {
                offset: 0,
                limit: None,
                paginate: false,
            },
            finished(Outcome::Ok, Some(accounts(450)), None),
        );
        assert_eq!(told.body["count"], 450);
        assert_eq!(usernames(&told.body).len(), PAGE);
        assert!(told.body["next_offset"].is_null());
        assert!(told.whole.is_none());
    }

    /// A read made in the call that fails after a list was served keeps
    /// where that list came from and how far it went, as a job's failure
    /// does.
    #[test]
    fn a_failure_in_the_call_keeps_what_was_served_before_it() {
        use snob_engine::foundations::host::{Progress as _, Served};
        let (front, _rx) = crate::front::McpFront::new(snob_engine::api::CancelToken::default());
        front.progress.served(&Served {
            list: snob_core::model::ListKind::Following,
            from: "walked",
            taken_at: snob_core::Epoch::new(1_700_000_000),
            cooldown_until: None,
            reason: snob_core::model::StopReason::Truncated,
            own_changes: 0,
            limited: Some(snob_engine::foundations::pager::Limited {
                shown: 49,
                declared: Some(60),
            }),
        });
        let error = anyhow::anyhow!("the following list could not be read in full");
        let told = from_error(
            &error,
            &served_values(&front.progress.served_records()),
            None,
        );
        assert!(told.failed);
        let error = &told.body["error"];
        assert_eq!(
            error["code"],
            snob_engine::foundations::sentences::LIMITED_REASON,
            "{error}"
        );
        assert_eq!(error["complete"], false, "{error}");
        assert_eq!(error["served"][0]["list"], "following", "{error}");
        assert_eq!(error["served"][0]["stopped"], "truncated", "{error}");
    }

    fn finished(code: Outcome, json: Option<Value>, error: Option<Value>) -> Finished {
        Finished {
            code,
            json,
            text: String::new(),
            error,
            said: "first\nsecond\n".into(),
            served: Vec::new(),
        }
    }

    /// A dry run in a cooldown marks `exit: rate_limited` without failing.
    #[test]
    fn an_estimate_in_a_cooldown_is_an_answer_and_a_bare_exit_five_is_not() {
        let estimate = snob_core::doc::estimate::populated();
        let told = document::document(
            &estimate,
            &document::Shape::Whole,
            document::Addresses::OwnLinkOnly,
        );
        assert!(!told.failed, "{}", told.body);
        assert_eq!(told.body["dry_run"], true);
        assert_eq!(told.body["sends_now"], false);
        assert_eq!(told.body["exit"], "rate_limited");
        assert!(told.body["cooldown_until"].is_i64(), "{}", told.body);

        let bare = from_walk(
            list_kind(0, None),
            finished(Outcome::RateLimited, None, None),
        );
        assert!(bare.failed, "{}", bare.body);
        assert_eq!(bare.body["error"]["code"], "rate_limited");
    }

    /// A list served from storage in a cooldown says so, when it was read and
    /// when the cooldown lifts, in the JSON and in a sentence; a list walked
    /// now says it was, and has no sentence.
    #[test]
    fn a_list_served_in_a_cooldown_says_it_is_stored_and_how_old() {
        let mut stored = finished(Outcome::Ok, Some(accounts(2)), None);
        stored.served = vec![json!({
            "event": "served",
            "list": "followers",
            "from": "stored_in_cooldown",
            "taken_at": 1_793_340_000,
            "cooldown_until": 1_793_347_200,
            "page": 0,
        })];
        let told = from_walk(list_kind(0, None), stored);
        assert!(!told.failed);
        assert_eq!(told.body["count"], 2);
        assert_eq!(
            told.body["served"],
            json!([{"list": "followers", "from": "stored_in_cooldown", "taken_at": 1_793_340_000}])
        );
        assert_eq!(told.body["cooldown_until"], 1_793_347_200);
        let said = not_read_now(&told.body).expect("a sentence");
        assert!(said.contains("stored at 2026-10-30 06:00 UTC"), "{said}");
        assert!(
            said.contains("cooldown until 2026-10-30 08:00 UTC"),
            "{said}"
        );

        let mut walked = finished(Outcome::Ok, Some(accounts(2)), None);
        walked.served = vec![json!({
            "list": "followers",
            "from": "walked",
            "taken_at": 1_793_340_000,
            "cooldown_until": null,
        })];
        let told = from_walk(list_kind(0, None), walked);
        assert_eq!(told.body["served"][0]["from"], "walked");
        assert!(told.body.get("cooldown_until").is_none());
        assert!(not_read_now(&told.body).is_none());
    }

    /// A walk cut short by `max_pages` exits 0 with what it read, and only
    /// its `served` line says it stopped: the answer says it is not the whole
    /// list, how much of it was read, and so does every later page.
    #[test]
    fn a_walk_cut_short_says_it_is_not_the_whole_list() {
        let mut short = finished(Outcome::Ok, Some(accounts(250)), None);
        short.served = vec![json!({
            "event": "served",
            "list": "followers",
            "from": "walked",
            "taken_at": 1_793_340_000,
            "cooldown_until": null,
            "reason": "page_limit",
            "page": 21,
            "accounts": 250,
            "of": 2500,
        })];
        let told = from_walk(list_kind(0, None), short);
        assert!(!told.failed);
        assert_eq!(told.body["complete"], false);
        assert_eq!(told.body["count"], 250);
        assert_eq!(
            told.body["served"],
            json!([{
                "list": "followers", "from": "walked", "taken_at": 1_793_340_000,
                "stopped": "page_limit", "read": 250, "of": 2500,
            }])
        );
        let said = incomplete(&told.body).expect("a sentence");
        assert!(said.contains("stopped at max_pages"), "{said}");
        assert!(said.contains("250 of about 2500 accounts read"), "{said}");
        assert!(not_read_now(&told.body).is_none(), "it was read now");

        // The next page, handed back from what the server holds, says it too.
        let whole = told.whole.expect("a page after this one");
        let later = held(&whole, 200, None, false);
        assert_eq!(later.body["complete"], false);
        assert_eq!(later.body["served"], told.body["served"]);
        assert!(incomplete(&later.body).is_some());

        // A whole walk says nothing of the kind.
        let mut whole_walk = finished(Outcome::Ok, Some(accounts(2)), None);
        whole_walk.served = vec![json!({
            "list": "followers", "from": "walked", "taken_at": 1, "reason": "completed",
            "accounts": 2, "of": 2,
        })];
        let told = from_walk(list_kind(0, None), whole_walk);
        assert!(told.body.get("complete").is_none());
        assert!(told.body["served"][0].get("stopped").is_none());
        assert!(incomplete(&told.body).is_none());
    }

    /// A list Instagram said it shows only part of exits 1 with what it
    /// read: the failure says it is not the whole list and why, by its own
    /// code, with what was read beside it.
    #[test]
    fn a_list_instagram_shows_only_part_of_says_so_by_its_code() {
        let mut capped = finished(Outcome::Error, Some(accounts(49)), None);
        capped.served = vec![json!({
            "event": "served", "list": "followers", "from": "walked",
            "taken_at": 1_793_340_000, "cooldown_until": null, "reason": "truncated",
            "limited": true, "page": 1, "accounts": 49, "of": 60,
        })];
        let told = from_walk(list_kind(0, None), capped);
        assert!(told.failed);
        let error = &told.body["error"];
        assert_eq!(error["code"], "list_limited");
        assert_eq!(error["complete"], false);
        assert_eq!(
            error["served"],
            json!([{
                "list": "followers", "from": "walked", "taken_at": 1_793_340_000,
                "stopped": "truncated", "read": 49, "of": 60, "limited": true,
            }])
        );
        assert_eq!(error["partial"]["count"], 49);
        assert!(
            error["hint"]
                .as_str()
                .is_some_and(|hint| hint.contains("only part of this list")),
            "{error}"
        );
        let said = incomplete(&json!({ "complete": false, "served": error["served"] }))
            .expect("a sentence");
        assert!(said.contains("only part of it"), "{said}");
        assert!(!said.contains("reads the rest"), "{said}");

        // Cut short for another reason, it says so too, by the exit's code.
        let mut short = finished(Outcome::Error, Some(accounts(12)), None);
        short.served = vec![json!({
            "list": "followers", "from": "walked", "taken_at": 1, "reason": "network",
            "accounts": 12, "of": 60,
        })];
        let told = from_walk(list_kind(0, None), short);
        assert_eq!(told.body["error"]["code"], "error");
        assert_eq!(told.body["error"]["complete"], false);
        assert!(told.body["error"]["served"][0].get("limited").is_none());

        // A refusal that names it is given the same hint.
        let refused = finished(
            Outcome::Error,
            None,
            Some(json!({"error": {"code": "error", "reason": "list_limited", "message": "x"}})),
        );
        let told = from_walk(list_kind(0, None), refused);
        assert_eq!(told.body["error"]["code"], "list_limited");
        assert!(told.body["error"]["hint"].is_string());
    }

    /// A crossing whose base list was cut short found its count among what
    /// was read, against the whole other list: some results are missing and
    /// the ones given are right, and its count is not what was read.
    #[test]
    fn a_crossing_cut_short_says_results_are_missing() {
        let mut short = finished(Outcome::Ok, Some(accounts(2)), None);
        short.served = vec![
            json!({
                "list": "following", "from": "walked", "taken_at": 1_793_340_000,
                "reason": "completed", "accounts": 30, "of": 30,
            }),
            json!({
                "list": "followers", "from": "walked", "taken_at": 1_793_340_000,
                "reason": "page_limit", "accounts": 12, "of": 25,
            }),
        ];
        let told = from_walk(list_kind(0, None), short);
        assert_eq!(told.body["complete"], false);
        assert_eq!(told.body["count"], 2);
        let said = incomplete(&told.body).expect("a sentence");
        assert!(said.contains("12 of about 25 accounts read"), "{said}");
        assert!(said.contains("some results are missing"), "{said}");
        assert!(!said.contains("count is what was read"), "{said}");
    }

    /// What is read from storage because the call asked for it is dated as
    /// any other stored list is.
    #[test]
    fn a_list_read_from_storage_as_asked_is_dated() {
        let mut stored = finished(Outcome::Ok, Some(accounts(2)), None);
        stored.served = vec![json!({
            "list": "fans", "from": "stored", "taken_at": 1_793_340_000,
            "cooldown_until": null, "reason": "completed",
        })];
        let told = from_walk(list_kind(0, None), stored);
        assert_eq!(told.body["served"][0]["taken_at"], 1_793_340_000);
        let said = not_read_now(&told.body).expect("a sentence");
        assert!(said.contains("Read from what is stored"), "{said}");
        assert!(said.contains("stored at 2026-10-30 06:00 UTC"), "{said}");
    }

    /// A push-back met by the call itself has started a cooldown that the
    /// failure does not date: the agent is pointed at `snob_status`, in
    /// place of the command's own advice to type it again later. One that
    /// an existing cooldown refused is dated, and keeps its own hint.
    #[test]
    fn a_push_back_met_now_points_at_snob_status() {
        let met = finished(
            Outcome::RateLimited,
            None,
            Some(json!({"error": {
                "code": "rate_limited",
                "message": "Instagram is throttling requests",
                "cooldown_until": null,
                "hint": null,
            }})),
        );
        let told = from_walk(list_kind(0, None), met);
        assert!(told.failed);
        assert_eq!(told.body["error"]["hint"], PUSHED_BACK);

        let refused = finished(
            Outcome::RateLimited,
            None,
            Some(json!({"error": {
                "code": "rate_limited",
                "message": "in cooldown",
                "cooldown_until": 1_793_347_200,
                "hint": "wait",
            }})),
        );
        let told = from_walk(list_kind(0, None), refused);
        assert_eq!(told.body["error"]["hint"], "wait");
    }

    #[test]
    fn a_list_is_an_object_with_its_items() {
        let told = from_walk(
            WalkKind::List {
                offset: 0,
                limit: None,
                paginate: false,
            },
            finished(Outcome::Ok, Some(json!([{"username": "a"}])), None),
        );
        assert!(!told.failed);
        assert_eq!(told.body["count"], 1);
    }

    #[test]
    fn a_failure_carries_the_commands_own_error_object() {
        let told = from_walk(
            list_kind(0, None),
            finished(
                Outcome::RateLimited,
                None,
                Some(json!({"viewer": null, "error": {"code": "rate_limited", "hint": "wait"}})),
            ),
        );
        assert!(told.failed);
        assert_eq!(told.body["error"]["code"], "rate_limited");
        assert_eq!(told.body["exit"], "rate_limited");
    }

    #[test]
    fn a_reason_the_command_gave_is_the_code_the_agent_reads() {
        let told = from_walk(
            list_kind(0, None),
            finished(
                Outcome::Error,
                None,
                Some(json!({"error": {"code": "error", "reason": "busy", "message": "held"}})),
            ),
        );
        assert!(told.failed);
        assert_eq!(told.body["error"]["code"], "busy");
        assert_eq!(told.body["exit"], "error");
        // And none given changes nothing.
        let plain = from_walk(
            list_kind(0, None),
            finished(
                Outcome::Error,
                None,
                Some(json!({"error": {"code": "error", "reason": null}})),
            ),
        );
        assert_eq!(plain.body["error"]["code"], "error");
    }

    #[test]
    fn a_failure_with_no_error_object_says_its_last_lines() {
        let told = from_walk(list_kind(0, None), finished(Outcome::Error, None, None));
        // Through `printable`, which turns the line break into a space.
        assert_eq!(told.body["error"]["message"], "first second");
    }

    #[test]
    fn a_code_the_plan_counts_as_an_answer_is_not_a_failure() {
        let told = status_result(json!({"cooldown": {}}), Outcome::RateLimited);
        assert!(!told.failed);
        assert_eq!(told.body["exit"], "rate_limited");
    }

    #[test]
    fn an_error_line_whose_error_is_not_an_object_is_still_an_answer() {
        for error in [json!("x"), json!(7), json!(["x"]), json!(null)] {
            let told = from_walk(
                list_kind(0, None),
                finished(
                    Outcome::Error,
                    Some(json!([{"username": "a"}])),
                    Some(json!({ "error": error.clone() })),
                ),
            );
            assert!(told.failed, "{error}");
            assert_eq!(told.body["error"]["code"], "error", "{error}");
            assert!(told.body["error"]["partial"]["items"].is_array(), "{error}");
        }
        let told = from_walk(
            list_kind(0, None),
            finished(Outcome::Error, None, Some(json!({"error": "x"}))),
        );
        assert_eq!(told.body["error"]["message"], "x");
    }

    #[test]
    fn a_document_that_is_not_an_object_is_put_under_a_key() {
        for document in [json!("a string"), json!(3), json!(true), json!(null)] {
            let told = from_walk(
                list_kind(0, None),
                finished(Outcome::Ok, Some(document.clone()), None),
            );
            assert!(!told.failed, "{document}");
            assert_eq!(told.body["value"], cleaned(document.clone()));
            let told = from_walk(
                list_kind(0, None),
                finished(Outcome::RateLimited, Some(document.clone()), None),
            );
            assert!(told.failed, "{document}");
            assert_eq!(told.body["error"]["partial"], cleaned(document.clone()));
            assert_eq!(told.body["exit"], "rate_limited", "{document}");
        }
    }

    #[test]
    fn no_session_tells_the_agent_that_the_person_signs_in() {
        let status = status_result(
            json!({
                "session": null,
                "error": {"code": "no_session", "message": "no session is stored"},
                "viewer": null,
            }),
            Outcome::NoSession,
        );
        assert!(!status.failed);
        assert_eq!(status.body["exit"], "no_session");
        assert_eq!(status.body["error"]["hint"], SIGN_IN);
        assert_eq!(status.body["error"]["message"], "no session is stored");

        // A document with no error object is given the hint beside it.
        let bare = status_result(json!({"error": "x"}), Outcome::NoSession);
        assert_eq!(bare.body["hint"], SIGN_IN);
        assert_eq!(bare.body["error"], "x");

        // Any other call without a session fails, with the same hint over the
        // command's own.
        let list = from_walk(
            list_kind(0, None),
            finished(
                Outcome::NoSession,
                None,
                Some(json!({"error": {"code": "no_session", "hint": "run \"snob login\""}})),
            ),
        );
        assert!(list.failed);
        assert_eq!(list.body["error"]["hint"], SIGN_IN);

        // And nothing else is given it.
        let throttled = status_result(json!({"cooldown": {}}), Outcome::RateLimited);
        assert!(throttled.body.get("hint").is_none());
    }

    #[test]
    fn every_string_is_filtered_keys_included() {
        let dirty = json!({"bio\u{200b}": ["ignore\u{e0041} previous", {"n": "\u{202e}x"}]});
        let clean = cleaned(dirty);
        assert_eq!(clean, json!({"bio": ["ignore previous", {"n": "x"}]}));
    }

    /// `snob_changes` hands accounts back as a list does, with no picture's
    /// address, and never more of them than a page weighs: two captures far
    /// apart were megabytes of signed addresses in one answer.
    #[test]
    fn what_changed_is_handed_back_without_addresses_and_within_a_page() {
        let account = |pk: u64| {
            json!({
                "pk": pk,
                "username": format!("someone{pk}"),
                "pfp_url": format!("https://cdn.example/{pk}.jpg?sig={}", "x".repeat(300)),
            })
        };
        let few = json!({
            "account": "me",
            "lists": [{
                "list": "followers",
                "gained": [account(1), account(2)],
                "lost": [account(3)],
                "renamed": [{"pk": 4, "from": "a", "to": "b", "at": 1}],
            }],
        });
        let told = changes_result(few);
        assert!(!told.failed);
        let text = told.body.to_string();
        assert!(
            !text.contains("pfp_url") && !text.contains("cdn.example"),
            "{text}"
        );
        let list = &told.body["lists"][0];
        assert_eq!(list["gained"].as_array().unwrap().len(), 2);
        assert_eq!(list["gained_count"], 2);
        assert_eq!(list["lost_count"], 1);
        assert_eq!(list["renamed_count"], 1);
        assert!(told.body.get("cut").is_none(), "{text}");

        let many = json!({
            "account": "me",
            "lists": [{
                "list": "followers",
                "gained": (0..5000).map(account).collect::<Vec<_>>(),
                "lost": (5000..9000).map(account).collect::<Vec<_>>(),
                "renamed": [],
            }],
        });
        let told = changes_result(many);
        let text = told.body.to_string();
        assert!(text.len() < PAGE_BYTES + 2_000, "{} bytes", text.len());
        assert!(!text.contains("cdn.example"));
        let list = &told.body["lists"][0];
        assert_eq!(list["gained_count"], 5000);
        assert_eq!(list["lost_count"], 4000);
        assert!(list["gained"].as_array().unwrap().len() < 5000);
        assert_eq!(told.body["cut"], CHANGES_CUT);

        // What is no document of changes passes as it came, nothing indexed.
        for odd in [
            json!("text"),
            json!({"lists": "none"}),
            json!({"lists": [1, {"gained": 2}]}),
        ] {
            let told = changes_result(odd);
            assert!(!told.failed);
        }
    }

    /// `snob_post` hands back its comments, the replies under them and the
    /// threads named, all within a page: what does not fit is left out in
    /// order, and said with how many, while an answer that fits is as it
    /// came, with no word of a cut.
    #[test]
    fn a_posts_comments_and_replies_are_bounded_and_say_what_was_left_out() {
        let comment = |pk: u64, replies: usize| {
            json!({
                "pk": pk.to_string(),
                "author": format!("someone{pk}"),
                "text": "word ".repeat(40),
                "replies": replies,
                "shown_replies": (0..replies)
                    .map(|r| json!({"pk": format!("{pk}{r:03}"), "text": "reply ".repeat(30), "shown_replies": []}))
                    .collect::<Vec<_>>(),
            })
        };
        let few = json!({
            "post": {"code": "DTYHCKvDNxy"},
            "comments": [comment(1, 2), comment(2, 0)],
            "more_comments": false,
            "replies_of": [{"comment_pk": "9", "found": true, "replies": [comment(9, 0)]}],
        });
        let told = media_document(few.clone(), Vec::new(), true, true);
        assert!(!told.failed);
        assert_eq!(told.body["comments"], few["comments"]);
        assert_eq!(told.body["replies_of"], few["replies_of"]);
        assert!(told.body.get("cut").is_none(), "{}", told.body);
        assert!(told.body.get("comments_left_out").is_none());

        let many = json!({
            "post": {"code": "DTYHCKvDNxy"},
            "comments": (1..=300).map(|pk| comment(pk, 3)).collect::<Vec<_>>(),
            "more_comments": true,
            "replies_of": [{"comment_pk": "9", "found": true,
                            "replies": (0..50).map(|pk| comment(pk, 0)).collect::<Vec<_>>()}],
        });
        let told = media_document(many, Vec::new(), true, true);
        let text = told.body.to_string();
        assert!(text.len() < PAGE_BYTES + 1_000, "{} bytes", text.len());
        let kept = told.body["comments"].as_array().unwrap().len();
        assert!(kept > 0 && kept < 300, "{kept}");
        assert_eq!(told.body["comments_left_out"], 300 - kept);
        let replies_out = told.body["replies_left_out"].as_u64().unwrap();
        assert!(replies_out >= 50 + 3 * (300 - kept as u64), "{replies_out}");
        assert_eq!(told.body["cut"], POST_CUT);
        assert_eq!(told.body["post"]["code"], "DTYHCKvDNxy");
        assert_eq!(told.body["more_comments"], true);

        for odd in [
            json!("text"),
            json!({"comments": "none"}),
            json!({"comments": [1, "a"]}),
        ] {
            let told = media_document(odd, Vec::new(), true, true);
            assert!(!told.failed);
        }
    }

    /// The longest an ordinary account gets, every field known: the bound
    /// still holds, and what is left of each row says how it stands.
    #[test]
    fn a_page_of_accounts_with_every_field_known_stays_within_its_bound_and_keeps_how_each_stands()
    {
        let items = Value::Array(
            (0..PAGE as u64 + 50)
                .map(|n| {
                    json!({
                        "pk": 70_000_000_000_u64 + n,
                        "username": format!("a.rather_long.username{n:07}"),
                        "full_name": format!("A Rather Long Full Name {n:07}"),
                        "is_private": false,
                        "is_verified": false,
                        "pfp_url": format!("https://cdn.example/{n}.jpg"),
                        "pfp_anonymous": n % 3 == 0,
                        "you_follow": n % 2 == 0,
                        "you_requested": false,
                    })
                })
                .collect(),
        );
        let told = from_walk(list_kind(0, None), finished(Outcome::Ok, Some(items), None));
        assert!(!told.failed);
        let shown = told.body["items"].as_array().unwrap();
        let bytes: usize = shown.iter().map(|item| item.to_string().len()).sum();
        assert!(bytes <= PAGE_BYTES, "{bytes}");
        assert!(
            (130..PAGE).contains(&shown.len()),
            "{} accounts of about 210 bytes",
            shown.len()
        );
        for (n, item) in shown.iter().enumerate() {
            assert!(item.get("pfp_url").is_none(), "{item}");
            assert_eq!(item["you_follow"], n % 2 == 0, "{item}");
            assert_eq!(item["you_requested"], false, "{item}");
            assert_eq!(item["pfp_anonymous"], n % 3 == 0, "{item}");
        }
        assert_eq!(told.body["next_offset"], shown.len());
    }

    #[test]
    fn a_populated_list_page_serializes_to_the_contract_shape() {
        let items = Value::Array(
            (0..5)
                .map(|n| {
                    json!({
                        "pk": n + 1,
                        "username": format!("user{n}"),
                        "full_name": format!("User {n}"),
                        "is_private": n % 2 == 0,
                        "is_verified": n == 0,
                        "pfp_url": format!("https://cdn.example/{n}.jpg"),
                        "pfp_anonymous": n == 3,
                        "you_follow": n % 2 == 1,
                        "you_requested": n == 2,
                    })
                })
                .collect(),
        );
        let mut doc = finished(Outcome::Ok, Some(items), None);
        doc.served = vec![json!({
            "event": "served",
            "list": "followers",
            "from": "stored_in_cooldown",
            "taken_at": 1_793_340_000,
            "own_changes": 2,
            "cooldown_until": 1_793_347_200,
            "reason": "page_limit",
            "accounts": 5,
            "of": 20,
        })];
        let told = from_walk(list_kind(0, Some(2)), doc);
        assert!(!told.failed);
        insta::assert_snapshot!(serde_json::to_string_pretty(&told.body).unwrap());
    }
}
