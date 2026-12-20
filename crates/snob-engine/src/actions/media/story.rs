use std::time::Duration;

use snob_core::Epoch;
use snob_core::model::printable;
use snob_ig::model::{PictureVersion, ReelItem, dash, largest};

use super::save::{Best, Named};
use crate::foundations::sentences;

pub const MAX_STORY_BYTES: usize = 64 * 1024 * 1024;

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

    pub fn label(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Video => "video",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Story {
    pub pk: String,
    pub kind: Kind,
    pub taken_at: Epoch,
    pub expiring_at: Option<Epoch>,
    pub url: Option<String>,
    pub mentions: Vec<String>,
    pub thumb: Option<String>,
    pub best: Option<Best>,
    pub viewed: Viewed,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Viewed {
    pub code: Option<String>,
    pub size: Option<(u32, u32)>,
    pub lasts: Option<Duration>,
    pub tracks: Option<Best>,
    pub sound: bool,
    pub rate: Option<f64>,
    pub song: Option<Song>,
    pub reshared_from: Option<String>,
    pub made_with: Option<String>,
    pub liked: Option<bool>,
    pub served: Option<snob_ig::web::ServedStory>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    pub artist: Option<String>,
    pub silenced: bool,
}

impl Story {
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

const STORY_FILE_WIDTH: u32 = 720;

pub(crate) fn wider_tracks(manifest: Option<&str>, width: Option<u32>) -> Option<Best> {
    let tracks = dash::tracks(manifest?)?;
    let wider = tracks.video.width.unwrap_or(0) > width.unwrap_or(0);
    wider.then_some(Best {
        video: tracks.video,
        audio: tracks.audio,
    })
}

const THUMB_WIDTH: u32 = 640;

pub fn thumb_among(candidates: &[PictureVersion]) -> Option<String> {
    let width = |v: &&PictureVersion| v.width.unwrap_or(0);
    candidates
        .iter()
        .filter(|v| width(v) >= THUMB_WIDTH)
        .min_by_key(width)
        .or_else(|| candidates.iter().rev().max_by_key(width))
        .map(|v| v.url.clone())
}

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

pub const USUAL_RATE: f64 = 30.0;

const SLOWEST_RATE: f64 = 15.0;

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

#[derive(Debug, Clone)]
pub struct Stories {
    pub username: String,
    pub items: Vec<Story>,
}

pub fn mentions_of(story: &Story) -> String {
    story
        .mentions
        .iter()
        .map(|m| format!("@{m}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn posted_of(story: &Story) -> String {
    sentences::stored_on(story.taken_at)
}

pub fn left_of(story: &Story) -> String {
    remaining(story.expiring_at)
}

fn remaining(expiring_at: Option<Epoch>) -> String {
    let Some(at) = expiring_at else {
        return "-".into();
    };
    countdown(at - snob_core::clock::now())
}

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

    #[test]
    fn a_video_with_no_video_falls_back_to_the_poster() {
        let story = story_from(&item(2, vec![version("poster", 1080, 1920)], vec![]));
        assert_eq!(story.url.as_deref(), Some("poster"));
    }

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
