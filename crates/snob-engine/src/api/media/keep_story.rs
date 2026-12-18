//! `keep_story`: the story or the highlight's item a viewer shows, kept in a
//! directory from **the copy the viewer already fetched** to show it
//! (`media::keep_shown`): nothing is sent, so it is done at once, in a
//! cooldown too. Under the name a download gives it (`media::stable_stem`),
//! so a download of the same stories finds it there, and never over a file
//! that is. Told as a download is (`doc::saved::Saved`), one file of it.
//!
//! **The copy is one of snob's own scratch files**: a path outside the
//! scratch directory is refused, so this copies nothing else of this
//! computer.

use std::path::{Path, PathBuf};

use serde::Serialize;
use snob_core::doc::media::HighlightRef;
use snob_core::doc::saved::{About, Report, Saved, SavedFile};
use snob_core::model::printable;

use crate::actions::lists::target;
use crate::actions::media::{self, Kind, Shown};
use crate::api::{Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::platform::ffmpeg::Ffmpeg;

pub struct KeepStory;

/// Which story, the copy of it its viewer shows, and where it is kept.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account's name, as the viewer's page holds it.
    pub target: String,
    /// The highlight it is an item of; `None` for one of the account's
    /// stories.
    pub highlight: Option<HighlightRef>,
    /// Its number in what the viewer shows, from 1.
    pub item: usize,
    /// Instagram's id for it, as text.
    pub pk: String,
    /// Whether it is a video: what its row of the document says it is.
    pub video: bool,
    /// The copy its viewer fetched.
    pub shown: Shown,
    /// The directory it is kept in, made when it is not there.
    pub into: PathBuf,
}

impl UseCase for KeepStory {
    const SPEC: Spec = Spec {
        name: "keep_story",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::No("the command line shows no story to keep a copy of: `snob stories -d`"),
            mcp: Offer::No(
                "an agent is shown no story to keep a copy of: `snob_stories_download` and \
                 `snob_highlights_download` save them",
            ),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = Saved;

    fn run(cx: Cx, request: Request) -> Run<Saved> {
        let scratch = cx.engine().paths().stories_root();
        let stop = cx
            .front()
            .cancel
            .clone()
            .unwrap_or_else(|| cx.engine().stop().child());
        Box::pin(async move {
            let username = printable(target::clean(&request.target));
            let copies = match &request.shown {
                Shown::File(file) => vec![file],
                Shown::Tracks { video, audio } => {
                    std::iter::once(video).chain(audio.as_ref()).collect()
                }
            };
            if copies.iter().any(|copy| !within(copy, &scratch)) {
                return Err(anyhow::anyhow!(
                    "what a viewer shows is kept from snob's own copy of it; this is another file"
                )
                .into());
            }
            let word = match &request.highlight {
                Some(_) => "highlight",
                None => "story",
            };
            let stem = media::stable_stem(&username, word, &request.pk);
            let ffmpeg = Ffmpeg::find(None);
            let kept =
                media::keep_shown(&request.shown, &stem, &request.into, ffmpeg.as_ref(), &stop)
                    .await;
            let (path, already) = match kept {
                Ok(media::Saved::Now(path)) => (path, false),
                Ok(media::Saved::Already(path)) => (path, true),
                Err(error) if stop.is_canceled() || media::was_canceled(&error) => {
                    return Err(Failure::interrupted());
                }
                Err(error) => return Err(error.into()),
            };
            let bytes = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
            let kind = if request.video {
                Kind::Video
            } else {
                Kind::Photo
            };
            let directory = std::path::absolute(&request.into)
                .unwrap_or_else(|_| request.into.clone())
                .to_string_lossy()
                .into_owned();
            Ok(Saved {
                about: match request.highlight {
                    Some(highlight) => About::Highlight {
                        username,
                        highlight,
                    },
                    None => About::Stories { username },
                },
                report: Report {
                    directory,
                    saved: vec![SavedFile {
                        item: request.item,
                        pk: Some(printable(&request.pk)),
                        kind: Some(kind.label().to_string()),
                        file: path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned()),
                        bytes,
                        already,
                        note: None,
                    }],
                    failed: Vec::new(),
                    left: Vec::new(),
                    // Nothing was fetched to keep it.
                    bytes: 0,
                },
            })
        })
    }
}

/// Whether `file` is under `root`, by its components as written: no `..`
/// leads out of it, and nothing is read to tell.
fn within(file: &Path, root: &Path) -> bool {
    use std::path::Component;
    let (Ok(file), Ok(root)) = (std::path::absolute(file), std::path::absolute(root)) else {
        return false;
    };
    file.starts_with(&root)
        && !file
            .components()
            .any(|part| matches!(part, Component::ParentDir))
}

#[cfg(test)]
mod tests {
    use snob_core::doc::Document;
    use snob_core::outcome::Outcome;

    use super::*;
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    async fn engine(name: &str) -> (tempfile::TempDir, Engine) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-keep-{name}-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;
        (tmp, engine)
    }

    /// The copy a viewer shows is kept under the name a download gives it,
    /// told as one file of a download, with nobody signed in and nothing
    /// sent; kept again it is found there. A highlight's item says its
    /// highlight, and is named as one.
    #[tokio::test]
    async fn the_copy_shown_is_kept_under_a_downloads_name_and_told_as_one() {
        let (tmp, engine) = engine("kept").await;
        let scratch = engine.paths().stories_root().join("viewer-1");
        std::fs::create_dir_all(&scratch).unwrap();
        let photo = scratch.join("1.media");
        std::fs::write(&photo, b"\xff\xd8\xff\xe0 a picture").unwrap();
        let into = tmp.path().join("kept");
        let request = Request {
            target: "@someone".into(),
            highlight: None,
            item: 2,
            pk: "3600000000000000001_9001".into(),
            video: false,
            shown: Shown::File(photo.clone()),
            into: into.clone(),
        };

        let kept = engine
            .run::<KeepStory>(Call::quiet(Who::Nobody), request.clone())
            .await
            .unwrap();
        assert_eq!(kept.outcome(), Outcome::Ok);
        let name = "someone-story-36000000000000000019001.jpg";
        assert!(into.join(name).is_file());
        assert_eq!(
            kept.to_json(),
            serde_json::json!({
                "username": "someone",
                "directory": std::path::absolute(&into).unwrap(),
                "saved": [{
                    "item": 2, "pk": "3600000000000000001_9001", "kind": "photo",
                    "file": name, "bytes": 14, "already": false,
                }],
                "failed": [], "left": [], "bytes": 0,
            })
        );
        let again = engine
            .run::<KeepStory>(Call::quiet(Who::Nobody), request.clone())
            .await
            .unwrap();
        assert!(again.report.saved[0].already);
        assert_eq!(again.report.saved[0].file.as_deref(), Some(name));

        let of_a_highlight = Request {
            highlight: Some(HighlightRef {
                number: 3,
                id: "highlight:17900000000000003".into(),
                title: "trip".into(),
            }),
            video: true,
            shown: Shown::Tracks {
                video: photo,
                audio: None,
            },
            ..request
        };
        let kept = engine
            .run::<KeepStory>(Call::quiet(Who::Nobody), of_a_highlight)
            .await
            .unwrap();
        let told = kept.to_json();
        assert_eq!(told["highlight"]["number"], 3);
        assert_eq!(told["saved"][0]["kind"], "video");
        assert_eq!(
            told["saved"][0]["file"],
            "someone-highlight-36000000000000000019001.mp4"
        );
    }

    /// A file that is not one of snob's own scratch copies is not kept: not
    /// one elsewhere on this computer, and not one a `..` leads out to.
    #[tokio::test]
    async fn a_file_outside_the_scratch_directory_is_refused_and_nothing_is_written() {
        let (tmp, engine) = engine("outside").await;
        let scratch = engine.paths().stories_root();
        std::fs::create_dir_all(&scratch).unwrap();
        let elsewhere = tmp.path().join("private.txt");
        std::fs::write(&elsewhere, b"not a story").unwrap();
        let into = tmp.path().join("kept");
        let request = |shown: Shown| Request {
            target: "someone".into(),
            highlight: None,
            item: 1,
            pk: "1".into(),
            video: false,
            shown,
            into: into.clone(),
        };
        let inside = scratch.join("1.media");
        std::fs::write(&inside, b"\xff\xd8\xff\xe0").unwrap();
        for shown in [
            Shown::File(elsewhere.clone()),
            Shown::File(scratch.join("..").join("private.txt")),
            Shown::Tracks {
                video: inside.clone(),
                audio: Some(elsewhere.clone()),
            },
        ] {
            let refused = engine
                .run::<KeepStory>(Call::quiet(Who::Nobody), request(shown))
                .await
                .expect_err("another file");
            assert!(
                refused.doc.message.contains("snob's own copy"),
                "{:?}",
                refused.doc
            );
        }
        assert!(!into.exists(), "nothing was made");

        // A name that is no file's is refused by the name itself.
        let odd = Request {
            target: "some/one".into(),
            ..request(Shown::File(inside))
        };
        let refused = engine
            .run::<KeepStory>(Call::quiet(Who::Nobody), odd)
            .await
            .expect_err("no file name");
        assert!(
            refused
                .doc
                .message
                .contains("cannot be used as a file name"),
            "{:?}",
            refused.doc
        );
    }
}
