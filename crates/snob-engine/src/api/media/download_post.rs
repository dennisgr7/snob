//! `post -d`, `snob_post_download`: a post's items saved into a
//! directory, a named file, or standard output, and told as one document
//! (`doc::saved::Saved`), **kept whatever became of the files**
//! (`Carry::Partial`). Each file under `<owner>-<code>[-<n>]`, never over
//! one there (`media::save_named`), and a bound of bytes or time leaves the
//! rest for the next call. **An agent is told the files' names and never
//! where they are**: the document's `directory` is left out for it, and no
//! sentence names a path (`told_to`). Refused in a cooldown before the
//! account is opened.

use std::path::PathBuf;

use serde::Serialize;
use snob_core::doc::saved::Saved;

use crate::actions::media::{Bounds, SaveMode, Selection, VideosAsked};
use crate::actions::posts::{self, likers};
use crate::api::{Ahead, Before, Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct DownloadPost;

/// Which post, which of its items, and where they go.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The post's own address, or its code.
    pub link: String,
    /// Its items by their numbers in it.
    pub items: Selection,
    pub videos: VideosAsked,
    /// Where the files go (see `mode`).
    pub into: PathBuf,
    pub bounds: Bounds,
    /// How `into` is used: a directory, a file when one is saved, or standard
    /// output.
    pub mode: SaveMode,
}

impl UseCase for DownloadPost {
    const SPEC: Spec = Spec {
        name: "download_post",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app's post viewer shows a post's items and keeps none of them: `snob post \
                 -d` saves them",
            ),
        },
    };
    type Request = Request;
    type Out = Saved;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Saved>, Failure> {
        likers::link(&request.link)?;
        super::check_mode(before.by(), request.mode, &request.items, &request.videos)?;
        Ok(Ahead::Go)
    }

    fn run(mut cx: Cx, request: Request) -> Run<Saved> {
        let by = cx.by();
        Box::pin(async move {
            let link = likers::link(&request.link)?;
            // Before the account is opened: a video at its best with no
            // ffmpeg costs nothing.
            let videos = request.mode.resolve_videos(&request.videos)?;
            let app = cx.account()?;
            let (post, first) = posts::open_link(&app, &link).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            first?;
            let numbers = request.items.numbers(&post.holder())?;
            let files = videos.prepare(numbers.iter().map(|n| post.file(n - 1)).collect());
            let saved = posts::save_told_with_mode(
                &app,
                &post,
                files,
                &request.into,
                request.mode,
                request.bounds,
            )
            .await;
            super::told_to(by, &request.into, saved)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{By, Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::config::VideoQuality;
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    #[tokio::test]
    async fn stdout_and_agent_modes_are_checked_before_opening_an_account() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-dl-post-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;

        let agent_call = Call {
            by: By::Agent,
            ..Call::quiet(Who::Active)
        };
        let refused = engine
            .run::<DownloadPost>(
                agent_call,
                Request {
                    link: "DdzEShhEWCR".into(),
                    items: Selection::These(vec![1]),
                    videos: VideosAsked::default(),
                    into: tmp.path().join("one.jpg"),
                    bounds: Bounds::default(),
                    mode: SaveMode::PathOrDir,
                },
            )
            .await
            .unwrap_err();
        assert!(
            refused.doc.message.contains("downloads directory"),
            "{:?}",
            refused.doc
        );

        let best_stdout = engine
            .run::<DownloadPost>(
                Call::quiet(Who::Active),
                Request {
                    link: "DdzEShhEWCR".into(),
                    items: Selection::These(vec![1]),
                    videos: VideosAsked {
                        quality: Some(VideoQuality::Best),
                        ffmpeg: None,
                    },
                    into: PathBuf::new(),
                    bounds: Bounds::default(),
                    mode: SaveMode::Stdout,
                },
            )
            .await
            .unwrap_err();
        assert!(
            best_stdout.doc.message.contains("two joined")
                || best_stdout.doc.message.contains("terminal"),
            "{:?}",
            best_stdout.doc
        );

        let several_stdout = engine
            .run::<DownloadPost>(
                Call::quiet(Who::Active),
                Request {
                    link: "DdzEShhEWCR".into(),
                    items: Selection::These(vec![1, 2]),
                    videos: VideosAsked::default(),
                    into: PathBuf::new(),
                    bounds: Bounds::default(),
                    mode: SaveMode::Stdout,
                },
            )
            .await
            .unwrap_err();
        assert!(
            several_stdout.doc.message.contains("and this is 2"),
            "{:?}",
            several_stdout.doc
        );
    }
}
