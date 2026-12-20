use anyhow::Result;
use snob_ig::error::IgError;

use crate::foundations::exit::ExitError;
use crate::session::app::Acting;
use snob_core::outcome::Outcome;

#[cfg(test)]
use crate::platform::ffmpeg::Ffmpeg;
#[cfg(test)]
use snob_core::Epoch;
#[cfg(test)]
use snob_ig::model::dash::Track;

pub mod save;
pub mod select;
pub mod story;

pub use save::{
    Best, Bounds, MAX_BEST_BYTES, Named, SaveMode, Saved, Shown, Told, Videos, VideosAsked,
    bytes_of, default_name, extension_of, keep_shown, keep_story, save_file, save_picture,
    save_story, save_told, save_told_with_mode, stable_stem, stopped_the_run, story_files,
    told_files, was_canceled, without_dir, without_dir_error,
};
pub(crate) use save::{
    Listed, already_saved, best_weight, ends_the_run, is_a_refusal, join_best, joinable,
    keep_listed_with_mode, save_file_saying, save_named, smaller,
};
#[cfg(test)]
use save::{joined, without_addresses};
pub use select::{Holder, Selection};
pub(crate) use story::wider_tracks;
pub use story::{
    Kind, MAX_STORY_BYTES, Song, Stories, Story, USUAL_RATE, Viewed, left_of, mentions_of,
    posted_of, story_from, thumb_among,
};

pub const MAX_SMALL_PICTURE: usize = 512 * 1024;

pub const MAX_LARGE_PICTURE: usize = 16 * 1024 * 1024;

pub(crate) const MOST_SMALL_PICTURES: usize = 4 * 1024 * 1024;

pub async fn small_pictures(
    app: &Acting,
    wanted: Vec<(usize, Option<String>)>,
) -> Result<Vec<serde_json::Value>> {
    let mut pictures = Vec::with_capacity(wanted.len());
    let mut total = 0usize;
    for (of, address) in wanted {
        let missing = |why: &str| serde_json::json!({ "of": of, "missing": why });
        let Some(address) = address else {
            pictures.push(missing("none is offered"));
            continue;
        };
        if total >= MOST_SMALL_PICTURES {
            pictures.push(missing("past what one answer carries"));
            continue;
        }
        match app
            .client()
            .download_capped(&address, MAX_SMALL_PICTURE)
            .await
        {
            Ok(bytes) => {
                let entry = picture_entry(of, &bytes);
                if entry.get("bytes").is_some() {
                    total += bytes.len();
                }
                pictures.push(entry);
            }
            Err(IgError::Canceled) => {
                return Err(ExitError::new(Outcome::Interrupted, "stopped").into());
            }
            Err(e) if ends_the_run(&e) => return Err(e.into()),
            Err(_) => pictures.push(missing("it could not be fetched")),
        }
    }
    Ok(pictures)
}

pub fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    let webp = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP");
    match bytes {
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        _ if webp => Some("image/webp"),
        _ => None,
    }
}

pub fn short_digest(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(bytes)
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn picture_entry(of: usize, bytes: &[u8]) -> serde_json::Value {
    use base64::Engine as _;

    let Some(mime) = picture_type(bytes) else {
        return serde_json::json!({ "of": of, "missing": "what came is not a picture" });
    };
    if bytes.len() > MAX_SMALL_PICTURE {
        return serde_json::json!({
            "of": of,
            "missing": "it is larger than an answer carries; it can be saved instead",
        });
    }
    serde_json::json!({
        "of": of,
        "mime": mime,
        "bytes": bytes.len(),
        "data": base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

pub fn saved_pictures(report: &snob_core::doc::saved::Report) -> Vec<serde_json::Value> {
    let directory = std::path::Path::new(&report.directory);
    let mut total = 0usize;
    report
        .saved
        .iter()
        .filter_map(|file| {
            let name = file.file.as_deref()?;
            let photo = std::path::Path::new(name)
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    ["jpg", "jpeg", "png", "webp"]
                        .iter()
                        .any(|known| extension.eq_ignore_ascii_case(known))
                });
            if !photo || file.kind.as_deref() == Some("video") {
                return None;
            }
            let bytes = usize::try_from(file.bytes).unwrap_or(usize::MAX);
            if bytes > MAX_SMALL_PICTURE || total + bytes > MOST_SMALL_PICTURES {
                return Some(serde_json::json!({
                    "of": file.item,
                    "missing": "it is larger than an answer carries; it is saved",
                }));
            }
            let read = std::fs::read(directory.join(name)).ok()?;
            total += read.len();
            Some(picture_entry(file.item, &read))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(url: &str, bytes: Option<u64>) -> Track {
        Track {
            url: url.into(),
            width: Some(1080),
            height: Some(1920),
            bandwidth: None,
            codecs: None,
            bytes,
        }
    }

    fn file(best: Option<Best>, ffmpeg: bool) -> Named {
        Named {
            number: 1,
            stem: "a-b".into(),
            url: Some("https://x.cdninstagram.com/p.mp4".into()),
            what: "item 1".into(),
            cap: 1,
            best,
            ffmpeg: ffmpeg.then(|| {
                std::sync::Arc::new(Ffmpeg::find(Some(&std::env::current_exe().unwrap())).unwrap())
            }),
        }
    }

    #[test]
    fn a_storys_best_tracks_are_kept_only_where_ffmpeg_joins_them() {
        let mut story = photo_like("1");
        story.kind = Kind::Video;
        story.url = Some("clip".into());
        story.best = Some(Best {
            video: track("https://x.fbcdn.net/v", Some(100)),
            audio: Some(track("https://x.fbcdn.net/a", Some(10))),
        });
        let items = [story];
        let compat = Videos::Compat { say_how: false };
        let ffmpeg =
            std::sync::Arc::new(Ffmpeg::find(Some(&std::env::current_exe().unwrap())).unwrap());
        let best = Videos::Best(ffmpeg);

        let plain = told_files("a", "story", &items, &[1, 2], &compat);
        assert_eq!(plain.len(), 1, "a number past the listing is left out");
        assert_eq!(plain[0].file.stem, "a-story-1");
        assert!(plain[0].file.best.is_none());
        let joined = told_files("a", "story", &items, &[1], &best);
        assert!(joined[0].file.best.is_some() && joined[0].file.ffmpeg.is_some());
        assert_eq!(joined[0].file.url.as_deref(), Some("clip"));

        let numbered = story_files("a", &items, &[1], &best);
        assert_eq!(numbered[0].stem, "a-1");
        assert!(numbered[0].best.is_some());
        assert!(story_files("a", &items, &[1], &compat)[0].best.is_none());
    }

    #[test]
    fn a_track_past_the_ceiling_falls_back_before_a_byte_is_fetched() {
        let pair = |video: u64, audio: u64| Best {
            video: track("https://x.fbcdn.net/v", Some(video)),
            audio: Some(track("https://x.fbcdn.net/a", Some(audio))),
        };
        assert!(joinable(&file(Some(pair(30, 20)), true)).0.is_some());
        let heavy = file(Some(pair(MAX_BEST_BYTES, 1)), true);
        let (best, said) = joinable(&heavy);
        assert!(best.is_none());
        assert!(said.is_some_and(|s| s.contains("past 536 MB")), "said why");
        assert!(joinable(&file(Some(pair(30, 20)), false)).0.is_none());
        let silent = Best {
            video: track("https://x.fbcdn.net/v", None),
            audio: None,
        };
        assert!(joinable(&file(Some(silent), false)).0.is_some());
        assert_eq!(joinable(&file(None, true)), (None, None));
    }

    #[test]
    fn the_extension_comes_from_the_bytes() {
        let mut mp4 = vec![0, 0, 0, 0x18];
        mp4.extend_from_slice(b"ftypmp42");
        assert_eq!(extension_of(&mp4), "mp4");
        assert_eq!(extension_of(b"\x89PNG\r\n\x1a\n"), "png");
        assert_eq!(extension_of(b"RIFF\0\0\0\0WEBPVP8 "), "webp");
        assert_eq!(extension_of(b"\xff\xd8\xff\xe0anything"), "jpg");
        assert_eq!(extension_of(&[0x89, b'P', b'N', b'G', 0x0D]), "png");
        assert_eq!(extension_of(b"???"), "jpg");
    }

    #[tokio::test]
    async fn a_stem_that_is_no_file_name_is_refused_before_any_path_is_built() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("downloads");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(tmp.path().join("escaped-1.jpg"), b"theirs").unwrap();

        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client =
            snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited()).unwrap();

        let saved = save_named(&client, "../escaped-1", None, "story 1", 1024, &dir).await;
        let error = saved.err().expect("a stem with a separator was used");
        assert!(
            error.to_string().contains("cannot be used as a file name"),
            "{error}"
        );

        let left: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(
            left.len(),
            2,
            "something was made beside the directory: {left:?}"
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn a_videos_tracks_are_not_fetched_under_a_stem_that_is_no_file_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("downloads");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(tmp.path().join("escaped-1.mp4"), b"theirs").unwrap();

        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client =
            snob_ig::client::IgClient::new(session.clone(), snob_ig::pace::Pacer::unlimited())
                .unwrap();
        let app = Acting::for_test_in_memory(
            snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited()).unwrap(),
            crate::session::app::Viewer {
                pk: snob_core::Pk::new(42),
                username: None,
            },
        )
        .unwrap();
        let silent = Best {
            video: track("https://cdn.invalid/v", None),
            audio: None,
        };
        let named = Named {
            stem: "../escaped-1".into(),
            url: None,
            ..file(Some(silent.clone()), false)
        };

        let saved = save_file_saying(&app, &named, &dir).await;
        let error = saved.err().expect("a stem with a separator was used");
        assert!(
            error.to_string().contains("cannot be used as a file name"),
            "{error}"
        );
        let fetched = joined(&client, &named.stem, &silent, None, &dir).await;
        let error = fetched.expect_err("the tracks were fetched under it");
        assert!(
            error.to_string().contains("cannot be used as a file name"),
            "{error}"
        );

        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 2);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn a_kept_story_reuses_the_copy_seen_only_when_it_is_what_would_be_saved() {
        let tmp = tempfile::tempdir().unwrap();
        let seen = tmp.path().join("seen.jpg");
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0];
        std::fs::write(&seen, jpeg).unwrap();
        let dir = tmp.path().join("here");
        std::fs::create_dir(&dir).unwrap();

        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let app = Acting::for_test_in_memory(
            snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited()).unwrap(),
            crate::session::app::Viewer {
                pk: snob_core::Pk::new(42),
                username: None,
            },
        )
        .unwrap();
        let photo = Story {
            pk: "1".into(),
            kind: Kind::Photo,
            taken_at: Epoch::default(),
            expiring_at: None,
            url: None,
            mentions: Vec::new(),
            thumb: None,
            best: None,
            viewed: Viewed::default(),
        };
        let compat = Videos::Compat { say_how: false };
        let (path, said) = keep_story(&app, "a", &[photo], 0, Some(&seen), &compat, &dir)
            .await
            .unwrap();
        assert_eq!(path, dir.join("a-1.jpg"));
        assert_eq!(std::fs::read(&path).unwrap(), jpeg);
        assert_eq!(said, None);

        let video = Story {
            pk: "2".into(),
            kind: Kind::Video,
            best: Some(Best {
                video: track("https://cdn.invalid/v", None),
                audio: None,
            }),
            ..photo_like("2")
        };
        let ffmpeg =
            std::sync::Arc::new(Ffmpeg::find(Some(&std::env::current_exe().unwrap())).unwrap());
        let kept = keep_story(
            &app,
            "b",
            &[video],
            0,
            Some(&seen),
            &Videos::Best(ffmpeg),
            &dir,
        )
        .await;
        assert!(kept.is_err(), "the copy seen was kept: {kept:?}");
        assert!(!dir.join("b-1.jpg").exists());
    }

    #[tokio::test]
    async fn the_copy_a_viewer_fetched_is_kept_once_under_its_stem_with_nothing_fetched() {
        let tmp = tempfile::tempdir().unwrap();
        let scratch = tmp.path().join("scratch");
        std::fs::create_dir(&scratch).unwrap();
        let photo = scratch.join("1.pic");
        let jpeg: Vec<u8> = [0xFF, 0xD8, 0xFF, 0xE0].into_iter().chain(0..40).collect();
        std::fs::write(&photo, &jpeg).unwrap();
        let dir = tmp.path().join("kept");
        let cancel = snob_ig::pace::CancelToken::default();

        let shown = Shown::File(photo.clone());
        let kept = keep_shown(&shown, "someone-story-1", &dir, None, &cancel)
            .await
            .unwrap();
        let Saved::Now(path) = kept else {
            panic!("nothing was kept there before");
        };
        assert_eq!(path, dir.join("someone-story-1.jpg"));
        assert_eq!(std::fs::read(&path).unwrap(), jpeg);
        assert!(photo.is_file(), "the copy shown stays where it is");
        let again = keep_shown(&shown, "someone-story-1", &dir, None, &cancel)
            .await
            .unwrap();
        assert!(matches!(again, Saved::Already(found) if found == path));

        let track = scratch.join("2-video.mp4");
        std::fs::write(&track, b"\0\0\0\x18ftypmp42 a video").unwrap();
        let silent = Shown::Tracks {
            video: track.clone(),
            audio: None,
        };
        let kept = keep_shown(&silent, "someone-story-2", &dir, None, &cancel)
            .await
            .unwrap();
        assert!(matches!(kept, Saved::Now(path) if path == dir.join("someone-story-2.mp4")));
        let file = Shown::File(track.clone());
        let kept = keep_shown(&file, "someone-highlight-3", &dir, None, &cancel)
            .await
            .unwrap();
        assert!(matches!(kept, Saved::Now(path) if path == dir.join("someone-highlight-3.mp4")));

        let with_sound = Shown::Tracks {
            video: track.clone(),
            audio: Some(track.clone()),
        };
        let refused = keep_shown(&with_sound, "someone-story-4", &dir, None, &cancel).await;
        assert!(refused.is_err_and(|error| error.to_string().contains("ffmpeg")));
        let gone = Shown::File(scratch.join("gone.pic"));
        assert!(
            keep_shown(&gone, "someone-story-5", &dir, None, &cancel)
                .await
                .is_err()
        );
        let escaped = keep_shown(&shown, "../someone-story-6", &dir, None, &cancel).await;
        assert!(
            escaped.is_err_and(|error| error.to_string().contains("cannot be used as a file name"))
        );
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "someone-highlight-3.mp4",
                "someone-story-1.jpg",
                "someone-story-2.mp4"
            ]
        );
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn a_told_download_keeps_its_document_with_what_failed_and_what_was_left() {
        use snob_core::doc::Document as _;
        use snob_core::doc::saved;

        let tmp = tempfile::tempdir().unwrap();
        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let app = Acting::for_test_in_memory(
            snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited()).unwrap(),
            crate::session::app::Viewer {
                pk: snob_core::Pk::new(42),
                username: None,
            },
        )
        .unwrap();
        let items = [photo_like("1"), photo_like("2")];
        let compat = Videos::Compat { say_how: false };
        let about = || saved::About::Stories {
            username: "someone".into(),
        };

        let files = told_files("someone", "story", &items, &[1, 2], &compat);
        let failed = save_told(&app, about(), files, tmp.path(), Bounds::default())
            .await
            .unwrap();
        assert_eq!(failed.report.failed.len(), 2);
        assert_eq!(failed.outcome(), snob_core::outcome::Outcome::Error);
        assert_eq!(
            failed.not_all_saved().as_deref(),
            Some("2 of 2 files could not be downloaded")
        );
        let json = failed.to_json();
        assert_eq!(json["username"], "someone");
        assert_eq!(json["failed"][1]["item"], 2);

        let none_fetched = Bounds {
            bytes: Some(0),
            within: None,
        };
        let files = told_files("someone", "story", &items, &[1, 2], &compat);
        let left = save_told(&app, about(), files, tmp.path(), none_fetched)
            .await
            .unwrap();
        assert_eq!(left.outcome(), snob_core::outcome::Outcome::Ok);
        assert_eq!(
            left.to_json()["left"],
            serde_json::json!([{"item": 1, "why": "bytes"}, {"item": 2, "why": "bytes"}])
        );
    }

    #[test]
    fn a_picture_saved_twice_is_written_once() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("pictures");
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4];
        let first = save_picture("some\u{1b}one", &jpeg, &dir).unwrap();
        let name = format!("someone-{}.jpg", short_digest(&jpeg));
        assert_eq!(first.file, name);
        assert!(!first.already);
        assert_eq!(
            first.directory.as_deref(),
            Some(&*std::path::absolute(&dir).unwrap().to_string_lossy())
        );
        assert_eq!(std::fs::read(dir.join(&name)).unwrap(), jpeg);
        let again = save_picture("some\u{1b}one", &jpeg, &dir).unwrap();
        assert!(again.already);
        assert_eq!(again.file, name);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let changed = save_picture("some\u{1b}one", &[0xFF, 0xD8, 0xFF, 0xE0, 9], &dir).unwrap();
        assert!(!changed.already);
        assert_ne!(changed.file, name);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    }

    fn photo_like(pk: &str) -> Story {
        Story {
            pk: pk.into(),
            kind: Kind::Photo,
            taken_at: Epoch::default(),
            expiring_at: None,
            url: None,
            mentions: Vec::new(),
            thumb: None,
            best: None,
            viewed: Viewed::default(),
        }
    }

    #[test]
    fn a_number_past_the_listing_names_no_file() {
        let story = Story {
            pk: "1".into(),
            kind: Kind::Photo,
            taken_at: Epoch::default(),
            expiring_at: None,
            url: Some("https://x.cdninstagram.com/s.jpg".into()),
            mentions: Vec::new(),
            thumb: None,
            best: None,
            viewed: Viewed::default(),
        };
        let items = [story];
        let files = story_files("a", &items, &[1, 0, 2], &Videos::Compat { say_how: false });
        let urls: Vec<Option<&str>> = files.iter().map(|f| f.url.as_deref()).collect();
        assert_eq!(urls, [Some("https://x.cdninstagram.com/s.jpg"), None, None]);
        assert_eq!(files[0].stem, "a-1");
    }

    #[test]
    fn a_push_back_ends_the_run_and_a_file_that_failed_does_not() {
        assert!(ends_the_run(&IgError::RateLimited));
        assert!(ends_the_run(&IgError::FeedbackRequired));
        assert!(ends_the_run(&IgError::Canceled));
        let wrapped = anyhow::Error::new(IgError::RateLimited).context("could not save 3");
        assert!(stopped_the_run(&wrapped));
        assert!(!stopped_the_run(&anyhow::anyhow!("no space left")));
    }

    #[test]
    fn a_refusal_is_anything_not_worth_retrying() {
        assert!(is_a_refusal(&IgError::SessionExpired.into()));
        assert!(is_a_refusal(&IgError::RateLimited.into()));
        assert!(is_a_refusal(
            &anyhow::Error::new(IgError::FeedbackRequired).context("highlight 2")
        ));
        assert!(!is_a_refusal(&anyhow::anyhow!("a file would not write")));
        let canceled: anyhow::Error = IgError::Canceled.into();
        assert!(was_canceled(&canceled));
        assert_eq!(
            crate::foundations::exit::exit_code_for(&canceled),
            Outcome::Interrupted
        );
    }

    #[test]
    fn what_was_not_saved_counts_the_highlights_not_tried() {
        let report = snob_core::doc::saved::SavedTrayReport {
            username: "someone".into(),
            directory: String::new(),
            highlights: Vec::new(),
            failed: vec!["highlight 2: refused".to_string()],
            not_tried: vec![3, 4, 5],
            asked: 5,
            bytes: 0,
            stopped_by: None,
        };
        let said = report.not_all_saved().unwrap();
        assert!(said.starts_with("4 of 5 highlights"), "{said}");
        assert!(said.ends_with("not tried after that: 3, 4, 5"), "{said}");
    }

    #[test]
    fn a_failure_told_to_a_program_names_no_address() {
        let said =
            "error sending request for url (https://scontent.cdninstagram.com/v/a.mp4?sig=abc)";
        assert_eq!(
            without_addresses(said),
            "error sending request for url (an address)"
        );
        assert_eq!(without_addresses("no space left"), "no space left");
    }

    #[test]
    fn a_download_failure_told_to_an_agent_names_no_local_path() {
        let dir = std::path::Path::new("/tmp/snob-agent-downloads");
        let file = dir.join("someone-abc.jpg");
        let err = anyhow::anyhow!("permission denied")
            .context(format!("could not create {}", dir.display()));
        let scrubbed = without_dir_error(err, dir);
        assert!(
            !scrubbed.to_string().contains("/tmp/snob-agent-downloads"),
            "{scrubbed:#}"
        );
        assert!(
            scrubbed
                .to_string()
                .contains("could not create the destination directory"),
            "{scrubbed:#}"
        );

        let file_err =
            anyhow::anyhow!("disk full").context(format!("could not write {}", file.display()));
        let scrubbed = without_dir_error(file_err, dir);
        let full = format!("{scrubbed:#}");
        assert!(!full.contains("/tmp/snob-agent-downloads"), "{full}");
        assert!(full.contains("could not write someone-abc.jpg"), "{full}");
    }
}
