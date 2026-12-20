use snob_core::Pk;
use snob_core::secret::Secret;

use crate::model::clips::LikedReel;
use crate::shortcode::MediaPk;

pub trait DocIds {
    fn get(&self, friendly_name: &str) -> Option<String>;
    fn put(&self, friendly_name: &str, doc_id: &str);
}

#[derive(Debug)]
pub struct PageTokens {
    pub fb_dtsg: Secret,
    pub lsd: Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mutation {
    Follow,
    Unfollow,
    LikeReel,
    UnlikeReel,
    LikePost,
    UnlikePost,
    SavePost,
    UnsavePost,
    Repost,
    UndoRepost,
    LikeStory,
    UnlikeStory,
}

impl Mutation {
    pub const ALL: [Self; 12] = [
        Self::Follow,
        Self::Unfollow,
        Self::LikeReel,
        Self::UnlikeReel,
        Self::LikePost,
        Self::UnlikePost,
        Self::SavePost,
        Self::UnsavePost,
        Self::Repost,
        Self::UndoRepost,
        Self::LikeStory,
        Self::UnlikeStory,
    ];

    pub fn path(self) -> &'static str {
        match self {
            Self::Follow
            | Self::Unfollow
            | Self::LikeReel
            | Self::UnlikeReel
            | Self::LikePost
            | Self::UnlikePost
            | Self::SavePost
            | Self::UnsavePost
            | Self::Repost
            | Self::UndoRepost
            | Self::LikeStory
            | Self::UnlikeStory => "/api/graphql",
        }
    }

    pub fn friendly_name(self) -> &'static str {
        match self {
            Self::Follow => "usePolarisFollowMutation",
            Self::Unfollow => "usePolarisUnfollowMutation",
            Self::LikeReel | Self::LikePost => "usePolarisLikeMediaXIGLikeMutation",
            Self::UnlikeReel | Self::UnlikePost => "usePolarisLikeMediaXIGUnlikeMutation",
            Self::SavePost => "usePolarisSaveMediaSaveMutation",
            Self::UnsavePost => "usePolarisSaveMediaUnsaveMutation",
            Self::Repost => "usePolarisCreateMediaRepostMutation",
            Self::UndoRepost => "usePolarisDeleteMediaRepostByMediaIDMutation",
            Self::LikeStory => "usePolarisStoriesV4LikeMutationLikeMutation",
            Self::UnlikeStory => "usePolarisStoriesV4LikeMutationUnlikeMutation",
        }
    }

    pub fn route(self) -> &'static str {
        match self {
            Self::Follow | Self::Unfollow => PROFILE_ROUTE,
            Self::LikeReel | Self::UnlikeReel => CLIPS_ROUTE,
            Self::LikePost
            | Self::UnlikePost
            | Self::SavePost
            | Self::UnsavePost
            | Self::Repost
            | Self::UndoRepost => crate::web::FEED_ROUTE,
            Self::LikeStory | Self::UnlikeStory => crate::web::STORIES_ROUTE,
        }
    }

    pub fn of_a_reel(self) -> bool {
        match self {
            Self::Follow | Self::Unfollow => false,
            Self::LikeReel | Self::UnlikeReel => true,
            Self::LikePost
            | Self::UnlikePost
            | Self::SavePost
            | Self::UnsavePost
            | Self::Repost
            | Self::UndoRepost
            | Self::LikeStory
            | Self::UnlikeStory => false,
        }
    }

    pub fn of_a_post(self) -> bool {
        match self {
            Self::Follow
            | Self::Unfollow
            | Self::LikeReel
            | Self::UnlikeReel
            | Self::LikeStory
            | Self::UnlikeStory => false,
            Self::LikePost
            | Self::UnlikePost
            | Self::SavePost
            | Self::UnsavePost
            | Self::Repost
            | Self::UndoRepost => true,
        }
    }

    pub fn of_a_story(self) -> bool {
        match self {
            Self::Follow
            | Self::Unfollow
            | Self::LikeReel
            | Self::UnlikeReel
            | Self::LikePost
            | Self::UnlikePost
            | Self::SavePost
            | Self::UnsavePost
            | Self::Repost
            | Self::UndoRepost => false,
            Self::LikeStory | Self::UnlikeStory => true,
        }
    }

    pub fn sends_the_token(self) -> bool {
        matches!(self, Self::LikePost | Self::UnlikePost)
    }

    pub fn rediscovered(self) -> bool {
        match self {
            Self::Follow | Self::Unfollow | Self::LikeReel | Self::UnlikeReel => true,
            Self::LikePost
            | Self::UnlikePost
            | Self::SavePost
            | Self::UnsavePost
            | Self::Repost
            | Self::UndoRepost
            | Self::LikeStory
            | Self::UnlikeStory => false,
        }
    }

    pub fn seed_doc_id(self) -> &'static str {
        match self {
            Self::Follow => "26508036048874888",
            Self::Unfollow => "27789106940691111",
            Self::LikeReel => "27182485238052618",
            Self::UnlikeReel => "27345296031770102",
            Self::LikePost => "29239450962377927",
            Self::UnlikePost => "29985658267787028",
            Self::SavePost => "27365486596441074",
            Self::UnsavePost => "27371251859134880",
            Self::Repost => "27933176649688558",
            Self::UndoRepost => "40277763751837685",
            Self::LikeStory => "26938887309082050",
            Self::UnlikeStory => "26510485515280697",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Target<'a> {
    Account(Pk),
    Reel(&'a LikedReel),
    Post(MediaPk),
    Story(MediaPk),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Report {
    Play,
}

impl Report {
    pub const ALL: [Self; 1] = [Self::Play];

    pub fn path(self) -> &'static str {
        match self {
            Self::Play => crate::web::UNIFIED_CVC,
        }
    }
}

pub fn jazoest(fb_dtsg: &str) -> String {
    let sum: u64 = fb_dtsg.bytes().map(u64::from).sum();
    format!("2{sum}")
}

pub fn extract_tokens(html: &str) -> Option<PageTokens> {
    Some(PageTokens {
        fb_dtsg: Secret::new(token_after(html, r#"["DTSGInitData","#)?),
        lsd: Secret::new(token_after(html, r#"["LSD","#)?),
    })
}

fn token_after(html: &str, marker: &str) -> Option<String> {
    const REACH: usize = 512;

    let at = html.find(marker)?;
    let window = &html[at..html.floor_char_boundary(at + REACH)];
    let key = "\"token\":\"";
    let start = window.find(key)? + key.len();
    let end = window[start..].find('"')? + start;
    let token = &window[start..end];
    (!token.is_empty()).then(|| token.to_string())
}

pub fn doc_id_in(js: &str, friendly_name: &str) -> Option<String> {
    const REACH: usize = 400;
    const SHORTEST: usize = 10;

    let quoted = format!("\"{friendly_name}\"");
    let at = js.find(&quoted)?;
    let from = js.floor_char_boundary(at.saturating_sub(REACH));
    let to = js.floor_char_boundary(at + quoted.len() + REACH);
    let window = &js[from..to];
    let name_at = at - from;
    let name_ends = name_at + quoted.len();

    let mut best: Option<(usize, String)> = None;
    for key in ["id:\"", "\"id\":\""] {
        let mut offset = 0;
        while let Some(found) = window[offset..].find(key) {
            let start = offset + found + key.len();
            let Some(len) = window[start..].find('"') else {
                break;
            };
            let candidate = &window[start..start + len];
            if candidate.len() >= SHORTEST && candidate.bytes().all(|b| b.is_ascii_digit()) {
                let ends = start + len;
                let gap = if start >= name_ends {
                    start - name_ends
                } else {
                    name_at.saturating_sub(ends)
                };
                if best.as_ref().is_none_or(|(near, _)| gap < *near) {
                    best = Some((gap, candidate.to_string()));
                }
            }
            offset = start;
        }
    }
    best.map(|(_, id)| id)
}

pub(crate) fn variables(mutation: Mutation, target: Target<'_>) -> Option<String> {
    match (mutation, target) {
        (Mutation::Follow | Mutation::Unfollow, Target::Account(target_pk)) => Some(format!(
            r#"{{"target_user_id":"{target_pk}","container_module":"profile","nav_chain":"{NAV_CHAIN}"}}"#
        )),
        (Mutation::LikeReel | Mutation::UnlikeReel, Target::Reel(reel)) => Some(reel_input(
            mutation,
            None,
            &reel.pk().to_string(),
            reel.token(),
        )),
        (
            Mutation::LikePost
            | Mutation::UnlikePost
            | Mutation::SavePost
            | Mutation::UnsavePost
            | Mutation::Repost
            | Mutation::UndoRepost,
            Target::Post(pk),
        ) => post_input(mutation, None, &pk.get().to_string(), None),
        (Mutation::LikeStory | Mutation::UnlikeStory, Target::Story(pk)) => {
            Some(story_input(None, &pk.get().to_string()))
        }
        _ => None,
    }
}

pub fn with_the_actor(
    mutation: Mutation,
    asked: &str,
    actor_id: &str,
    counted: u32,
) -> Option<String> {
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(asked) else {
        return None;
    };
    let input = fields.get("input").and_then(Value::as_object)?;
    let media_id = input.get("media_id").and_then(Value::as_str)?;
    let token = input.get("tracking_token").and_then(Value::as_str)?;
    let half = reel_input(mutation, None, media_id, token);
    let counted = counted.to_string();
    (mutation.of_a_reel() && asked == half)
        .then(|| reel_input(mutation, Some((actor_id, &counted)), media_id, token))
}

pub const LIKED_FROM: &str = "reels_tab";

pub(crate) fn reel_input(
    mutation: Mutation,
    actor: Option<(&str, &str)>,
    media_id: &str,
    token: &str,
) -> String {
    let text = |value: &str| serde_json::to_string(value).unwrap_or_default();
    let mut fields = Vec::new();
    if let Some((actor_id, counted)) = actor {
        fields.push(format!(r#""actor_id":{}"#, text(actor_id)));
        fields.push(format!(r#""client_mutation_id":{}"#, text(counted)));
    }
    if mutation == Mutation::LikeReel {
        fields.push(format!(r#""container_module":{}"#, text(LIKED_FROM)));
    }
    fields.push(format!(r#""media_id":{}"#, text(media_id)));
    fields.push(format!(r#""tracking_token":{}"#, text(token)));
    format!(r#"{{"input":{{{}}}}}"#, fields.join(","))
}

pub fn post_with_the_actor(
    mutation: Mutation,
    asked: &str,
    actor_id: &str,
    counted: u32,
    token: Option<&str>,
) -> Option<String> {
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(asked) else {
        return None;
    };
    let input = fields.get("input").and_then(Value::as_object)?;
    let media_id = input.get("media_id").and_then(Value::as_str)?;
    let half = post_input(mutation, None, media_id, None)?;
    let counted = counted.to_string();
    (asked == half)
        .then(|| post_input(mutation, Some((actor_id, &counted)), media_id, token))
        .flatten()
}

const POSTED_FROM: &str = "feed_timeline";
const FEED_NAV_CHAIN: &str = "PolarisFeedRoot:feedPage:1:via_cold_start";

const REPOST_AUDIENCE: u8 = 7;
const REPOST_STYLE: u8 = 13;

pub(crate) fn post_input(
    mutation: Mutation,
    actor: Option<(&str, &str)>,
    media_id: &str,
    token: Option<&str>,
) -> Option<String> {
    let text = |value: &str| serde_json::to_string(value).unwrap_or_default();
    let mut fields = Vec::new();
    if let Some((actor_id, counted)) = actor {
        fields.push(format!(r#""actor_id":{}"#, text(actor_id)));
        fields.push(format!(r#""client_mutation_id":{}"#, text(counted)));
    }
    let media = format!(r#""media_id":{}"#, text(media_id));
    match mutation {
        Mutation::LikePost | Mutation::UnlikePost => {
            if mutation == Mutation::LikePost {
                fields.push(format!(r#""container_module":{}"#, text(POSTED_FROM)));
            }
            fields.push(media);
            match (actor, token) {
                (Some(_), Some(token)) if !token.is_empty() => {
                    fields.push(format!(r#""tracking_token":{}"#, text(token)));
                }
                (None, None) => {}
                _ => return None,
            }
            Some(format!(
                r#"{{"include_hidden_likes_string_variant":true,"input":{{{}}}}}"#,
                fields.join(",")
            ))
        }
        Mutation::SavePost | Mutation::UnsavePost => {
            if token.is_some() {
                return None;
            }
            if mutation == Mutation::SavePost {
                fields.push(format!(r#""container_module":{}"#, text(POSTED_FROM)));
                fields.push(r#""inventory_source":null"#.to_string());
                fields.push(r#""logging_info_token":null"#.to_string());
                fields.push(media);
                fields.push(format!(r#""nav_chain":{}"#, text(FEED_NAV_CHAIN)));
            } else {
                fields.push(media);
            }
            Some(format!(r#"{{"input":{{{}}}}}"#, fields.join(",")))
        }
        Mutation::Repost | Mutation::UndoRepost => {
            if token.is_some() {
                return None;
            }
            if mutation == Mutation::Repost {
                fields.push(format!(r#""audience":{REPOST_AUDIENCE}"#));
                fields.push(media);
                fields.push(format!(r#""note_style":{REPOST_STYLE}"#));
                fields.push(r#""text":"""#.to_string());
            } else {
                fields.push(media);
            }
            Some(format!(r#"{{"input":{{{}}}}}"#, fields.join(",")))
        }
        Mutation::Follow
        | Mutation::Unfollow
        | Mutation::LikeReel
        | Mutation::UnlikeReel
        | Mutation::LikeStory
        | Mutation::UnlikeStory => None,
    }
}

pub(crate) fn story_input(actor: Option<(&str, &str)>, media_id: &str) -> String {
    let text = |value: &str| serde_json::to_string(value).unwrap_or_default();
    let mut fields = Vec::new();
    if let Some((actor_id, counted)) = actor {
        fields.push(format!(r#""actor_id":{}"#, text(actor_id)));
        fields.push(format!(r#""client_mutation_id":{}"#, text(counted)));
    }
    fields.push(format!(r#""media_id":{}"#, text(media_id)));
    format!(r#"{{"input":{{{}}}}}"#, fields.join(","))
}

pub fn story_with_the_actor(
    mutation: Mutation,
    asked: &str,
    actor_id: &str,
    counted: u32,
) -> Option<String> {
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(asked) else {
        return None;
    };
    let input = fields.get("input").and_then(Value::as_object)?;
    let media_id = input.get("media_id").and_then(Value::as_str)?;
    let counted = counted.to_string();
    (mutation.of_a_story() && asked == story_input(None, media_id))
        .then(|| story_input(Some((actor_id, &counted)), media_id))
}

const NAV_CHAIN: &str = "PolarisProfilePostsTabRoot:profilePage:1:via_cold_start";

pub const PROFILE_ROUTE: &str = "comet.igweb.PolarisProfilePostsTabRoute";

pub const CLIPS_ROUTE: &str = "comet.igweb.PolarisClipsTabDesktopProfiledContentRoute";

const BUNDLE_PREFIX: &str = "https://static.cdninstagram.com/";

pub(crate) fn is_bundle(url: &str) -> bool {
    url.starts_with(BUNDLE_PREFIX) && url.ends_with(".js")
}

pub fn bundles_in(html: &str) -> Vec<String> {
    const HOST: &str = "static.cdninstagram.com";

    let mut found: Vec<String> = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find(HOST) {
        let line_start = rest[..at].rfind("https:").filter(|s| at - s <= 10);
        let from = &rest[line_start.unwrap_or(at)..];
        let end = from
            .find(|c: char| c == '"' || c == '\'' || c == '<' || c == ')' || c.is_whitespace())
            .unwrap_or(from.len());
        let url = from[..end].replace("\\/", "/");
        if is_bundle(&url) && !found.contains(&url) {
            found.push(url);
        }
        rest = &rest[at + HOST.len()..];
    }
    found
}

pub fn mutation_body(
    tokens: &PageTokens,
    mutation: Mutation,
    doc_id: &str,
    target_pk: Pk,
) -> Option<Vec<(String, String)>> {
    let variables = variables(mutation, Target::Account(target_pk))?;
    let fb_dtsg = tokens.fb_dtsg.expose().to_string();
    let jazoest = jazoest(&fb_dtsg);
    Some(vec![
        ("__d".into(), "www".into()),
        ("__user".into(), "0".into()),
        ("__a".into(), "1".into()),
        ("__comet_req".into(), "7".into()),
        ("fb_dtsg".into(), fb_dtsg),
        ("jazoest".into(), jazoest),
        ("lsd".into(), tokens.lsd.expose().to_string()),
        ("fb_api_caller_class".into(), "RelayModern".into()),
        (
            "fb_api_req_friendly_name".into(),
            mutation.friendly_name().into(),
        ),
        ("server_timestamps".into(), "true".into()),
        ("variables".into(), variables),
        ("doc_id".into(), doc_id.into()),
    ])
}

#[cfg(test)]
mod tests {
    use snob_core::Pk;

    use super::*;

    #[test]
    fn the_only_mutations_are_the_twelve_that_carry_the_writes() {
        assert_eq!(Mutation::ALL.len(), 12);
        let like = |verb: &str| format!("usePolarisLikeMedia{}{verb}Mutation", "XIG");
        assert_eq!(
            Mutation::ALL.map(|mutation| mutation.friendly_name().to_string()),
            [
                "usePolarisFollowMutation".to_string(),
                "usePolarisUnfollowMutation".to_string(),
                like("Like"),
                like("Unlike"),
                like("Like"),
                like("Unlike"),
                "usePolarisSaveMediaSaveMutation".to_string(),
                "usePolarisSaveMediaUnsaveMutation".to_string(),
                "usePolarisCreateMediaRepostMutation".to_string(),
                "usePolarisDeleteMediaRepostByMediaIDMutation".to_string(),
                "usePolarisStoriesV4LikeMutationLikeMutation".to_string(),
                "usePolarisStoriesV4LikeMutationUnlikeMutation".to_string(),
            ],
        );
        let feed = crate::web::FEED_ROUTE;
        let stories = crate::web::STORIES_ROUTE;
        assert_eq!(
            Mutation::ALL.map(Mutation::route),
            [
                PROFILE_ROUTE,
                PROFILE_ROUTE,
                CLIPS_ROUTE,
                CLIPS_ROUTE,
                feed,
                feed,
                feed,
                feed,
                feed,
                feed,
                stories,
                stories
            ]
        );
        assert_eq!(
            Mutation::ALL.map(Mutation::of_a_reel),
            [
                false, false, true, true, false, false, false, false, false, false, false, false
            ]
        );
        assert_eq!(
            Mutation::ALL.map(Mutation::of_a_post),
            [
                false, false, false, false, true, true, true, true, true, true, false, false
            ]
        );
        assert_eq!(
            Mutation::ALL.map(Mutation::of_a_story),
            [
                false, false, false, false, false, false, false, false, false, false, true, true
            ]
        );
        assert_eq!(
            Mutation::ALL.map(Mutation::rediscovered),
            [
                true, true, true, true, false, false, false, false, false, false, false, false
            ]
        );
        for mutation in Mutation::ALL {
            assert_eq!(mutation.path(), "/api/graphql");
            let name = mutation.friendly_name();
            assert!(
                !name.contains("Seen"),
                "a write that marks something seen: {name}"
            );
        }
    }

    #[test]
    fn the_one_report_is_a_reels_play() {
        assert_eq!(Report::ALL, [Report::Play]);
        assert_eq!(Report::Play.path(), crate::web::UNIFIED_CVC);
        assert_eq!(
            Report::Play.path(),
            ["/video/", "unified", "_cvc/"].concat(),
            "the web's play report"
        );
    }

    #[test]
    fn jazoest_is_two_and_the_sum_of_the_bytes() {
        assert_eq!(jazoest("aaa"), "2291");
        assert_eq!(jazoest(""), "20");
    }

    #[test]
    fn jazoest_of_an_absurdly_long_token_does_not_overflow() {
        let long = "\u{ff}".repeat(12_000_000);
        let expected = 12_000_000u64 * (0xc3 + 0xbf);
        assert!(expected > u64::from(u32::MAX));
        assert_eq!(jazoest(&long), format!("2{expected}"));
    }

    const PAGE: &str = r#"...{"define":[["DTSGInitData",[],{"token":"NAfyABC:123:456","async_get_token":"x"},258],
        ["LSD",[],{"token":"G8i4s1ETVk"},323]]}..."#;

    #[test]
    fn both_tokens_come_out_of_a_rendered_page() {
        let tokens = extract_tokens(PAGE).expect("a logged-in page has both");
        assert_eq!(tokens.fb_dtsg.expose(), "NAfyABC:123:456");
        assert_eq!(tokens.lsd.expose(), "G8i4s1ETVk");
    }

    #[test]
    fn a_page_without_the_marker_does_not_borrow_the_next_token() {
        let no_dtsg = r#"["LSD",[],{"token":"onlythisone"}]"#;
        assert!(extract_tokens(no_dtsg).is_none());
    }

    #[test]
    fn a_name_that_merely_starts_with_the_marker_is_not_the_marker() {
        let page = concat!(
            r#"["LSDatabaseSingletonLazyWrapper",[],{"token":"WRONG"},7],"#,
            r#"["DTSGInitData",[],{"token":"dtsg"},1],"#,
            r#"["LSD",[],{"token":"right"},2]"#
        );
        let tokens = extract_tokens(page).expect("both tokens are there");
        assert_eq!(tokens.lsd.expose(), "right");
        assert_eq!(tokens.fb_dtsg.expose(), "dtsg");
    }

    #[test]
    fn a_multi_byte_character_on_the_window_edge_is_not_a_panic() {
        let marker = "[\"DTSGInitData\",";
        for filler in 490..500 {
            let page = format!(
                "{marker}{}\u{e9}[],{{\"token\":\"t\"}}][\"LSD\",[],{{\"token\":\"l\"}}]",
                "x".repeat(filler)
            );
            let _ = extract_tokens(&page);
        }

        let near = format!("{marker}\u{e9}[],{{\"token\":\"t\"}}][\"LSD\",[],{{\"token\":\"l\"}}]");
        let tokens = extract_tokens(&near).expect("both tokens are within reach");
        assert_eq!(tokens.fb_dtsg.expose(), "t");
        assert_eq!(tokens.lsd.expose(), "l");
    }

    #[test]
    fn a_lossy_bundle_does_not_panic_the_discovery_walk() {
        let name = "\"usePolarisFollowMutation\"";
        let tail = ",id:\"26508036048874888\"";

        for pad in 394..404 {
            let js = format!("\u{fffd}{}{name}{tail}", "y".repeat(pad));
            assert_eq!(
                doc_id_in(&js, "usePolarisFollowMutation").as_deref(),
                Some("26508036048874888"),
                "lower edge, pad {pad}"
            );
        }

        for pad in 370..382 {
            let js = format!("{name}{tail}{}\u{fffd}", "z".repeat(pad));
            assert_eq!(
                doc_id_in(&js, "usePolarisFollowMutation").as_deref(),
                Some("26508036048874888"),
                "upper edge, pad {pad}"
            );
        }
    }

    #[test]
    fn the_doc_id_is_found_either_side_of_the_name() {
        let after = r#"params:{id:"26508036048874888",metadata:{},name:"usePolarisFollowMutation",operationKind:"mutation"}"#;
        let before = r#"params:{name:"usePolarisFollowMutation",operationKind:"mutation",id:"26508036048874888"}"#;
        for js in [after, before] {
            assert_eq!(
                doc_id_in(js, "usePolarisFollowMutation").as_deref(),
                Some("26508036048874888"),
                "{js}"
            );
        }
    }

    #[test]
    fn each_mutation_gets_its_own_id() {
        let js = concat!(
            r#"{name:"usePolarisFollowMutation",id:"26508036048874888"},"#,
            r#"{name:"usePolarisUnfollowMutation",id:"27789106940691111"}"#
        );
        assert_eq!(
            doc_id_in(js, "usePolarisUnfollowMutation").as_deref(),
            Some("27789106940691111")
        );
        assert_eq!(
            doc_id_in(js, "usePolarisFollowMutation").as_deref(),
            Some("26508036048874888")
        );
    }

    #[test]
    fn a_chunk_without_the_mutation_finds_nothing() {
        let js = r#"params:{id:"11111111111111111",name:"useSomethingElseMutation"}"#;
        assert!(doc_id_in(js, "usePolarisFollowMutation").is_none());
    }

    #[test]
    fn a_short_number_is_not_mistaken_for_an_id() {
        let js = r#"{id:"7",name:"usePolarisFollowMutation"}"#;
        assert!(doc_id_in(js, "usePolarisFollowMutation").is_none());
    }

    #[test]
    fn the_bundles_come_out_in_the_order_the_page_names_them() {
        let html = concat!(
            r#"<script src="https://static.cdninstagram.com/rsrc.php/v4/yD/r/first.js"></script>"#,
            r#"<link href="https://static.cdninstagram.com/rsrc.php/v4/yE/r/second.js">"#
        );
        let found = bundles_in(html);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].ends_with("first.js"));
        assert!(found[1].ends_with("second.js"));
    }

    #[test]
    fn a_bundle_written_inside_a_json_string_is_found_too() {
        let html = r#"{"src":"https:\/\/static.cdninstagram.com\/rsrc.php\/v4\/lazy.js","c":1}"#;
        let found = bundles_in(html);
        assert_eq!(
            found,
            vec!["https://static.cdninstagram.com/rsrc.php/v4/lazy.js"],
            "the escaped form has to be unescaped, not skipped"
        );
    }

    #[test]
    fn a_bundle_named_twice_is_fetched_once() {
        let once = "https://static.cdninstagram.com/rsrc.php/v4/a.js";
        let html = format!(r#"<script src="{once}"></script><script src="{once}"></script>"#);
        assert_eq!(bundles_in(&html).len(), 1);
    }

    #[test]
    fn a_script_somewhere_else_is_not_walked() {
        let html = r#"<script src="https://evil.example/rsrc.php/x.js"></script>
                      <script src="https://static.cdninstagram.com.evil.example/a.js"></script>"#;
        assert!(bundles_in(html).is_empty());
    }

    #[test]
    fn a_bundle_is_a_script_on_the_fixed_cdn_address() {
        assert!(is_bundle(
            "https://static.cdninstagram.com/rsrc.php/v4/a.js"
        ));
        for not in [
            "http://127.0.0.1:9/rsrc.php/v4/a.js",
            "https://static.cdninstagram.com.evil.example/a.js",
            "http://static.cdninstagram.com/a.js",
            "https://static.cdninstagram.com/a.css",
            "https://evil.example/https://static.cdninstagram.com/a.js",
        ] {
            assert!(!is_bundle(not), "{not}");
        }
    }

    #[test]
    fn only_scripts_are_walked() {
        let html = r#"<img src="https://static.cdninstagram.com/rsrc.php/v4/logo.png">"#;
        assert!(bundles_in(html).is_empty());
    }

    #[test]
    fn the_body_carries_what_the_site_carries() {
        let tokens = PageTokens {
            fb_dtsg: Secret::new("TOKEN".to_string()),
            lsd: Secret::new("LSD".to_string()),
        };
        let body = mutation_body(&tokens, Mutation::Unfollow, "27789106940691111", Pk::new(7))
            .expect("an unfollow's form");
        let field = |name: &str| {
            body.iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        assert_eq!(
            field("fb_api_req_friendly_name"),
            "usePolarisUnfollowMutation"
        );
        assert_eq!(field("doc_id"), "27789106940691111");
        assert_eq!(field("fb_dtsg"), "TOKEN");
        assert_eq!(field("jazoest"), jazoest("TOKEN"));
        assert!(field("variables").contains(r#""target_user_id":"7""#));
    }

    #[test]
    fn no_relay_telemetry_is_invented() {
        let tokens = PageTokens {
            fb_dtsg: Secret::new("TOKEN".to_string()),
            lsd: Secret::new("LSD".to_string()),
        };
        let body = mutation_body(&tokens, Mutation::Follow, "1", Pk::new(7)).expect("a form");
        for invented in ["__dyn", "__csr", "__hsdp", "__hblp", "__sjsp", "__spin_t"] {
            assert!(
                !body.iter().any(|(k, _)| k == invented),
                "{invented} was made up"
            );
        }
    }

    #[test]
    fn the_variables_name_the_account_and_the_screen() {
        let vars = variables(Mutation::Follow, Target::Account(Pk::new(528817151)))
            .expect("a follow's variables");
        assert!(vars.contains(r#""target_user_id":"528817151""#), "{vars}");
        assert!(vars.contains(r#""container_module":"profile""#), "{vars}");
    }

    fn a_reel() -> LikedReel {
        let answer = serde_json::json!({ "data": {
            crate::allowlist::Operation::ClipsHome.root_field(): { "edges": [{ "node": {
                "media": {
                    "pk": "3100000000000000001",
                    "code": "a",
                    "product_type": "clips",
                    "organic_tracking_token": "invented-token",
                },
            }}]},
        }});
        let page = crate::model::clips::Connection::of(&answer).expect("a page");
        page.items[0].liked().expect("a reel with its token")
    }

    #[test]
    fn a_like_is_its_reel_and_token_and_the_page_adds_the_actor() {
        let reel = a_reel();
        let like = variables(Mutation::LikeReel, Target::Reel(&reel)).expect("a like");
        assert_eq!(
            like,
            r#"{"input":{"container_module":"reels_tab","media_id":"3100000000000000001","tracking_token":"invented-token"}}"#
        );
        let unlike = variables(Mutation::UnlikeReel, Target::Reel(&reel)).expect("an unlike");
        assert_eq!(
            unlike,
            r#"{"input":{"media_id":"3100000000000000001","tracking_token":"invented-token"}}"#
        );
        assert_eq!(
            with_the_actor(Mutation::LikeReel, &like, "17841400000000001", 1).as_deref(),
            Some(
                r#"{"input":{"actor_id":"17841400000000001","client_mutation_id":"1","container_module":"reels_tab","media_id":"3100000000000000001","tracking_token":"invented-token"}}"#
            )
        );
        assert_eq!(
            with_the_actor(Mutation::UnlikeReel, &unlike, "17841400000000001", 2).as_deref(),
            Some(
                r#"{"input":{"actor_id":"17841400000000001","client_mutation_id":"2","media_id":"3100000000000000001","tracking_token":"invented-token"}}"#
            )
        );
        assert_eq!(with_the_actor(Mutation::UnlikeReel, &like, "1", 1), None);
        assert_eq!(with_the_actor(Mutation::LikeReel, &unlike, "1", 1), None);
        let follow = variables(Mutation::Follow, Target::Account(Pk::new(7))).expect("a follow");
        assert_eq!(with_the_actor(Mutation::Follow, &follow, "1", 1), None);
        let whole = with_the_actor(Mutation::LikeReel, &like, "1", 1).expect("a like");
        assert_eq!(with_the_actor(Mutation::LikeReel, &whole, "1", 2), None);
    }

    #[test]
    fn a_write_is_made_to_its_own_kind_of_target_alone() {
        let reel = a_reel();
        assert_eq!(variables(Mutation::Follow, Target::Reel(&reel)), None);
        assert_eq!(
            variables(Mutation::LikeReel, Target::Account(Pk::new(7))),
            None
        );
        let tokens = PageTokens {
            fb_dtsg: Secret::new("TOKEN".to_string()),
            lsd: Secret::new("LSD".to_string()),
        };
        for like in [Mutation::LikeReel, Mutation::UnlikeReel] {
            assert_eq!(mutation_body(&tokens, like, "1", Pk::new(7)), None);
        }
    }

    #[test]
    fn a_posts_write_is_its_post_and_the_page_adds_the_rest() {
        let post = Target::Post(MediaPk::new(3100000000000000001));
        let half = |mutation| variables(mutation, post).expect("a post's write");
        assert_eq!(
            half(Mutation::LikePost),
            r#"{"include_hidden_likes_string_variant":true,"input":{"container_module":"feed_timeline","media_id":"3100000000000000001"}}"#
        );
        assert_eq!(
            half(Mutation::UnlikePost),
            r#"{"include_hidden_likes_string_variant":true,"input":{"media_id":"3100000000000000001"}}"#
        );
        assert_eq!(
            half(Mutation::SavePost),
            r#"{"input":{"container_module":"feed_timeline","inventory_source":null,"logging_info_token":null,"media_id":"3100000000000000001","nav_chain":"PolarisFeedRoot:feedPage:1:via_cold_start"}}"#
        );
        assert_eq!(
            half(Mutation::UnsavePost),
            r#"{"input":{"media_id":"3100000000000000001"}}"#
        );
        let whole = |mutation, token| {
            post_with_the_actor(mutation, &half(mutation), "17841400000000001", 3, token)
        };
        assert_eq!(
            whole(Mutation::LikePost, Some("invented-token")).as_deref(),
            Some(
                r#"{"include_hidden_likes_string_variant":true,"input":{"actor_id":"17841400000000001","client_mutation_id":"3","container_module":"feed_timeline","media_id":"3100000000000000001","tracking_token":"invented-token"}}"#
            )
        );
        assert_eq!(
            whole(Mutation::UnlikePost, Some("invented-token")).as_deref(),
            Some(
                r#"{"include_hidden_likes_string_variant":true,"input":{"actor_id":"17841400000000001","client_mutation_id":"3","media_id":"3100000000000000001","tracking_token":"invented-token"}}"#
            )
        );
        assert_eq!(
            whole(Mutation::SavePost, None).as_deref(),
            Some(
                r#"{"input":{"actor_id":"17841400000000001","client_mutation_id":"3","container_module":"feed_timeline","inventory_source":null,"logging_info_token":null,"media_id":"3100000000000000001","nav_chain":"PolarisFeedRoot:feedPage:1:via_cold_start"}}"#
            )
        );
        assert_eq!(
            whole(Mutation::UnsavePost, None).as_deref(),
            Some(
                r#"{"input":{"actor_id":"17841400000000001","client_mutation_id":"3","media_id":"3100000000000000001"}}"#
            )
        );
        assert_eq!(whole(Mutation::LikePost, None), None);
        assert_eq!(whole(Mutation::UnlikePost, Some("")), None);
        assert_eq!(whole(Mutation::SavePost, Some("invented-token")), None);
        assert_eq!(
            post_with_the_actor(
                Mutation::UnlikePost,
                &half(Mutation::LikePost),
                "1",
                1,
                Some("t")
            ),
            None
        );
        assert_eq!(
            post_with_the_actor(
                Mutation::SavePost,
                &half(Mutation::UnsavePost),
                "1",
                1,
                None
            ),
            None
        );
        let done = whole(Mutation::SavePost, None).expect("a save");
        assert_eq!(
            post_with_the_actor(Mutation::SavePost, &done, "1", 2, None),
            None
        );
        assert_eq!(variables(Mutation::LikeReel, post), None);
        assert_eq!(
            variables(Mutation::LikePost, Target::Account(Pk::new(7))),
            None
        );
        let tokens = PageTokens {
            fb_dtsg: Secret::new("TOKEN".to_string()),
            lsd: Secret::new("LSD".to_string()),
        };
        for write in [
            Mutation::LikePost,
            Mutation::UnlikePost,
            Mutation::SavePost,
            Mutation::UnsavePost,
        ] {
            assert_eq!(mutation_body(&tokens, write, "1", Pk::new(7)), None);
        }
    }
}
