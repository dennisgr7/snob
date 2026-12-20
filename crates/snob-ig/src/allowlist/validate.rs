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

fn header<'a>(request: &'a PageRequest, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn navigation(tab: Tab, request: &PageRequest) -> bool {
    match routed_to(request) {
        Some(route) if route == REELS => tab == Tab::Reels,
        Some(route) => list_route(&route),
        None => false,
    }
}

fn routed_to(request: &PageRequest) -> Option<String> {
    let form = form_of(request);
    let mut routes = form.iter().filter(|(name, _)| name == "route_url");
    let route = routes.next()?;
    routes.next().is_none().then(|| route.1.clone())
}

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

#[cfg(test)]
const LIKE_INPUT: [&str; 5] = [
    "actor_id",
    "client_mutation_id",
    "container_module",
    "media_id",
    "tracking_token",
];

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

fn played_story(request: &PageRequest) -> Option<String> {
    let d = field(&form_of(request), "d")?.to_string();
    let read: serde_json::Value = serde_json::from_str(&d).ok()?;
    read.get("vi")?.as_str().map(str::to_string)
}

fn from_the_story(request: &PageRequest, story: Option<String>) -> bool {
    let (Ok(url), Some(story)) = (Url::parse(&request.referrer), story) else {
        return false;
    };
    story_address(url.path()).is_some_and(|(_, pk)| pk == story) && url.query().is_none()
}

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

pub fn story_address(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("/stories/")?.strip_suffix('/')?;
    let (owner, pk) = rest.split_once('/')?;
    let pk_held = (1..=20).contains(&pk.len()) && pk.bytes().all(|b| b.is_ascii_digit());
    (profile_name(owner) && pk_held).then_some((owner, pk))
}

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

fn operation_posted(request: &PageRequest, path: &str, found: &Rediscovered) -> Option<Operation> {
    let form = form_of(request);
    named_on(request, &form, path).find(|operation| operation_holds(*operation, &form, found))
}

fn operation_holds(operation: Operation, form: &[(String, String)], found: &Rediscovered) -> bool {
    let Some(doc_id) = field(form, "doc_id") else {
        return false;
    };
    let number = operation.write().is_some_and(Mutation::rediscovered)
        || doc_id == operation.doc_id()
        || found.get(operation) == Some(doc_id);
    let variables = match operation.write() {
        Some(like) if like.of_a_reel() => {
            field(form, "variables").is_some_and(|v| like_variables_hold(operation, v, false))
                && field(form, "__crn") == Some(like.route())
        }
        Some(write) if write.of_a_post() => {
            field(form, "variables").is_some_and(|v| post_variables_hold(operation, v, false))
                && field(form, "__crn") == Some(write.route())
        }
        Some(write) if write.of_a_story() => {
            field(form, "variables").is_some_and(|v| story_variables_hold(operation, v, false))
                && field(form, "__crn") == Some(write.route())
        }
        Some(_) => true,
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

pub fn profile_name(name: &str) -> bool {
    (1..=30).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

pub fn refused_ask(ask: &Ask) -> Option<String> {
    match ask {
        Ask::Viewer | Ask::Tray | Ask::Home { .. } => None,
        Ask::Query {
            operation: Operation::HomeFeedPage,
            variables,
        } => crate::web::home_page_after(variables, false)
            .is_none()
            .then(|| format!("POST {}", Operation::HomeFeedPage.path())),
        Ask::Query { operation, .. } => {
            (operation.write().is_some() || operation.armed_only() || operation.preloaded_only())
                .then(|| format!("POST {}", operation.path()))
        }
        Ask::Reels(_) => None,
        Ask::Played(played) => (!play_holds(&played.d())).then(|| format!("POST {UNIFIED_CVC}")),
        Ask::StoryPlayed(played) => (!play_holds(&played.played().d())
            || !profile_name(played.story().owner_name()))
        .then(|| format!("POST {UNIFIED_CVC}")),
        Ask::StorySeen(seen) => (!profile_name(seen.story().owner_name()))
            .then(|| format!("POST {}", Operation::StorySeen.path())),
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

pub fn refused(request: &PageRequest) -> Option<String> {
    refused_with(request, &Rediscovered::default())
}

pub fn refused_with(request: &PageRequest, found: &Rediscovered) -> Option<String> {
    refused_from(Tab::Account, request, found)
}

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

pub fn refused_app(request: &PageRequest, found: &Rediscovered) -> Option<String> {
    refused_app_from(Tab::Account, request, found)
}

pub fn refused_app_from(tab: Tab, request: &PageRequest, found: &Rediscovered) -> Option<String> {
    if let Some(held) = a_held_call(request) {
        return Some(held);
    }
    let what = refused_from(tab, request, found)?;
    (!app_read(request)).then_some(what)
}

pub fn held_in_a_get(request: &PageRequest) -> Option<String> {
    if request.method != Method::Get {
        return None;
    }
    a_held_call(request)
}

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

pub fn document_of(tab: Tab, path: &str) -> bool {
    match tab {
        Tab::Home => path == "/",
        Tab::Reels => document(path) || crate::web::reels_address(path),
        Tab::Account => document(path),
    }
}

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
