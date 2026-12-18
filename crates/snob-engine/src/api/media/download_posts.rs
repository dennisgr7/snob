//! `posts [target] [--tab ...] [post] -d <selection>`: whole posts or one
//! post's items saved from a profile's grid or tab, told as one document
//! (`doc::saved::SavedPosts`), **kept whatever became of the files**
//! (`Carry::Partial`). Refused in a cooldown before the account is opened.

use std::path::PathBuf;

use serde::Serialize;
use snob_core::doc::saved::SavedPosts;
use snob_ig::client::ProfileTab;
use snob_ig::shortcode::MediaPk;

use crate::actions::media::{Bounds, SaveMode, Selection, VideosAsked};
use crate::actions::posts::{self, Fetched, Grid, Post, files_of, read_grid, read_tab};
use crate::actions::whose::Whose;
use crate::api::{Ahead, Before, Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct DownloadPosts;

/// Whose grid or tab, which post or posts, and where they go.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// Another of the profile's tabs; `None` is its grid.
    #[serde(serialize_with = "tab_token")]
    pub tab: Option<ProfileTab>,
    /// Pages to read; `None` is one, or as many as `--until` takes.
    pub pages: Option<u32>,
    /// The newest posts the reader already has.
    pub until: Vec<MediaPk>,
    /// When `Some(n)`, download the selected items inside post `n`; when
    /// `None`, download whole posts selected by `items`.
    pub post: Option<usize>,
    /// Which items (when `post` is `Some`) or whole posts (when `None`).
    pub items: Selection,
    pub videos: VideosAsked,
    /// Where the files go (see `mode`).
    pub into: PathBuf,
    pub bounds: Bounds,
    pub mode: SaveMode,
}

fn tab_token<S: serde::Serializer>(
    tab: &Option<ProfileTab>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    tab.map(ProfileTab::segment).serialize(serializer)
}

impl UseCase for DownloadPosts {
    const SPEC: Spec = Spec {
        name: "download_posts",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(
                "an agent reads a grid with snob_posts and downloads one post by its link with \
                 snob_post_download",
            ),
            app: Offer::No(
                "the app's post viewer shows one post's items and keeps none of them: `snob \
                 posts -d` saves a tab's",
            ),
        },
    };
    type Request = Request;
    type Out = SavedPosts;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<SavedPosts>, Failure> {
        super::check_mode(before.by(), request.mode, &request.items, &request.videos)?;
        Ok(Ahead::Go)
    }

    fn run(mut cx: Cx, request: Request) -> Run<SavedPosts> {
        Box::pin(async move {
            let videos = request.mode.resolve_videos(&request.videos)?;
            let app = cx.account()?;
            let whose = Whose::of(&app, request.target.as_deref()).await?;
            let pages = posts::pages_to_read(request.pages, &request.until);
            let at_least = request.post.unwrap_or(0);
            let viewer = app.viewer().pk;
            let (fetched, _) = match request.tab {
                None => {
                    read_grid(
                        &app,
                        &whose.typed,
                        viewer,
                        whose.known,
                        pages,
                        at_least,
                        &request.until,
                    )
                    .await?
                }
                Some(tab) => {
                    read_tab(
                        &app,
                        &whose.typed,
                        viewer,
                        whose.known,
                        tab,
                        pages,
                        at_least,
                        &request.until,
                    )
                    .await?
                }
            };
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let grid = match fetched {
                Fetched::Hidden { username } => {
                    return Ok(SavedPosts::Hidden {
                        username,
                        hidden: true,
                    });
                }
                Fetched::Grid(grid) if grid.posts.is_empty() => {
                    let what = grid.what().to_string();
                    return Ok(SavedPosts::Empty {
                        username: grid.username,
                        what,
                    });
                }
                Fetched::Grid(grid) => grid,
            };

            if let Some(number) = request.post {
                if number == 0 || number > grid.posts.len() {
                    return Err(grid.holder().no_such(number).into());
                }
                let chosen = vec![grid.posts[number - 1].clone()];
                let Some(chosen) = filled_for_a_tab(&app, &grid, chosen).await? else {
                    return Err(Failure::interrupted());
                };
                let Some(post) = chosen.first() else {
                    let what = grid.what().to_string();
                    return Ok(SavedPosts::Empty {
                        username: grid.username,
                        what,
                    });
                };
                let numbers = request.items.numbers(&post.holder())?;
                let files = videos.prepare(numbers.iter().map(|n| post.file(n - 1)).collect());
                let saved = posts::save_told_with_mode(
                    &app,
                    post,
                    files,
                    &request.into,
                    request.mode,
                    request.bounds,
                )
                .await?;
                return Ok(SavedPosts::Saved(saved));
            }

            let numbers = request.items.numbers(&grid.holder())?;
            let chosen: Vec<Post> = numbers.iter().map(|n| grid.posts[n - 1].clone()).collect();
            let Some(chosen) = filled_for_a_tab(&app, &grid, chosen).await? else {
                return Err(Failure::interrupted());
            };
            let refs: Vec<&Post> = chosen.iter().collect();
            let files = videos.prepare(files_of(&refs));
            let batch = posts::save_batch_with_mode(
                &app,
                &grid.username,
                &refs,
                files,
                &request.into,
                request.mode,
                request.bounds,
            )
            .await?;
            Ok(SavedPosts::Batch(batch))
        })
    }
}

async fn filled_for_a_tab(
    app: &crate::session::app::Acting,
    grid: &Grid,
    chosen: Vec<Post>,
) -> anyhow::Result<Option<Vec<Post>>> {
    if grid.tab.is_none() {
        return Ok(Some(chosen));
    }
    posts::filled(app, chosen).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::config::VideoQuality;
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    #[tokio::test]
    async fn download_posts_checks_stdout_mode_before_opening_an_account() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-dl-posts-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;

        let refused = engine
            .run::<DownloadPosts>(
                Call::quiet(Who::Active),
                Request {
                    target: Some("someone".into()),
                    tab: None,
                    pages: None,
                    until: Vec::new(),
                    post: None,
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
            refused.doc.message.contains("two joined") || refused.doc.message.contains("terminal"),
            "{:?}",
            refused.doc
        );
    }
}
