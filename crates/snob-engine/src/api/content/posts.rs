//! `posts`: the posts on an account's grid, or on another of its tabs: the
//! profile, then a page of twelve posts a request (`actions::posts`). A
//! reader that comes back names the newest posts it has, and the read stops
//! at the first page that holds one. A post looked into by its number
//! (`post`) is read up to, and a tab's read again by its info
//! (`posts::filled`). **Refused in a cooldown before the account is opened**
//! (`WhenHeld::Refuse`).

use serde::Serialize;
use snob_ig::client::ProfileTab;
use snob_ig::shortcode::MediaPk;

use crate::actions::media;
use crate::actions::posts::{self, Fetched, Listed};
use crate::actions::whose::Whose;
use crate::api::{Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Posts;

/// Whose posts, which tab of them, and how far to read.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// Another of the profile's tabs; `None` is its grid.
    #[serde(serialize_with = "tab_token")]
    pub tab: Option<ProfileTab>,
    /// Pages to read; `None` is one, or as many as a read told of posts to
    /// stop at takes (`posts::pages_to_read`).
    pub pages: Option<u32>,
    /// The newest posts the reader already has.
    pub until: Vec<MediaPk>,
    /// A small picture of each post's first item beside the grid.
    pub pictures: bool,
    /// A post to look into by its number in the grid (`snob posts <name>
    /// <n>`): read up to, and on a tab read again by its info.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post: Option<usize>,
}

fn tab_token<S: serde::Serializer>(
    tab: &Option<ProfileTab>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    tab.map(ProfileTab::segment).serialize(serializer)
}

impl UseCase for Posts {
    const SPEC: Spec = Spec {
        name: "posts",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("a tab read on as its end nears: TabReader is LATER"),
        },
    };
    type Request = Request;
    type Out = Listed;

    fn run(mut cx: Cx, request: Request) -> Run<Listed> {
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, request.target.as_deref()).await?;
            let pages = posts::pages_to_read(request.pages, &request.until);
            let at_least = request.post.unwrap_or(0);
            let viewer = app.viewer().pk;
            let (mut fetched, read) = match request.tab {
                None => {
                    posts::read_grid(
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
                    posts::read_tab(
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
            if let Some(number) = request.post
                && let Fetched::Grid(grid) = &mut fetched
                && !grid.posts.is_empty()
            {
                if number == 0 || number > grid.posts.len() {
                    return Err(grid.holder().no_such(number).into());
                }
                if grid.tab.is_some() {
                    let chosen = vec![grid.posts[number - 1].clone()];
                    let Some(filled) = posts::filled(&app, chosen).await? else {
                        return Err(Failure::interrupted());
                    };
                    if let Some(post) = filled.into_iter().next() {
                        grid.posts[number - 1] = post;
                    }
                }
            }
            let pictures = match (&fetched, request.pictures) {
                (Fetched::Grid(grid), true) => {
                    let firsts = grid
                        .posts
                        .iter()
                        .enumerate()
                        .map(|(index, post)| {
                            let first = post.items.first();
                            (index + 1, first.and_then(|item| item.thumb.clone()))
                        })
                        .collect();
                    media::small_pictures(&app, firsts).await?
                }
                _ => Vec::new(),
            };
            Ok(Listed {
                fetched,
                read,
                asked_until: !request.until.is_empty(),
                pictures,
                selected: request.post,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{By, Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::session::app::OpenConfig;
    use crate::store::paths::{AccountPaths, AppPaths};
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;
    use snob_core::outcome::Outcome;

    const ME: Pk = Pk::new(42);

    struct Sandbox {
        _tmp: tempfile::TempDir,
        engine: Engine,
        me: AccountPaths,
        secrets: SecretStore,
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = self.secrets.session_of(&self.me).delete();
        }
    }

    async fn sandbox(name: &str, signed_in: bool) -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-posts-{name}-{}", std::process::id()));
        let me = paths.account(ME);
        if signed_in {
            let session =
                Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste)
                    .unwrap();
            me.admit_session(session.created_at).unwrap();
            secrets.session_of(&me).save(&session).unwrap();
            Registry::update(&paths, |registry| {
                registry.upsert(ME, "me", Epoch::new(1));
                registry.active = Some(ME);
            })
            .unwrap();
        }
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            limits: OpenConfig {
                max_wait: None,
                spend_alone: true,
            },
            ..EngineConfig::new(paths, secrets.clone())
        })
        .await
        .unwrap()
        .engine;
        Sandbox {
            _tmp: tmp,
            engine,
            me,
            secrets,
        }
    }

    fn grid_request(target: Option<&str>, tab: Option<ProfileTab>) -> Request {
        Request {
            target: target.map(str::to_string),
            tab,
            pages: None,
            until: Vec::new(),
            pictures: false,
            post: None,
        }
    }

    #[tokio::test]
    async fn without_a_session_posts_refuses_with_no_session() {
        let sandbox = sandbox("no-session", false).await;
        let refused = sandbox
            .engine
            .run::<Posts>(Call::quiet(Who::Active), grid_request(None, None))
            .await
            .expect_err("no session");
        assert_eq!(refused.kind(), Outcome::NoSession);
    }

    #[tokio::test]
    async fn in_a_cooldown_posts_refuses_before_opening_the_account() {
        let sandbox = sandbox("cooldown", true).await;
        crate::session::budget::start_cooldown_for_test(
            &sandbox.me,
            "throttled",
            std::time::Duration::from_secs(7_200),
        )
        .unwrap();
        let _held = crate::store::fs_security::try_lock_file(&sandbox.me.spend_lock())
            .unwrap()
            .expect("nothing else holds it");
        for (by, tab) in [
            (By::Person, None),
            (By::Agent, Some(ProfileTab::Reels)),
            (By::Agent, Some(ProfileTab::Tagged)),
        ] {
            let call = Call {
                by,
                ..Call::quiet(Who::Active)
            };
            let refused = sandbox
                .engine
                .run::<Posts>(call, grid_request(Some("someone"), tab))
                .await
                .expect_err("refused in cooldown before spend.lock");
            assert_eq!(refused.kind(), Outcome::RateLimited);
            assert!(refused.doc.cooldown_until.is_some());
        }
    }

    #[test]
    fn request_serializes_tab_by_its_segment_token() {
        let reels =
            serde_json::to_value(grid_request(Some("me"), Some(ProfileTab::Reels))).unwrap();
        assert_eq!(reels["tab"], ProfileTab::Reels.segment());
        let grid = serde_json::to_value(grid_request(None, None)).unwrap();
        assert!(grid["tab"].is_null());
    }
}
