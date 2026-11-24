//! A video's DASH manifest (`video_dash_manifest`), read for the one thing
//! snob wants from it: where the widest video track and the sound track are.
//!
//! The progressive file a post offers (`video_versions`) is 720 wide on 160
//! of 180 post videos of the capture of 2026-11-13; the manifest beside it
//! holds a wider rendition on 165 of them, usually 1080, as a video track and
//! a separate sound track, and that is what the app's player plays.
//!
//! The manifest is text Instagram wrote, read in a process that aborts on a
//! panic (`panic = "abort"`), so it is read by hand with `find` and `get`
//! only: no indexing, no XML crate, bounded length. **A manifest this cannot
//! read is no manifest**: the caller falls back to the progressive file, and
//! nothing fails because of it.
//!
//! What it holds, in that capture (195 manifests): one `Period`, one video
//! `AdaptationSet` of 1 to 9 `Representation`s and, on 191, an audio one with
//! a single `Representation`; each `Representation` has its `width`,
//! `height`, `bandwidth`, `codecs`, `mimeType` (`video/mp4` or `audio/mp4`),
//! `FBContentLength` (bytes) and one `BaseURL`, a whole file, whose `&` are
//! written `&amp;` (on 194 of 195). No `SegmentTemplate`, no CDATA.

/// The longest manifest read. The longest seen was about 19 KB (2026-11-13).
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

/// The most renditions read from one manifest. Nine was the most seen
/// (2026-11-13); a manifest with more is not one this was written for.
pub const MOST_REPRESENTATIONS: usize = 32;

/// One track of a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// The whole file, its entities decoded.
    pub url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Bits a second.
    pub bandwidth: Option<u64>,
    /// `vp09...`, `avc1...`, `mp4a...`.
    pub codecs: Option<String>,
    /// Its size, as the manifest states it, before any byte is fetched.
    pub bytes: Option<u64>,
}

/// The widest video track of a manifest and its sound, when it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracks {
    pub video: Track,
    pub audio: Option<Track>,
}

/// The widest video track of `manifest`, the highest `bandwidth` among
/// equals, and the first sound track; `None` when it holds no video track
/// this can read, or is not one this was written for.
pub fn tracks(manifest: &str) -> Option<Tracks> {
    if manifest.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    let mut videos: Vec<Track> = Vec::new();
    let mut audios: Vec<Track> = Vec::new();
    let mut rest = manifest;
    let mut seen = 0;
    while let Some(start) = rest.find("<Representation ") {
        seen += 1;
        if seen > MOST_REPRESENTATIONS {
            return None;
        }
        let from = rest.get(start..)?;
        let open = from.get(..from.find('>')?)?;
        let end = from.find("</Representation>")?;
        let body = from.get(..end)?;
        rest = from.get(end + "</Representation>".len()..)?;

        // Where it may be fetched from is not judged here: every download
        // is held to the CDN's hosts over HTTPS (`cdn::check_downloadable`)
        // before anything is asked.
        let Some(url) = between(body, "<BaseURL>", "</BaseURL>").map(decoded) else {
            continue;
        };
        if url.is_empty() {
            continue;
        }
        let track = Track {
            url,
            width: attribute(open, "width").and_then(|w| w.parse().ok()),
            height: attribute(open, "height").and_then(|h| h.parse().ok()),
            bandwidth: attribute(open, "bandwidth").and_then(|b| b.parse().ok()),
            codecs: attribute(open, "codecs").map(decoded),
            bytes: attribute(open, "FBContentLength").and_then(|b| b.parse().ok()),
        };
        match attribute(open, "mimeType") {
            Some(mime) if mime.starts_with("audio/") => audios.push(track),
            Some(mime) if mime.starts_with("video/") => videos.push(track),
            // With no type said, a track with a width is a picture's.
            None if track.width.is_some() => videos.push(track),
            _ => {}
        }
    }
    let video = videos
        .into_iter()
        .rev()
        .max_by_key(|t| (t.width.unwrap_or(0), t.bandwidth.unwrap_or(0)))?;
    Some(Tracks {
        video,
        audio: audios.into_iter().next(),
    })
}

/// A reel's manifest whole, for the player: how long it plays, every video
/// track, and the one sound track (2 to 9 video `Representation`s and one
/// audio, `mp4a.40.5`, on every reel of the recording of 2026-11-22).
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    /// `mediaPresentationDuration`, in milliseconds: 7.6 to 148.9 s recorded.
    pub duration_ms: Option<u64>,
    /// In the manifest's order.
    pub videos: Vec<Representation>,
    pub audio: Option<Track>,
}

/// One video track and the frames a second it says it holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Representation {
    pub track: Track,
    /// `frameRate`, written as a number or a fraction (`30000/1001`).
    pub frame_rate: Option<f64>,
}

/// Every track of `text`, under the bounds [`tracks`] reads within. `None`
/// when it holds no video track this can read.
pub fn manifest(text: &str) -> Option<Manifest> {
    if text.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    let duration_ms = text
        .find("<MPD ")
        .and_then(|at| text.get(at + "<MPD".len()..))
        .and_then(|from| from.get(..from.find('>')?))
        .and_then(|open| attribute(open, "mediaPresentationDuration"))
        .and_then(duration);
    let mut videos = Vec::new();
    let mut audio = None;
    let mut rest = text;
    let mut seen = 0;
    while let Some(start) = rest.find("<Representation ") {
        seen += 1;
        if seen > MOST_REPRESENTATIONS {
            return None;
        }
        let from = rest.get(start..)?;
        let open = from.get(..from.find('>')?)?;
        let end = from.find("</Representation>")?;
        let body = from.get(..end)?;
        rest = from.get(end + "</Representation>".len()..)?;
        let Some(url) = between(body, "<BaseURL>", "</BaseURL>").map(decoded) else {
            continue;
        };
        if url.is_empty() {
            continue;
        }
        let track = Track {
            url,
            width: attribute(open, "width").and_then(|w| w.parse().ok()),
            height: attribute(open, "height").and_then(|h| h.parse().ok()),
            bandwidth: attribute(open, "bandwidth").and_then(|b| b.parse().ok()),
            codecs: attribute(open, "codecs").map(decoded),
            bytes: attribute(open, "FBContentLength").and_then(|b| b.parse().ok()),
        };
        let video = match attribute(open, "mimeType") {
            Some(mime) if mime.starts_with("audio/") => {
                audio = audio.or(Some(track));
                continue;
            }
            Some(mime) => mime.starts_with("video/"),
            None => track.width.is_some(),
        };
        if video {
            videos.push(Representation {
                frame_rate: attribute(open, "frameRate").and_then(frame_rate),
                track,
            });
        }
    }
    if videos.is_empty() {
        return None;
    }
    Some(Manifest {
        duration_ms,
        videos,
        audio,
    })
}

/// An ISO 8601 duration as a manifest writes one, `PT1M2.5S` or `PT7.6S`,
/// in milliseconds. Days and longer are no reel's.
fn duration(text: &str) -> Option<u64> {
    let mut rest = text.strip_prefix("PT")?;
    if rest.is_empty() {
        return None;
    }
    let mut ms: f64 = 0.0;
    for (unit, scale) in [('H', 3_600_000.0), ('M', 60_000.0), ('S', 1_000.0)] {
        if let Some(at) = rest.find(unit) {
            let number: f64 = rest.get(..at)?.parse().ok()?;
            if !number.is_finite() || number < 0.0 {
                return None;
            }
            ms += number * scale;
            rest = rest.get(at + 1..)?;
        }
    }
    (rest.is_empty() && ms.is_finite() && ms < 1e12).then(|| ms.round() as u64)
}

/// `30`, `29.97` or `30000/1001`, when it is a rate a video plays at.
fn frame_rate(text: &str) -> Option<f64> {
    let rate = match text.split_once('/') {
        Some((top, bottom)) => top.parse::<f64>().ok()? / bottom.parse::<f64>().ok()?,
        None => text.parse().ok()?,
    };
    (rate.is_finite() && rate > 0.0 && rate <= 1_000.0).then_some(rate)
}

/// The value of attribute `name` in the opening tag `open`, as written.
fn attribute<'a>(open: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let from = open.get(open.find(&key)? + key.len()..)?;
    from.get(..from.find('"')?)
}

/// What sits between `first` and the next `last` in `text`.
fn between<'a>(text: &'a str, first: &str, last: &str) -> Option<&'a str> {
    let from = text.get(text.find(first)? + first.len()..)?;
    from.get(..from.find(last)?)
}

/// `text` with XML's five named entities decoded, `&amp;` last so that an
/// escaped entity comes out as written.
fn decoded(text: &str) -> String {
    text.trim()
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A representation as the capture shapes it, with `&amp;` in its
    /// address.
    fn representation(mime: &str, width: u32, bandwidth: u64, name: &str) -> String {
        format!(
            concat!(
                r#"<Representation id="{name}" bandwidth="{bandwidth}" codecs="vp09.00.31.08" "#,
                r#"mimeType="{mime}" width="{width}" height="{height}" FBContentLength="{bytes}" "#,
                r#"FBQualityLabel="x"><BaseURL>https://x.fbcdn.net/{name}.mp4?a=1&amp;b=2</BaseURL>"#,
                r#"<SegmentBase indexRange="818-933"><Initialization range="0-817"/></SegmentBase>"#,
                r#"</Representation>"#
            ),
            name = name,
            bandwidth = bandwidth,
            mime = mime,
            width = width,
            height = width * 16 / 9,
            bytes = bandwidth * 10,
        )
    }

    fn manifest(representations: &[String]) -> String {
        format!(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8"?><MPD type="static"><Period id="0">"#,
                r#"<AdaptationSet id="0" contentType="video">{}</AdaptationSet></Period></MPD>"#
            ),
            representations.concat()
        )
    }

    #[test]
    fn the_widest_representation_wins_and_bandwidth_breaks_a_tie() {
        let text = manifest(&[
            representation("video/mp4", 720, 900, "v720"),
            representation("video/mp4", 1080, 2_000, "v1080low"),
            representation("video/mp4", 1080, 3_000, "v1080"),
            representation("video/mp4", 576, 100, "v576"),
            representation("audio/mp4", 0, 64, "a"),
        ]);
        let tracks = tracks(&text).unwrap();
        assert_eq!(tracks.video.url, "https://x.fbcdn.net/v1080.mp4?a=1&b=2");
        assert_eq!(tracks.video.width, Some(1080));
        assert_eq!(tracks.video.height, Some(1920));
        assert_eq!(tracks.video.bandwidth, Some(3_000));
        assert_eq!(tracks.video.bytes, Some(30_000));
        assert_eq!(tracks.video.codecs.as_deref(), Some("vp09.00.31.08"));
        assert_eq!(
            tracks.audio.map(|a| a.url),
            Some("https://x.fbcdn.net/a.mp4?a=1&b=2".to_string())
        );
    }

    #[test]
    fn entities_in_an_address_are_decoded() {
        assert_eq!(decoded(" a&amp;b&lt;c&gt;d&quot;e&apos;f "), "a&b<c>d\"e'f");
        assert_eq!(decoded("&amp;lt;"), "&lt;");
    }

    #[test]
    fn a_manifest_with_no_audio_gives_the_video_alone() {
        let text = manifest(&[representation("video/mp4", 1080, 3_000, "v")]);
        let tracks = tracks(&text).unwrap();
        assert_eq!(tracks.video.width, Some(1080));
        assert_eq!(tracks.audio, None);
    }

    #[test]
    fn a_manifest_cut_short_reads_as_none() {
        let whole = manifest(&[
            representation("video/mp4", 1080, 3_000, "v"),
            representation("audio/mp4", 0, 64, "a"),
        ]);
        // Every cut of it, at every character boundary, reads or does not,
        // and never panics; one cut before the video's end is no video.
        for (cut, _) in whole.char_indices() {
            let _ = tracks(&whole[..cut]);
        }
        let before = whole.find("</Representation>").unwrap();
        assert_eq!(tracks(&whole[..before]), None);
        assert_eq!(tracks(""), None);
        assert_eq!(tracks("not a manifest"), None);
    }

    #[test]
    fn a_manifest_past_the_bound_is_not_read() {
        let mut long = manifest(&[representation("video/mp4", 1080, 3_000, "v")]);
        long.push_str(&" ".repeat(MAX_MANIFEST_BYTES));
        assert_eq!(tracks(&long), None);
        let many: Vec<String> = (0..=MOST_REPRESENTATIONS)
            .map(|i| representation("video/mp4", 720, i as u64, &format!("v{i}")))
            .collect();
        assert_eq!(tracks(&manifest(&many)), None);
    }

    #[test]
    fn a_reels_manifest_says_its_length_its_rates_and_every_track() {
        let text = manifest(&[
            representation("video/mp4", 720, 900, "v720")
                .replace("FBQualityLabel", r#"frameRate="30000/1001" FBQualityLabel"#),
            representation("video/mp4", 1080, 3_000, "v1080")
                .replace("FBQualityLabel", r#"frameRate="30" FBQualityLabel"#),
            representation("audio/mp4", 0, 64, "a"),
        ])
        .replace(
            r#"<MPD type="static">"#,
            r#"<MPD type="static" mediaPresentationDuration="PT1M2.512S">"#,
        );
        let read = super::manifest(&text).unwrap();
        assert_eq!(read.duration_ms, Some(62_512));
        assert_eq!(read.videos.len(), 2);
        assert_eq!(read.videos[0].track.width, Some(720));
        let rate = read.videos[0].frame_rate.unwrap();
        assert!((rate - 29.97).abs() < 0.01, "{rate}");
        assert_eq!(read.videos[1].frame_rate, Some(30.0));
        assert_eq!(
            read.audio.map(|a| a.url),
            Some("https://x.fbcdn.net/a.mp4?a=1&b=2".to_string())
        );
        assert!(super::manifest(&manifest(&[representation("audio/mp4", 0, 64, "a")])).is_none());
    }

    #[test]
    fn a_duration_or_a_rate_that_does_not_read_is_not_known() {
        assert_eq!(duration("PT7.6S"), Some(7_600));
        assert_eq!(duration("PT2M"), Some(120_000));
        assert_eq!(duration("PT"), None);
        assert_eq!(duration("P1D"), None);
        assert_eq!(duration("PT-1S"), None);
        assert_eq!(duration("PT1S2"), None);
        assert_eq!(frame_rate("0"), None);
        assert_eq!(frame_rate("1/0"), None);
        assert_eq!(frame_rate("NaN"), None);
        assert_eq!(frame_rate("25"), Some(25.0));
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

            /// Any text, a manifest cut anywhere or with any value in its
            /// duration and its rate included, reads without a panic, and
            /// every track it hands over has an address the text holds.
            #[test]
            fn a_manifest_never_panics_and_names_only_its_own_tracks(
                text in ".{0,120}",
                cut in 0usize..1_200,
            ) {
                let value = text.replace('"', "");
                let whole = manifest(&[
                    representation("video/mp4", 1080, 3_000, "v")
                        .replace("FBQualityLabel", &format!(r#"frameRate="{value}" FBQualityLabel"#)),
                    representation("audio/mp4", 0, 64, "a"),
                ])
                .replace(
                    r#"<MPD type="static">"#,
                    &format!(r#"<MPD mediaPresentationDuration="{value}">"#),
                );
                let cut = whole
                    .char_indices()
                    .map(|(i, _)| i)
                    .find(|i| *i >= cut)
                    .unwrap_or(whole.len());
                for body in [&whole[..cut], whole.as_str(), text.as_str()] {
                    if let Some(read) = super::super::manifest(body) {
                        for video in &read.videos {
                            let address = video.track.url.split('?').next().unwrap_or_default();
                            prop_assert!(body.contains(address));
                        }
                    }
                    let _ = tracks(body);
                }
                let _ = duration(&text);
                let _ = frame_rate(&text);
            }
        }
    }

    #[test]
    fn a_representation_with_no_address_is_skipped() {
        let text = manifest(&[
            representation("video/mp4", 1080, 3_000, "v")
                .replace("https://x.fbcdn.net/v.mp4?a=1&amp;b=2", ""),
            representation("video/mp4", 720, 900, "w"),
        ]);
        assert_eq!(tracks(&text).unwrap().video.width, Some(720));
    }
}
