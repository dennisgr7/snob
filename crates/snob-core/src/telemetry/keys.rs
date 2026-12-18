//! The dictionary of keys an answer's structure may name: every key snob
//! knows, compiled in. A key of an answer that is not here is written as
//! `unknown`, since an answer may key a map by a pk, a media id or a
//! username, and no key of an answer is ever copied.
//!
//! **Appended, never reordered or removed**: a [`Key`] is an index into
//! [`KEYS`], and the vocabulary's snapshot pins the list. The first word is
//! `unknown`; the next are the keys snob's readers of Instagram's answers name
//! (`crates/snob-ig/src/model/`), then those the fake Instagram answers with
//! (`testing/fake-ig`'s `every_key_the_fake_answers_is_in_the_dictionary`)
//! and the error bodies `snob_ig::error` reads. The like's two roots are
//! left out: `no_seen.rs` lets them be spelled in `allowlist/ops.rs` alone.

use std::sync::LazyLock;

/// Every key snob knows, `unknown` first.
pub const KEYS: &[&str] = &[
    "unknown",
    "accessibility_caption",
    "ai_label_info",
    "audio_type",
    "biography",
    "bloks_sticker",
    "candidates",
    "caption",
    "caption_is_edited",
    "carousel_media",
    "carousel_media_count",
    "category",
    "category_name",
    "child_comment_count",
    "child_comments",
    "clips_connection",
    "clips_metadata",
    "coauthor_producers",
    "code",
    "comment_count",
    "comment_like_count",
    "comments",
    "count",
    "cover_media",
    "created_at",
    "cropped_image_version",
    "data",
    "display_artist",
    "edge_follow",
    "edge_followed_by",
    "edge_mutual_followed_by",
    "edge_owner_to_timeline_media",
    "edges",
    "end_cursor",
    "expiring_at",
    "external_url",
    "facepile_top_likers",
    "fb_play_count",
    "fetch__XDTMediaDict",
    "fetch__XDTUserDict",
    "followed_by",
    "followed_by_viewer",
    "follower_count",
    "following",
    "following_count",
    "follows_viewer",
    "friendship_status",
    "full_name",
    "gen_ai_detection_method",
    "has_anonymous_profile_picture",
    "has_audio",
    "has_more_comments",
    "has_more_head_child_comments",
    "has_more_headload_comments",
    "has_more_tail_child_comments",
    "has_next_page",
    "has_requested_viewer",
    "hd_profile_pic_url_info",
    "height",
    "highlight_reel_count",
    "highlights",
    "id",
    "ig_artist",
    "ig_mention",
    "ig_play_count",
    "ig_username",
    "image_versions2",
    "in",
    "incoming_request",
    "is_business",
    "is_business_account",
    "is_edited",
    "is_paid_partnership",
    "is_private",
    "is_verified",
    "items",
    "lat",
    "latest_reel_media",
    "like_and_view_counts_disabled",
    "like_count",
    "likers_connection",
    "lng",
    "location",
    "media",
    "media_count",
    "media_id",
    "media_notes",
    "media_repost_count",
    "media_type",
    "music_asset_info",
    "music_info",
    "music_metadata",
    "mutual_followers_count",
    "name",
    "next_max_id",
    "next_min_id",
    "node",
    "original_audio_title",
    "original_height",
    "original_sound_info",
    "original_width",
    "outgoing_request",
    "page_info",
    "parent_comment",
    "pk",
    "play_count",
    "preview_child_comments",
    "product_type",
    "profile_context_links_with_user_ids",
    "profile_pic_url",
    "profile_pic_url_hd",
    "reel_mentions",
    "reels",
    "reels_media",
    "repost_grid_items",
    "repost_more_available",
    "repost_next_max_id",
    "requested_by_viewer",
    "reshare_count",
    "result",
    "share_count_disabled",
    "should_limit_list_of_followers",
    "should_limit_list_of_followings",
    "sticker_data",
    "story_bloks_stickers",
    "taken_at",
    "text",
    "timeline",
    "timeline_pinned_user_ids",
    "title",
    "top_likers",
    "tray",
    "updated_timestamp",
    "url",
    "user",
    "user_count",
    "user_dict",
    "user_reposts_timeline",
    "username",
    "users",
    "usertags",
    "video_dash_manifest",
    "video_duration",
    "video_versions",
    "view_count",
    "viewer",
    "width",
    "xdt_api__v1__feed__reels_media",
    "xdt_api__v1__feed__reels_media__connection",
    "xdt_api__v1__usertags__user_id__feed_connection",
    "xdt_create_friendship",
    "xdt_destroy_friendship",
    "xig_user_by_igid_v2",
    "__typename",
    "account_badges",
    "additional_candidates",
    "attribution_label_text",
    "big_list",
    "blocking",
    "child_comment_index",
    "child_comments_connection",
    "clips_tab_pinned_user_ids",
    "commenting_disabled_for_viewer",
    "comments_connection",
    "comments_disabled",
    "comments_media",
    "crosspost_metadata",
    "cursor",
    "extensions",
    "fallback_user_info",
    "fb_comment_count",
    "fb_like_count",
    "fbid_v2",
    "fetch__XIGComment",
    "first_frame",
    "follow_ranking_token",
    "geoblocked_comment_notices",
    "giphy_media_info",
    "has_liked",
    "has_liked_comment",
    "has_more",
    "has_previous_page",
    "has_translation",
    "hidden_following_account_count",
    "inbox_tray_items",
    "inventory_source",
    "is_bestie",
    "is_covered",
    "is_favorite",
    "is_feed_favorite",
    "is_final",
    "is_muting_reel",
    "is_pinned",
    "is_ranked_replies",
    "is_restricted",
    "is_unpublished",
    "live_broadcast_id",
    "live_broadcast_visibility",
    "media_overlay_info",
    "muting",
    "next_min_child_cursor",
    "num_head_child_comments",
    "num_results",
    "organic_tracking_token",
    "page_size",
    "parent_comment_id",
    "pk_id",
    "polaris_ordered_timeline_connection",
    "position",
    "profile_pic_id",
    "restricted_status",
    "school_partner",
    "should_read_attribution_label",
    "show_spam_follow_request_tab",
    "social_context",
    "start_cursor",
    "status",
    "strong_id__",
    "subtitle_text",
    "supervision_info",
    "third_party_downloads_enabled",
    "thumbnails",
    "type",
    "unviewable_authors_infos",
    "use_clickable_see_more",
    "user_id",
    "view_state_item_type",
    "xdt_api__v1__clips__home__connection_v2",
    "xdt_api__v1__feed__user_timeline_graphql_connection",
    "xdt_get_inbox_tray_items",
    "xdt_viewer",
    "errors",
    "message",
    "error",
    "payload",
    "token",
    "props",
    "__bbox",
    "cached_comments_cursor",
    "fbid",
    "description",
    "severity",
    "summary",
    "is_silent",
    "is_transient",
    "requires_reauth",
    "debug_info",
    "path",
    "spam",
    "require_login",
    "feedback_title",
    "feedback_message",
    "challenge",
    "checkpoint_url",
    "lock",
    "api_path",
    "logout_reason",
    "friendship_statuses",
    "story_music_stickers",
    "should_mute_audio",
    "reshared_story_media_author",
    "wearable_attribution_info",
    "attribution_title",
    "attribution_type",
    "ranked_position",
    "muted",
    "has_besties_media",
    "reel_type",
    "explore_story",
    "ad",
    "seen",
    "xdt_api__v1__feed__timeline__connection",
    "pagination_source",
    "ad_id",
    "label",
    "hidden_likes_string_variant",
    "xdt_create_media_note_v2",
    "audience",
    "note_style",
    "viewer_has_liked",
    "reactions",
    "xig_delete_repost",
    "xig_send_story_like",
    "xig_unsend_story_like",
];

/// A key of an answer, by its place in [`KEYS`]: `Key(0)` is `unknown`.
/// Serialized as its word, and read back by looking the word up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key(u16);

/// [`KEYS`]' places, sorted by their words, made once.
static SORTED: LazyLock<Vec<u16>> = LazyLock::new(|| {
    let mut places: Vec<u16> = (0..KEYS.len())
        .map(|place| u16::try_from(place).expect("the dictionary holds fewer than 65,536 keys"))
        .collect();
    places.sort_by_key(|&place| KEYS[usize::from(place)]);
    places
});

impl Key {
    /// The key no word of the dictionary names.
    pub const UNKNOWN: Key = Key(0);

    /// The key `word` is, or [`Key::UNKNOWN`] when the dictionary does not
    /// hold it.
    pub fn of(word: &str) -> Key {
        SORTED
            .binary_search_by(|&place| KEYS[usize::from(place)].cmp(word))
            .map_or(Key::UNKNOWN, |found| Key(SORTED[found]))
    }

    /// Its word.
    pub fn as_str(self) -> &'static str {
        KEYS.get(usize::from(self.0)).copied().unwrap_or(KEYS[0])
    }

    pub fn is_known(self) -> bool {
        self != Key::UNKNOWN
    }
}

impl serde::Serialize for Key {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for Key {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(Word)
    }
}

/// Reads a key's word back into its place.
struct Word;

impl serde::de::Visitor<'_> for Word {
    type Value = Key;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a key's word")
    }

    fn visit_str<E: serde::de::Error>(self, word: &str) -> Result<Key, E> {
        Ok(Key::of(word))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dictionary_starts_with_unknown_and_holds_each_word_once() {
        assert_eq!(KEYS[0], "unknown");
        let mut words = KEYS.to_vec();
        words.sort_unstable();
        words.dedup();
        assert_eq!(words.len(), KEYS.len(), "a word is in the dictionary twice");
    }

    #[test]
    fn every_word_is_found_at_its_place_and_nothing_else_is() {
        for (place, word) in KEYS.iter().enumerate() {
            assert_eq!(usize::from(Key::of(word).0), place, "{word}");
            assert_eq!(Key::of(word).as_str(), *word);
        }
        assert_eq!(Key::of("4340136074"), Key::UNKNOWN);
        assert_eq!(Key::of("someone"), Key::UNKNOWN);
        assert_eq!(Key::of(""), Key::UNKNOWN);
    }

    #[test]
    fn a_key_is_written_as_its_word_and_read_back() {
        let key = Key::of("username");
        let json = serde_json::to_string(&key).unwrap();
        assert_eq!(json, "\"username\"");
        assert_eq!(serde_json::from_str::<Key>(&json).unwrap(), key);
        assert_eq!(
            serde_json::from_str::<Key>("\"no_such_key\"").unwrap(),
            Key::UNKNOWN
        );
    }
}
