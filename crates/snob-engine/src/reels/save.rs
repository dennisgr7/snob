//! A reel of the feed saved into the folder the front names: **its best
//! video track and its sound, joined by ffmpeg**, as a post's video is saved
//! at its best, under `<user>-reel-<pk>.mp4` (`media::stable_stem`); its
//! progressive file when they cannot be.
//!
//! - **Never over a file**: a name already there is [`Outcome::AlreadySaved`],
//!   told before anything is sent.
//! - **`media::MAX_BEST_BYTES` holds for the best tracks, `posts::MAX_POST_BYTES`
//!   for the progressive file**: best tracks said to weigh more are not
//!   fetched, and the reel is saved as its progressive file, which is held to
//!   `posts::MAX_POST_BYTES` as a post's is, said so; the two tracks fetched
//!   are held to `media::MAX_BEST_BYTES` together, whatever they said.
//! - **Addresses older than `fetch::REFRESH_AFTER` are read again** first,
//!   from the reel's own address (`fetch::refreshed`).
//! - **Each file is preceded by the person's pace**
//!   (`Pacer::clear_for_the_person`): the CDN client has no pacer, and this
//!   is what stops the next one in a cooldown or after a cancel, a cooldown
//!   begun while the one before arrived included.
//!
//! The front chooses the folder and hands it in; nothing here picks one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, anyhow};

use super::fetch;
use super::reel::Reel;
use crate::actions::media::{self, Named, Saved, Videos};
use crate::platform::ffmpeg::Ffmpeg;
use crate::session::app::Acting;

/// What a save of a reel came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Written now, with the sentence a reel saved as the app's smaller file
    /// says.
    Saved { path: PathBuf, said: Option<String> },
    /// A file of its name was there already: nothing was sent or written.
    AlreadySaved(PathBuf),
}

/// The stem `reel` is saved under: `<user>-reel-<pk>`.
pub fn stem_of(reel: &Reel) -> String {
    media::stable_stem(&reel.post().owner, "reel", &reel.pk().to_string())
}

/// Saves `reel` into `dir`, a folder that must exist, its best tracks joined
/// by `ffmpeg`, its addresses read again from `from`, the current reel's
/// address, when they are about to lapse.
pub async fn save(
    app: &Acting,
    reel: &Reel,
    from: &str,
    ffmpeg: Arc<Ffmpeg>,
    dir: &Path,
) -> Result<Outcome> {
    if !dir.is_dir() {
        return Err(anyhow!("{} is not a folder", dir.display()));
    }
    let stem = stem_of(reel);
    crate::platform::files::usable_stem(&stem)?;
    if let Some(existing) = media::already_saved(dir, &stem) {
        return Ok(Outcome::AlreadySaved(existing));
    }
    let reel = fetch::refreshed(app, reel, from).await?;
    let client = app.client();
    let (file, mut said) = held_to_the_best_ceiling(named(&reel, stem, ffmpeg));
    if let (Some(best), Some(ffmpeg)) = (&file.best, &file.ffmpeg) {
        match media::join_best(client, &file.stem, best, Some(ffmpeg), dir, || async {
            client.pacer().clear_for_the_person().await?;
            Ok(())
        })
        .await
        {
            Ok(part) => {
                let path = crate::platform::files::place_new(&part, dir, &file.stem, "mp4")?;
                return Ok(Outcome::Saved { path, said: None });
            }
            // A stop and a push-back: neither is a reason to go on to the
            // smaller file, which would be one more fetch after a refusal.
            Err(e) if media::stopped_the_run(&e) => return Err(e),
            Err(e) => said = Some(media::smaller(&file, &format!("{e:#}"))),
        }
    }
    client.pacer().clear_for_the_person().await?;
    let saved = media::save_named(
        client,
        &file.stem,
        file.url.as_deref(),
        &file.what,
        file.cap,
        dir,
    )
    .await?;
    Ok(match saved {
        Saved::Now(path) => Outcome::Saved { path, said },
        Saved::Already(path) => Outcome::AlreadySaved(path),
    })
}

/// `reel`'s one item as a file saved under `stem`, its best tracks kept with
/// `ffmpeg` to join them.
fn named(reel: &Reel, stem: String, ffmpeg: Arc<Ffmpeg>) -> Named {
    let file = Named {
        stem,
        what: "the reel".into(),
        ..reel.post().file(0)
    };
    let [file] = <[Named; 1]>::try_from(Videos::Best(ffmpeg).prepare(vec![file]))
        .unwrap_or_else(|_| unreachable!("prepare keeps each file"));
    file
}

/// `file` with best tracks said to weigh more than [`media::MAX_BEST_BYTES`]
/// dropped, and the sentence that says so.
fn held_to_the_best_ceiling(file: Named) -> (Named, Option<String>) {
    match media::joinable(&file) {
        (Some(_), None) => (file, None),
        (_, said) => (Named { best: None, ..file }, said),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use snob_ig::allowlist::Operation;
    use snob_ig::model::clips::Connection;

    use super::*;
    use crate::actions::media::MAX_BEST_BYTES;
    use crate::actions::posts::MAX_POST_BYTES;

    /// A reel by `owner`, its manifest's best track declared `bytes` long,
    /// every value invented.
    fn reel(owner: &str, bytes: u64) -> Reel {
        let manifest = format!(
            concat!(
                r#"<?xml version="1.0"?><MPD><Period id="0"><AdaptationSet id="0" contentType="video">"#,
                r#"<Representation id="v" mimeType="video/mp4" width="1080" height="1920" bandwidth="9" FBContentLength="{}">"#,
                r#"<BaseURL>https://x.cdninstagram.com/v.mp4</BaseURL></Representation></AdaptationSet>"#,
                r#"<AdaptationSet id="1" contentType="audio"><Representation id="a" mimeType="audio/mp4" bandwidth="1" FBContentLength="7">"#,
                r#"<BaseURL>https://x.cdninstagram.com/a.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#
            ),
            bytes
        );
        let answer = json!({ "data": { Operation::ClipsHome.root_field(): {
            "edges": [{ "node": { "media": {
                "pk": "3100000000000000011", "code": "DAbCdEfGhIj", "product_type": "clips",
                "media_type": 2,
                "user": { "pk": "4000000001", "username": owner },
                "video_versions": [{ "type": 101, "width": 720, "height": 1280, "url": "https://x.cdninstagram.com/p.mp4" }],
                "video_dash_manifest": manifest,
            }}}],
        }}});
        let page = Connection::of(&answer).expect("a page");
        Reel::new(page.items.into_iter().next().expect("a reel"), 1)
    }

    fn ffmpeg() -> Arc<Ffmpeg> {
        Arc::new(Ffmpeg::find(Some(&std::env::current_exe().unwrap())).unwrap())
    }

    /// A reel is saved as `<user>-reel-<pk>`, its author's name made
    /// printable, from its best tracks with ffmpeg to join them.
    #[test]
    fn a_reel_is_named_by_its_author_and_pk_and_kept_at_its_best() {
        let reel = reel("some\u{202e}one", 1_000);
        assert_eq!(stem_of(&reel), "someone-reel-3100000000000000011");
        let file = named(&reel, stem_of(&reel), ffmpeg());
        assert!(file.best.is_some() && file.ffmpeg.is_some());
        assert_eq!(file.cap, MAX_POST_BYTES);
        assert_eq!(held_to_the_best_ceiling(file).1, None);
    }

    /// Best tracks heavier than a post's progressive ceiling but within the
    /// best-tracks ceiling are kept at their best, while the progressive
    /// fallback cap stays a post's.
    #[test]
    fn a_reel_between_a_posts_and_the_best_ceiling_is_kept_at_its_best() {
        for bytes in [MAX_POST_BYTES as u64 + 1, MAX_BEST_BYTES - 7] {
            let reel = reel("someone", bytes);
            let (file, said) = held_to_the_best_ceiling(named(&reel, stem_of(&reel), ffmpeg()));
            assert!(file.best.is_some(), "kept at {bytes} bytes");
            assert_eq!(file.cap, MAX_POST_BYTES);
            assert_eq!(said, None);
        }
    }

    /// Best tracks said to weigh past the best-tracks ceiling are not fetched:
    /// the reel is saved as its progressive file, held to a post's ceiling,
    /// and the sentence says why.
    #[test]
    fn a_reel_past_the_best_ceiling_is_saved_as_its_smaller_file() {
        // Video plus the 7-byte audio track is one byte past the ceiling.
        let reel = reel("someone", MAX_BEST_BYTES - 6);
        let (file, said) = held_to_the_best_ceiling(named(&reel, stem_of(&reel), ffmpeg()));
        assert!(file.best.is_none());
        assert_eq!(file.cap, MAX_POST_BYTES);
        assert_eq!(
            file.url.as_deref(),
            Some("https://x.cdninstagram.com/p.mp4")
        );
        let said = said.unwrap();
        assert!(said.contains("smaller file"), "{said}");
        assert!(said.contains("past 536 MB"), "{said}");
    }

    /// A reel already in the folder is told so before anything is sent, and
    /// nothing is written over it; a folder that is not there is refused.
    #[tokio::test]
    async fn a_reel_already_saved_is_told_so_and_nothing_is_sent() {
        let tmp = tempfile::tempdir().unwrap();
        let reel = reel("someone", 1_000);
        let there = tmp.path().join(format!("{}.mp4", stem_of(&reel)));
        std::fs::write(&there, b"kept").unwrap();
        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        // No page and no base: anything sent would fail.
        let client =
            snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited()).unwrap();
        let app = Acting::for_test_in_memory(
            client,
            crate::session::app::Viewer {
                pk: snob_core::Pk::new(42),
                username: None,
            },
        )
        .unwrap();
        let outcome = save(&app, &reel, &reel.address(), ffmpeg(), tmp.path())
            .await
            .unwrap();
        assert_eq!(outcome, Outcome::AlreadySaved(there.clone()));
        assert_eq!(std::fs::read(&there).unwrap(), b"kept");
        let missing = tmp.path().join("not-here");
        assert!(
            save(&app, &reel, &reel.address(), ffmpeg(), &missing)
                .await
                .is_err()
        );
    }

    /// Against the fake Instagram, from a tab: a reel of the feed saved at
    /// its best, its two tracks joined by a fake ffmpeg; saved again, it is
    /// already there; in a cooldown nothing is fetched.
    #[cfg(feature = "testing")]
    mod on_the_fake {
        use std::sync::Arc;

        use snob_core::budget::RateBudget;
        use snob_fake_ig::world::World;

        use super::*;
        use crate::reels::feed::tests::on_the_fake::{Kept, entered_on, go_to};

        /// An ffmpeg that writes its video input then its audio input to its
        /// output, as the join's arguments name them (the command line's
        /// tests' `common::fake_ffmpeg`).
        fn fake_ffmpeg(dir: &Path) -> Arc<Ffmpeg> {
            // The output is the twentieth argument; cmd reaches past the
            // ninth only by shifting.
            #[cfg(windows)]
            let (name, script) = (
                "ffmpeg.cmd",
                format!(
                    "@echo off\r\nsetlocal\r\nset \"V=%~7\"\r\nset \"A=%~9\"\r\n{}copy /b \"%V%\"+\"%A%\" \"%~9\" >NUL\r\n",
                    "shift\r\n".repeat(11)
                ),
            );
            #[cfg(unix)]
            let (name, script) = (
                "ffmpeg",
                "#!/bin/sh\ncat \"$7\" \"$9\" > \"${20}\"\n".to_string(),
            );
            let path = dir.join(name);
            std::fs::write(&path, script).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            Arc::new(Ffmpeg::find(Some(&path)).unwrap())
        }

        #[tokio::test]
        async fn a_reel_is_saved_at_its_best_and_once() {
            let world = World::new();
            let tools = tempfile::tempdir().unwrap();
            let downloads = tempfile::tempdir().unwrap();
            let (mut feed, client, _server) = entered_on(&world, Arc::new(Kept::default())).await;
            go_to(&mut feed, &client, 0).await;
            let reel = feed.loaded()[0].clone();
            let ffmpeg = fake_ffmpeg(tools.path());
            let outcome = save(
                &client,
                &reel,
                &reel.address(),
                Arc::clone(&ffmpeg),
                downloads.path(),
            )
            .await
            .unwrap();
            let Outcome::Saved { path, said } = outcome else {
                panic!("saved now: {outcome:?}");
            };
            assert_eq!(said, None);
            assert_eq!(
                path,
                downloads.path().join(format!("{}.mp4", stem_of(&reel)))
            );
            assert!(
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .ends_with(&format!("-reel-{}.mp4", reel.pk())),
                "{}",
                path.display()
            );
            let bytes = std::fs::read(&path).unwrap();
            assert!(!bytes.is_empty());

            let again = save(&client, &reel, &reel.address(), ffmpeg, downloads.path())
                .await
                .unwrap();
            assert_eq!(again, Outcome::AlreadySaved(path.clone()));
            assert_eq!(
                std::fs::read(&path).unwrap(),
                bytes,
                "nothing written over it"
            );
            let left: Vec<_> = std::fs::read_dir(downloads.path()).unwrap().collect();
            assert_eq!(left.len(), 1, "no part left behind");
        }

        #[tokio::test]
        async fn nothing_of_a_reel_is_fetched_in_a_cooldown() {
            let world = World::new();
            let tools = tempfile::tempdir().unwrap();
            let downloads = tempfile::tempdir().unwrap();
            let budget = Arc::new(Kept::default());
            let (mut feed, client, server) = entered_on(&world, Arc::clone(&budget)).await;
            go_to(&mut feed, &client, 0).await;
            let reel = feed.loaded()[0].clone();
            budget
                .start_cooldown("elsewhere", std::time::Duration::ZERO)
                .unwrap();
            let sent = server.received_requests().await.unwrap().len();
            let error = save(
                &client,
                &reel,
                &reel.address(),
                fake_ffmpeg(tools.path()),
                downloads.path(),
            )
            .await
            .unwrap_err();
            assert!(media::stopped_the_run(&error), "{error:#}");
            assert_eq!(server.received_requests().await.unwrap().len(), sent);
            assert_eq!(std::fs::read_dir(downloads.path()).unwrap().count(), 0);
        }

        /// The CDN answering a reel's video track while a cooldown begins
        /// elsewhere in the section.
        struct CoolsDown(Arc<Kept>);

        impl wiremock::Respond for CoolsDown {
            fn respond(&self, _: &wiremock::Request) -> wiremock::ResponseTemplate {
                self.0
                    .start_cooldown("a push-back elsewhere", std::time::Duration::ZERO)
                    .unwrap();
                wiremock::ResponseTemplate::new(200)
                    .set_body_bytes(b"\0\0\0\x10ftypisom a video".to_vec())
            }
        }

        /// A cooldown begun while a reel's video track arrives stops its
        /// sound track before it is asked for, and the smaller file after
        /// it: nothing more goes to the CDN, and nothing is left in the
        /// folder.
        #[tokio::test]
        async fn a_cooldown_begun_between_a_reels_tracks_stops_the_next_one() {
            let world = World::new();
            let tools = tempfile::tempdir().unwrap();
            let downloads = tempfile::tempdir().unwrap();
            let budget = Arc::new(Kept::default());
            let (mut feed, client, server) = entered_on(&world, Arc::clone(&budget)).await;
            go_to(&mut feed, &client, 0).await;
            let reel = feed.loaded()[0].clone();
            wiremock::Mock::given(wiremock::matchers::path_regex(
                r"/media/reel-\d+-v\d+\.mp4$",
            ))
            .respond_with(CoolsDown(Arc::clone(&budget)))
            .with_priority(1)
            .mount(&server)
            .await;
            let error = save(
                &client,
                &reel,
                &reel.address(),
                fake_ffmpeg(tools.path()),
                downloads.path(),
            )
            .await
            .unwrap_err();
            assert!(media::stopped_the_run(&error), "{error:#}");
            let fetched: Vec<String> = server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .map(|request| request.url.path().to_string())
                .filter(|path| path.starts_with("/media/"))
                .collect();
            assert_eq!(fetched.len(), 1, "the video track alone: {fetched:?}");
            assert_eq!(std::fs::read_dir(downloads.path()).unwrap().count(), 0);
        }
    }
}
