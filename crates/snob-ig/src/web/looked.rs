//! What the desktop app tells Instagram a person looked at, with Incognito
//! off (docs/instagram.md, "Hard lines"): a story of Home's tray seen, and a
//! story video's play report. **Each is made here and nowhere else**, from a
//! story a gallery answer served ([`ServedStory`]), and sent from the home
//! tab at the story's own address (`crate::client::page::Tab::Home`).
//!
//! The seen's name, number and the key that says when are **spelled once,
//! here** (`crates/snob-core/tests/no_seen.rs`, `OPENINGS`); every other
//! file names them through these constants.

use serde::{Deserialize, Serialize};
use snob_core::Pk;

use crate::shortcode::MediaPk;

use super::Ask;
use super::play::{PlayId, PlayStart, Played};

/// The seen's operation name, as the story viewer sends it.
pub const SEEN_NAME: &str = "PolarisStoriesV3SeenMutation";

/// The seen's number, unchanged from the capture of 2026-08 to the one of
/// 2026-12-17.
pub const SEEN_DOC_ID: &str = "26234228992942885";

/// The seen's variables, in the web's order (2026-12-17): the reel, the
/// story, its owner, when it was taken and when it was seen, both in whole
/// seconds. No `input`.
pub const SEEN_KEYS: [&str; 5] = [
    "reelId",
    "reelMediaId",
    "reelMediaOwnerId",
    "reelMediaTakenAt",
    "viewSeenAt",
];

/// A story a gallery answer served: an account's reel's, never a
/// highlight's. **Minted by [`ServedStory::all_in`] alone**, so a pk, a post
/// or a reel never makes one.
///
/// ```compile_fail
/// use snob_ig::web::ServedStory;
/// use snob_ig::shortcode::MediaPk;
/// let _ = ServedStory { pk: MediaPk::new(1), owner: snob_core::Pk::new(2), owner_name: String::new(), taken_at: 0 };
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServedStory {
    pk: MediaPk,
    owner: Pk,
    owner_name: String,
    taken_at: i64,
}

impl ServedStory {
    /// The stories of every account's reel of a page of the story gallery,
    /// in its order; none of a highlight, of a reel whose owner is not
    /// named, or of an item with no pk.
    pub fn all_in(answer: &str) -> Vec<Self> {
        let Ok(page) = serde_json::from_str::<crate::model::web::ReelsPage>(answer) else {
            return Vec::new();
        };
        page.reels()
            .into_iter()
            .filter(|reel| {
                !reel
                    .id
                    .as_deref()
                    .is_some_and(|id| id.starts_with("highlight:"))
            })
            .filter_map(|reel| {
                let user = reel.user?;
                // The reel of an account is its owner's pk.
                let own = reel
                    .id
                    .as_deref()
                    .is_none_or(|id| id == user.pk.to_string());
                (own && crate::allowlist::profile_name(&user.username))
                    .then_some((user, reel.items))
            })
            .flat_map(|(user, items)| {
                items.into_iter().filter_map(move |item| {
                    Some(Self {
                        pk: MediaPk::new(item.pk.parse().ok()?),
                        owner: user.pk,
                        owner_name: user.username.clone(),
                        taken_at: item.taken_at.get(),
                    })
                })
            })
            .collect()
    }

    pub fn pk(&self) -> MediaPk {
        self.pk
    }

    pub fn owner(&self) -> Pk {
        self.owner
    }

    pub fn owner_name(&self) -> &str {
        &self.owner_name
    }

    pub fn taken_at(&self) -> i64 {
        self.taken_at
    }

    /// Its own address, `/stories/<owner>/<pk>/`, which its viewer is on.
    pub fn address(&self) -> String {
        format!("/stories/{}/{}/", self.owner_name, self.pk)
    }
}

/// A story seen. Made only by [`story_seen`]; the moment it was seen is the
/// home tab's to say, as it sends it ([`StorySeen::stamped`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorySeen {
    story: ServedStory,
    at: Option<i64>,
}

impl StorySeen {
    pub fn story(&self) -> &ServedStory {
        &self.story
    }

    /// The same, seen at `at`, in seconds.
    #[must_use]
    pub fn stamped(mut self, at: i64) -> Self {
        self.at = Some(at);
        self
    }

    /// The variables as the web writes them (2026-12-17): compact JSON in
    /// [`SEEN_KEYS`]' order, the ids as text and the moments as numbers.
    /// None until stamped.
    pub fn variables(&self) -> Option<String> {
        let owner = self.story.owner.to_string();
        Some(seen_variables(
            &owner,
            &self.story.pk.to_string(),
            self.story.taken_at,
            self.at?,
        ))
    }
}

/// A seen's variables, of the story `story` of the account `owner`, both
/// pks of digits: the one writer, which the allowlist rebuilds a seen's
/// with to compare it whole.
pub(crate) fn seen_variables(owner: &str, story: &str, taken_at: i64, at: i64) -> String {
    let text = |value: &str| serde_json::Value::from(value).to_string();
    let values = [
        text(owner),
        text(story),
        text(owner),
        taken_at.to_string(),
        at.to_string(),
    ];
    let fields: Vec<String> = SEEN_KEYS
        .iter()
        .zip(values)
        .map(|(key, value)| format!(r#""{key}":{value}"#))
        .collect();
    format!("{{{}}}", fields.join(","))
}

/// The seen of `story`. **The one builder of a seen**: `story` can only be
/// one a gallery answer served.
///
/// ```compile_fail
/// use snob_ig::shortcode::MediaPk;
/// use snob_ig::web::story_seen;
/// let _ = story_seen(&MediaPk::new(3_200_000_000_000_000_001));
/// ```
///
/// ```compile_fail
/// use snob_ig::model::post::Media;
/// use snob_ig::web::{Ask, story_seen};
/// fn seen(post: &Media) -> Ask { story_seen(post) }
/// ```
///
/// ```compile_fail
/// use snob_ig::model::clips::ServedReel;
/// use snob_ig::web::{Ask, story_seen};
/// fn seen(reel: &ServedReel) -> Ask { story_seen(reel) }
/// ```
pub fn story_seen(story: &ServedStory) -> Ask {
    Ask::StorySeen(StorySeen {
        story: story.clone(),
        at: None,
    })
}

/// A story video's play report: a reel's ([`Played`]), for a story.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryPlayed {
    story: ServedStory,
    played: Played,
}

impl StoryPlayed {
    pub fn story(&self) -> &ServedStory {
        &self.story
    }

    pub fn played(&self) -> &Played {
        &self.played
    }
}

/// The play report of `story`, a video its viewer started playing as `start`
/// says, under `play`. **The one builder of a story's report**.
///
/// ```compile_fail
/// use snob_ig::model::clips::ServedReel;
/// use snob_ig::web::{Ask, PlayId, PlayStart, story_played};
/// fn reported(reel: &ServedReel, start: PlayStart) -> Ask { story_played(reel, start, PlayId::of([7; 8])) }
/// ```
pub fn story_played(story: &ServedStory, start: PlayStart, play: PlayId) -> Ask {
    Ask::StoryPlayed(StoryPlayed {
        story: story.clone(),
        played: Played::of(story.pk, start, play),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A gallery page of one account's reel, two stories, and a highlight.
    pub(crate) const GALLERY: &str = r#"{"data":{"xdt_api__v1__feed__reels_media__connection":{"edges":[
        {"node":{"id":"2345678901","user":{"pk":"2345678901","username":"someone"},
         "items":[{"pk":"3200000000000000001","taken_at":1797400000},
                  {"pk":"3200000000000000002","taken_at":1797400100}]}},
        {"node":{"id":"highlight:17900000000000001","user":{"pk":"2345678901","username":"someone"},
         "items":[{"pk":"3100000000000000001","taken_at":1797300000}]}}
    ],"page_info":{"end_cursor":null,"has_next_page":false}}}}"#;

    #[test]
    fn the_stories_of_an_accounts_reel_are_served_and_a_highlights_are_not() {
        let served = ServedStory::all_in(GALLERY);
        let pks: Vec<u64> = served.iter().map(|story| story.pk().get()).collect();
        assert_eq!(pks, [3_200_000_000_000_000_001, 3_200_000_000_000_000_002]);
        assert_eq!(served[0].owner(), Pk::new(2_345_678_901));
        assert_eq!(served[0].address(), "/stories/someone/3200000000000000001/");
        assert!(ServedStory::all_in("not json").is_empty());
    }

    /// The variables are the web's (2026-12-17), in its order, and none
    /// until the tab says when.
    #[test]
    fn a_seen_is_written_as_the_web_writes_it() {
        let served = ServedStory::all_in(GALLERY);
        let Ask::StorySeen(seen) = story_seen(&served[1]) else {
            unreachable!()
        };
        assert_eq!(seen.variables(), None);
        let variables = seen.stamped(1_797_400_200).variables().unwrap();
        let read: serde_json::Value = serde_json::from_str(&variables).unwrap();
        let keys: Vec<&str> = read
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let mut sorted = SEEN_KEYS.to_vec();
        sorted.sort_unstable();
        assert_eq!(keys, sorted);
        assert_eq!(
            variables,
            format!(
                r#"{{"{}":"2345678901","{}":"3200000000000000002","{}":"2345678901","{}":1797400100,"{}":1797400200}}"#,
                SEEN_KEYS[0], SEEN_KEYS[1], SEEN_KEYS[2], SEEN_KEYS[3], SEEN_KEYS[4]
            )
        );
    }
}
