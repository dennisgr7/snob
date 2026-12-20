use serde::Deserialize;
use snob_core::Epoch;

use super::web::Connection;
use super::{Candidates, PictureVersion, flexible_id, flexible_ids, nullable};
use crate::shortcode::MediaPk;

#[derive(Debug, Clone, Deserialize)]
pub struct Media {
    pub pk: MediaPk,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub media_type: u8,
    #[serde(default)]
    pub product_type: Option<String>,
    #[serde(default)]
    pub taken_at: Epoch,
    #[serde(default)]
    pub caption: Option<Caption>,
    #[serde(default)]
    pub like_count: Option<u64>,
    #[serde(default)]
    pub comment_count: Option<u64>,
    #[serde(default)]
    pub play_count: Option<u64>,
    #[serde(default)]
    pub ig_play_count: Option<u64>,
    #[serde(default)]
    pub view_count: Option<u64>,
    #[serde(default)]
    pub like_and_view_counts_disabled: Option<bool>,
    #[serde(default, deserialize_with = "nullable")]
    pub top_likers: Vec<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub facepile_top_likers: Vec<Account>,
    #[serde(default)]
    pub media_repost_count: Option<u64>,
    #[serde(default)]
    pub reshare_count: Option<u64>,
    #[serde(default)]
    pub share_count_disabled: Option<bool>,
    #[serde(default)]
    pub fb_play_count: Option<u64>,
    #[serde(default)]
    pub video_duration: Option<f64>,
    #[serde(default)]
    pub has_audio: Option<bool>,
    #[serde(default)]
    pub video_dash_manifest: Option<String>,
    #[serde(default)]
    pub accessibility_caption: Option<String>,
    #[serde(default, deserialize_with = "flexible_ids")]
    pub timeline_pinned_user_ids: Vec<String>,
    #[serde(default)]
    pub is_paid_partnership: Option<bool>,
    #[serde(default)]
    pub caption_is_edited: Option<bool>,
    #[serde(default, deserialize_with = "lenient_label")]
    pub ai_label_info: Option<AiLabelInfo>,
    #[serde(default)]
    pub clips_metadata: Option<ClipsMetadata>,
    #[serde(default)]
    pub music_metadata: Option<MusicMetadata>,
    #[serde(default)]
    pub usertags: Option<Usertags>,
    #[serde(default, deserialize_with = "nullable")]
    pub coauthor_producers: Vec<Account>,
    #[serde(default)]
    pub user: Option<Account>,
    #[serde(default)]
    pub location: Option<Location>,
    #[serde(default)]
    pub image_versions2: Option<Candidates>,
    #[serde(default, deserialize_with = "nullable")]
    pub video_versions: Vec<PictureVersion>,
    #[serde(default, deserialize_with = "carousel_items")]
    pub carousel_media: Vec<Media>,
    #[serde(default)]
    pub carousel_media_count: Option<u32>,
    #[serde(default)]
    pub original_width: Option<u32>,
    #[serde(default)]
    pub original_height: Option<u32>,
    #[serde(default)]
    pub media_notes: Option<MediaNotes>,
}

fn carousel_items<'de, D>(deserializer: D) -> Result<Vec<Media>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error as _;
    use serde_json::Value;

    let items = Option::<Vec<Value>>::deserialize(deserializer)?.unwrap_or_default();
    items
        .into_iter()
        .map(|mut item| {
            if let Value::Object(fields) = &mut item
                && !fields.contains_key("pk")
                && let Some(pk) = fields.get("id").and_then(Value::as_str).and_then(pk_of_id)
            {
                fields.insert("pk".into(), Value::String(pk.to_string()));
            }
            Media::deserialize(item).map_err(D::Error::custom)
        })
        .collect()
}

fn pk_of_id(id: &str) -> Option<&str> {
    let pk = id.split_once('_').map_or(id, |(pk, _)| pk);
    (!pk.is_empty() && pk.bytes().all(|b| b.is_ascii_digit())).then_some(pk)
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MediaNotes {
    #[serde(default, deserialize_with = "nullable")]
    pub items: Vec<MediaNote>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MediaNote {
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AiLabelInfo {
    #[serde(default, deserialize_with = "lenient_text")]
    pub gen_ai_detection_method: Option<String>,
}

fn lenient_label<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<AiLabelInfo>, D::Error> {
    let value = <serde_json::Value as Deserialize>::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok().flatten())
}

fn lenient_text<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let value = <serde_json::Value as Deserialize>::deserialize(deserializer)?;
    Ok(value.as_str().map(str::to_owned))
}

const MOST_AI_METHOD_BYTES: usize = 48;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Caption {
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Usertags {
    #[serde(default, rename = "in", deserialize_with = "nullable")]
    pub tagged: Vec<Usertag>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Usertag {
    #[serde(default)]
    pub user: Option<Account>,
    #[serde(default, deserialize_with = "lenient_position")]
    pub position: Option<(f64, f64)>,
}

fn lenient_position<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<(f64, f64)>, D::Error> {
    let value = <serde_json::Value as Deserialize>::deserialize(deserializer)?;
    let fraction = |v: &serde_json::Value| v.as_f64().filter(|f| (0.0..=1.0).contains(f));
    Ok(match value.as_array().map(Vec::as_slice) {
        Some([x, y]) => fraction(x).zip(fraction(y)),
        _ => None,
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Account {
    #[serde(default, deserialize_with = "flexible_id")]
    pub pk: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub is_private: Option<bool>,
    #[serde(default)]
    pub is_verified: Option<bool>,
    #[serde(default)]
    pub profile_pic_url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Location {
    #[serde(default, deserialize_with = "flexible_id")]
    pub pk: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lng: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ClipsMetadata {
    #[serde(default)]
    pub audio_type: Option<String>,
    #[serde(default)]
    pub music_info: Option<MusicInfo>,
    #[serde(default)]
    pub original_sound_info: Option<OriginalSound>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MusicMetadata {
    #[serde(default)]
    pub audio_type: Option<String>,
    #[serde(default)]
    pub music_info: Option<MusicInfo>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MusicInfo {
    #[serde(default)]
    pub music_asset_info: Option<MusicAsset>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MusicAsset {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub display_artist: Option<String>,
    #[serde(default)]
    pub ig_username: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OriginalSound {
    #[serde(default)]
    pub original_audio_title: Option<String>,
    #[serde(default)]
    pub ig_artist: Option<Account>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Music {
    pub licensed: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub artist_username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub pk: Option<String>,
    pub username: String,
}

pub const FACEPILE_SHOWN: usize = 3;

impl Media {
    pub fn items(&self) -> Vec<&Media> {
        if self.carousel_media.is_empty() {
            vec![self]
        } else {
            self.carousel_media.iter().collect()
        }
    }

    pub fn best_url(&self) -> Option<&str> {
        widest(&self.video_versions).or_else(|| {
            self.image_versions2
                .as_ref()
                .and_then(|c| widest(&c.candidates))
        })
    }

    pub fn is_video(&self) -> bool {
        self.media_type == 2 || !self.video_versions.is_empty()
    }

    pub fn caption_text(&self) -> &str {
        self.caption
            .as_ref()
            .and_then(|c| c.text.as_deref())
            .unwrap_or_default()
    }

    pub fn owner(&self) -> Option<&str> {
        self.user.as_ref().and_then(|u| u.username.as_deref())
    }

    pub fn tagged(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        let all = std::iter::once(self).chain(self.carousel_media.iter());
        for media in all {
            let tags = media.usertags.iter().flat_map(|t| t.tagged.iter());
            for name in tags.filter_map(|t| t.user.as_ref()?.username.as_deref()) {
                if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                    names.push(name.to_string());
                }
            }
        }
        names
    }

    pub fn mentioned(&self) -> Vec<String> {
        mentions_in(self.caption_text())
    }

    pub fn tagged_accounts(&self) -> Vec<Named> {
        let mut found: Vec<Named> = Vec::new();
        let all = std::iter::once(self).chain(self.carousel_media.iter());
        for media in all {
            let tags = media.usertags.iter().flat_map(|t| t.tagged.iter());
            for account in tags.filter_map(|t| named(t.user.as_ref()?)) {
                if !found
                    .iter()
                    .any(|n| n.username.eq_ignore_ascii_case(&account.username))
                {
                    found.push(account);
                }
            }
        }
        found
    }

    pub fn with_accounts(&self) -> Vec<Named> {
        self.coauthor_producers.iter().filter_map(named).collect()
    }

    pub fn known_likers(&self) -> Vec<Named> {
        let faces: Vec<Named> = self
            .facepile_top_likers
            .iter()
            .filter_map(named)
            .take(FACEPILE_SHOWN)
            .collect();
        if !faces.is_empty() {
            return faces;
        }
        self.top_likers
            .iter()
            .take(FACEPILE_SHOWN)
            .map(|name| Named {
                pk: None,
                username: name.clone(),
            })
            .collect()
    }

    pub fn music(&self) -> Option<Music> {
        let clips = self.clips_metadata.as_ref();
        let song = clips
            .and_then(|c| c.music_info.as_ref())
            .or_else(|| {
                self.music_metadata
                    .as_ref()
                    .and_then(|m| m.music_info.as_ref())
            })
            .and_then(|m| m.music_asset_info.as_ref())
            .filter(|song| song.title.is_some() || song.display_artist.is_some());
        if let Some(song) = song {
            return Some(Music {
                licensed: true,
                title: song.title.clone(),
                artist: song.display_artist.clone(),
                artist_username: song.ig_username.clone(),
            });
        }
        let sound = clips.and_then(|c| c.original_sound_info.as_ref())?;
        let artist = sound.ig_artist.as_ref().and_then(|a| a.username.clone());
        (sound.original_audio_title.is_some() || artist.is_some()).then(|| Music {
            licensed: false,
            title: sound.original_audio_title.clone(),
            artist: artist.clone(),
            artist_username: artist,
        })
    }

    pub fn pinned(&self) -> bool {
        let owner = self.user.as_ref().and_then(|u| u.pk.as_deref());
        let coauthors = self
            .coauthor_producers
            .iter()
            .filter_map(|a| a.pk.as_deref());
        owner
            .into_iter()
            .chain(coauthors)
            .any(|pk| self.timeline_pinned_user_ids.iter().any(|id| id == pk))
    }

    pub fn pinned_for(&self, pk: snob_core::Pk) -> bool {
        self.timeline_pinned_user_ids.contains(&pk.to_string())
    }

    pub fn pinned_on(&self, username: &str) -> bool {
        self.user
            .iter()
            .chain(&self.coauthor_producers)
            .filter(|account| {
                account
                    .username
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(username))
            })
            .filter_map(|account| account.pk.as_deref())
            .any(|pk| self.timeline_pinned_user_ids.iter().any(|id| id == pk))
    }

    pub fn notes(&self) -> Vec<&str> {
        self.media_notes
            .iter()
            .flat_map(|notes| notes.items.iter())
            .filter_map(|note| note.text.as_deref())
            .filter(|text| !text.trim().is_empty())
            .collect()
    }

    pub fn with(&self) -> Vec<String> {
        self.coauthor_producers
            .iter()
            .filter_map(|a| a.username.clone())
            .collect()
    }

    pub fn plays(&self) -> Option<u64> {
        self.play_count.or(self.ig_play_count)
    }

    pub fn views(&self) -> Option<u64> {
        self.view_count
    }

    pub fn ai_label(&self) -> Option<&str> {
        let method = self
            .ai_label_info
            .as_ref()?
            .gen_ai_detection_method
            .as_deref()?;
        let token = (1..=MOST_AI_METHOD_BYTES).contains(&method.len())
            && method
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        (token && method != "NONE").then_some(method)
    }

    pub fn liked_by(&self) -> Option<LikedBy> {
        let name = self.top_likers.first()?.clone();
        let others = if self.like_and_view_counts_disabled == Some(true) {
            None
        } else {
            self.like_count.map(|n| n.saturating_sub(1))
        };
        Some(LikedBy { name, others })
    }
}

fn named(account: &Account) -> Option<Named> {
    Some(Named {
        pk: account.pk.clone(),
        username: account.username.clone()?,
    })
}

fn widest(versions: &[PictureVersion]) -> Option<&str> {
    versions
        .iter()
        .rev()
        .max_by_key(|v| (v.width.unwrap_or(0), v.height.unwrap_or(0)))
        .map(|v| v.url.as_str())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LikedBy {
    pub name: String,
    pub others: Option<u64>,
}

pub fn mentions_in(text: &str) -> Vec<String> {
    let name_char = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_';
    let mut names: Vec<String> = Vec::new();
    let mut previous: Option<char> = None;
    for (at, c) in text.char_indices() {
        let starts = c == '@' && !previous.is_some_and(name_char);
        previous = Some(c);
        if !starts {
            continue;
        }
        let rest = &text[at + 1..];
        let len = rest.find(|c: char| !name_char(c)).unwrap_or(rest.len());
        let name = rest[..len].trim_end_matches('.');
        if crate::allowlist::profile_name(name) && !names.iter().any(|n| n == name) {
            names.push(name.to_string());
        }
    }
    names
}

#[derive(Debug, Clone, Deserialize)]
pub struct TimelinePage {
    #[serde(default)]
    pub data: Option<TimelineData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TimelineData {
    #[serde(
        default,
        rename = "xdt_api__v1__feed__user_timeline_graphql_connection"
    )]
    pub timeline: Option<Connection<Media>>,
}

impl TimelinePage {
    pub fn posts(self) -> (Vec<Media>, Option<String>) {
        let Some(timeline) = self.data.and_then(|d| d.timeline) else {
            return (Vec::new(), None);
        };
        let next = timeline.next_cursor().map(str::to_string);
        (timeline.nodes(), next)
    }
}

pub fn reels_cursor_has_its_shape(cursor: &str) -> bool {
    (1..=MOST_TAB_CURSOR_BYTES).contains(&cursor.len())
        && cursor
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub const MOST_TAB_CURSOR_BYTES: usize = 200;

pub fn tagged_cursor_has_its_shape(cursor: &str) -> bool {
    (1..=20).contains(&cursor.len()) && cursor.bytes().all(|b| b.is_ascii_digit())
}

fn tab_cursor(next: Option<&str>, shaped: fn(&str) -> bool) -> Option<String> {
    let next = next.filter(|next| !next.is_empty() && *next != "None")?;
    if !shaped(next) {
        tracing::warn!(
            bytes = next.len(),
            "a tab's page handed out a cursor of a shape never seen; reading no further"
        );
        return None;
    }
    Some(next.to_string())
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReelsTabPage {
    #[serde(default)]
    pub data: Option<ReelsTabData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReelsTabData {
    #[serde(default, rename = "fetch__XDTUserDict")]
    pub user: Option<ReelsTabUser>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReelsTabUser {
    #[serde(default)]
    pub clips_connection: Option<Connection<ReelsTabNode>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReelsTabNode {
    pub media: Media,
}

impl ReelsTabPage {
    pub fn posts(self) -> (Vec<Media>, Option<String>) {
        let Some(clips) = self
            .data
            .and_then(|d| d.user)
            .and_then(|u| u.clips_connection)
        else {
            return (Vec::new(), None);
        };
        let next = tab_cursor(clips.next_cursor(), reels_cursor_has_its_shape);
        (clips.nodes().into_iter().map(|n| n.media).collect(), next)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaggedTabPage {
    #[serde(default)]
    pub data: Option<TaggedTabData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaggedTabData {
    #[serde(default, rename = "xdt_api__v1__usertags__user_id__feed_connection")]
    pub feed: Option<Connection<Media>>,
}

impl TaggedTabPage {
    pub fn posts(self) -> (Vec<Media>, Option<String>) {
        let Some(feed) = self.data.and_then(|d| d.feed) else {
            return (Vec::new(), None);
        };
        let next = tab_cursor(feed.next_cursor(), tagged_cursor_has_its_shape);
        (feed.nodes(), next)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepostsTabPage {
    #[serde(default)]
    pub data: Option<RepostsTabData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepostsTabData {
    #[serde(default, rename = "fetch__XDTUserDict")]
    pub user: Option<RepostsTabUser>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepostsTabUser {
    #[serde(default)]
    pub user_reposts_timeline: Option<RepostsTimeline>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepostsTimeline {
    #[serde(default, deserialize_with = "nullable")]
    pub repost_grid_items: Vec<RepostItem>,
    #[serde(default)]
    pub repost_more_available: Option<bool>,
    #[serde(default)]
    pub repost_next_max_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepostItem {
    pub media: Media,
}

impl RepostsTabPage {
    pub fn posts(self) -> (Vec<Media>, Option<String>) {
        let Some(timeline) = self
            .data
            .and_then(|d| d.user)
            .and_then(|u| u.user_reposts_timeline)
        else {
            return (Vec::new(), None);
        };
        let next = timeline
            .repost_more_available
            .filter(|more| *more)
            .and_then(|_| {
                tab_cursor(
                    timeline.repost_next_max_id.as_deref(),
                    reels_cursor_has_its_shape,
                )
            });
        let posts = timeline
            .repost_grid_items
            .into_iter()
            .map(|item| item.media)
            .collect();
        (posts, next)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct MediaInfo {
    #[serde(default, deserialize_with = "nullable")]
    pub items: Vec<Media>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CommentsPage {
    #[serde(default, deserialize_with = "nullable")]
    pub comments: Vec<Comment>,
    #[serde(default)]
    pub comment_count: Option<u64>,
    #[serde(default)]
    pub has_more_comments: Option<bool>,
    #[serde(default)]
    pub has_more_headload_comments: Option<bool>,
    #[serde(default)]
    pub next_min_id: Option<String>,
}

impl CommentsPage {
    pub fn next(&self) -> Option<&str> {
        let more =
            self.has_more_headload_comments != Some(false) || self.has_more_comments == Some(true);
        let next = self
            .next_min_id
            .as_deref()
            .filter(|next| more && !next.is_empty())?;
        if !comments_cursor_has_its_shape(next) {
            tracing::warn!(
                bytes = next.len(),
                "a page of comments handed out a cursor of a shape never seen; reading no further"
            );
            return None;
        }
        Some(next)
    }

    pub fn accounts(&self) -> usize {
        self.comments
            .iter()
            .map(|c| 1 + c.preview_child_comments.len())
            .sum()
    }
}

const MOST_CURSOR_BYTES: usize = 1_400;

pub fn comments_cursor_has_its_shape(cursor: &str) -> bool {
    if cursor.len() > MOST_CURSOR_BYTES {
        return false;
    }
    let Ok(serde_json::Value::Object(keys)) = serde_json::from_str(cursor) else {
        return false;
    };
    let digits = |v: &serde_json::Value| {
        v.as_str()
            .is_some_and(|s| (1..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
    };
    let base64 = |v: &serde_json::Value| {
        v.as_str().is_some_and(|s| {
            !s.is_empty()
                && s.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'-' | b'_' | b'=')
                })
        })
    };
    keys.get("cached_comments_cursor").is_some_and(digits)
        && keys.iter().all(|(key, value)| match key.as_str() {
            "cached_comments_cursor" => true,
            "bifilter_token" => base64(value),
            _ => false,
        })
}

#[derive(Debug, Clone, Deserialize)]
pub struct LikersPage {
    #[serde(default, deserialize_with = "nullable")]
    pub users: Vec<Liker>,
    #[serde(default)]
    pub user_count: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LikersDialogPage {
    #[serde(default)]
    pub data: Option<LikersDialogData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LikersDialogData {
    #[serde(default, rename = "fetch__XDTMediaDict")]
    pub media: Option<LikersDialogMedia>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LikersDialogMedia {
    #[serde(default)]
    pub likers_connection: Option<LikersConnection>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LikersConnection {
    #[serde(default, deserialize_with = "nullable")]
    pub edges: Vec<LikerEdge>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LikerEdge {
    #[serde(default)]
    pub node: Option<Liker>,
}

impl LikersDialogPage {
    pub fn into_page(self) -> LikersPage {
        let users = self
            .data
            .and_then(|data| data.media)
            .and_then(|media| media.likers_connection)
            .map(|connection| {
                connection
                    .edges
                    .into_iter()
                    .filter_map(|edge| edge.node)
                    .collect()
            })
            .unwrap_or_default();
        LikersPage {
            users,
            user_count: None,
        }
    }
}

impl LikersPage {
    pub fn accounts(&self) -> Vec<(snob_core::model::User, Option<super::FriendshipStatus>)> {
        self.users
            .iter()
            .filter_map(|liker| {
                let pk = liker.pk.as_deref()?.parse().ok()?;
                let username = liker.username.clone().filter(|name| !name.is_empty())?;
                Some((
                    snob_core::model::User {
                        pk,
                        username,
                        full_name: liker.full_name.clone(),
                        is_private: liker.is_private,
                        is_verified: liker.is_verified,
                        pfp_url: liker.profile_pic_url.clone(),
                        pfp_anonymous: None,
                        you_follow: None,
                        you_requested: None,
                    },
                    liker.friendship_status.clone(),
                ))
            })
            .collect()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Liker {
    #[serde(default, deserialize_with = "flexible_id")]
    pub pk: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub is_private: Option<bool>,
    #[serde(default)]
    pub is_verified: Option<bool>,
    #[serde(default)]
    pub profile_pic_url: Option<String>,
    #[serde(default)]
    pub friendship_status: Option<super::FriendshipStatus>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Comment {
    #[serde(default, deserialize_with = "flexible_id")]
    pub pk: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub created_at: Epoch,
    #[serde(default)]
    pub user: Option<Account>,
    #[serde(default)]
    pub comment_like_count: Option<u64>,
    #[serde(default)]
    pub child_comment_count: Option<u64>,
    #[serde(default, deserialize_with = "nullable")]
    pub preview_child_comments: Vec<Comment>,
    #[serde(default)]
    pub is_edited: Option<bool>,
}

impl Comment {
    pub fn replies_missing(&self) -> bool {
        let shown = u64::try_from(self.preview_child_comments.len()).unwrap_or(u64::MAX);
        self.child_comment_count.unwrap_or(0) > shown
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ParentComment {
    #[serde(default, deserialize_with = "flexible_id")]
    pub pk: Option<String>,
    #[serde(default, deserialize_with = "flexible_id")]
    pub media_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepliesPage {
    #[serde(default, deserialize_with = "nullable")]
    pub child_comments: Vec<Comment>,
    #[serde(default)]
    pub child_comment_count: Option<u64>,
    #[serde(default)]
    pub has_more_head_child_comments: Option<bool>,
    #[serde(default)]
    pub has_more_tail_child_comments: Option<bool>,
    #[serde(default)]
    pub parent_comment: Option<ParentComment>,
    #[serde(flatten)]
    pub other: std::collections::BTreeMap<String, serde::de::IgnoredAny>,
}

impl RepliesPage {
    pub fn more(&self) -> bool {
        let more = self.has_more_head_child_comments == Some(true)
            || self.has_more_tail_child_comments == Some(true);
        if more {
            let keys: Vec<&str> = self.other.keys().map(String::as_str).collect();
            tracing::debug!(
                ?keys,
                "a thread of replies said it has more than it handed out; its other keys"
            );
        }
        more
    }

    pub fn is_on(&self, pk: MediaPk) -> bool {
        let pk = pk.to_string();
        self.parent_comment
            .as_ref()
            .and_then(|parent| parent.media_id.as_deref())
            .is_some_and(|media| media == pk)
    }

    pub fn accounts(&self) -> usize {
        self.child_comments.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comments_cursor_is_taken_only_in_the_shape_instagram_hands_out() {
        let token = "QVFBd0RfZm9v-_=";
        for good in [
            format!(
                r#"{{"cached_comments_cursor":"18012345678901234","bifilter_token":"{token}"}}"#
            ),
            r#"{"cached_comments_cursor":"18012345678901234"}"#.to_string(),
        ] {
            assert!(comments_cursor_has_its_shape(&good), "{good}");
        }
        for bad in [
            String::new(),
            "18012345678901234".to_string(),
            r#"{"c":"1"}"#.to_string(),
            r#"{"bifilter_token":"QVFB"}"#.to_string(),
            r#"{"cached_comments_cursor":18012345678901234}"#.to_string(),
            r#"{"cached_comments_cursor":"12a"}"#.to_string(),
            r#"{"cached_comments_cursor":"1","bifilter_token":"a&b=c"}"#.to_string(),
            r#"{"cached_comments_cursor":"1","bifilter_token":""}"#.to_string(),
            r#"{"cached_comments_cursor":"1","sort_order":"newest"}"#.to_string(),
            format!(
                r#"{{"cached_comments_cursor":"1","bifilter_token":"{}"}}"#,
                "A".repeat(2_000)
            ),
        ] {
            assert!(!comments_cursor_has_its_shape(&bad), "{bad}");
        }
    }

    #[test]
    fn a_page_whose_cursor_has_another_shape_is_the_last() {
        let page = |next: &str| -> CommentsPage {
            serde_json::from_value(serde_json::json!({
                "comments": [], "has_more_headload_comments": true, "next_min_id": next,
            }))
            .unwrap()
        };
        let good = r#"{"cached_comments_cursor":"1","bifilter_token":"QVFB"}"#;
        assert_eq!(page(good).next(), Some(good));
        assert_eq!(page(r#"{"c":"1"}"#).next(), None);
    }

    #[test]
    fn the_likers_are_read_with_how_the_viewer_stands_with_each() {
        let page: LikersPage = serde_json::from_str(
            r#"{"users":[
              {"pk":"11","username":"first","is_private":true,
               "friendship_status":{"following":true,"followed_by":false}},
              {"pk":12,"username":"second"},
              {"pk":"13"},
              {"username":"nopk"}
            ],"user_count":603328,"status":"ok"}"#,
        )
        .unwrap();
        assert_eq!(page.user_count, Some(603_328));
        let accounts = page.accounts();
        let names: Vec<&str> = accounts.iter().map(|(u, _)| u.username.as_str()).collect();
        assert_eq!(names, ["first", "second"]);
        assert_eq!(accounts[0].0.pk, snob_core::Pk::new(11));
        assert!(
            accounts[0]
                .1
                .as_ref()
                .is_some_and(|f| f.following && !f.followed_by)
        );
        assert!(accounts[1].1.is_none());
        let empty: LikersPage = serde_json::from_str(r#"{"users":null}"#).unwrap();
        assert!(empty.accounts().is_empty());
    }

    fn media(json: &str) -> Media {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_facepile_entry_with_no_name_is_skipped() {
        let faces = media(
            r#"{"pk":"1","top_likers":["first"],"facepile_top_likers":[
              {"pk":"11","username":"first"},
              {"id":"12","profile_pic_url":"https://x.cdninstagram.com/p.jpg"},
              {"pk":13,"username":"second"},
              {"pk":"14","username":"third"},
              {"pk":"15","username":"fourth"}]}"#,
        );
        let names: Vec<_> = faces
            .known_likers()
            .into_iter()
            .map(|n| (n.pk, n.username))
            .collect();
        assert_eq!(
            names,
            [
                (Some("11".into()), "first".into()),
                (Some("13".into()), "second".into()),
                (Some("14".into()), "third".into()),
            ]
        );
        let none = media(r#"{"pk":"1","top_likers":["first"],"facepile_top_likers":null}"#);
        assert!(none.facepile_top_likers.is_empty());
        assert_eq!(
            none.known_likers(),
            [Named {
                pk: None,
                username: "first".into()
            }]
        );
        assert!(media(r#"{"pk":"1"}"#).known_likers().is_empty());
    }

    #[test]
    fn an_account_pk_is_read_as_text_or_as_a_number() {
        let text: Account = serde_json::from_str(r#"{"pk":"42","username":"a"}"#).unwrap();
        let number: Account = serde_json::from_str(r#"{"pk":42,"username":"a"}"#).unwrap();
        assert_eq!(text.pk.as_deref(), Some("42"));
        assert_eq!(number.pk.as_deref(), Some("42"));
        let pinned = media(r#"{"pk":"1","timeline_pinned_user_ids":[42,"43"]}"#);
        assert_eq!(pinned.timeline_pinned_user_ids, ["42", "43"]);
        let none = media(r#"{"pk":"1","timeline_pinned_user_ids":null}"#);
        assert!(none.timeline_pinned_user_ids.is_empty());
    }

    #[test]
    fn a_post_is_pinned_for_its_owner_or_a_coauthor() {
        let owners = media(r#"{"pk":"1","user":{"pk":"42"},"timeline_pinned_user_ids":[42]}"#);
        assert!(owners.pinned());
        let coauthors = media(
            r#"{"pk":"1","user":{"pk":"42"},"coauthor_producers":[{"pk":"7","username":"b"}],
            "timeline_pinned_user_ids":["7"]}"#,
        );
        assert!(coauthors.pinned());
        let anothers = media(r#"{"pk":"1","user":{"pk":"42"},"timeline_pinned_user_ids":["9"]}"#);
        assert!(!anothers.pinned());
        assert!(!media(r#"{"pk":"1"}"#).pinned());
    }

    #[test]
    fn music_is_read_from_a_reel_or_a_photo() {
        let song = media(
            r#"{"pk":"1","clips_metadata":{"audio_type":"licensed_music","music_info":
              {"music_asset_info":{"title":"A Song","display_artist":"Singer","ig_username":"singer"}}}}"#,
        );
        assert_eq!(
            song.music(),
            Some(Music {
                licensed: true,
                title: Some("A Song".into()),
                artist: Some("Singer".into()),
                artist_username: Some("singer".into()),
            })
        );
        let sound = media(
            r#"{"pk":"1","clips_metadata":{"audio_type":"original_sounds","music_info":null,
              "original_sound_info":{"original_audio_title":"Original audio","ig_artist":{"pk":"2","username":"maker"}}}}"#,
        );
        assert_eq!(
            sound.music(),
            Some(Music {
                licensed: false,
                title: Some("Original audio".into()),
                artist: Some("maker".into()),
                artist_username: Some("maker".into()),
            })
        );
        let photo = media(
            r#"{"pk":"1","clips_metadata":null,"music_metadata":{"audio_type":"licensed_music",
              "music_info":{"music_asset_info":{"title":"Tune","display_artist":"Band","ig_username":null}}}}"#,
        );
        assert_eq!(photo.music().and_then(|m| m.title), Some("Tune".into()));
        let silent = media(r#"{"pk":"1","clips_metadata":{"original_sound_info":{}}}"#);
        assert_eq!(silent.music(), None);
    }

    fn grid() -> &'static str {
        r#"{"data":{"xdt_api__v1__feed__user_timeline_graphql_connection":{
            "edges":[
              {"node":{"pk":"3995556159532654737","code":"DdzEShhEWCR","media_type":8,
                "product_type":"carousel_container","taken_at":1790527432,
                "caption":{"text":"sun with @friend.one and @friend.one. hi@nope"},
                "like_count":80,"comment_count":8,"top_likers":["close"],
                "like_and_view_counts_disabled":false,
                "usertags":null,"coauthor_producers":[{"username":"partner"}],
                "user":{"username":"someone"},"location":{"name":"A beach"},
                "image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/big.jpg","width":1440,"height":1920},{"url":"https://x.cdninstagram.com/small.jpg","width":150,"height":150}]},
                "video_versions":null,
                "carousel_media":[
                  {"pk":"3995554512760065776","media_type":1,"usertags":{"in":[{"user":{"username":"tagged"}}]},
                   "image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/a.jpg","width":1080,"height":1440}]},"video_versions":null},
                  {"pk":"3995554515981225378","media_type":2,
                   "image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/b.jpg","width":720,"height":1280}]},
                   "video_versions":[{"type":101,"width":720,"height":1280,"url":"https://x.cdninstagram.com/b.mp4"},{"type":102,"width":480,"height":854,"url":"https://x.cdninstagram.com/b-small.mp4"}]}
                ],"carousel_media_count":2}},
              {"node":{"pk":"3900000000000000011","code":"DYflVZABgAL","media_type":2,"product_type":"clips",
                "taken_at":1790000000,"caption":null,"like_count":206082,"comment_count":552,
                "like_and_view_counts_disabled":true,"top_likers":["close"],
                "video_versions":[{"type":101,"url":"https://x.cdninstagram.com/r.mp4"}],
                "carousel_media":null}}
            ],
            "page_info":{"end_cursor":"AQH-next","has_next_page":true}},
          "xdt_viewer":{"user":{"id":"42"}}},"extensions":{"is_final":true}}"#
    }

    #[test]
    fn a_grid_page_reads_its_posts_and_its_cursor() {
        let page: TimelinePage = serde_json::from_str(grid()).unwrap();
        let (posts, next) = page.posts();
        assert_eq!(next.as_deref(), Some("AQH-next"));
        assert_eq!(posts.len(), 2);

        let carousel = &posts[0];
        assert_eq!(carousel.pk, MediaPk::new(3_995_556_159_532_654_737));
        assert_eq!(carousel.items().len(), 2);
        assert_eq!(
            carousel.items()[0].best_url(),
            Some("https://x.cdninstagram.com/a.jpg")
        );
        assert!(carousel.items()[1].is_video());
        assert_eq!(
            carousel.items()[1].best_url(),
            Some("https://x.cdninstagram.com/b.mp4"),
            "the widest progressive file, not its cover"
        );
        assert_eq!(carousel.tagged(), ["tagged"]);
        assert_eq!(carousel.mentioned(), ["friend.one"]);
        assert_eq!(carousel.with(), ["partner"]);
        assert_eq!(carousel.owner(), Some("someone"));
        assert_eq!(
            carousel.liked_by(),
            Some(LikedBy {
                name: "close".into(),
                others: Some(79)
            })
        );

        let reel = &posts[1];
        assert_eq!(reel.items().len(), 1);
        assert_eq!(reel.caption_text(), "");
        assert_eq!(
            reel.liked_by(),
            Some(LikedBy {
                name: "close".into(),
                others: None
            }),
            "a hidden count is not said"
        );
    }

    #[test]
    fn the_last_grid_page_has_no_cursor() {
        let page: TimelinePage = serde_json::from_str(
            r#"{"data":{"xdt_api__v1__feed__user_timeline_graphql_connection":{"edges":[],"page_info":{"end_cursor":null,"has_next_page":false}}}}"#,
        )
        .unwrap();
        let (posts, next) = page.posts();
        assert!(posts.is_empty());
        assert_eq!(next, None);
    }

    #[test]
    fn comments_page_by_their_next_min_id() {
        let page: CommentsPage = serde_json::from_str(
            r#"{"comments":[{"pk":"18177246133428661","text":"nice","created_at":1790527508,
                "user":{"username":"friend"},"comment_like_count":3,"child_comment_count":2,
                "preview_child_comments":[{"pk":1,"text":"yes","user":{"username":"owner"}}]}],
               "comment_count":836,"has_more_comments":false,"has_more_headload_comments":true,
               "next_min_id":"{\"cached_comments_cursor\":\"1\",\"bifilter_token\":\"x\"}"}"#,
        )
        .unwrap();
        assert_eq!(
            page.next(),
            Some(r#"{"cached_comments_cursor":"1","bifilter_token":"x"}"#)
        );
        assert_eq!(page.accounts(), 2);
        assert_eq!(page.comments[0].preview_child_comments.len(), 1);

        let last: CommentsPage = serde_json::from_str(
            r#"{"comments":[],"has_more_comments":false,"has_more_headload_comments":false,"next_min_id":"{}"}"#,
        )
        .unwrap();
        assert_eq!(last.next(), None);
    }

    #[test]
    fn fewer_replies_than_the_count_are_not_called_more_to_read() {
        let page: RepliesPage = serde_json::from_str(
            r#"{"child_comment_count":9,"child_comments":[
                {"pk":"18000000000000001","text":"a","user":{"pk":42,"username":"one"},"created_at":1790000000},
                {"pk":"18000000000000002","text":"b","user":{"pk":"43","username":"two"}}],
              "has_more_head_child_comments":false,"has_more_tail_child_comments":false,
              "is_ranked_replies":false,
              "parent_comment":{"pk":"18000000000000000","media_id":"3807824420233075826"},
              "status":"ok"}"#,
        )
        .unwrap();
        assert_eq!(page.child_comments.len(), 2);
        assert_eq!(page.child_comment_count, Some(9));
        assert!(
            !page.more(),
            "seven short of the count is still the whole thread"
        );
        assert_eq!(page.accounts(), 2);
        let authors: Vec<_> = page
            .child_comments
            .iter()
            .map(|c| c.user.as_ref().and_then(|u| u.pk.clone()))
            .collect();
        assert_eq!(authors, [Some("42".into()), Some("43".into())]);
        assert!(page.is_on(MediaPk::new(3_807_824_420_233_075_826)));
        assert!(!page.is_on(MediaPk::new(3_807_824_420_233_075_827)));
        assert!(page.other.contains_key("is_ranked_replies"));
    }

    #[test]
    fn a_thread_that_says_it_has_more_is_believed() {
        let page: RepliesPage = serde_json::from_str(
            r#"{"child_comments":[],"has_more_tail_child_comments":true,"status":"ok"}"#,
        )
        .unwrap();
        assert!(page.more());
        assert!(!page.is_on(MediaPk::new(1)));
        let empty: RepliesPage = serde_json::from_str(r#"{"child_comments":null}"#).unwrap();
        assert!(empty.child_comments.is_empty() && !empty.more());
    }

    #[test]
    fn a_thread_whose_previews_hold_it_whole_is_not_asked_for() {
        let comment = |json: &str| serde_json::from_str::<Comment>(json).unwrap();
        assert!(
            !comment(r#"{"pk":"1","child_comment_count":1,"preview_child_comments":[{"pk":"2"}]}"#)
                .replies_missing()
        );
        assert!(
            comment(r#"{"pk":"1","child_comment_count":9,"preview_child_comments":[]}"#)
                .replies_missing()
        );
        assert!(!comment(r#"{"pk":"1"}"#).replies_missing());
        assert!(!comment(r#"{"pk":"1","child_comment_count":0}"#).replies_missing());
    }

    #[test]
    fn a_reels_tab_reads_its_reels_and_its_cursor() {
        let page: ReelsTabPage = serde_json::from_str(
            r#"{"data":{"fetch__XDTUserDict":{"id":"42","clips_connection":{
                "edges":[{"cursor":null,"node":{"__typename":"XDTClipsItemDict","media":
                  {"pk":"3807824420233075826","code":"DTYHCKvDNxy","media_type":2,
                   "product_type":"clips","play_count":12,"like_count":3,
                   "like_and_view_counts_disabled":true,"user":{"pk":"42","username":"someone"},
                   "video_versions":null}}}],
                "page_info":{"end_cursor":"AQHT0vU8-x_y","has_next_page":true}}},
              "xdt_viewer":{"user":{"id":"1"}}}}"#,
        )
        .unwrap();
        let (reels, next) = page.posts();
        assert_eq!(reels.len(), 1);
        assert_eq!(reels[0].taken_at, Epoch::default());
        assert_eq!(reels[0].owner(), Some("someone"));
        assert_eq!(next.as_deref(), Some("AQHT0vU8-x_y"));
        let last: ReelsTabPage = serde_json::from_str(
            r#"{"data":{"fetch__XDTUserDict":{"clips_connection":{"edges":[],
                "page_info":{"end_cursor":null,"has_next_page":false}}}}}"#,
        )
        .unwrap();
        assert_eq!(last.posts().1, None);
    }

    #[test]
    fn the_word_none_is_no_cursor() {
        let page = |cursor: &str, more: bool| -> TaggedTabPage {
            serde_json::from_value(serde_json::json!({"data": {
                "xdt_api__v1__usertags__user_id__feed_connection": {
                    "edges": [], "page_info": {"end_cursor": cursor, "has_next_page": more,
                                               "has_previous_page": false, "start_cursor": null}}}}))
            .unwrap()
        };
        assert_eq!(
            page("3807824420233075826", true).posts().1.as_deref(),
            Some("3807824420233075826")
        );
        assert_eq!(page("None", false).posts().1, None);
        assert_eq!(page("None", true).posts().1, None);
        assert_eq!(page("AQHT", true).posts().1, None, "not a pk");
    }

    #[test]
    fn a_reposts_tab_ends_when_it_says_no_more() {
        let page = |more: serde_json::Value, next: serde_json::Value| -> RepostsTabPage {
            serde_json::from_value(
                serde_json::json!({"data": {"fetch__XDTUserDict": {"id": "42",
                "user_reposts_timeline": {
                    "repost_grid_items": [{"media": {"pk": "1", "user": {"username": "author"},
                        "media_notes": {"items": [{"id": "n", "text": "so good", "user_id": "7"},
                                                  {"id": "m", "text": " "}]}}}],
                    "repost_more_available": more, "repost_next_max_id": next}}}}),
            )
            .unwrap()
        };
        let (posts, next) = page(serde_json::json!(true), serde_json::json!("AQHT_x-y")).posts();
        assert_eq!(next.as_deref(), Some("AQHT_x-y"));
        assert_eq!(posts[0].owner(), Some("author"));
        assert_eq!(posts[0].notes(), ["so good"]);
        assert_eq!(
            page(serde_json::json!(false), serde_json::json!(null))
                .posts()
                .1,
            None
        );
        assert_eq!(
            page(serde_json::json!(false), serde_json::json!("AQHT"))
                .posts()
                .1,
            None
        );
        assert_eq!(
            page(serde_json::json!(true), serde_json::json!("a&b"))
                .posts()
                .1,
            None
        );
    }

    #[test]
    fn a_tab_cursor_of_another_shape_is_refused() {
        for good in ["AQHT0vU8QRVn5wKUsKTgqbp1zP3QVQhsRHZDYtRIy8j-_", "a"] {
            assert!(reels_cursor_has_its_shape(good), "{good}");
        }
        for bad in ["", "a b", "a&b=c", "a/b", "a+b", "a=", &"A".repeat(201)] {
            assert!(!reels_cursor_has_its_shape(bad), "{bad}");
        }
        for good in ["3807824420233075826", "1"] {
            assert!(tagged_cursor_has_its_shape(good), "{good}");
        }
        for bad in ["", "None", "-1", "12a", &"1".repeat(21)] {
            assert!(!tagged_cursor_has_its_shape(bad), "{bad}");
        }
    }

    #[test]
    fn a_mention_is_an_at_sign_and_a_name() {
        assert_eq!(
            mentions_in("@a.b, @c_d! mail@example.com (@e.) @@f @"),
            ["a.b", "c_d", "e", "f"]
        );
        assert!(mentions_in("no names here").is_empty());
    }

    #[test]
    fn a_tagged_carousel_reads_its_items_pks_from_their_ids() {
        let page: TaggedTabPage = serde_json::from_str(
            r#"{"data":{"xdt_api__v1__usertags__user_id__feed_connection":{
                "edges":[{"cursor":null,"node":{"pk":"3807824420233075826",
                  "id":"3807824420233075826_2345678901","code":"DTYHCKvDNxy",
                  "media_type":8,"product_type":"carousel_container","carousel_media_count":2,
                  "user":{"pk":"2345678901","username":"author"},
                  "media_notes":{"items":[]},"view_count":null,
                  "carousel_media":[
                    {"image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/a.jpg","width":1080,"height":1350}]},
                     "id":"3807824420233075827_2345678901","media_type":1,"carousel_media":null,
                     "thumbnails":null,"usertags":{"in":[{"user":{"pk":"1002","id":"1002"}}]},
                     "media_overlay_info":null},
                    {"image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/b.jpg","width":1080,"height":1350}]},
                     "id":"3807824420233075828_2345678901","media_type":2,"carousel_media":null,
                     "thumbnails":null,"usertags":null,"media_overlay_info":null}
                  ]}}],
                "page_info":{"end_cursor":"3807824420233075800","has_next_page":true}}}}"#,
        )
        .unwrap();
        let (posts, next) = page.posts();
        assert_eq!(next.as_deref(), Some("3807824420233075800"));
        let pks: Vec<u64> = posts[0].items().iter().map(|item| item.pk.get()).collect();
        assert_eq!(pks, [3_807_824_420_233_075_827, 3_807_824_420_233_075_828]);
        assert!(posts[0].items()[1].is_video());
        assert_eq!(
            posts[0].items()[0].best_url(),
            Some("https://x.cdninstagram.com/a.jpg")
        );
    }

    #[test]
    fn a_reposts_carousel_of_ids_alone_reads_as_photos() {
        let page: RepostsTabPage = serde_json::from_value(serde_json::json!({"data": {
            "fetch__XDTUserDict": {"id": "42", "user_reposts_timeline": {
                "repost_grid_items": [{"media": {
                    "pk": "3807824420233075900", "id": "3807824420233075900_3456789012",
                    "media_type": 8, "product_type": "carousel_container",
                    "user": {"pk": "3456789012", "username": "author"},
                    "media_notes": {"items": []},
                    "carousel_media": [
                        {"image_versions2": {"candidates": [{"url": "https://x.cdninstagram.com/a.jpg",
                                                             "width": 2643, "height": 3200}]},
                         "id": "3807824420233075901_3456789012", "media_overlay_info": null},
                        {"image_versions2": {"candidates": []},
                         "id": "3807824420233075902_3456789012", "media_overlay_info": null}]}}],
                "repost_more_available": false, "repost_next_max_id": null}}}}))
        .unwrap();
        let (posts, _) = page.posts();
        let items = posts[0].items();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].pk, MediaPk::new(3_807_824_420_233_075_901));
        assert_eq!(items[1].pk, MediaPk::new(3_807_824_420_233_075_902));
        assert!(!items[0].is_video());
    }

    #[test]
    fn only_a_carousel_item_takes_its_pk_from_its_id() {
        let carousel = |items: serde_json::Value| {
            serde_json::from_value::<Media>(serde_json::json!({"pk": "1", "carousel_media": items}))
        };
        let own = carousel(serde_json::json!([{"pk": "5", "id": "6_7"}])).unwrap();
        assert_eq!(own.items()[0].pk, MediaPk::new(5));
        let digits = carousel(serde_json::json!([{"id": "8"}])).unwrap();
        assert_eq!(digits.items()[0].pk, MediaPk::new(8));
        for refused in [
            serde_json::json!([{"media_type": 1}]),
            serde_json::json!([{"id": "_7"}]),
            serde_json::json!([{"id": "x_7"}]),
            serde_json::json!([{"id": ""}]),
            serde_json::json!([{"id": 6}]),
            serde_json::json!([{"id": "99999999999999999999999_1"}]),
            serde_json::json!([{"pk": null, "id": "6_7"}]),
        ] {
            assert!(carousel(refused.clone()).is_err(), "{refused}");
        }
        assert!(
            carousel(serde_json::json!(null))
                .unwrap()
                .carousel_media
                .is_empty()
        );
        assert!(
            serde_json::from_value::<Media>(serde_json::json!({"id": "6_7"})).is_err(),
            "a post needs its pk"
        );
    }

    #[test]
    fn a_tags_position_reads_two_fractions_or_none() {
        let position = |position: serde_json::Value| {
            let tag = serde_json::json!({"user": {"username": "a"}, "position": position});
            serde_json::from_value::<Usertag>(tag).unwrap().position
        };
        assert_eq!(position(serde_json::json!([0.25, 1])), Some((0.25, 1.0)));
        assert_eq!(position(serde_json::json!([0, 0.0])), Some((0.0, 0.0)));
        for none in [
            serde_json::json!(null),
            serde_json::json!([]),
            serde_json::json!([0.5]),
            serde_json::json!([0.5, 0.5, 0.5]),
            serde_json::json!([1.5, 0.5]),
            serde_json::json!([0.5, -0.1]),
            serde_json::json!(["0.5", "0.5"]),
            serde_json::json!({"x": 0.5, "y": 0.5}),
            serde_json::json!("0.5,0.5"),
        ] {
            assert_eq!(position(none.clone()), None, "{none}");
        }
        let absent: Usertag = serde_json::from_str(r#"{"user":{"username":"a"}}"#).unwrap();
        assert_eq!(absent.position, None);
    }

    use proptest::prelude::*;

    fn any_json() -> impl Strategy<Value = serde_json::Value> {
        let leaf = prop_oneof![
            Just(serde_json::Value::Null),
            any::<bool>().prop_map(serde_json::Value::from),
            any::<i64>().prop_map(serde_json::Value::from),
            any::<f64>().prop_map(serde_json::Value::from),
            any::<String>().prop_map(serde_json::Value::from),
        ];
        leaf.prop_recursive(3, 16, 4, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4).prop_map(serde_json::Value::from),
                prop::collection::btree_map("[a-z_]{0,24}", inner, 0..4)
                    .prop_map(|map| serde_json::Value::Object(map.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        #[test]
        fn a_carousel_items_id_never_panics_the_read(id in prop_oneof![
            any::<String>(),
            "[0-9_a-z]{0,40}",
        ]) {
            let read = serde_json::from_value::<Media>(
                serde_json::json!({"pk": "1", "carousel_media": [{"id": id}]}),
            );
            if let Ok(media) = read {
                let digits = id.split('_').next().unwrap_or_default();
                prop_assert_eq!(Some(media.items()[0].pk.get()), digits.parse::<u64>().ok());
            }
        }

        #[test]
        fn an_ai_labels_method_never_costs_the_read(
            method in any_json(),
            info in any_json(),
            text in prop_oneof![any::<String>(), "[A-Z_]{0,60}"],
        ) {
            for label in [
                serde_json::json!({"gen_ai_detection_method": method}),
                serde_json::json!({"gen_ai_detection_method": text}),
                info,
            ] {
                let read = serde_json::from_value::<Media>(serde_json::json!(
                    {"pk": "1", "ai_label_info": label}
                ));
                prop_assert!(read.is_ok(), "{:?}", read.err());
                if let Some(label) = read.ok().as_ref().and_then(Media::ai_label) {
                    prop_assert!(label != "NONE" && label.len() <= MOST_AI_METHOD_BYTES);
                    prop_assert!(label.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'));
                }
            }
        }

        #[test]
        fn a_tags_position_never_costs_the_read(
            position in any_json(),
            pair in (any::<f64>(), any::<f64>()),
        ) {
            for position in [position, serde_json::json!([pair.0, pair.1])] {
                let read = serde_json::from_value::<Media>(serde_json::json!(
                    {"pk": "1", "usertags": {"in": [{"user": {"username": "a"}, "position": position}]}}
                ));
                prop_assert!(read.is_ok(), "{:?}", read.err());
                let media = read.unwrap();
                let tags = media.usertags.unwrap();
                prop_assert_eq!(tags.tagged.len(), 1);
                if let Some((x, y)) = tags.tagged[0].position {
                    prop_assert!((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
                }
            }
        }

        #[test]
        fn the_likers_dialog_never_panics_the_read(body in prop_oneof![
            any::<String>(),
            r#"\{"data":\{"fetch__XDTMediaDict":\{"likers_connection":\{"edges":\[\{"node":\{"pk":"[0-9a-z]{0,8}","username":"[a-z]{0,4}"\}\}\]\}\}\}\}"#,
        ]) {
            if let Ok(page) = serde_json::from_str::<LikersDialogPage>(&body) {
                let _ = page.into_page().accounts();
            }
        }
    }

    #[test]
    fn the_likers_dialog_reads_as_the_likers_page() {
        let dialog: LikersDialogPage = serde_json::from_str(
            r#"{"data":{"fetch__XDTMediaDict":{"likers_connection":{"fb_like_count":null,"edges":[
                {"latest_reel_media":0,"node":{"id":"11","pk":"11","username":"one","full_name":"One",
                  "is_verified":true,"profile_pic_url":"https://x.cdninstagram.com/1.jpg",
                  "friendship_status":{"following":true,"followed_by":false,"outgoing_request":false,
                    "blocking":false,"is_bestie":false,"is_feed_favorite":false,
                    "incoming_request":false,"is_restricted":false}}},
                {"latest_reel_media":0,"node":null},
                {"node":{"pk":"12","username":"two","friendship_status":{"followed_by":true}}}]},
              "id":"3900000000000000011"}},"extensions":{"is_final":true}}"#,
        )
        .unwrap();
        let page = dialog.into_page();
        assert_eq!(page.user_count, None);
        let accounts = page.accounts();
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].0.username, "one");
        assert_eq!(accounts[0].0.is_private, None, "the dialog never says it");
        assert!(accounts[0].1.as_ref().is_some_and(|s| s.following));
        assert!(accounts[1].1.as_ref().is_some_and(|s| s.followed_by));
        let empty: LikersDialogPage =
            serde_json::from_str(r#"{"data":{"fetch__XDTMediaDict":null}}"#).unwrap();
        assert!(empty.into_page().users.is_empty());
    }

    #[test]
    fn an_ai_label_is_its_method_alone() {
        let labeled = |info: &str| media(&format!(r#"{{"pk":"1","ai_label_info":{info}}}"#));
        let created = labeled(
            r#"{"attribution_label_text":"Made with AI","subtitle_text":"x",
               "gen_ai_detection_method":"AI_CREATED","should_read_attribution_label":true}"#,
        );
        assert_eq!(created.ai_label(), Some("AI_CREATED"));
        assert_eq!(labeled("null").ai_label(), None);
        assert_eq!(
            labeled(r#"{"gen_ai_detection_method":"NONE"}"#).ai_label(),
            None
        );
        assert_eq!(
            labeled(r#"{"gen_ai_detection_method":"ai created"}"#).ai_label(),
            None
        );
        assert_eq!(media(r#"{"pk":"1"}"#).ai_label(), None);
    }

    #[test]
    fn a_videos_views_are_told_apart_from_its_plays() {
        let igtv =
            media(r#"{"pk":"1","product_type":"igtv","play_count":null,"view_count":1234567}"#);
        assert_eq!(igtv.plays(), None);
        assert_eq!(igtv.views(), Some(1_234_567));
        let reel = media(r#"{"pk":"1","product_type":"clips","play_count":12,"view_count":null}"#);
        assert_eq!(reel.plays(), Some(12));
        assert_eq!(reel.views(), None);
        let unsaid = media(r#"{"pk":"1","view_count":null}"#);
        assert_eq!((unsaid.plays(), unsaid.views()), (None, None));
    }
}
