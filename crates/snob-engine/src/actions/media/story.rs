//! Story and highlight item models reduced from Instagram's wire shapes
//! (`stories`, `highlights`), and what a viewer shows of one beside its
//! picture ([`Viewed`]).

use std::time::Duration;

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
    /// What a viewer shows of it beside its picture. Not in the JSON
    /// contract.
    pub viewed: Viewed,
}

/// What a viewer shows of a story beside its picture, and plays a video by:
/// each absent when its answer does not say it, and none of it part of a
/// listing or a download.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Viewed {
    /// Its shortcode, which its address carries. Filtered.
    pub code: Option<String>,
    /// Its own size in pixels, as it was posted.
    pub size: Option<(u32, u32)>,
    /// How long a video lasts.
    pub lasts: Option<Duration>,
    /// What a player plays of a video: its manifest's widest video track
    /// and its sound track, **whether or not they are wider than its file**
    /// ([`Story::best`] is those a download prefers to the file). A track
    /// says its own size, which a player decodes by; the file's
    /// (`video_versions`) is not said. `None` for a photo, and for a video
    /// whose manifest does not read, which a viewer shows the cover of.
    pub tracks: Option<Best>,
    /// Whether a video has sound to play: its tracks' sound track, or its
    /// file's own when its answer says it has one. Never one whose song
    /// Instagram says is not to be played ([`Song::silenced`]).
    pub sound: bool,
    /// The frames a second its tracks are played at ([`played_rate`]); its
    /// file's are not said.
    pub rate: Option<f64>,
    pub song: Option<Song>,
    /// The account whose story it shares, which is one of its mentions too.
    /// Filtered.
    pub reshared_from: Option<String>,
    /// What it was made with, as Instagram names it in the viewer's
    /// language. Filtered.
    pub made_with: Option<String>,
    /// Whether the person has liked it, when its answer says.
    pub liked: Option<bool>,
    /// The story as the home tray's gallery served it: the one kind of
    /// story the desktop app may say it showed (`crate::looked`).
    pub served: Option<snob_ig::web::ServedStory>,
}

/// The song a story plays, as its sticker names it. Filtered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    pub artist: Option<String>,
    /// Instagram says the song is not to be played.
    pub silenced: bool,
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
/// beside a post's text reaches some 600 pixels wide, where a picture of 320
/// is drawn blown up and looks pixelated; 640 fills it and is still a
/// fraction of the full picture's bytes.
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
    let viewed = viewed_of(item, kind);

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
        viewed,
    }
}

/// The frames a second a video is played at when nothing says its own: what
/// 288 of the 379 video tracks of the story viewers' manifests said
/// (`15360/512`, the captures of 2026-11-21).
pub const USUAL_RATE: f64 = 30.0;

/// The fewest frames a second a track's own rate is taken at. 41 of those
/// 379 tracks said `16384/16384`, one a second, as a still made a video
/// does: one that moves all the same would be shown a frame a second, and
/// a still played at [`USUAL_RATE`] is the same still. The slowest of the
/// others said 20.
const SLOWEST_RATE: f64 = 15.0;

/// The frames a second `track` of `manifest` is played at: what the manifest
/// says of it, or [`USUAL_RATE`] when it says none or under [`SLOWEST_RATE`].
fn played_rate(manifest: Option<&str>, track: &dash::Track) -> f64 {
    manifest
        .and_then(dash::manifest)
        .and_then(|read| {
            read.videos
                .into_iter()
                .find(|video| video.track.url == track.url)
        })
        .and_then(|video| video.frame_rate)
        .filter(|rate| *rate >= SLOWEST_RATE)
        .unwrap_or(USUAL_RATE)
}

/// What a viewer shows of `item`, a video's manifest being what it plays
/// from where it reads.
fn viewed_of(item: &ReelItem, kind: Kind) -> Viewed {
    let shown = |text: Option<&str>| {
        text.map(|text| printable(text).trim().to_string())
            .filter(|text| !text.is_empty())
    };
    let video = kind == Kind::Video;
    let manifest = item.video_dash_manifest.as_deref().filter(|_| video);
    let tracks = manifest.and_then(dash::tracks).map(|tracks| Best {
        video: tracks.video,
        audio: tracks.audio,
    });
    let music = item.music();
    let silenced = music.is_some_and(|music| music.should_mute_audio == Some(true));
    let song = music.and_then(|music| {
        let (title, artist) = (
            shown(music.title.as_deref()),
            shown(music.display_artist.as_deref()),
        );
        Some(Song {
            title: title.clone().or_else(|| artist.clone())?,
            artist: artist.filter(|_| title.is_some()),
            silenced,
        })
    });
    let has_sound = match &tracks {
        Some(tracks) => tracks.audio.is_some(),
        // A file with no sound in it gives a player an empty track, which it
        // takes for the video's end: only one said to have sound is played
        // with it.
        None => item.has_audio == Some(true),
    };
    let lasts = item
        .video_duration
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
        .or_else(|| {
            dash::manifest(manifest?)?
                .duration_ms
                .map(Duration::from_millis)
        })
        .filter(|lasts| video && !lasts.is_zero());
    Viewed {
        code: shown(item.code.as_deref()),
        size: match (item.original_width, item.original_height) {
            (Some(wide), Some(tall)) if wide > 0 && tall > 0 => Some((wide, tall)),
            _ => None,
        },
        lasts,
        sound: video && has_sound && !silenced,
        rate: tracks
            .as_ref()
            .map(|tracks| played_rate(manifest, &tracks.video)),
        tracks,
        song,
        reshared_from: shown(
            item.reshared_story_media_author
                .as_ref()
                .and_then(|author| author.username.as_deref()),
        ),
        made_with: shown(
            item.wearable_attribution_info
                .as_ref()
                .and_then(|made| made.attribution_title.as_deref()),
        ),
        liked: item.has_liked,
        served: item.served.clone(),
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
            code: None,
            has_audio: None,
            video_duration: None,
            original_width: None,
            original_height: None,
            story_music_stickers: None,
            reshared_story_media_author: None,
            wearable_attribution_info: None,
            has_liked: None,
            served: None,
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

    /// What a viewer shows of a story is read off its item and filtered: its
    /// code, its size, how long it lasts, its song, whose story it shares
    /// and what it was made with. A photo says none of a video's.
    #[test]
    fn a_story_tells_a_viewer_its_song_whose_story_it_shares_and_what_made_it() {
        let full: ReelItem = serde_json::from_value(serde_json::json!({
            "pk": "1", "media_type": 2, "code": "DgBL6Brsu7E", "has_audio": true,
            "video_duration": 28.003, "original_width": 1076, "original_height": 1914,
            "video_versions": [{"type": 101, "url": "clip"}],
            "story_music_stickers": [{"music_asset_info": {
                "title": "A\u{1b} Song", "display_artist": " An Artist ",
                "should_mute_audio": false,
            }}],
            "reshared_story_media_author": {"username": "shared"},
            "wearable_attribution_info": {
                "attribution_title": "Ray-Ban Meta glasses",
                "attribution_type": "greathammerhead",
            },
            "has_liked": true,
        }))
        .unwrap();
        assert_eq!(
            story_from(&full).viewed,
            Viewed {
                code: Some("DgBL6Brsu7E".into()),
                size: Some((1076, 1914)),
                lasts: Some(Duration::from_secs_f64(28.003)),
                tracks: None,
                sound: true,
                rate: None,
                song: Some(Song {
                    title: "A Song".into(),
                    artist: Some("An Artist".into()),
                    silenced: false,
                }),
                reshared_from: Some("shared".into()),
                made_with: Some("Ray-Ban Meta glasses".into()),
                liked: Some(true),
                served: None,
            }
        );

        let photo = item(1, vec![version("photo", 1080, 1920)], vec![]);
        assert_eq!(story_from(&photo).viewed, Viewed::default());
        let bare: ReelItem = serde_json::from_value(serde_json::json!({
            "pk": "2", "media_type": 1, "has_audio": true, "video_duration": 9.0,
            "original_width": 0, "original_height": 1920, "code": " ",
            "story_music_stickers": [{"music_asset_info": {"display_artist": "Alone"}}],
        }))
        .unwrap();
        let viewed = story_from(&bare).viewed;
        assert!(
            !viewed.sound && viewed.lasts.is_none(),
            "a photo plays nothing"
        );
        assert_eq!((viewed.code, viewed.size), (None, None));
        assert_eq!(
            viewed.song,
            Some(Song {
                title: "Alone".into(),
                artist: None,
                silenced: false,
            })
        );
    }

    /// A video is played with sound when its best tracks hold a sound track,
    /// or, played from its file, when its answer says it has sound; never
    /// when Instagram says its song is not to be played. Its best tracks are
    /// played at the rate their manifest says, or at the usual one when it
    /// says a still's or none.
    #[test]
    fn a_video_story_is_played_with_the_sound_and_at_the_rate_its_answer_says() {
        let video = |extra: serde_json::Value| {
            let mut item = serde_json::json!({
                "pk": "1", "media_type": 2,
                "video_versions": [{"type": 101, "url": "clip"}],
            });
            for (key, value) in extra.as_object().unwrap() {
                item[key] = value.clone();
            }
            story_from(&serde_json::from_value::<ReelItem>(item).unwrap())
        };
        // From its file: with sound only when it is said to have some.
        assert!(video(serde_json::json!({"has_audio": true})).viewed.sound);
        assert!(!video(serde_json::json!({"has_audio": false})).viewed.sound);
        assert!(!video(serde_json::json!({})).viewed.sound);
        let silenced = video(serde_json::json!({
            "has_audio": true,
            "story_music_stickers": [{"music_asset_info": {
                "title": "Gone", "should_mute_audio": true,
            }}],
        }));
        assert!(!silenced.viewed.sound);
        assert!(silenced.viewed.song.is_some_and(|song| song.silenced));

        // From its best tracks: with their sound track, whatever is said.
        let rated = |rate: &str| {
            story_manifest(&[720, 1080]).replace(
                r#"id="1080v""#,
                &format!(r#"id="1080v" frameRate="{rate}""#),
            )
        };
        let with = |manifest: String| video(serde_json::json!({ "video_dash_manifest": manifest }));
        let best = with(rated("15360/256"));
        assert!(best.best.is_some() && best.viewed.sound);
        assert_eq!(best.viewed.rate, Some(60.0));
        assert_eq!(best.viewed.tracks, best.best, "what is played is its best");
        // Tracks no wider than its file are played all the same: they say
        // their size, and a download keeps the file.
        let narrow = with(story_manifest(&[360, 720]));
        assert!(narrow.best.is_none());
        let played = narrow.viewed.tracks.expect("its manifest's widest");
        assert_eq!(
            (played.video.width, played.video.height),
            (Some(720), Some(1920))
        );
        assert!(played.audio.is_some() && narrow.viewed.sound);
        assert_eq!(with(rated("10240/512")).viewed.rate, Some(20.0));
        assert_eq!(with(rated("16384/16384")).viewed.rate, Some(USUAL_RATE));
        assert_eq!(
            with(story_manifest(&[720, 1080])).viewed.rate,
            Some(USUAL_RATE)
        );
        let silent = with(
            story_manifest(&[1080])
                .split(r#"<AdaptationSet id="1""#)
                .next()
                .map(|videos| format!("{videos}</Period></MPD>"))
                .unwrap(),
        );
        assert!(silent.best.is_some_and(|best| best.audio.is_none()));
        assert!(!silent.viewed.sound);

        // Its length is the item's, or its manifest's.
        let timed = story_manifest(&[1080])
            .replace("<MPD>", r#"<MPD mediaPresentationDuration="PT12.5S">"#);
        assert_eq!(
            with(timed.clone()).viewed.lasts,
            Some(Duration::from_millis(12_500))
        );
        let said =
            video(serde_json::json!({ "video_dash_manifest": timed, "video_duration": 7.25 }));
        assert_eq!(said.viewed.lasts, Some(Duration::from_secs_f64(7.25)));
        for odd in [0.0, -3.0, f64::MAX] {
            assert_eq!(
                video(serde_json::json!({ "video_duration": odd }))
                    .viewed
                    .lasts,
                None,
                "{odd}"
            );
        }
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
