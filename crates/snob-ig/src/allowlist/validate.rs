//! Request, intent, variable, and route verification against the allowlist.

use url::Url;

use crate::client::page::{Method, PageRequest, Tab};
use crate::graphql::{CLIPS_ROUTE, Mutation};
use crate::shortcode::CommentPk;
use crate::web::{
    Ask, BULK_ROUTE_DEFINITIONS, NAVIGATION, PlayId, SEEN_REELS, SHOW_MANY, STORIES_ROUTE,
    UNIFIED_CVC,
};

use super::ops::{
    APP_READS, CLIPS_FLAGS, CLIPS_MODULE, MOST_SHOWN, MOST_STATUSES, Number, Operation,
    PROFILE_TABS, REELS, Rediscovered, SCREENS, is_doc_id,
};

/// The longest cursor a next page may carry: [`crate::model::clips`]'s.
const LONGEST_CURSOR: usize = crate::model::clips::LONGEST_CURSOR;

fn posted(tab: Tab, request: &PageRequest, path: &str, found: &Rediscovered) -> bool {
    match path {
        BULK_ROUTE_DEFINITIONS => true,
        NAVIGATION => navigation(tab, request),
        SHOW_MANY => show_many(request),
        UNIFIED_CVC => {
            (tab == Tab::Reels && play_report(request, CLIPS_ROUTE))
                || (tab == Tab::Home
                    && play_report(request, STORIES_ROUTE)
                    && from_the_story(request, played_story(request)))
        }
        _ => operation_posted(request, path, found).is_some_and(|operation| {
            let of_a_reel = operation.write().is_some_and(Mutation::of_a_reel);
            let of_a_post = operation.write().is_some_and(Mutation::of_a_post);
            if of_a_post {
                return tab == Tab::Home;
            }
            if operation.write().is_some_and(Mutation::of_a_story) {
                return tab == Tab::Home && story_referred(request);
            }
            if operation == Operation::StorySeen {
                let seen = field(&form_of(request), "variables").and_then(seen_story);
                return tab == Tab::Home && from_the_story(request, seen);
            }
            !(operation.armed_only() || of_a_reel) || tab == Tab::Reels
        }),
    }
}

/// The fields of a request's form, in its order: none without a body.
fn form_of(request: &PageRequest) -> Vec<(String, String)> {
    url::form_urlencoded::parse(request.body.as_deref().unwrap_or_default().as_bytes())
        .into_owned()
        .collect()
}

fn field<'a>(form: &'a [(String, String)], name: &str) -> Option<&'a str> {
    form.iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

/// A header of `request`, by name in any case.
fn header<'a>(request: &'a PageRequest, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Whether `request` is the app's navigation to a route snob may be on: one
/// `route_url`, a [`list_route`], or [`REELS`] from the reels tab alone. The
/// app's navigations to its own screens, the story viewer among them, stay
/// refused.
fn navigation(tab: Tab, request: &PageRequest) -> bool {
    match routed_to(request) {
        Some(route) if route == REELS => tab == Tab::Reels,
        Some(route) => list_route(&route),
        None => false,
    }
}

/// The one `route_url` of a navigation's form, if it has exactly one.
fn routed_to(request: &PageRequest) -> Option<String> {
    let form = form_of(request);
    let mut routes = form.iter().filter(|(name, _)| name == "route_url");
    let route = routes.next()?;
    routes.next().is_none().then(|| route.1.clone())
}

/// Whether `variables` are exactly what the feed's `operation` sends: the
/// keys of every call recorded and no other, the values the app sends, and,
/// on a next page, a cursor and the list of reels shown in its compact form
/// (`[{"id":"<pk>"}]`, ids as text, none twice). A reel's comment calls are
/// judged by [`comments_variables_hold`].
pub fn clips_variables_hold(operation: Operation, variables: &str) -> bool {
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(variables) else {
        return false;
    };
    let flags = CLIPS_FLAGS
        .iter()
        .all(|(name, value)| fields.get(*name) == Some(&Value::Bool(*value)));
    let keys_are = |asked: &[&str]| {
        fields.len() == asked.len() + CLIPS_FLAGS.len()
            && asked.iter().all(|key| fields.contains_key(*key))
    };
    let module = |data: &serde_json::Map<String, Value>| {
        data.get("container_module").and_then(Value::as_str) == Some(CLIPS_MODULE)
    };
    match operation {
        Operation::ClipsHome => {
            let data = fields.get("data").and_then(Value::as_object);
            flags
                && keys_are(operation.asked_keys())
                && data.is_some_and(|data| data.len() == 1 && module(data))
                && fields.get("first").and_then(Value::as_u64) == Some(2)
                && fields.get("useChannelsPagination") == Some(&Value::Bool(false))
        }
        Operation::ClipsHomePage => {
            let data = fields.get("data").and_then(Value::as_object);
            let after = fields
                .get("after")
                .and_then(Value::as_str)
                .is_some_and(|after| !after.is_empty() && after.len() <= LONGEST_CURSOR);
            flags
                && keys_are(operation.asked_keys())
                && after
                && fields.get("before") == Some(&Value::Null)
                && fields.get("last") == Some(&Value::Null)
                && fields.get("first").and_then(Value::as_u64) == Some(10)
                && data.is_some_and(|data| {
                    data.len() == 2
                        && module(data)
                        && data
                            .get(SEEN_REELS)
                            .and_then(Value::as_str)
                            .is_some_and(shown_list_holds)
                })
        }
        operation if operation.of_reel_comments() => comments_variables_hold(operation, variables),
        _ => false,
    }
}

/// Whether `variables` are exactly what the reels surface sends with
/// `operation`, one of a reel's comment calls: a reel's pk as text, a next
/// page's cursor as it was handed out, a thread's comment as text, the
/// fixed values and the flags, in the recorded order, compact. **Rebuilt
/// and compared whole** ([`crate::web::comments_variables`]).
fn comments_variables_hold(operation: Operation, variables: &str) -> bool {
    use crate::web::CommentsRead;
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(variables) else {
        return false;
    };
    let text = |key: &str| fields.get(key).and_then(Value::as_str);
    let reel = text("media_id")
        .filter(|id| (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|id| id.parse().ok())
        .map(crate::shortcode::MediaPk::new);
    let read = match operation {
        Operation::ReelCommentsHeader => CommentsRead::Header,
        Operation::ReelComments => CommentsRead::First,
        Operation::ReelCommentsPage => match text("after").filter(|after| {
            !after.is_empty() && after.len() <= crate::model::comments::LONGEST_CURSOR
        }) {
            Some(after) => CommentsRead::After(after.to_string()),
            None => return false,
        },
        Operation::ReelReplies => match text("parent_comment_id").and_then(CommentPk::parse) {
            Some(comment) => CommentsRead::Replies(comment),
            None => return false,
        },
        _ => return false,
    };
    crate::web::comments_variables(reel, &read).is_some_and(|rebuilt| rebuilt == variables)
}

/// The keys of a reel like's `input`, in the recorded order (the recording
/// of 2026-11-22); the unlike's lack `container_module`.
#[cfg(test)]
const LIKE_INPUT: [&str; 5] = [
    "actor_id",
    "client_mutation_id",
    "container_module",
    "media_id",
    "tracking_token",
];

/// Whether `variables` are a reel like's or unlike's (`operation`) exactly
/// as the web writes them, compact: one `input` holding exactly
/// `LIKE_INPUT`'s keys in their order (the unlike's without
/// `container_module`), each a string: the actor and the media as digits,
/// the count of mutations as digits from 1, the container
/// [`crate::graphql::LIKED_FROM`], and a token. **Rebuilt and compared
/// whole.** `asked` holds the asked half instead, before the tab adds the
/// actor and the count (`graphql::with_the_actor`).
pub fn like_variables_hold(operation: Operation, variables: &str, asked: bool) -> bool {
    use serde_json::Value;

    let Some(mutation) = operation.write().filter(|write| write.of_a_reel()) else {
        return false;
    };
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(variables) else {
        return false;
    };
    let Some(input) = fields.get("input").and_then(Value::as_object) else {
        return false;
    };
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    let digits = |value: &str, most: usize| {
        (1..=most).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
    };
    let (Some(media_id), Some(token)) = (text("media_id"), text("tracking_token")) else {
        return false;
    };
    let actor = if asked {
        None
    } else {
        let (Some(actor), Some(counted)) = (text("actor_id"), text("client_mutation_id")) else {
            return false;
        };
        if !(digits(actor, 20) && digits(counted, 10) && !counted.starts_with('0')) {
            return false;
        }
        Some((actor, counted))
    };
    digits(media_id, 20)
        && !token.is_empty()
        && token.len() <= crate::model::clips::LONGEST_TOKEN
        && crate::graphql::reel_input(mutation, actor, media_id, token) == variables
}

/// Whether `variables` are a post's like, its undo, its save or its undo
/// exactly as [`crate::graphql::post_input`] writes them: the asked half
/// (`asked`), its post alone, or the whole the home tab sends, with the
/// page's actor, a count from 1 and, for a like and its undo, a tracking
/// token. **Rebuilt and compared whole.**
pub fn post_variables_hold(operation: Operation, variables: &str, asked: bool) -> bool {
    use serde_json::Value;

    let Some(mutation) = operation.write().filter(|write| write.of_a_post()) else {
        return false;
    };
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(variables) else {
        return false;
    };
    let Some(input) = fields.get("input").and_then(Value::as_object) else {
        return false;
    };
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    let digits = |value: &str, most: usize| {
        (1..=most).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
    };
    let Some(media_id) = text("media_id").filter(|id| digits(id, 20)) else {
        return false;
    };
    let rebuilt = if asked {
        crate::graphql::post_input(mutation, None, media_id, None)
    } else {
        let (Some(actor), Some(counted)) = (text("actor_id"), text("client_mutation_id")) else {
            return false;
        };
        if !(digits(actor, 20) && digits(counted, 10) && !counted.starts_with('0')) {
            return false;
        }
        let token = text("tracking_token");
        if token.is_some_and(|token| token.len() > crate::model::clips::LONGEST_TOKEN) {
            return false;
        }
        crate::graphql::post_input(mutation, Some((actor, counted)), media_id, token)
    };
    rebuilt.is_some_and(|rebuilt| rebuilt == variables)
}

/// Whether `variables` are a story's like or its undo exactly as
/// [`crate::graphql::story_input`] writes them: the asked half (`asked`),
/// its story alone, or the whole the home tab sends, with the page's actor
/// and a count from 1. **Rebuilt and compared whole.**
pub fn story_variables_hold(operation: Operation, variables: &str, asked: bool) -> bool {
    use serde_json::Value;

    if !operation.write().is_some_and(Mutation::of_a_story) {
        return false;
    }
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(variables) else {
        return false;
    };
    let Some(input) = fields.get("input").and_then(Value::as_object) else {
        return false;
    };
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    let digits = |value: &str, most: usize| {
        (1..=most).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
    };
    let Some(media_id) = text("media_id").filter(|id| digits(id, 20)) else {
        return false;
    };
    let rebuilt = if asked {
        crate::graphql::story_input(None, media_id)
    } else {
        let (Some(actor), Some(counted)) = (text("actor_id"), text("client_mutation_id")) else {
            return false;
        };
        if !(digits(actor, 20) && digits(counted, 10) && !counted.starts_with('0')) {
            return false;
        }
        crate::graphql::story_input(Some((actor, counted)), media_id)
    };
    rebuilt == variables
}

/// Whether a story's like or its undo is made from its story's own address,
/// `/stories/<owner>/<story pk>/`, the story the one its variables name.
fn story_referred(request: &PageRequest) -> bool {
    let Ok(url) = Url::parse(&request.referrer) else {
        return false;
    };
    let Some(liked) = form_of(request)
        .iter()
        .find(|(name, _)| name == "variables")
        .and_then(|(_, variables)| serde_json::from_str::<serde_json::Value>(variables).ok())
        .and_then(|variables| {
            variables
                .get("input")?
                .get("media_id")?
                .as_str()
                .map(str::to_string)
        })
    else {
        return false;
    };
    story_address(url.path()).is_some_and(|(_, pk)| pk == liked) && url.query().is_none()
}

/// The story a play report names, its `d`'s `vi`.
fn played_story(request: &PageRequest) -> Option<String> {
    let d = field(&form_of(request), "d")?.to_string();
    let read: serde_json::Value = serde_json::from_str(&d).ok()?;
    read.get("vi")?.as_str().map(str::to_string)
}

/// Whether `request` is made from the story `story`'s own address,
/// `/stories/<owner>/<story pk>/`, with no query.
fn from_the_story(request: &PageRequest, story: Option<String>) -> bool {
    let (Ok(url), Some(story)) = (Url::parse(&request.referrer), story) else {
        return false;
    };
    story_address(url.path()).is_some_and(|(_, pk)| pk == story) && url.query().is_none()
}

/// The story a seen names, when `variables` are exactly as
/// [`crate::web::StorySeen::variables`] writes them: rebuilt and compared
/// whole, its reel its owner's.
pub fn seen_story(variables: &str) -> Option<String> {
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(variables) else {
        return None;
    };
    let [reel, story, owner, taken, at] = crate::web::SEEN_KEYS;
    let digits = |key: &str| {
        fields
            .get(key)?
            .as_str()
            .filter(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
    };
    let (Some(reel), Some(story), Some(owner)) = (digits(reel), digits(story), digits(owner))
    else {
        return None;
    };
    let (Some(taken), Some(at)) = (
        fields.get(taken).and_then(Value::as_i64),
        fields.get(at).and_then(Value::as_i64),
    ) else {
        return None;
    };
    (reel == owner && crate::web::looked_variables(owner, story, taken, at) == variables)
        .then(|| story.to_string())
}

/// The owner and the story of a story's own address,
/// `/stories/<owner>/<story pk>/`.
pub fn story_address(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("/stories/")?.strip_suffix('/')?;
    let (owner, pk) = rest.split_once('/')?;
    let pk_held = (1..=20).contains(&pk.len()) && pk.bytes().all(|b| b.is_ascii_digit());
    (profile_name(owner) && pk_held).then_some((owner, pk))
}

/// Whether `list` is a list of reels shown as the app writes one: compact
/// JSON, objects of one `id` each, the id a pk as text, none twice, at most
/// [`MOST_SHOWN`], and at least one.
fn shown_list_holds(list: &str) -> bool {
    use serde_json::Value;

    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(list) else {
        return false;
    };
    let ids: Option<Vec<&str>> = entries
        .iter()
        .map(|entry| {
            let entry = entry.as_object().filter(|entry| entry.len() == 1)?;
            entry
                .get("id")?
                .as_str()
                .filter(|id| (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    let Some(ids) = ids else {
        return false;
    };
    let once = ids
        .iter()
        .enumerate()
        .all(|(at, id)| !ids[..at].contains(id));
    let compact = serde_json::to_string(&entries).is_ok_and(|written| written == list);
    (1..=MOST_SHOWN).contains(&ids.len()) && once && compact
}

/// The play report's form, in the order of every report recorded (56 of 56,
/// 2026-11-22): `d`, then the page's own fields, `__crn` last.
const PLAY_REPORT: [&str; 24] = [
    "d",
    "__d",
    "__user",
    "__a",
    "__req",
    "__hs",
    "dpr",
    "__ccg",
    "__rev",
    "__s",
    "__hsi",
    "__dyn",
    "__csr",
    "__hsdp",
    "__hblp",
    "__sjsp",
    "__comet_req",
    "fb_dtsg",
    "jazoest",
    "lsd",
    "__spin_r",
    "__spin_b",
    "__spin_t",
    "__crn",
];

/// Whether `request` is the play report as the web sends it from the reels
/// feed: its fields exactly, in their order, `d` a report of one play start
/// ([`play_holds`]), the fields the app fixes at their values, `__crn` the
/// reels feed's route, and none of the headers a report never carried (the
/// CSRF token, the app id, an operation's name).
fn play_report(request: &PageRequest, route: &str) -> bool {
    let form = form_of(request);
    let names: Vec<&str> = form.iter().map(|(name, _)| name.as_str()).collect();
    let fixed = [
        ("__d", "www"),
        ("__user", "0"),
        ("__a", "1"),
        ("__comet_req", "7"),
        ("__crn", route),
    ]
    .iter()
    .all(|(name, value)| field(&form, name) == Some(*value));
    let digits = |value: &str| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    names == PLAY_REPORT
        && fixed
        && field(&form, "d").is_some_and(play_holds)
        && field(&form, "jazoest").is_some_and(digits)
        && ["x-csrftoken", "x-ig-app-id", "x-fb-friendly-name"]
            .iter()
            .all(|name| header(request, name).is_none())
}

/// Whether `d` is a report of one play start exactly as the web writes it:
/// compact JSON, its keys in alphabetical order, `pps` null, `ps` the sound
/// choice and two counts of milliseconds, `s` `playing`, `si` a play id
/// ([`PlayId::holds`]), `so` `inline::inline`, and `vi` a media pk as text.
/// **Rebuilt and compared whole**, so a key more, a key less, another order
/// or a space is not the report.
pub fn play_holds(d: &str) -> bool {
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(d) else {
        return false;
    };
    let ps = fields.get("ps").and_then(Value::as_object);
    let (Some(muted), Some(played), Some(start)) = (
        ps.and_then(|ps| ps.get("m")).and_then(Value::as_bool),
        ps.and_then(|ps| ps.get("pf")).and_then(Value::as_u64),
        ps.and_then(|ps| ps.get("sa")).and_then(Value::as_u64),
    ) else {
        return false;
    };
    let Some(play) = fields
        .get("si")
        .and_then(Value::as_str)
        .filter(|id| PlayId::holds(id))
    else {
        return false;
    };
    let Some(pk) = fields
        .get("vi")
        .and_then(Value::as_str)
        .filter(|pk| (1..=20).contains(&pk.len()) && pk.bytes().all(|b| b.is_ascii_digit()))
    else {
        return false;
    };
    let rebuilt = format!(
        r#"{{"pps":null,"ps":{{"m":{muted},"pf":{played},"s":"playing","sa":{start}}},"si":"{play}","so":"inline::inline","vi":"{pk}"}}"#
    );
    rebuilt == d
}

/// Whether `request` is `friendships/show_many` as the app sends it after a
/// list page (16 of 16 in the capture of 2026-10-01): `user_ids`, `jazoest`,
/// `fb_dtsg`, and nothing else.
///
/// **A read, though it is a POST**: it changes nothing, is paid as a read,
/// and can never reach the write bucket. A write is a
/// [`crate::graphql::Mutation`] and nothing else.
fn show_many(request: &PageRequest) -> bool {
    let form = form_of(request);
    let names: Vec<&str> = form.iter().map(|(name, _)| name.as_str()).collect();
    names == ["user_ids", "jazoest", "fb_dtsg"]
        && field(&form, "user_ids").is_some_and(|ids| statuses_of(ids).is_some())
        && field(&form, "jazoest")
            .is_some_and(|j| !j.is_empty() && j.bytes().all(|b| b.is_ascii_digit()))
}

fn statuses_of(ids: &str) -> Option<usize> {
    let count = ids.split(',').count();
    let pks = ids
        .split(',')
        .all(|pk| !pk.is_empty() && pk.len() <= 20 && pk.bytes().all(|b| b.is_ascii_digit()));
    (pks && (1..=MOST_STATUSES).contains(&count)).then_some(count)
}

/// Whether `route` is one snob may navigate the app to: the home page, a
/// profile ([`document`]), `/<name>/followers/mutualOnly`, or one of
/// [`PROFILE_TABS`] (6 of 6 in the capture of 2026-11-14). Never one of the
/// app's screens: `/reels/` alone is a screen.
pub fn list_route(route: &str) -> bool {
    if document(route) {
        return true;
    }
    let under_a_profile = |tail: &str| {
        route
            .strip_suffix(tail)
            .is_some_and(|profile| profile != "/" && document(profile))
    };
    under_a_profile("followers/mutualOnly")
        || PROFILE_TABS
            .iter()
            .any(|tab| under_a_profile(&format!("{tab}/")))
}

/// The operation `request` is, of those its name names (a post's like is a
/// reel's by name), when one holds whole.
fn operation_posted(request: &PageRequest, path: &str, found: &Rediscovered) -> Option<Operation> {
    let form = form_of(request);
    named_on(request, &form, path).find(|operation| operation_holds(*operation, &form, found))
}

/// Whether `form` is `operation` as snob sends it: under its number (a
/// write's that is looked for again under any), its variables held whole
/// where they are snob's own.
fn operation_holds(operation: Operation, form: &[(String, String)], found: &Rediscovered) -> bool {
    let Some(doc_id) = field(form, "doc_id") else {
        return false;
    };
    let number = operation.write().is_some_and(Mutation::rediscovered)
        || doc_id == operation.doc_id()
        || found.get(operation) == Some(doc_id);
    let variables = match operation.write() {
        // Under the reels feed's route alone, as both were recorded.
        Some(like) if like.of_a_reel() => {
            field(form, "variables").is_some_and(|v| like_variables_hold(operation, v, false))
                && field(form, "__crn") == Some(like.route())
        }
        // Under the home feed's route alone, as the four were recorded.
        Some(write) if write.of_a_post() => {
            field(form, "variables").is_some_and(|v| post_variables_hold(operation, v, false))
                && field(form, "__crn") == Some(write.route())
        }
        // Under the story viewer's route alone, as both were recorded.
        Some(write) if write.of_a_story() => {
            field(form, "variables").is_some_and(|v| story_variables_hold(operation, v, false))
                && field(form, "__crn") == Some(write.route())
        }
        Some(_) => true,
        // Exactly snob's, with the document's device id and no report of
        // what was shown.
        // Under the story viewer's route alone, as every one was recorded.
        None if operation == Operation::StorySeen => {
            field(form, "variables").is_some_and(|v| seen_story(v).is_some())
                && field(form, "__crn") == Some(STORIES_ROUTE)
        }
        None if operation == Operation::HomeFeedPage => {
            field(form, "variables").is_some_and(|v| crate::web::home_page_after(v, true).is_some())
        }
        None => {
            !operation.armed_only()
                || field(form, "variables").is_some_and(|v| clips_variables_hold(operation, v))
        }
    };
    number && variables && !operation.preloaded_only()
}

/// The registry's operations a Relay form names, in its form and its header
/// alike, on that operation's endpoint: under any number. Two for a like
/// and for its undo, a post's and a reel's.
fn named_on<'a>(
    request: &PageRequest,
    form: &'a [(String, String)],
    path: &'a str,
) -> impl Iterator<Item = Operation> + 'a {
    let name = field(form, "fb_api_req_friendly_name")
        .filter(|name| header(request, "x-fb-friendly-name") == Some(*name));
    name.into_iter()
        .flat_map(Operation::all_named)
        .filter(move |operation| operation.path() == path)
}

/// One to thirty ASCII letters, digits, dots and underscores: every name
/// Instagram hands out. A percent-encoded name is no profile's.
pub fn profile_name(name: &str) -> bool {
    (1..=30).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

/// What `ask` is, when the page must not be asked it: only the method and the
/// path, so a refused `Pk` does not print its name.
pub fn refused_ask(ask: &Ask) -> Option<String> {
    match ask {
        Ask::Viewer | Ask::Tray | Ask::Home { .. } => None,
        // The home feed's next page in its asked half alone.
        Ask::Query {
            operation: Operation::HomeFeedPage,
            variables,
        } => crate::web::home_page_after(variables, false)
            .is_none()
            .then(|| format!("POST {}", Operation::HomeFeedPage.path())),
        // The feed's calls go out as the reels tab's asks alone.
        Ask::Query { operation, .. } => {
            (operation.write().is_some() || operation.armed_only() || operation.preloaded_only())
                .then(|| format!("POST {}", operation.path()))
        }
        // Each is built whole from snob's own values.
        Ask::Reels(_) => None,
        // Crossed to the tab as data: held to the web's form again.
        Ask::Played(played) => (!play_holds(&played.d())).then(|| format!("POST {UNIFIED_CVC}")),
        Ask::StoryPlayed(played) => (!play_holds(&played.played().d())
            || !profile_name(played.story().owner_name()))
        .then(|| format!("POST {UNIFIED_CVC}")),
        // Its variables are the home tab's to write, from the story it
        // served.
        Ask::StorySeen(seen) => (!profile_name(seen.story().owner_name()))
            .then(|| format!("POST {}", Operation::StorySeen.path())),
        // A write under its own route, a like in its asked half's form.
        Ask::Write {
            mutation,
            variables,
            route,
            ..
        } => {
            let operation = Operation::of_write(*mutation);
            let held = route == mutation.route()
                && (!mutation.of_a_reel() || like_variables_hold(operation, variables, true))
                && (!mutation.of_a_post() || post_variables_hold(operation, variables, true))
                && (!mutation.of_a_story() || story_variables_hold(operation, variables, true));
            (!held).then(|| format!("POST {}", operation.path()))
        }
        // The host is [`refused_asset`]'s to judge, where the site is known.
        Ask::Asset { url } => Url::parse(url)
            .map_or(true, |url| !matches!(url.scheme(), "http" | "https"))
            .then(|| "a download from an address that is not a web one".to_string()),
        Ask::Pk { name } => (!profile_name(name)).then(|| format!("POST {BULK_ROUTE_DEFINITIONS}")),
        Ask::Navigation { route } => (!list_route(route)).then(|| format!("POST {NAVIGATION}")),
        Ask::Statuses { pks } => {
            (!(1..=MOST_STATUSES).contains(&pks.len())).then(|| format!("POST {SHOW_MANY}"))
        }
        Ask::Document { path } => (path.contains('?') || !document_of(ask.tab(), path))
            .then(|| format!("a navigation to {}", path.escape_debug())),
        // A profile's document alone: never the home page, a screen or a reel.
        Ask::SignedOut { name } => (!profile_name(name) || !document(&format!("/{name}/")))
            .then(|| format!("a signed-out navigation to /{}/", name.escape_debug())),
        Ask::Rest { read, query } => {
            let keys = read.keys();
            let held = query.iter().all(|(name, value)| {
                keys.iter()
                    .any(|(key, only)| key == name && only.is_none_or(|only| only == value))
            });
            let whole = !read.takes_every_key()
                || query
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .eq(keys.iter().map(|(key, _)| *key));
            (!(held && whole)).then(|| format!("GET {}", read.path()))
        }
    }
}

/// Why the tab must not fetch `url` as an asset of the site at `origin`. The
/// one copy of where a file may come from, asked by the client and again by
/// the tab.
///
/// **HTTPS, and one of the two hosts Instagram serves media from** (the
/// leading dot stops `evilcdninstagram.com`), or exactly the site's own
/// scheme, host and port when the site is not Instagram (a test's server).
/// Never Instagram itself: its API is not a file to read unpaced.
pub fn refused_asset(origin: &str, url: &str) -> Option<String> {
    const CDN_HOSTS: [&str; 2] = ["cdninstagram.com", "fbcdn.net"];

    let refusal = |url: &Url| {
        Some(format!(
            "a download from {}",
            url.host_str().unwrap_or("nowhere")
        ))
    };
    let Ok(url) = Url::parse(url) else {
        return Some("a download from an address that does not parse".into());
    };
    let instagram = |host: &str| host == "instagram.com" || host.ends_with(".instagram.com");
    if Url::parse(origin).is_ok_and(|origin| {
        !origin.host_str().is_some_and(instagram)
            && origin.scheme() == url.scheme()
            && origin.host_str() == url.host_str()
            && origin.port_or_known_default() == url.port_or_known_default()
    }) {
        return None;
    }
    let cdn = url.scheme() == "https"
        && url.host_str().is_some_and(|host| {
            CDN_HOSTS
                .iter()
                .any(|cdn| host == *cdn || host.ends_with(&format!(".{cdn}")))
        });
    if cdn { None } else { refusal(&url) }
}

/// What `request` is, when the account's tab must not send it. Only the
/// method and the path: the rest can carry tokens.
pub fn refused(request: &PageRequest) -> Option<String> {
    refused_with(request, &Rediscovered::default())
}

/// [`refused`], also letting a read out under a number in `found`.
pub fn refused_with(request: &PageRequest, found: &Rediscovered) -> Option<String> {
    refused_from(Tab::Account, request, found)
}

/// [`refused_with`] for a request of `tab`: the reels feed's calls and the
/// navigation to [`REELS`] are the reels tab's alone.
pub fn refused_from(tab: Tab, request: &PageRequest, found: &Rediscovered) -> Option<String> {
    let method = match request.method {
        Method::Get if request.navigate => "a navigation to",
        Method::Get => "GET",
        Method::Post => "POST",
    };
    let Ok(url) = Url::parse(&request.url) else {
        return Some(format!("{method} an address that does not parse"));
    };
    let path = url.path();
    let allowed = match (request.method, request.navigate) {
        (Method::Post, false) => posted(tab, request, path, found),
        (Method::Get, false) => rest_read(path),
        (Method::Get, true) => url.query().is_none() && document_of(tab, path),
        (Method::Post, true) => false,
    };
    (!allowed).then(|| format!("{method} {path}"))
}

/// What a request the app sent on its own is, when the account's tab must
/// not let it out: [`refused_with`]'s answer unless it is one of
/// [`APP_READS`], and **a write (a follow, an unfollow, a reel's like or its
/// undo) whatever its number**.
pub fn refused_app(request: &PageRequest, found: &Rediscovered) -> Option<String> {
    refused_app_from(Tab::Account, request, found)
}

/// [`refused_app`] for the app of `tab`: **a write, the reels feed's
/// container and pages, the home feed's next page, the navigation to
/// [`REELS`] and a play report are refused whatever their number**, from
/// either tab ([`Operation::never_the_apps`]).
pub fn refused_app_from(tab: Tab, request: &PageRequest, found: &Rediscovered) -> Option<String> {
    if let Some(held) = a_held_call(request) {
        return Some(held);
    }
    let what = refused_from(tab, request, found)?;
    (!app_read(request)).then_some(what)
}

/// What the app's GET is, when it carries a call only snob's armed POST
/// may send ([`a_held_call`]): **a GET carries the signal as well as a
/// POST does**, so none goes with one in its query. Every other GET is not
/// judged here.
pub fn held_in_a_get(request: &PageRequest) -> Option<String> {
    if request.method != Method::Get {
        return None;
    }
    a_held_call(request)
}

/// `POST <path>` (or `GET <path>`) when `request` is one of the registry's
/// writes, the reels feed's calls or the home feed's next page, under any
/// number, the navigation to
/// [`REELS`], in a POST's form or a GET's query, or a play report by its
/// path. **Any one of its marks holds it**: a held call named in its form
/// or its header, a feed's call by its pinned number, or variables or a
/// field naming reels shown, so a call that also names one of
/// [`APP_READS`] is held all the same.
fn a_held_call(request: &PageRequest) -> Option<String> {
    if request.navigate {
        return None;
    }
    let url = Url::parse(&request.url).ok()?;
    let path = url.path();
    let (method, form) = match request.method {
        Method::Post => ("POST", form_of(request)),
        Method::Get => ("GET", url.query_pairs().into_owned().collect()),
    };
    let all = |name: &'static str| {
        form.iter()
            .filter(move |(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let by_name = all("fb_api_req_friendly_name")
        .chain(header(request, "x-fb-friendly-name"))
        .filter_map(Operation::named)
        .any(|operation| operation.write().is_some() || operation.never_the_apps());
    // A write's seed number too: the app's own like goes out under it.
    let by_number = all("doc_id").any(|doc_id| {
        Operation::ALL.into_iter().any(|operation| {
            (operation.never_the_apps() || operation.write().is_some())
                && operation.doc_id() == doc_id
        })
    });
    let names_shown = all("variables").any(|variables| variables.contains(SEEN_REELS))
        || form.iter().any(|(name, _)| name == SEEN_REELS);
    let to_reels = path == NAVIGATION && all("route_url").any(|route| route == REELS);
    let a_report = path == UNIFIED_CVC;
    (by_name || by_number || names_shown || to_reels || a_report)
        .then(|| format!("{method} {path}"))
}

fn app_read(request: &PageRequest) -> bool {
    if request.method != Method::Post || request.navigate {
        return false;
    }
    let Ok(url) = Url::parse(&request.url) else {
        return false;
    };
    let form = form_of(request);
    let (Some(name), Some(doc_id)) = (
        field(&form, "fb_api_req_friendly_name"),
        field(&form, "doc_id"),
    ) else {
        return false;
    };
    let Some(read) = APP_READS.iter().find(|read| read.name == name) else {
        return false;
    };
    let number = match read.number {
        Number::Pinned(pinned) => doc_id == pinned,
        Number::Vouched {
            root_field,
            asked_key,
        } => {
            let asks = field(&form, "variables")
                .and_then(|v| serde_json::from_str::<serde_json::Value>(v).ok())
                .is_some_and(|v| v.get(asked_key).is_some());
            is_doc_id(doc_id) && header(request, "x-root-field-name") == root_field && asks
        }
    };
    url.path() == read.path && header(request, "x-fb-friendly-name") == Some(name) && number
}

/// Whether `path` is one of [`Rest`]'s, by pks of digits. Nothing else under
/// a post: not the share link, which ties a visit to whoever shared it.
fn rest_read(path: &str) -> bool {
    let under = |prefix: &str, ends: &[&str]| {
        path.strip_prefix(prefix)
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(pk, rest)| digits(pk) && ends.contains(&rest))
    };
    let replies = path
        .strip_prefix("/api/v1/media/")
        .and_then(|rest| rest.split_once("/comments/"))
        .and_then(|(pk, rest)| Some((pk, rest.strip_suffix("/child_comments/")?)))
        .is_some_and(|(pk, comment)| digits(pk) && digits(comment));
    under(
        "/api/v1/friendships/",
        &["followers/", "following/", "mutual_followers/"],
    ) || under("/api/v1/media/", &["info/", "comments/", "likers/"])
        || replies
}

fn digits(pk: &str) -> bool {
    !pk.is_empty() && pk.bytes().all(|b| b.is_ascii_digit())
}

/// The few reads only the client that sends without a browser makes
/// (`SNOB_NO_BROWSER`): the tab asks the same things through [`Operation`]s.
fn direct_only(path: &str) -> bool {
    let between = |prefix: &str, suffix: &str| {
        path.strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
            .is_some_and(digits)
    };
    matches!(
        path,
        "/api/v1/users/web_profile_info/" | "/web/search/topsearch/" | "/api/v1/feed/reels_media/"
    ) || between("/api/v1/users/", "/info/")
        || between("/api/v1/highlights/", "/highlights_tray/")
}

/// What a read of `path` is, when the client that sends without a browser
/// must not make it: a [`Rest`] read or one of the few reads only it makes,
/// or, for a `navigate`, a [`document`] of the account's tab.
pub fn refused_direct(path: &str, navigate: bool) -> Option<String> {
    let allowed = if navigate {
        document(path)
    } else {
        rest_read(path) || direct_only(path)
    };
    (!allowed).then(|| {
        let what = if navigate { "a navigation to" } else { "GET" };
        format!("{what} {}", path.escape_debug())
    })
}

/// Where `tab` may go: [`document`], and for the reels tab a reel's own
/// document too (`/reels/<code>/`, where `/reel/<code>/` lands), which a like
/// by link is made from; the home tab the home page alone.
pub fn document_of(tab: Tab, path: &str) -> bool {
    match tab {
        Tab::Home => path == "/",
        Tab::Reels => document(path) || crate::web::reels_address(path),
        Tab::Account => document(path),
    }
}

/// The home page or a profile's: where the account's tab may go.
pub fn document(path: &str) -> bool {
    if path == "/" {
        return true;
    }
    path.strip_prefix('/')
        .and_then(|rest| rest.strip_suffix('/'))
        .is_some_and(|name| {
            profile_name(name) && !SCREENS.iter().any(|s| s.eq_ignore_ascii_case(name))
        })
}

#[cfg(test)]
mod tests;
