//! Models of Instagram's responses. **Everything but `pk` is optional**: this
//! is an undocumented API, and one unexpected `null` must not bring down a
//! walk. The JSON contract snob prints is `snob_core::model`, kept separate.

use serde::Deserialize;
use snob_core::{Epoch, Pk};

pub mod clips;
pub mod comet;
pub mod comments;
pub mod dash;
pub mod home;
pub mod post;
pub mod web;

/// An account as it appears in a followers or following list.
#[derive(Debug, Clone, Deserialize)]
pub struct UserSummary {
    #[serde(deserialize_with = "flexible_pk")]
    pub pk: Pk,
    pub username: String,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub is_private: Option<bool>,
    #[serde(default)]
    pub is_verified: Option<bool>,
    #[serde(default)]
    pub profile_pic_url: Option<String>,
    /// The account keeps the default picture: on 200 list rows of 200 in the
    /// capture of 2026-11-21.
    #[serde(default, rename = "has_anonymous_profile_picture")]
    pub anonymous_picture: Option<bool>,
    /// How the viewer stands with it, as the app's `show_many` after the page
    /// answered (`IgClient::statuses`); never in the page itself.
    #[serde(skip)]
    pub standing: Option<Standing>,
}

impl From<&UserSummary> for snob_core::model::User {
    fn from(u: &UserSummary) -> Self {
        Self {
            pk: u.pk,
            username: u.username.clone(),
            full_name: u.full_name.clone(),
            is_private: u.is_private,
            is_verified: u.is_verified,
            pfp_url: u.profile_pic_url.clone(),
            pfp_anonymous: u.anonymous_picture,
            you_follow: u.standing.map(|s| s.following),
            you_requested: u.standing.map(|s| s.requested),
        }
    }
}

/// Whether the viewer follows an account, and whether a request to follow it
/// is pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub following: bool,
    pub requested: bool,
}

/// How the viewer stands with each of `asked`, from a `show_many` answer
/// (`friendship_statuses`, keyed by the pk as text). **An entry counts only
/// when it says both halves as booleans** (535 entries of 536 over the
/// captures of 2026-11-13, 2026-11-14 and 2026-11-21): the empty object the
/// last recorded, or a half missing, leaves that account unknown. No other
/// key is read, and an account not asked about is never named.
pub fn standings(
    answer: &serde_json::Value,
    asked: &[Pk],
) -> std::collections::HashMap<Pk, Standing> {
    let Some(statuses) = answer
        .get("friendship_statuses")
        .and_then(serde_json::Value::as_object)
    else {
        return std::collections::HashMap::new();
    };
    asked
        .iter()
        .filter_map(|&pk| {
            let entry = statuses.get(&pk.get().to_string())?;
            let following = entry.get("following")?.as_bool()?;
            let requested = entry.get("outgoing_request")?.as_bool()?;
            Some((
                pk,
                Standing {
                    following,
                    requested,
                },
            ))
        })
        .collect()
}

impl From<snob_core::model::ListKind> for crate::client::Direction {
    fn from(kind: snob_core::model::ListKind) -> Self {
        match kind {
            snob_core::model::ListKind::Followers => Self::Followers,
            snob_core::model::ListKind::Following => Self::Following,
        }
    }
}

/// One page of `/api/v1/friendships/{pk}/{followers|following}/`.
#[derive(Debug, Clone, Deserialize)]
pub struct FriendshipsPage {
    #[serde(default)]
    pub users: Vec<UserSummary>,
    /// Absent or empty means the list is done.
    #[serde(default)]
    pub next_max_id: Option<String>,
    /// Instagram's word that it shows only part of the followers list. A value
    /// that is not a boolean reads as absent.
    #[serde(default, deserialize_with = "flag")]
    pub should_limit_list_of_followers: Option<bool>,
    /// The same of the following list.
    #[serde(default, deserialize_with = "flag")]
    pub should_limit_list_of_followings: Option<bool>,
}

impl FriendshipsPage {
    pub fn next_cursor(&self) -> Option<&str> {
        self.next_max_id.as_deref().filter(|c| !c.is_empty())
    }

    /// Whether this page says Instagram shows only part of the list of
    /// `direction`: its flag for that list `true`. **Absent or `false` says
    /// nothing**: every page of the viewer's own lists carried both `false`,
    /// and the one capped list recorded, another account's followers on the
    /// capture of 2026-11-21, carried the followers flag alone.
    pub fn limits(&self, direction: crate::client::Direction) -> bool {
        let flag = match direction {
            crate::client::Direction::Followers => self.should_limit_list_of_followers,
            crate::client::Direction::Following => self.should_limit_list_of_followings,
        };
        flag == Some(true)
    }
}

/// A flag of a list page: a boolean, or absent whatever else it is, so an
/// unexpected value never costs the page.
fn flag<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<bool>, D::Error> {
    Ok(serde_json::Value::deserialize(deserializer)?.as_bool())
}

/// Response of `/api/v1/users/{pk}/info/`.
#[derive(Debug, Clone, Deserialize)]
pub struct UserInfoEnvelope {
    #[serde(default)]
    pub user: Option<UserInfo>,
}

/// Kept apart from [`UserSummary`], which is deserialized once per account on
/// every page of a walk.
#[derive(Debug, Clone, Deserialize)]
pub struct UserInfo {
    pub username: String,
    /// The full-size picture, which only this endpoint offers:
    /// `web_profile_info`'s `_hd` URL tells the CDN to downscale, under the
    /// signature.
    #[serde(default)]
    pub hd_profile_pic_url_info: Option<PictureVersion>,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub biography: Option<String>,
    #[serde(default)]
    pub profile_pic_url: Option<String>,
}

impl UserInfo {
    /// What this answer shows of the account beside its name.
    pub fn face(&self) -> crate::page_values::Face {
        crate::page_values::Face {
            full_name: self.full_name.clone(),
            biography: self.biography.clone(),
            picture: self.profile_pic_url.clone(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PictureVersion {
    pub url: String,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

/// Response of `/api/v1/users/web_profile_info/?username=`.
#[derive(Debug, Clone, Deserialize)]
pub struct WebProfileInfoEnvelope {
    pub data: WebProfileInfoData,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WebProfileInfoData {
    pub user: Option<WebProfileInfo>,
}

/// Which route answered: only some carry the counters
/// ([`WebProfileInfo::counters_are_knowable`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Via {
    /// `/api/v1/users/web_profile_info/`, which answers with everything.
    #[default]
    Profile,
    /// The web client's profile query, by pk, with the counters too.
    Graph,
    /// The search box: an identity and no counters.
    Search,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WebProfileInfo {
    /// Set by whichever route built the value; no response carries it.
    #[serde(skip)]
    pub via: Via,
    #[serde(deserialize_with = "flexible_pk")]
    pub id: Pk,
    pub username: String,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub is_private: Option<bool>,
    #[serde(default)]
    pub is_verified: Option<bool>,
    /// `None` means unknown and must never block anything.
    #[serde(default)]
    pub followed_by_viewer: Option<bool>,
    #[serde(default)]
    pub requested_by_viewer: Option<bool>,
    #[serde(default)]
    pub profile_pic_url: Option<String>,
    /// From `web_profile_info`, despite the name, 320x320 (measured); the
    /// full 1080x1080 comes from [`UserInfo`]. From the profile query
    /// ([`web::ProfilePage`]) it is the full size.
    #[serde(default)]
    pub profile_pic_url_hd: Option<String>,
    #[serde(default, rename = "edge_followed_by")]
    pub followers: Option<CountEdge>,
    #[serde(default, rename = "edge_follow")]
    pub following: Option<CountEdge>,
    /// Whether this account follows the logged-in viewer.
    #[serde(default)]
    pub follows_viewer: Option<bool>,
    /// Whether this account has asked to follow the viewer and is waiting.
    #[serde(default)]
    pub has_requested_viewer: Option<bool>,
    #[serde(default)]
    pub biography: Option<String>,
    #[serde(default)]
    pub external_url: Option<String>,
    #[serde(default, rename = "edge_owner_to_timeline_media")]
    pub posts: Option<CountEdge>,
    /// The accounts the viewer follows that follow this one: the count and
    /// the first three names. The full list is
    /// `IgClient::mutual_followers_page`.
    #[serde(default, rename = "edge_mutual_followed_by")]
    pub mutual: Option<MutualEdge>,
    #[serde(default)]
    pub highlight_reel_count: Option<u64>,
    #[serde(default)]
    pub is_business_account: Option<bool>,
    #[serde(default)]
    pub category_name: Option<String>,
    /// The account keeps the default avatar.
    #[serde(default, rename = "has_anonymous_profile_picture")]
    pub anonymous_picture: Option<bool>,
    /// When the account's newest story was posted, `0` with none up.
    #[serde(default)]
    pub latest_reel_media: Option<i64>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct CountEdge {
    pub count: u64,
}

/// `edge_mutual_followed_by`: a count and a preview of three names, however
/// large the count (verified live in August 2026).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MutualEdge {
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub edges: Vec<UsernameEdge>,
}

impl MutualEdge {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.edges.iter().map(|e| e.node.username.as_str())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct UsernameEdge {
    pub node: UsernameNode,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UsernameNode {
    pub username: String,
}

/// Response of `/api/v1/highlights/{pk}/highlights_tray/`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct HighlightsTray {
    #[serde(default)]
    pub tray: Vec<Highlight>,
}

/// One highlight under an account's bio: the tray entry. Its items are a
/// [`Reel`], asked from `reels_media` with this `id`.
#[derive(Debug, Clone, Deserialize)]
pub struct Highlight {
    /// `highlight:17900000000000001`, prefix and all: the spelling the items
    /// are fetched with.
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub media_count: Option<u64>,
    #[serde(default)]
    pub created_at: Option<Epoch>,
    #[serde(default)]
    pub updated_timestamp: Option<Epoch>,
    #[serde(default)]
    pub cover_media: Option<CoverMedia>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct CoverMedia {
    #[serde(default)]
    pub cropped_image_version: Option<PictureVersion>,
}

/// An account's two counters, as one answer declared them. `None` is a
/// counter the answer did not carry, never zero: a declared zero would make
/// every walk look complete to `pager::verify_completion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counters {
    pub followers: Option<u64>,
    pub following: Option<u64>,
}

impl Counters {
    pub fn of(&self, kind: snob_core::model::ListKind) -> Option<u64> {
        match kind {
            snob_core::model::ListKind::Followers => self.followers,
            snob_core::model::ListKind::Following => self.following,
        }
    }
}

impl WebProfileInfo {
    pub fn follower_count(&self) -> Option<u64> {
        self.followers.map(|e| e.count)
    }

    pub fn following_count(&self) -> Option<u64> {
        self.following.map(|e| e.count)
    }

    pub fn counters(&self) -> Counters {
        Counters {
            followers: self.follower_count(),
            following: self.following_count(),
        }
    }

    /// Whether this route could have answered with counters at all. **Not
    /// whether there are any**: `None` from search is ordinary, `None` from
    /// the profile is odd, and neither is zero.
    pub fn counters_are_knowable(&self) -> bool {
        matches!(self.via, Via::Profile | Via::Graph)
    }

    /// Builds one from what search knows. Everything absent stays absent, the
    /// counters above all.
    pub fn from_search(user: SearchUser) -> Self {
        Self {
            via: Via::Search,
            id: user.pk,
            username: user.username,
            full_name: user.full_name,
            is_private: user.is_private,
            is_verified: user.is_verified,
            // Search's spelling of the two facts the private-account refusal
            // in the engine's `actions::lists::target` turns on.
            followed_by_viewer: user.friendship_status.as_ref().map(|f| f.following),
            requested_by_viewer: user.friendship_status.as_ref().map(|f| f.outgoing_request),
            profile_pic_url: user.profile_pic_url,
            profile_pic_url_hd: None,
            followers: None,
            following: None,
            follows_viewer: user.friendship_status.as_ref().map(|f| f.followed_by),
            has_requested_viewer: None,
            biography: None,
            external_url: None,
            posts: None,
            mutual: None,
            highlight_reel_count: None,
            is_business_account: None,
            category_name: None,
            anonymous_picture: None,
            latest_reel_media: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Identity {
    pub pk: Pk,
    pub username: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum NumberOrText {
    Number(u64),
    Text(String),
}

/// Instagram returns the id as a number or as a string, by endpoint.
fn flexible_pk<'de, D>(deserializer: D) -> Result<Pk, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error as _;

    match NumberOrText::deserialize(deserializer)? {
        NumberOrText::Number(n) => Ok(Pk::new(n)),
        NumberOrText::Text(s) => s.parse().map_err(D::Error::custom),
    }
}

/// A field GraphQL may answer `null` for, read as its default.
fn nullable<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// A value a viewer only shows: read when it is what is expected, and
/// absent whatever else is there, so it never costs the item it is in.
fn shown<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    Ok(serde_json::from_value(serde_json::Value::deserialize(deserializer)?).ok())
}

/// Ids that arrive as numbers or as text, kept as text; `null` is empty.
fn flexible_ids<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<Vec<NumberOrText>>::deserialize(deserializer)?.unwrap_or_default();
    Ok(raw
        .into_iter()
        .map(|raw| match raw {
            NumberOrText::Number(n) => n.to_string(),
            NumberOrText::Text(s) => s,
        })
        .collect())
}

fn flexible_id<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(
        Option::<NumberOrText>::deserialize(deserializer)?.map(|raw| match raw {
            NumberOrText::Number(n) => n.to_string(),
            NumberOrText::Text(s) => s,
        }),
    )
}

/// What Instagram answers to a follow or an unfollow.
///
/// **Three shapes**: the GraphQL envelope under `data`, which is what
/// arrives, and the two REST spellings the web does not serve today (see
/// [`crate::graphql`]), read so that a move onto one changes nothing. What
/// matters is **requested versus following**: following a private account
/// only asks.
#[derive(Debug, Clone, Deserialize)]
pub struct FriendshipResult {
    #[serde(default)]
    pub friendship_status: Option<FriendshipStatus>,
    #[serde(default)]
    pub result: Option<String>,
    /// The GraphQL envelope, which is the one that arrives.
    #[serde(default)]
    pub data: Option<MutationData>,
}

/// `{"data":{"xdt_create_friendship":{"friendship_status":{…}}}}`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MutationData {
    #[serde(default)]
    pub xdt_create_friendship: Option<Box<FriendshipResult>>,
    #[serde(default)]
    pub xdt_destroy_friendship: Option<Box<FriendshipResult>>,
}

impl FriendshipResult {
    /// The relationship as it stands now, whichever shape said so. An
    /// unrecognized word gives the default, every flag false, which the
    /// command reports as "accepted, nothing changed" rather than a success.
    pub fn status(self) -> FriendshipStatus {
        if let Some(inner) = self
            .data
            .and_then(|d| d.xdt_create_friendship.or(d.xdt_destroy_friendship))
        {
            return inner.status();
        }
        if let Some(status) = self.friendship_status {
            return status;
        }
        match self.result.as_deref() {
            Some("following") => FriendshipStatus {
                following: true,
                ..Default::default()
            },
            Some("requested") => FriendshipStatus {
                outgoing_request: true,
                ..Default::default()
            },
            // What an unfollow answers: not following, nothing outstanding.
            _ => FriendshipStatus::default(),
        }
    }
}

/// The relationship, as a mutation's answer and as a search result describe
/// it.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FriendshipStatus {
    #[serde(default)]
    pub following: bool,
    #[serde(default)]
    pub outgoing_request: bool,
    #[serde(default)]
    pub followed_by: bool,
    /// Decides whether a follow became a follow or a request.
    #[serde(default)]
    pub is_private: bool,
}

/// Response of `/api/v1/feed/reels_media/?reel_ids={pk}`. Instagram serves
/// two shapes, a list and a map keyed by id, and which one arrives has moved
/// between versions; [`Self::reel`] reads both.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ReelsMedia {
    #[serde(default)]
    pub reels_media: Vec<Reel>,
    #[serde(default)]
    pub reels: std::collections::HashMap<String, Reel>,
}

impl ReelsMedia {
    /// The one reel asked for. `None` means "no stories", not "no such
    /// account": nothing up answers with both collections empty.
    pub fn reel(self) -> Option<Reel> {
        self.reels_media
            .into_iter()
            .next()
            .or_else(|| self.reels.into_values().next())
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Reel {
    /// The owner's pk, or `highlight:<id>` for a highlight.
    #[serde(default, deserialize_with = "flexible_id")]
    pub id: Option<String>,
    /// GraphQL answers `null` for a reel whose items it did not load.
    #[serde(default, deserialize_with = "nullable")]
    pub items: Vec<ReelItem>,
    #[serde(default)]
    pub user: Option<UserSummary>,
    /// A highlight's title, as its viewer's window names it; `null` on an
    /// account's own reel (the standalone viewer of 2026-11-21).
    #[serde(default, deserialize_with = "shown")]
    pub title: Option<String>,
    /// When its newest item was posted: the newest `taken_at` of its items
    /// on the six highlights and the one reel of the captures of 2026-11-21.
    #[serde(default, deserialize_with = "shown")]
    pub latest_reel_media: Option<i64>,
}

/// One story. `media_type` is Instagram's integer: 1 a photo, 2 a video.
///
/// **What a viewer only shows is read with [`shown`]**: its code, its size,
/// its length, its song, the story it shares and what it was made with are
/// absent when they are not what is expected, and never cost the item.
#[derive(Debug, Clone, Deserialize)]
pub struct ReelItem {
    pub pk: String,
    #[serde(default)]
    pub media_type: u8,
    #[serde(default)]
    pub taken_at: Epoch,
    /// Absent on some items, and then unknown, not "expired at the epoch".
    #[serde(default)]
    pub expiring_at: Option<Epoch>,
    #[serde(default)]
    pub image_versions2: Option<Candidates>,
    /// No sizes on the GraphQL answer, only a `type` and a URL.
    #[serde(default, deserialize_with = "nullable")]
    pub video_versions: Vec<PictureVersion>,
    /// A video's DASH manifest, an MPD as text (`dash::tracks`): wider than
    /// `video_versions` on most story videos of the capture of 2026-11-21.
    #[serde(default)]
    pub video_dash_manifest: Option<String>,
    /// The REST answer's mentions.
    #[serde(default, deserialize_with = "nullable")]
    pub reel_mentions: Vec<ReelMention>,
    /// The GraphQL answer's mentions.
    #[serde(default, deserialize_with = "nullable")]
    pub story_bloks_stickers: Vec<BloksSticker>,
    /// Its shortcode, which its address carries: 11 characters, or 39 on an
    /// item of a private account (188 and 101 of 289 on 2026-11-21).
    #[serde(default, deserialize_with = "shown")]
    pub code: Option<String>,
    /// Whether a video has sound: `null` on every photo, `false` on 6 of
    /// 109 videos, whose manifests held no sound track (2026-11-21).
    #[serde(default, deserialize_with = "shown")]
    pub has_audio: Option<bool>,
    /// A video's length in seconds: 2.9 to 60.0 on 2026-11-21.
    #[serde(default, deserialize_with = "shown")]
    pub video_duration: Option<f64>,
    /// Its own size in pixels, as it was posted.
    #[serde(default, deserialize_with = "shown")]
    pub original_width: Option<u32>,
    #[serde(default, deserialize_with = "shown")]
    pub original_height: Option<u32>,
    /// The song it plays. On videos alone (51 of 109, none of 180 photos),
    /// and never two on one item (2026-11-21).
    #[serde(default, deserialize_with = "shown")]
    pub story_music_stickers: Option<Vec<MusicSticker>>,
    /// The account whose story it shares, which it also mentions (17 of 17
    /// on 2026-11-21).
    #[serde(default, deserialize_with = "shown")]
    pub reshared_story_media_author: Option<ResharedAuthor>,
    /// The glasses it was made with (1 item of 289 on 2026-11-21).
    #[serde(default, deserialize_with = "shown")]
    pub wearable_attribution_info: Option<WearableAttribution>,
    /// Whether the viewer has liked it: on every item of the story
    /// gallery's answers of 2026-12-17.
    #[serde(default, deserialize_with = "shown")]
    pub has_liked: Option<bool>,
    /// The story as the home tray's gallery served it, which the desktop app
    /// may say it showed (`crate::web::story_seen`): never read off an
    /// answer, set by the gallery's reader alone.
    #[serde(skip)]
    pub served: Option<crate::web::ServedStory>,
}

impl ReelItem {
    /// The song its sticker names: the first's.
    pub fn music(&self) -> Option<&MusicAssetInfo> {
        self.story_music_stickers
            .as_ref()?
            .iter()
            .find_map(|sticker| sticker.music_asset_info.as_ref())
    }

    /// The usernames the story mentions. The stickers are read only when
    /// `reel_mentions` names nobody: a REST item can carry both.
    pub fn mentioned(&self) -> impl Iterator<Item = &str> {
        let rest = self
            .reel_mentions
            .iter()
            .filter_map(|m| m.user.as_ref())
            .map(|u| u.username.as_str());
        let from_stickers = rest.clone().next().is_none();
        let graphql = self
            .story_bloks_stickers
            .iter()
            .filter(move |_| from_stickers)
            .filter_map(|s| {
                s.bloks_sticker
                    .as_ref()?
                    .sticker_data
                    .as_ref()?
                    .ig_mention
                    .as_ref()?
                    .username
                    .as_deref()
            });
        rest.chain(graphql)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Candidates {
    #[serde(default, deserialize_with = "nullable")]
    pub candidates: Vec<PictureVersion>,
}

/// `bloks_sticker.sticker_data.ig_mention` is a mention; other stickers are
/// skipped.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BloksSticker {
    #[serde(default)]
    pub bloks_sticker: Option<BloksStickerBody>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BloksStickerBody {
    #[serde(default)]
    pub sticker_data: Option<StickerData>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StickerData {
    #[serde(default)]
    pub ig_mention: Option<Mention>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Mention {
    #[serde(default)]
    pub username: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReelMention {
    #[serde(default)]
    pub user: Option<UserSummary>,
}

/// One of `story_music_stickers`: where the song's sticker is, and the song.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MusicSticker {
    #[serde(default)]
    pub music_asset_info: Option<MusicAssetInfo>,
}

/// The song of a story, as its sticker names it.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MusicAssetInfo {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub display_artist: Option<String>,
    /// Instagram's word that the song is not to be played: `true` on 1 of 51
    /// stickers of 2026-11-21, with a reason in the viewer's language that
    /// said the song was not available then.
    #[serde(default)]
    pub should_mute_audio: Option<bool>,
}

/// `reshared_story_media_author`: whose story an item shares.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ResharedAuthor {
    #[serde(default)]
    pub username: Option<String>,
}

/// `wearable_attribution_info`: what an item was made with.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WearableAttribution {
    /// Its name in the viewer's language: "Gafas de Ray-Ban Meta" on the one
    /// item of 2026-11-21.
    #[serde(default)]
    pub attribution_title: Option<String>,
    /// Instagram's own word for the kind, `greathammerhead` on that item.
    #[serde(default)]
    pub attribution_type: Option<String>,
}

/// The largest of the versions Instagram offers. Missing dimensions sort
/// last; among equals the first listed wins, so a list with no sizes
/// (GraphQL's videos) keeps Instagram's own first choice.
pub fn largest(versions: &[PictureVersion]) -> Option<&PictureVersion> {
    versions
        .iter()
        .rev()
        .max_by_key(|v| (v.width.unwrap_or(0) as u64) * (v.height.unwrap_or(0) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_accepted_as_a_number_or_as_text() {
        let as_text: UserSummary = serde_json::from_str(r#"{"pk":"123","username":"a"}"#).unwrap();
        let as_number: UserSummary = serde_json::from_str(r#"{"pk":123,"username":"a"}"#).unwrap();
        assert_eq!(as_text.pk, Pk::new(123));
        assert_eq!(as_number.pk, Pk::new(123));
    }

    /// A REST item can name a mention in `reel_mentions` and again in a
    /// sticker; it is listed once.
    #[test]
    fn a_mention_in_both_places_is_listed_once() {
        let item = r#"{"pk":"1",
            "reel_mentions":[{"user":{"pk":5,"username":"tagged"}}],
            "story_bloks_stickers":[{"bloks_sticker":{"sticker_data":
                {"ig_mention":{"username":"tagged"}}}}]}"#;
        let item: ReelItem = serde_json::from_str(item).unwrap();
        assert_eq!(item.mentioned().collect::<Vec<_>>(), ["tagged"]);
    }

    /// A REST item that names its mention only in `reel_mentions`: the case
    /// above would still pass with that field unread, since its sticker names
    /// the same account.
    #[test]
    fn a_rest_mention_still_reads() {
        let item = r#"{"pk":"1","reel_mentions":[{"user":{"pk":5,"username":"tagged"}}]}"#;
        let item: ReelItem = serde_json::from_str(item).unwrap();
        assert_eq!(item.mentioned().collect::<Vec<_>>(), ["tagged"]);
    }

    /// What a viewer shows of a story, with the keys of the viewers' answers
    /// of 2026-11-21 and invented values.
    #[test]
    fn a_story_says_its_song_whose_story_it_shares_and_what_it_was_made_with() {
        let item: ReelItem = serde_json::from_str(
            r#"{"pk":"1","media_type":2,"code":"DgBL6Brsu7E","has_audio":true,
                "video_duration":28.003,"original_width":1076,"original_height":1914,
                "story_music_stickers":[{"music_asset_info":{"should_mute_audio":false,
                    "should_mute_audio_reason":"","title":"A Song",
                    "display_artist":"An Artist"},"id":"1614885099841961"}],
                "reshared_story_media_author":{"profile_pic_url":"https://cdn.test/a.jpg",
                    "username":"shared","id":"42"},
                "wearable_attribution_info":{"attribution_title":"Ray-Ban Meta glasses",
                    "attribution_cta_action_url":"https://www.meta.com/",
                    "attribution_type":"greathammerhead"}}"#,
        )
        .unwrap();
        assert_eq!(item.code.as_deref(), Some("DgBL6Brsu7E"));
        assert_eq!(item.has_audio, Some(true));
        assert_eq!(item.video_duration, Some(28.003));
        assert_eq!(
            (item.original_width, item.original_height),
            (Some(1076), Some(1914))
        );
        let song = item.music().expect("a song");
        assert_eq!(song.title.as_deref(), Some("A Song"));
        assert_eq!(song.display_artist.as_deref(), Some("An Artist"));
        assert_eq!(song.should_mute_audio, Some(false));
        let shared = item.reshared_story_media_author.as_ref().unwrap();
        assert_eq!(shared.username.as_deref(), Some("shared"));
        let made = item.wearable_attribution_info.as_ref().unwrap();
        assert_eq!(
            made.attribution_title.as_deref(),
            Some("Ray-Ban Meta glasses")
        );
        assert_eq!(made.attribution_type.as_deref(), Some("greathammerhead"));

        // A photo says none of it, with `null` or without the key.
        let photo: ReelItem = serde_json::from_str(
            r#"{"pk":"2","media_type":1,"has_audio":null,"video_duration":null,
                "story_music_stickers":null,"reshared_story_media_author":null,
                "wearable_attribution_info":null}"#,
        )
        .unwrap();
        assert_eq!(photo.has_audio, None);
        assert_eq!(photo.video_duration, None);
        assert!(photo.music().is_none());
        assert!(photo.reshared_story_media_author.is_none());
        assert!(photo.wearable_attribution_info.is_none());
        assert_eq!(photo.code, None);
    }

    /// A highlight of a viewer's window names itself and its newest item; an
    /// account's own reel has no title.
    #[test]
    fn a_reel_says_its_title_and_when_its_newest_item_was_posted() {
        let highlight: Reel = serde_json::from_str(
            r#"{"id":"highlight:1","items":[],"title":"trip","latest_reel_media":1786281212,
                "cover_media":{"cropped_image_version":{"url":"https://cdn.test/c.jpg"}}}"#,
        )
        .unwrap();
        assert_eq!(highlight.title.as_deref(), Some("trip"));
        assert_eq!(highlight.latest_reel_media, Some(1_786_281_212));
        let own: Reel =
            serde_json::from_str(r#"{"id":"9001","items":null,"title":null,"seen":0}"#).unwrap();
        assert_eq!((own.title, own.latest_reel_media), (None, None));
        let odd: Reel =
            serde_json::from_str(r#"{"id":"9001","title":7,"latest_reel_media":"soon"}"#).unwrap();
        assert_eq!((odd.title, odd.latest_reel_media), (None, None));
    }

    /// Among versions of the same size the first listed wins, REST answers
    /// included.
    #[test]
    fn the_first_of_equal_sizes_is_the_largest() {
        let versions: Vec<PictureVersion> = serde_json::from_str(
            r#"[{"url":"https://cdn.test/small.mp4","width":480,"height":854},
                {"url":"https://cdn.test/first.mp4","width":720,"height":1280},
                {"url":"https://cdn.test/second.mp4","width":720,"height":1280}]"#,
        )
        .unwrap();
        assert_eq!(
            largest(&versions).unwrap().url,
            "https://cdn.test/first.mp4"
        );
    }

    #[test]
    fn missing_fields_are_tolerated() {
        let u: UserSummary = serde_json::from_str(r#"{"pk":1,"username":"a"}"#).unwrap();
        assert_eq!(u.full_name, None);
        assert_eq!(u.is_verified, None);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let json = r#"{"pk":1,"username":"a","field_from_the_future":{"nested":true}}"#;
        let u: UserSummary = serde_json::from_str(json).unwrap();
        assert_eq!(u.username, "a");
    }

    #[test]
    fn a_page_with_no_cursor_is_the_last_one() {
        let empty: FriendshipsPage = serde_json::from_str(r#"{"users":[]}"#).unwrap();
        assert_eq!(empty.next_cursor(), None);

        let empty_string: FriendshipsPage =
            serde_json::from_str(r#"{"users":[],"next_max_id":""}"#).unwrap();
        assert_eq!(empty_string.next_cursor(), None);

        let with_cursor: FriendshipsPage =
            serde_json::from_str(r#"{"users":[],"next_max_id":"QVFB"}"#).unwrap();
        assert_eq!(with_cursor.next_cursor(), Some("QVFB"));
    }

    /// The keys of the capped followers page of the capture of 2026-11-21:
    /// the followers flag `true`, the following one `false`.
    #[test]
    fn only_the_flag_of_the_list_walked_set_true_limits_it() {
        use crate::client::Direction;
        let capped: FriendshipsPage = serde_json::from_str(
            r#"{"users":[],"has_more":false,"page_size":49,"big_list":false,
                "should_limit_list_of_followers":true,
                "should_limit_list_of_followings":false,"status":"ok"}"#,
        )
        .unwrap();
        assert!(capped.limits(Direction::Followers));
        assert!(!capped.limits(Direction::Following));

        let silent: FriendshipsPage = serde_json::from_str(r#"{"users":[]}"#).unwrap();
        assert!(!silent.limits(Direction::Followers));
        assert!(!silent.limits(Direction::Following));

        let odd: FriendshipsPage = serde_json::from_str(
            r#"{"users":[],"should_limit_list_of_followers":"true",
                "should_limit_list_of_followings":null}"#,
        )
        .unwrap();
        assert_eq!(odd.should_limit_list_of_followers, None);
        assert!(!odd.limits(Direction::Followers));
    }

    #[test]
    fn the_profile_counters_are_read() {
        let json = r#"{"data":{"user":{"id":"42","username":"someone","edge_followed_by":{"count":1200},"edge_follow":{"count":340}}}}"#;
        let envelope: WebProfileInfoEnvelope = serde_json::from_str(json).unwrap();
        let u = envelope.data.user.unwrap();
        assert_eq!(u.id, Pk::new(42));
        assert_eq!(u.follower_count(), Some(1200));
        assert_eq!(u.following_count(), Some(340));
        assert_eq!(u.followed_by_viewer, None, "absent means unknown");
        assert_eq!(u.requested_by_viewer, None);
    }

    #[test]
    fn the_viewer_relationship_fields_are_read() {
        let json = r#"{"data":{"user":{"id":1,"username":"ghost","is_private":true,"followed_by_viewer":false,"requested_by_viewer":true}}}"#;
        let envelope: WebProfileInfoEnvelope = serde_json::from_str(json).unwrap();
        let u = envelope.data.user.unwrap();
        assert_eq!(u.is_private, Some(true));
        assert_eq!(u.followed_by_viewer, Some(false));
        assert_eq!(u.requested_by_viewer, Some(true));
    }

    #[test]
    fn a_missing_profile_arrives_as_a_null_user() {
        let envelope: WebProfileInfoEnvelope =
            serde_json::from_str(r#"{"data":{"user":null}}"#).unwrap();
        assert!(envelope.data.user.is_none());
    }

    #[test]
    fn the_wire_model_converts_to_the_domain_one() {
        let wire = UserSummary {
            pk: Pk::new(7),
            username: "someone".into(),
            full_name: Some("Some One".into()),
            is_private: Some(false),
            is_verified: Some(true),
            profile_pic_url: Some("https://example/pic.jpg".into()),
            anonymous_picture: Some(false),
            standing: Some(Standing {
                following: true,
                requested: false,
            }),
        };
        let domain: snob_core::model::User = (&wire).into();
        assert_eq!(domain.pk, Pk::new(7));
        assert_eq!(domain.pfp_url.as_deref(), Some("https://example/pic.jpg"));
        assert_eq!(domain.pfp_anonymous, Some(false));
        assert_eq!(domain.you_follow, Some(true));
        assert_eq!(domain.you_requested, Some(false));

        let unknown: snob_core::model::User = (&UserSummary {
            standing: None,
            anonymous_picture: None,
            ..wire
        })
            .into();
        assert_eq!(unknown.pfp_anonymous, None);
        assert_eq!((unknown.you_follow, unknown.you_requested), (None, None));
    }

    #[test]
    fn a_list_row_reads_its_default_picture_flag() {
        let faceless: UserSummary = serde_json::from_str(
            r#"{"pk":"1","username":"a","has_anonymous_profile_picture":true}"#,
        )
        .unwrap();
        assert_eq!(faceless.anonymous_picture, Some(true));
        let own: UserSummary = serde_json::from_str(
            r#"{"pk":"2","username":"b","has_anonymous_profile_picture":false}"#,
        )
        .unwrap();
        assert_eq!(own.anonymous_picture, Some(false));
        let unsaid: UserSummary = serde_json::from_str(r#"{"pk":"3","username":"c"}"#).unwrap();
        assert_eq!(unsaid.anonymous_picture, None);
        assert_eq!(unsaid.standing, None, "a page never says how a row stands");
    }

    #[test]
    fn show_many_counts_a_row_only_when_it_says_both_halves() {
        let answer: serde_json::Value = serde_json::from_str(
            r#"{"friendship_statuses":{
                "1":{"following":true,"outgoing_request":false,"incoming_request":true},
                "2":{"following":false,"outgoing_request":true},
                "3":{},
                "4":{"following":true},
                "5":{"following":"yes","outgoing_request":false},
                "6":{"following":true,"outgoing_request":false}
            },"status":"ok"}"#,
        )
        .unwrap();
        let asked: Vec<Pk> = (1..=5).map(Pk::new).collect();
        let read = standings(&answer, &asked);
        assert_eq!(
            read.get(&Pk::new(1)),
            Some(&Standing {
                following: true,
                requested: false
            })
        );
        assert_eq!(
            read.get(&Pk::new(2)),
            Some(&Standing {
                following: false,
                requested: true
            })
        );
        for unknown in [3, 4, 5] {
            assert!(!read.contains_key(&Pk::new(unknown)), "{unknown}");
        }
        assert!(
            !read.contains_key(&Pk::new(6)),
            "an account not asked about is never named"
        );
        assert!(standings(&serde_json::json!({"status":"ok"}), &asked).is_empty());
        assert!(standings(&serde_json::json!({"friendship_statuses":[]}), &asked).is_empty());
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        /// Whatever `show_many` answers, reading it neither panics nor names
        /// an account that was not asked about.
        #[test]
        fn show_many_never_panics_and_names_only_the_accounts_asked(
            text in any::<String>(),
            entries in proptest::collection::btree_map(
                0u64..16,
                (
                    proptest::option::of(prop_oneof![
                        any::<bool>().prop_map(serde_json::Value::Bool),
                        any::<i64>().prop_map(serde_json::Value::from),
                        "[a-z]{0,4}".prop_map(serde_json::Value::String),
                    ]),
                    proptest::option::of(any::<bool>()),
                ),
                0..12,
            ),
            asked in proptest::collection::vec(0u64..16, 0..12),
        ) {
            let asked: Vec<Pk> = asked.into_iter().map(Pk::new).collect();
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                for pk in standings(&value, &asked).keys() {
                    prop_assert!(asked.contains(pk));
                }
            }
            let mut statuses = serde_json::Map::new();
            for (pk, (following, requested)) in &entries {
                let mut entry = serde_json::Map::new();
                if let Some(following) = following {
                    entry.insert("following".into(), following.clone());
                }
                if let Some(requested) = requested {
                    entry.insert("outgoing_request".into(), (*requested).into());
                }
                statuses.insert(pk.to_string(), entry.into());
            }
            let answer = serde_json::json!({ "friendship_statuses": statuses });
            let read = standings(&answer, &asked);
            for (pk, standing) in &read {
                prop_assert!(asked.contains(pk));
                let (following, requested) = &entries[&pk.get()];
                prop_assert_eq!(following.as_ref().and_then(serde_json::Value::as_bool), Some(standing.following));
                prop_assert_eq!(*requested, Some(standing.requested));
            }
        }

        /// Whatever a list page's two flags hold, the page is read, and it
        /// limits a list only where that list's flag is the boolean `true`.
        #[test]
        fn a_list_page_is_read_whatever_its_flags_hold(
            followers in proptest::option::of(prop_oneof![
                any::<bool>().prop_map(serde_json::Value::Bool),
                any::<i64>().prop_map(serde_json::Value::from),
                "[a-z]{0,5}".prop_map(serde_json::Value::String),
                Just(serde_json::Value::Null),
                Just(serde_json::json!([true])),
            ]),
            following in proptest::option::of(any::<bool>().prop_map(serde_json::Value::Bool)),
        ) {
            use crate::client::Direction;
            let mut page = serde_json::json!({ "users": [] });
            if let Some(value) = &followers {
                page["should_limit_list_of_followers"] = value.clone();
            }
            if let Some(value) = &following {
                page["should_limit_list_of_followings"] = value.clone();
            }
            let read: FriendshipsPage = serde_json::from_value(page).expect("the page is read");
            prop_assert_eq!(
                read.limits(Direction::Followers),
                followers == Some(serde_json::Value::Bool(true))
            );
            prop_assert_eq!(
                read.limits(Direction::Following),
                following == Some(serde_json::Value::Bool(true))
            );
        }

        /// Whatever the values a viewer only shows hold, the story and its
        /// reel are read, with what a listing needs of them.
        #[test]
        fn a_story_is_read_whatever_it_holds_for_show(
            odd in proptest::collection::vec(any_json(), 10),
        ) {
            let mut item = serde_json::json!({
                "pk": "1",
                "media_type": 2,
                "reel_mentions": [{"user": {"pk": 5, "username": "tagged"}}],
            });
            for (key, value) in [
                "code",
                "has_audio",
                "video_duration",
                "original_width",
                "original_height",
                "story_music_stickers",
                "reshared_story_media_author",
                "wearable_attribution_info",
            ]
            .iter()
            .zip(&odd)
            {
                item[*key] = value.clone();
            }
            let reel = serde_json::json!({
                "id": "highlight:1",
                "items": [item],
                "title": odd[8],
                "latest_reel_media": odd[9],
            });
            let read: Reel = serde_json::from_value(reel).expect("the reel is read");
            prop_assert_eq!(read.id.as_deref(), Some("highlight:1"));
            prop_assert_eq!(read.items.len(), 1);
            prop_assert_eq!(read.items[0].mentioned().collect::<Vec<_>>(), ["tagged"]);
            let _ = read.items[0].music();
        }
    }

    /// Any JSON value, an object's keys being those a story's values for
    /// show are read by as often as not.
    fn any_json() -> impl Strategy<Value = serde_json::Value> {
        let leaf = prop_oneof![
            Just(serde_json::Value::Null),
            any::<bool>().prop_map(serde_json::Value::Bool),
            any::<i64>().prop_map(serde_json::Value::from),
            any::<f64>().prop_map(|number| serde_json::json!(number)),
            ".{0,8}".prop_map(serde_json::Value::String),
        ];
        let key = prop_oneof![
            Just("music_asset_info".to_string()),
            Just("title".to_string()),
            Just("display_artist".to_string()),
            Just("should_mute_audio".to_string()),
            Just("username".to_string()),
            Just("attribution_title".to_string()),
            Just("attribution_type".to_string()),
            "[a-z]{0,4}",
        ];
        leaf.prop_recursive(3, 16, 4, move |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..4).prop_map(serde_json::Value::Array),
                proptest::collection::btree_map(key.clone(), inner, 0..4)
                    .prop_map(|map| serde_json::Value::Object(map.into_iter().collect())),
            ]
        })
    }
}

/// Response of the web client's search box.
///
/// Only the accounts matter here: the endpoint also answers with places and
/// hashtags, and both are ignored rather than modeled.
#[derive(Debug, Clone, Deserialize)]
pub struct TopSearch {
    #[serde(default)]
    pub users: Vec<TopSearchHit>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TopSearchHit {
    pub user: SearchUser,
}

/// What search says about an account.
///
/// **Far less than [`WebProfileInfo`]**, and the gap is the point: there are no
/// counters and no `followed_by_viewer` here, so anything resolved this way has
/// to say "unknown" rather than fill a number in.
#[derive(Debug, Clone, Deserialize)]
pub struct SearchUser {
    #[serde(deserialize_with = "flexible_pk")]
    pub pk: Pk,
    pub username: String,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub is_private: Option<bool>,
    #[serde(default)]
    pub is_verified: Option<bool>,
    #[serde(default)]
    pub profile_pic_url: Option<String>,
    /// What search says about the viewer's relationship to this account.
    ///
    /// The two fields that matter are the two `web_profile_info` spells
    /// `followed_by_viewer` and `requested_by_viewer`, so a private account is
    /// still refused before a page is walked when this route was the one that
    /// answered.
    #[serde(default)]
    pub friendship_status: Option<FriendshipStatus>,
}
