//! The writes, which the web serves through Relay only, and what a mutation
//! is built from: **twelve variants carry them** (a follow, an unfollow, a
//! reel's like and its undo, a post's like, its undo, its save, its undo,
//! its repost and its undo, and a story's like and its undo), **and there is
//! no thirteenth**.
//!
//! The August 2026 capture of the real web client showed the Follow button
//! sending `POST /api/graphql` with `fb_api_req_friendly_name:
//! usePolarisFollowMutation`. The REST spellings are the mobile app's:
//! `/api/v1/friendships/create/{pk}/` answers 200 with the app's HTML shell and
//! `/web/friendships/{pk}/follow/` answers 404 (both sent live; neither
//! changed anything).
//!
//! `fb_dtsg` and `lsd` come from the HTML of a logged-in page, `jazoest` is
//! computed ([`jazoest`]), and the `doc_id` is **discovered from the page's own
//! JavaScript** ([`doc_id_in`]), since Instagram rotates them. From the browser
//! the tab builds the app's 29 fields ([`crate::web`]); without one, the twelve
//! of [`mutation_body`], and none of the app's telemetry, which would describe
//! a browsing session that did not happen. **A like goes from the browser
//! alone**: a reel's from the reels tab, under the reels feed's route
//! ([`CLIPS_ROUTE`]), a post's, its save and its repost from the home tab,
//! under the home feed's ([`crate::web::FEED_ROUTE`]), a story's from the
//! home tab too, under the story viewer's ([`crate::web::STORIES_ROUTE`]).

use snob_core::Pk;
use snob_core::secret::Secret;

use crate::model::clips::LikedReel;
use crate::shortcode::MediaPk;

/// What a run already knows about the mutation identifiers. Discovery costs
/// megabytes of bundles, so it is cached: once per rotation, not per follow.
///
/// A trait because the database remembers and this crate opens none.
/// **Deliberately not `Send + Sync`**: `rusqlite::Connection` is neither.
pub trait DocIds {
    fn get(&self, friendly_name: &str) -> Option<String>;
    fn put(&self, friendly_name: &str, doc_id: &str);
}

/// The two tokens a page hands out, which together authorize a mutation.
/// Credentials, hence `Secret`.
#[derive(Debug)]
pub struct PageTokens {
    pub fb_dtsg: Secret,
    pub lsd: Secret,
}

/// The writes snob makes, by the mutation each goes out as: a follow, an
/// unfollow, a reel's like and its undo (the web's generic media like), and
/// a post of the home feed's like, its undo, its save, its undo, its repost
/// to the person's followers and its undo, and a story of the home tray's
/// like and its undo.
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
    /// Every write this program can make, as a value a test can read. The
    /// matches below have no wildcard arm on purpose.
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

    /// Where the write goes: on the mutation, never at the call site.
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

    /// The name the request announces itself with, and the one looked for
    /// when discovering the `doc_id`: one constant, so they cannot disagree.
    /// The like's two are openings of `crates/snob-core/tests/no_seen.rs`.
    /// **A post's like is a reel's by name** (the recording of 2026-12-17):
    /// the route, the number and the variables tell them apart.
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

    /// The `__crn` it is sent under: a profile's for a follow and an
    /// unfollow, the reels feed's for a reel's like and its undo (the
    /// recording of 2026-11-22), the home feed's for a post's six and the
    /// story viewer's for a story's two (the recording of 2026-12-17).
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

    /// Whether it is made to a reel, from the reels tab, rather than to an
    /// account, a post or a story.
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

    /// Whether it is made to a post the home feed served, from the home tab.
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

    /// Whether it is made to a story the home tray's gallery served, from
    /// the home tab on the story's own address.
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

    /// Whether it sends back the tracking token the feed served with its
    /// post: a post's like and its undo.
    pub fn sends_the_token(self) -> bool {
        matches!(self, Self::LikePost | Self::UnlikePost)
    }

    /// Whether a refused number is looked for again
    /// ([`crate::client::IgClient::doc_id_for`]): a follow's and a reel's
    /// like's. **A post's six and a story's two go under their recorded
    /// numbers alone**: a second attempt is a second press nobody made, so
    /// one that fails says so and the person presses again.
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

    /// The identifier as captured on 21 August 2026 (Chrome 151, `POST
    /// /api/graphql`), the like's and its undo's on 22 November 2026: a
    /// seed. A post's six and a story's two as recorded on 17 December 2026,
    /// the only number each goes under ([`Mutation::rediscovered`]).
    ///
    /// Discovering it on the way in is not buildable: the mutation lives in a
    /// chunk loaded on demand, in none of the about 440 bundles a profile page
    /// names (measured August 2026: sixty opened, about seven megabytes, no
    /// match). When the seed is refused,
    /// [`crate::client::IgClient::doc_id_for`] tries the walk anyway.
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

/// What a write is made to.
#[derive(Debug, Clone, Copy)]
pub enum Target<'a> {
    /// The account a follow or an unfollow is made to.
    Account(Pk),
    /// The reel a like or its undo is made to, as a clips answer or a reel's
    /// document served it.
    Reel(&'a LikedReel),
    /// The post of the home feed a like, a save, a repost or their undo is
    /// made to:
    /// its pk alone, the home tab adding what it served with it.
    Post(MediaPk),
    /// The story of the home tray's gallery a like or its undo is made to:
    /// its pk alone, the home tab adding the page's actor.
    Story(MediaPk),
}

/// What snob tells Instagram of what was shown: **one report, the play start
/// of a reel the desktop app's Reels viewer showed** (docs/instagram.md,
/// "Hard lines"). Built by `web::played` alone, from a reel a clips answer served,
/// and sent by `IgClient::report` alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Report {
    Play,
}

impl Report {
    /// Every report this program can send, as a value a test can read. The
    /// match below has no wildcard arm on purpose.
    pub const ALL: [Self; 1] = [Self::Play];

    /// Where the report goes: on the report, never at the call site.
    pub fn path(self) -> &'static str {
        match self {
            Self::Play => crate::web::UNIFIED_CVC,
        }
    }
}

/// Instagram's checksum over `fb_dtsg`: the literal `2`, then the sum of the
/// token's bytes, as Facebook's own client computes it. Derived, not a secret.
///
/// Summed as `u64`, which no string held in memory can overflow: a page's
/// form drives it (`guard::claim_form`), and a `u32` sum overflows, a panic
/// in a debug build, past about 16 MiB of bytes.
pub fn jazoest(fb_dtsg: &str) -> String {
    let sum: u64 = fb_dtsg.bytes().map(u64::from).sum();
    format!("2{sum}")
}

/// Pulls `fb_dtsg` and `lsd` out of a rendered page's bootstrap JSON
/// (`["DTSGInitData",[],{"token":"..."}]`, `["LSD",[],{"token":"..."}]`),
/// without parsing megabytes of it.
///
/// `None` when either is missing. A logged-out page carries both too: the
/// page's `PolarisViewer` tells it apart, and the write reads that first.
pub fn extract_tokens(html: &str) -> Option<PageTokens> {
    Some(PageTokens {
        // **The bracket and the comma are part of the marker**: the page also
        // holds `LSDatabaseSingletonLazyWrapper`, and a wrong token would be
        // refused as a stale identifier and spend a second write slot.
        fb_dtsg: Secret::new(token_after(html, r#"["DTSGInitData","#)?),
        lsd: Secret::new(token_after(html, r#"["LSD","#)?),
    })
}

/// The first `"token":"…"` within reach of `marker`. Bounded, so a page
/// missing `DTSGInitData` cannot hand back the `lsd` token as `fb_dtsg`. The
/// window's end is floored to a character boundary: slicing mid-character
/// panics.
fn token_after(html: &str, marker: &str) -> Option<String> {
    /// In every capture the token is within forty bytes of the marker.
    const REACH: usize = 512;

    let at = html.find(marker)?;
    let window = &html[at..html.floor_char_boundary(at + REACH)];
    let key = "\"token\":\"";
    let start = window.find(key)? + key.len();
    let end = window[start..].find('"')? + start;
    let token = &window[start..end];
    (!token.is_empty()).then(|| token.to_string())
}

/// Finds the `doc_id` of a named mutation in a compiled Relay artifact, where
/// `name:"usePolarisFollowMutation"` sits beside `id:"26508036048874888"`, in
/// either order. Only a long, all-digit id is taken.
///
/// **The id taken is the one nearest the name, not the first in the window**:
/// the two mutations sit side by side in one chunk, and a first match would
/// follow when asked to unfollow.
pub fn doc_id_in(js: &str, friendly_name: &str) -> Option<String> {
    const REACH: usize = 400;
    /// Instagram's ids are seventeen digits today; no unrelated numeric field
    /// nearby reaches ten.
    const SHORTEST: usize = 10;

    let quoted = format!("\"{friendly_name}\"");
    let at = js.find(&quoted)?;
    // Floored to character boundaries: slicing mid-character panics, and
    // `from_utf8_lossy` leaves three-byte replacement characters.
    let from = js.floor_char_boundary(at.saturating_sub(REACH));
    let to = js.floor_char_boundary(at + quoted.len() + REACH);
    let window = &js[from..to];
    // "Nearest" is the gap between the two spans, not the distance between
    // their starts: measured start to start, the follow id would win the
    // search for the unfollow one.
    let name_at = at - from;
    let name_ends = name_at + quoted.len();

    let mut best: Option<(usize, String)> = None;
    // The same field before and after minification.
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

/// The `variables` object of `mutation` made to `target`, as the site sends
/// it; `None` when the target is not the mutation's kind.
///
/// A follow's whole: `nav_chain` is a constant, since assembling one would
/// invent a path through the site nobody walked. **A like's asked half**:
/// its `input`'s reel and token, and the like's `container_module`; the tab
/// adds the page's actor and the document's count of mutations
/// ([`with_the_actor`]), which only the page knows.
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

/// A like's `variables` whole, from its asked half (`asked`, as
/// [`variables`] makes it): `actor_id`, the page's `av`, and
/// `client_mutation_id`, the document's count of the mutations built on it
/// (`counted`, from 1), added in the recorded order. `None` when `asked` is
/// not that mutation's asked half, exactly.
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

/// The like's container, on the like alone (the recording of 2026-11-22:
/// the unlike carried none).
pub const LIKED_FROM: &str = "reels_tab";

/// A reel like's `variables`, compact, its `input`'s keys in the recorded
/// order: `actor_id` and `client_mutation_id` when known, `container_module`
/// on the like alone, `media_id`, `tracking_token`.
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

/// A post's write's `variables` whole, from its asked half (`asked`, as
/// [`variables`] makes it): the page's actor, the document's count of the
/// mutations built on it (`counted`, from 1), and for a like and its undo
/// the tracking token the feed served with the post (`token`), added in
/// the recorded order. `None` when `asked` is not that mutation's asked
/// half exactly, or a like's token is missing.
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

/// Where a post's like and save are made from, and its save's path there
/// (the recording of 2026-12-17: every one from the feed of a cold home
/// page).
const POSTED_FROM: &str = "feed_timeline";
const FEED_NAV_CHAIN: &str = "PolarisFeedRoot:feedPage:1:via_cold_start";

/// A repost's audience and style, as both reposts of the recording of
/// 2026-12-17 sent them: what they mean is the web's, and is not read.
const REPOST_AUDIENCE: u8 = 7;
const REPOST_STYLE: u8 = 13;

/// A post's write's `variables`, compact, as the recording of 2026-12-17
/// sent each: a like and its undo with `include_hidden_likes_string_variant`
/// before `input`, the like alone naming its container; a save with its
/// container, two nulls and its path; an unsave with the post alone; a
/// repost with its audience, the post, its style and no text, as the web's
/// repost without a note sent it; its undo with the post alone.
/// `actor` and `token` are the tab's to add: the asked half has neither,
/// and a whole like or unlike has both (`None` otherwise).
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

/// A story's like's or its undo's `variables`, compact, as the recording of
/// 2026-12-17 sent both: `input` with the page's actor and the document's
/// count when known, and the story's pk.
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

/// A story's write's `variables` whole, from its asked half (`asked`, as
/// [`variables`] makes it): the page's actor and the document's count of
/// the mutations built on it (`counted`, from 1). `None` when `asked` is
/// not the asked half exactly.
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

/// The `__crn` of a write made from a profile: the route a profile document
/// loads cold, which [`NAV_CHAIN`] describes too.
pub const PROFILE_ROUTE: &str = "comet.igweb.PolarisProfilePostsTabRoute";

/// The `__crn` of the reels feed once it is entered: its navigation, its
/// pages, and every call made from `/reels/<code>/` (5 of 5 pages and 55 of
/// 56 play reports of the recording of 2026-11-22).
pub const CLIPS_ROUTE: &str = "comet.igweb.PolarisClipsTabDesktopProfiledContentRoute";

/// The trailing slash anchors the host: without it
/// `static.cdninstagram.com.evil.example` would match.
const BUNDLE_PREFIX: &str = "https://static.cdninstagram.com/";

/// Whether `url` is a bundle a `doc_id` may be looked for in. Applied to any
/// list of bundles, whoever made it, before one is downloaded.
pub(crate) fn is_bundle(url: &str) -> bool {
    url.starts_with(BUNDLE_PREFIX) && url.ends_with(".js")
}

/// Every JavaScript bundle a page pulls in, **in the page's order**: it lists
/// the chunk its own route needs early. Only the fixed script host is
/// accepted. Most arrive with their slashes escaped, inside JSON strings
/// (`https:\/\/static.cdninstagram.com\/…`): reading only the plain ones
/// finds six of 437.
pub fn bundles_in(html: &str) -> Vec<String> {
    const HOST: &str = "static.cdninstagram.com";

    let mut found: Vec<String> = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find(HOST) {
        let line_start = rest[..at].rfind("https:").filter(|s| at - s <= 10);
        let from = &rest[line_start.unwrap_or(at)..];
        // A backslash is no terminator here: it escapes a slash.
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

/// The form body of a follow or an unfollow, in the browser's order.
/// `__user=0` is what the real request sends, logged in. A like has none:
/// it goes from the browser alone.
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

    /// **Eight variants carry the writes, and there is no ninth.**
    ///
    /// The rule this pins is the writes (docs/instagram.md, "Hard lines"), and it is pinned in two
    /// directions because there are two ways to break it. Adding a variant is
    /// already a compile error -- `path`, `friendly_name`, `seed_doc_id` and
    /// `route` have no wildcard arm between them. What this catches is the
    /// quieter one: pointing a variant that already exists at a different
    /// operation, which changes what the program does to somebody else's
    /// account or post without changing a single type.
    ///
    /// The names are written out rather than derived, so that changing one is
    /// a decision somebody has to make here, in front of this comment. The
    /// like's are built from pieces: `crates/snob-core/tests/no_seen.rs`
    /// lets them stand on their one line above alone.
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
            // Nothing that registers a view. The web client's operation for
            // that is named in `crates/snob-core/tests/no_seen.rs`, which is
            // the one file allowed to write it down; this checks the value that
            // would actually go on the wire, which that guard cannot see.
            let name = mutation.friendly_name();
            assert!(
                !name.contains("Seen"),
                "a write that marks something seen: {name}"
            );
        }
    }

    /// **There is one report, and it is a reel's play start.** A second
    /// variant is a compile error in `path`; what this catches is the one
    /// there is pointed somewhere else: at a story's, a post's or the event
    /// log's path, which would tell Instagram more than the Reels viewer
    /// showed without changing a type.
    #[test]
    fn the_one_report_is_a_reels_play() {
        assert_eq!(Report::ALL, [Report::Play]);
        assert_eq!(Report::Play.path(), crate::web::UNIFIED_CVC);
        assert_eq!(
            Report::Play.path(),
            ["/video/", "unified", "_cvc/"].concat(),
            // From pieces: `no_seen.rs` lets the whole spelling stand in
            // `web.rs` alone.
            "the web's play report"
        );
    }

    /// The literal `2` and the sum of the bytes. Checked against a hand-worked
    /// value rather than against the implementation restated.
    #[test]
    fn jazoest_is_two_and_the_sum_of_the_bytes() {
        // 'a' is 97, three of them is 291.
        assert_eq!(jazoest("aaa"), "2291");
        assert_eq!(jazoest(""), "20");
    }

    /// A form's token of any length sums without overflowing: past
    /// `u32::MAX` the sum still comes out whole.
    #[test]
    fn jazoest_of_an_absurdly_long_token_does_not_overflow() {
        let long = "\u{ff}".repeat(12_000_000);
        let expected = 12_000_000u64 * (0xc3 + 0xbf);
        assert!(expected > u64::from(u32::MAX));
        assert_eq!(jazoest(&long), format!("2{expected}"));
    }

    /// The shape the page really has, trimmed to the two markers.
    const PAGE: &str = r#"...{"define":[["DTSGInitData",[],{"token":"NAfyABC:123:456","async_get_token":"x"},258],
        ["LSD",[],{"token":"G8i4s1ETVk"},323]]}..."#;

    #[test]
    fn both_tokens_come_out_of_a_rendered_page() {
        let tokens = extract_tokens(PAGE).expect("a logged-in page has both");
        assert_eq!(tokens.fb_dtsg.expose(), "NAfyABC:123:456");
        assert_eq!(tokens.lsd.expose(), "G8i4s1ETVk");
    }

    /// A page without `DTSGInitData` has no `fb_dtsg`, and that has to be
    /// `None` rather than the next token further down the file — which is what
    /// an unbounded search would return, and would send the `lsd` where the
    /// `fb_dtsg` goes.
    #[test]
    fn a_page_without_the_marker_does_not_borrow_the_next_token() {
        let no_dtsg = r#"["LSD",[],{"token":"onlythisone"}]"#;
        assert!(extract_tokens(no_dtsg).is_none());
    }

    /// **A decoy before the real entry must not win.**
    ///
    /// The test above covers the marker being *absent*. This covers it being
    /// present twice, which is the case the real page is one reordering away
    /// from: `LSDatabaseSingletonLazyWrapper` appears five times in a profile
    /// page, and a bare three-character `LSD` search would have taken whatever
    /// token sat near the first one it met.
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

    /// **A page with an accent in it must not end the process.**
    ///
    /// The window is a byte count and the page is UTF-8, so a character lying
    /// across the far edge was a panic rather than a miss. Swept across the
    /// edge rather than placed on it, because the arithmetic that decides
    /// which byte the edge is on is the arithmetic under test.
    #[test]
    fn a_multi_byte_character_on_the_window_edge_is_not_a_panic() {
        let marker = "[\"DTSGInitData\",";
        // The marker is sixteen bytes and the reach is five hundred and
        // twelve, so the edge falls on the character when the filler is around
        // four hundred and ninety-five. Swept, not pinned, so the test does not
        // depend on my arithmetic being right.
        for filler in 490..500 {
            let page = format!(
                "{marker}{}\u{e9}[],{{\"token\":\"t\"}}][\"LSD\",[],{{\"token\":\"l\"}}]",
                "x".repeat(filler)
            );
            // The answer may be `None` -- the token is past the reach at these
            // lengths. What it may not be is an abort.
            let _ = extract_tokens(&page);
        }

        // And with the character in the way but the token still inside, the
        // token still comes out.
        let near = format!("{marker}\u{e9}[],{{\"token\":\"t\"}}][\"LSD\",[],{{\"token\":\"l\"}}]");
        let tokens = extract_tokens(&near).expect("both tokens are within reach");
        assert_eq!(tokens.fb_dtsg.expose(), "t");
        assert_eq!(tokens.lsd.expose(), "l");
    }

    /// The same hazard on the recovery path, where it matters more: the text is
    /// `from_utf8_lossy` of a minified bundle, so it is dense with three-byte
    /// replacement characters, and this is the code that only runs on the day a
    /// `doc_id` has already rotated.
    #[test]
    fn a_lossy_bundle_does_not_panic_the_discovery_walk() {
        let name = "\"usePolarisFollowMutation\"";
        let tail = ",id:\"26508036048874888\"";

        // Below the window: a replacement character where `at - 400` falls.
        for pad in 394..404 {
            let js = format!("\u{fffd}{}{name}{tail}", "y".repeat(pad));
            assert_eq!(
                doc_id_in(&js, "usePolarisFollowMutation").as_deref(),
                Some("26508036048874888"),
                "lower edge, pad {pad}"
            );
        }

        // Above it: one where `at + len + 400` falls.
        for pad in 370..382 {
            let js = format!("{name}{tail}{}\u{fffd}", "z".repeat(pad));
            assert_eq!(
                doc_id_in(&js, "usePolarisFollowMutation").as_deref(),
                Some("26508036048874888"),
                "upper edge, pad {pad}"
            );
        }
    }

    /// Minified Relay, in both the orders the minifier produces.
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

    /// The two mutations must not be confused for each other. They sit in the
    /// same file, so a search that found the nearest id rather than the right
    /// one would follow when asked to unfollow.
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

    /// A chunk that does not contain the mutation says so, rather than handing
    /// back somebody else's id.
    #[test]
    fn a_chunk_without_the_mutation_finds_nothing() {
        let js = r#"params:{id:"11111111111111111",name:"useSomethingElseMutation"}"#;
        assert!(doc_id_in(js, "usePolarisFollowMutation").is_none());
    }

    /// A short number near the name is not an id. Without the length floor,
    /// `version:2` or an array index next to the name would be sent as one.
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

    /// **The escaped form is most of them.** A page writes a handful plainly in
    /// `<script src>` and every other one inside a JSON string, where the
    /// slashes are escaped. Reading only the plain ones looks like it works and
    /// finds one and a half per cent of what is there — measured on a real
    /// profile page: six out of four hundred and thirty-seven.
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

    /// A page names the same bundle in more than one place. Fetching it twice
    /// is two requests for one answer.
    #[test]
    fn a_bundle_named_twice_is_fetched_once() {
        let once = "https://static.cdninstagram.com/rsrc.php/v4/a.js";
        let html = format!(r#"<script src="{once}"></script><script src="{once}"></script>"#);
        assert_eq!(bundles_in(&html).len(), 1);
    }

    /// **Only Instagram's script host.** A page is full of URLs and some of
    /// them point at places this tool has no business fetching from; the host
    /// is fixed in the code rather than read out of the document, which is what
    /// makes walking the list safe.
    #[test]
    fn a_script_somewhere_else_is_not_walked() {
        let html = r#"<script src="https://evil.example/rsrc.php/x.js"></script>
                      <script src="https://static.cdninstagram.com.evil.example/a.js"></script>"#;
        assert!(bundles_in(html).is_empty());
    }

    /// The same rule for a list handed over whole, whoever made it.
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

    /// Things that are not JavaScript are not JavaScript.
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
        // Derived, not fetched, and derived from the token beside it.
        assert_eq!(field("jazoest"), jazoest("TOKEN"));
        assert!(field("variables").contains(r#""target_user_id":"7""#));
    }

    /// **The telemetry the browser attaches is not sent.** It is Relay's record
    /// of what the page had already loaded; inventing it would describe a
    /// browsing session that did not happen, and it is kilobytes long.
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

    /// A reel a clips answer served, with an invented token.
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

    /// A like asks for its reel and token, the like alone naming its
    /// container; the page adds its actor and its count, in the recorded
    /// order, and nothing else is taken as a like's asked half.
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
        // The like's half is not the unlike's, a follow's is no like's, and
        // a half that already names an actor is not a half.
        assert_eq!(with_the_actor(Mutation::UnlikeReel, &like, "1", 1), None);
        assert_eq!(with_the_actor(Mutation::LikeReel, &unlike, "1", 1), None);
        let follow = variables(Mutation::Follow, Target::Account(Pk::new(7))).expect("a follow");
        assert_eq!(with_the_actor(Mutation::Follow, &follow, "1", 1), None);
        let whole = with_the_actor(Mutation::LikeReel, &like, "1", 1).expect("a like");
        assert_eq!(with_the_actor(Mutation::LikeReel, &whole, "1", 2), None);
    }

    /// A follow is made to an account and a like to a reel, never the other
    /// way, and a like has no form without a browser.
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

    /// A post's write asks for its post alone; the page adds its actor, its
    /// count and, for a like and its undo, the token the feed served, in the
    /// recorded order, and refuses a like without one.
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
        // A like with no token, or an empty one, and a save with one.
        assert_eq!(whole(Mutation::LikePost, None), None);
        assert_eq!(whole(Mutation::UnlikePost, Some("")), None);
        assert_eq!(whole(Mutation::SavePost, Some("invented-token")), None);
        // One verb's half is not another's, and a whole is not a half.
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
        // A post's write is made to a post, and a post's to nothing else.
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
