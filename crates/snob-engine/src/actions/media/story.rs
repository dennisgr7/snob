//! Story and highlight item models reduced from Instagram's wire shapes
//! (`stories`, `highlights`).

use snob_core::Epoch;
use snob_core::model::printable;
use snob_ig::model::{PictureVersion, ReelItem, dash, largest};

use super::save::{Best, Named};
use crate::foundations::sentences;

/// Ceiling on one downloaded story.
///
/// Higher than the profile-picture ceiling, and it has to be: a fifteen-second
/// story video at Instagram's own bitrate lands in the single-digit megabytes
/// and the 8 MB cap on `IgClient::download` refuses some of them.
pub const MAX_STORY_BYTES: usize = 64 * 1024 * 1024;

/// A photo or a video, as Instagram's `media_type` integer means it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Video,
    Unknown,
}

impl Kind {
    pub fn of(media_type: u8) -> Self {
        match media_type {
            1 => Self::Photo,
            2 => Self::Video,
            _ => Self::Unknown,
        }
    }

    /// What the printed listings and the views write for it: different
    /// shapes, and the words in them are one decision.
    pub fn label(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Video => "video",
            Self::Unknown => "unknown",
        }
    }
}

/// One story or highlight item, reduced to what a listing and a download need.
#[derive(Debug, Clone)]
pub struct Story {
    /// Instagram's id for the item, which keeps it apart from every other
    /// however the tray changes. Filtered: it came off somebody else's profile.
    pub pk: String,
    pub kind: Kind,
    pub taken_at: Epoch,
    pub expiring_at: Option<Epoch>,
    /// Where the best copy is.
    pub url: Option<String>,
    /// Accounts tagged in it, already filtered for a terminal.
    pub mentions: Vec<String>,
    /// A small picture of it for a view to draw: a photo's own, a video's
    /// cover ([`thumb_among`]). Not in the JSON contract.
    pub thumb: Option<String>,
    /// A video's widest track and its sound, when they are wider than
    /// [`Self::url`]'s file ([`wider_tracks`]). Not in the JSON contract.
    pub best: Option<Best>,
}

impl Story {
    /// This story as file `number` of a download, saved as `stem` and called
    /// `what` in a sentence, its best tracks kept for
    /// [`super::save::Videos::prepare`] to keep or drop.
    pub fn file(&self, number: usize, stem: String, what: String) -> Named {
        Named {
            number,
            stem,
            url: self.url.clone(),
            what,
            cap: MAX_STORY_BYTES,
            best: self.best.clone(),
            ffmpeg: None,
        }
    }
}

/// How wide a story's progressive file is when its answer does not say: the
/// viewers' `video_versions` carry a `type` and an address alone, and that
/// file was 720 wide on every story video of the capture of 2026-11-21.
const STORY_FILE_WIDTH: u32 = 720;

/// A video's best tracks, read from its DASH `manifest`, when its widest
/// video is wider than its progressive file (`width`, unknown read as 0).
/// `None` with no manifest, one [`dash::tracks`] cannot read, or nothing
/// wider: the progressive file is then what is saved.
pub(crate) fn wider_tracks(manifest: Option<&str>, width: Option<u32>) -> Option<Best> {
    let tracks = dash::tracks(manifest?)?;
    let wider = tracks.video.width.unwrap_or(0) > width.unwrap_or(0);
    wider.then_some(Best {
        video: tracks.video,
        audio: tracks.audio,
    })
}

/// The narrowest picture at least this wide is a thumbnail. The views draw
/// it in real pixels where the terminal can (`ui::graphics`), and the panel
/// beside a post's text reaches some 600 pixels wide, so a picture of 320
/// was drawn blown up and looked pixelated (Dennis, 2026-11-13); 640 fills
/// it and is still a fraction of the full picture's bytes.
const THUMB_WIDTH: u32 = 640;

/// The picture a view draws small, of the `candidates` Instagram offers for one
/// item (a video's are its cover): the narrowest at least [`THUMB_WIDTH`] wide,
/// and when none is, the widest; on a tie, the one listed first.
pub fn thumb_among(candidates: &[PictureVersion]) -> Option<String> {
    let width = |v: &&PictureVersion| v.width.unwrap_or(0);
    candidates
        .iter()
        .filter(|v| width(v) >= THUMB_WIDTH)
        .min_by_key(width)
        .or_else(|| candidates.iter().rev().max_by_key(width))
        .map(|v| v.url.clone())
}

/// The wire item, reduced. A video's best tracks are those of its manifest
/// wider than its progressive file (VP9 1080 wide on 27 of 33 story videos
/// of the capture of 2026-11-21, 720 on 5; a highlight's 720 at most).
pub fn story_from(item: &ReelItem) -> Story {
    let kind = Kind::of(item.media_type);
    let progressive = largest(&item.video_versions);
    let video = progressive.map(|v| v.url.clone());
    let best = match kind {
        Kind::Video => wider_tracks(
            item.video_dash_manifest.as_deref(),
            Some(
                progressive
                    .and_then(|v| v.width)
                    .unwrap_or(STORY_FILE_WIDTH),
            ),
        ),
        _ => None,
    };
    let image = item
        .image_versions2
        .as_ref()
        .and_then(|c| largest(&c.candidates))
        .map(|v| v.url.clone());

    Story {
        pk: printable(&item.pk),
        kind,
        taken_at: item.taken_at,
        expiring_at: item.expiring_at,
        url: match kind {
            Kind::Video => video.or(image),
            _ => image.or(video),
        },
        mentions: item.mentioned().map(printable).collect(),
        thumb: item
            .image_versions2
            .as_ref()
            .and_then(|c| thumb_among(&c.candidates)),
        best,
    }
}

/// Everything the story listing needs, gathered before anything is printed.
#[derive(Debug, Clone)]
pub struct Stories {
    /// As Instagram spells it, not as it was typed.
    pub username: String,
    pub items: Vec<Story>,
}

/// The accounts a story tags, `@a @b`, for a table cell.
pub fn mentions_of(story: &Story) -> String {
    story
        .mentions
        .iter()
        .map(|m| format!("@{m}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// When a story was posted, and what is left of it: the two time columns of
/// the printed listing and of the browser, read off the same clock code.
pub fn posted_of(story: &Story) -> String {
    sentences::stored_on(story.taken_at)
}

pub fn left_of(story: &Story) -> String {
    remaining(story.expiring_at)
}

/// How long a story has left, or nothing when Instagram did not say.
fn remaining(expiring_at: Option<Epoch>) -> String {
    let Some(at) = expiring_at else {
        return "-".into();
    };
    countdown(at - snob_core::clock::now())
}

/// "7h 23m", "12m", "expired".
///
/// Not `snob_core::duration::format`, which exists to write a duration back
/// into the monitor's configuration file the way somebody would have typed it —
/// so it uses the largest unit that divides **exactly** and falls back to
/// seconds.
fn countdown(seconds: i64) -> String {
    if seconds <= 0 {
        return "expired".into();
    }
    let hours = seconds / 3_600;
    let minutes = (seconds % 3_600) / 60;
    match (hours, minutes) {
        (0, 0) => "under a minute".into(),
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_ig::model::Candidates;

    /// A story's thumbnail is the narrowest of its pictures wide enough
    /// for a view, a video's cover included, and never the video's file.
    #[test]
    fn a_storys_thumbnail_is_its_narrowest_picture_wide_enough() {
        let item: ReelItem = serde_json::from_value(serde_json::json!({
            "pk": "1", "media_type": 2,
            "image_versions2": {"candidates": [
                {"url": "https://x.cdninstagram.com/1080.jpg", "width": 1080},
                {"url": "https://x.cdninstagram.com/720.jpg", "width": 720},
                {"url": "https://x.cdninstagram.com/480.jpg", "width": 480},
                {"url": "https://x.cdninstagram.com/240.jpg", "width": 240},
            ]},
            "video_versions": [{"url": "https://x.cdninstagram.com/v.mp4", "width": 720}],
        }))
        .unwrap();
        let story = story_from(&item);
        assert_eq!(
            story.url.as_deref(),
            Some("https://x.cdninstagram.com/v.mp4")
        );
        assert_eq!(
            story.thumb.as_deref(),
            Some("https://x.cdninstagram.com/720.jpg")
        );

        let bare: ReelItem = serde_json::from_value(serde_json::json!({"pk": "2"})).unwrap();
        assert_eq!(story_from(&bare).thumb, None);
    }

    fn version(url: &str, w: u32, h: u32) -> PictureVersion {
        PictureVersion {
            url: url.into(),
            width: Some(w),
            height: Some(h),
        }
    }

    fn item(media_type: u8, images: Vec<PictureVersion>, videos: Vec<PictureVersion>) -> ReelItem {
        ReelItem {
            pk: "1".into(),
            media_type,
            taken_at: Epoch::new(1_000),
            expiring_at: Some(Epoch::new(2_000)),
            image_versions2: Some(Candidates { candidates: images }),
            video_versions: videos,
            video_dash_manifest: None,
            reel_mentions: Vec::new(),
            story_bloks_stickers: Vec::new(),
        }
    }

    #[test]
    fn the_biggest_version_wins_not_the_first() {
        let story = story_from(&item(
            1,
            vec![version("small", 320, 320), version("big", 1080, 1920)],
            vec![],
        ));
        assert_eq!(story.url.as_deref(), Some("big"));
    }

    /// A video item carries a poster frame in `image_versions2`. Taking the
    /// first URL of either list would hand back the poster for a video, which
    /// is a picture where a video was asked for.
    #[test]
    fn a_video_prefers_its_video_over_its_poster_frame() {
        let story = story_from(&item(
            2,
            vec![version("poster", 1080, 1920)],
            vec![version("clip", 720, 1280)],
        ));
        assert_eq!(story.kind, Kind::Video);
        assert_eq!(story.url.as_deref(), Some("clip"));
    }

    /// And falls back to it rather than to nothing, because a poster is more
    /// use than a refusal.
    #[test]
    fn a_video_with_no_video_falls_back_to_the_poster() {
        let story = story_from(&item(2, vec![version("poster", 1080, 1920)], vec![]));
        assert_eq!(story.url.as_deref(), Some("poster"));
    }

    /// A manifest shaped as the viewers' of 2026-11-21: VP9 tracks of
    /// `widths` and one sound track.
    fn story_manifest(widths: &[u32]) -> String {
        let videos: String = widths
            .iter()
            .map(|w| {
                format!(
                    concat!(
                        r#"<Representation id="{w}v" bandwidth="{w}" codecs="vp09.00.40.08" "#,
                        r#"mimeType="video/mp4" FBContentLength="{w}0" width="{w}" height="1920">"#,
                        r#"<BaseURL>https://x.fbcdn.net/{w}.mp4?a=1&amp;b=2</BaseURL></Representation>"#
                    ),
                    w = w
                )
            })
            .collect();
        format!(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?><MPD><Period id="0">"#,
                r#"<AdaptationSet id="0" contentType="video">{}</AdaptationSet>"#,
                r#"<AdaptationSet id="1" contentType="audio"><Representation id="a" "#,
                r#"bandwidth="64" codecs="mp4a.40.5" mimeType="audio/mp4" FBContentLength="7">"#,
                r#"<BaseURL>https://x.fbcdn.net/a.mp4</BaseURL></Representation></AdaptationSet>"#,
                r#"</Period></MPD>"#
            ),
            videos
        )
    }

    /// A story video's best tracks are its manifest's widest and its sound
    /// when they are wider than the 720-wide file the viewers' answer names
    /// with no width; with none wider, no manifest, or one that does not
    /// read, it keeps the progressive file alone, as a post does. A photo has
    /// none.
    #[test]
    fn a_story_videos_best_tracks_are_its_manifests_when_wider_than_its_file() {
        let with = |manifest: Option<String>, media_type: u8| {
            let mut item = item(
                media_type,
                vec![version("poster", 1080, 1920)],
                vec![PictureVersion {
                    url: "clip".into(),
                    width: None,
                    height: None,
                }],
            );
            item.video_dash_manifest = manifest;
            story_from(&item)
        };
        let story = with(Some(story_manifest(&[360, 720, 1080])), 2);
        let best = story.best.expect("wider than the file");
        assert_eq!(best.video.width, Some(1080));
        assert_eq!(best.video.url, "https://x.fbcdn.net/1080.mp4?a=1&b=2");
        assert_eq!(
            best.audio.map(|a| a.url).as_deref(),
            Some("https://x.fbcdn.net/a.mp4")
        );
        assert_eq!(story.url.as_deref(), Some("clip"));

        assert!(with(Some(story_manifest(&[360, 720])), 2).best.is_none());
        assert!(with(None, 2).best.is_none());
        assert!(with(Some("<MPD><Representation ".into()), 2).best.is_none());
        assert!(with(Some(story_manifest(&[1080])), 1).best.is_none());
    }

    /// A media type nobody has seen before is downloadable and honestly
    /// labeled, rather than called a photo and given a `.jpg`.
    #[test]
    fn an_unknown_media_type_is_not_guessed_at() {
        let story = story_from(&item(9, vec![version("something", 100, 100)], vec![]));
        assert_eq!(story.kind, Kind::Unknown);
        assert_eq!(story.kind.label(), "unknown");
        assert_eq!(story.url.as_deref(), Some("something"));
    }

    #[test]
    fn an_unknown_expiry_is_not_reported_as_expired() {
        assert_eq!(remaining(None), "-");
    }
}
