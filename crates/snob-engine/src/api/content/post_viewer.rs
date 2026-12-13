//! `post_viewer`: what the app's viewer reads of a post opened from a
//! profile's tab, one read at a time (`actions::posts::viewer`): the post by
//! its code with its first page of comments, the page of comments after the
//! one before, or one thread of replies. **The request holds everything a
//! read needs**: the code, whether the post was opened from the reels tab
//! (which page it is asked about from), and the cursor of the page before.
//! What it asks for is checked before anything is opened, and it is refused
//! in a cooldown before the account is (`WhenHeld::Refuse`). Nothing it reads
//! marks anything as seen, and it asks no consent, as `post` asks none.

use serde::Serialize;

use crate::actions::posts::viewer::{self, Read, Viewed};
use crate::api::{Ahead, Before, Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct PostViewer;

/// Which post, and what is read of it.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The post's code, as the tile it was opened from holds it.
    pub code: String,
    /// Opened from the reels tab: asked about from `/reel/<code>/`, as the
    /// app asks; from any other tab, from `/p/<code>/`.
    pub from_reels_tab: bool,
    pub read: Read,
}

impl UseCase for PostViewer {
    const SPEC: Spec = Spec {
        name: "post_viewer",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::No(
                "a viewer reads on as a person scrolls a post opened from a tab: `snob post` \
                 reads the same post and its comments by its link",
            ),
            mcp: Offer::No(
                "a viewer reads on as a person scrolls a post opened from a tab: `snob_post` \
                 answers the same post and its comments by its link",
            ),
            app: Offer::No("the post viewer's backend is LATER"),
        },
    };
    type Request = Request;
    type Out = Viewed;

    fn ahead(_: &Before<'_>, request: &Request) -> Result<Ahead<Viewed>, Failure> {
        viewer::link(&request.code, request.from_reels_tab)?;
        viewer::checked(&request.read)?;
        Ok(Ahead::Go)
    }

    fn run(mut cx: Cx, request: Request) -> Run<Viewed> {
        Box::pin(async move {
            let link = viewer::link(&request.code, request.from_reels_tab)?;
            viewer::checked(&request.read)?;
            let app = cx.account()?;
            let viewed = viewer::read(&app, &link, request.read).await?;
            match viewed {
                Some(viewed) if !app.cancel().is_canceled() => Ok(viewed),
                _ => Err(Failure::interrupted()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::actions::posts::MOST_COMMENT_PAGES;
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::session::app::OpenConfig;
    use crate::store::paths::{AccountPaths, AppPaths};
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;
    use snob_core::outcome::Outcome;

    const ME: Pk = Pk::new(42);
    const CODE: &str = "DYflVZABgAL";
    const CURSOR: &str = r#"{"cached_comments_cursor": "15", "bifilter_token": "KGkA"}"#;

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

    /// An engine **that can send nothing**, signed in as `ME` when
    /// `signed_in`.
    async fn sandbox(name: &str, signed_in: bool) -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-post-viewer-{name}-{}",
            std::process::id()
        ));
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

    fn of(code: &str, read: Read) -> Request {
        Request {
            code: code.into(),
            from_reels_tab: false,
            read,
        }
    }

    #[tokio::test]
    async fn without_a_session_a_viewer_refuses_with_no_session() {
        let sandbox = sandbox("no-session", false).await;
        let refused = sandbox
            .engine
            .run::<PostViewer>(Call::quiet(Who::Active), of(CODE, Read::Open))
            .await
            .expect_err("no session");
        assert_eq!(refused.kind(), Outcome::NoSession);
    }

    #[tokio::test]
    async fn in_a_cooldown_every_read_is_refused_before_the_account_is_opened() {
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
        let comments = Read::Comments {
            after: CURSOR.into(),
            page: 2,
        };
        let replies = Read::Replies {
            comment: snob_ig::shortcode::CommentPk::new(18_000_000_000_000_001),
        };
        for read in [Read::Open, comments, replies] {
            let refused = sandbox
                .engine
                .run::<PostViewer>(Call::quiet(Who::Active), of(CODE, read))
                .await
                .expect_err("refused in cooldown before spend.lock");
            assert_eq!(refused.kind(), Outcome::RateLimited);
            assert!(refused.doc.cooldown_until.is_some());
        }
    }

    /// What is no post's code, and a page of comments the viewer does not
    /// read, are refused before the account is opened: the code would be
    /// part of the address the read is sent from.
    #[tokio::test]
    async fn what_names_no_post_or_no_page_is_refused_with_nothing_opened() {
        let sandbox = sandbox("code", true).await;
        let _held = crate::store::fs_security::try_lock_file(&sandbox.me.spend_lock())
            .unwrap()
            .expect("nothing else holds it");
        let past = Read::Comments {
            after: CURSOR.into(),
            page: MOST_COMMENT_PAGES + 1,
        };
        let unknown = Read::Comments {
            after: "a cursor".into(),
            page: 2,
        };
        for request in [
            of("", Read::Open),
            of("..", Read::Open),
            of("p/DYflVZABgAL", Read::Open),
            of("https://www.instagram.com/p/DYflVZABgAL/", Read::Open),
            of(CODE, past),
            of(CODE, unknown),
        ] {
            let refused = sandbox
                .engine
                .run::<PostViewer>(Call::quiet(Who::Active), request.clone())
                .await
                .expect_err("refused");
            assert_eq!(refused.kind(), Outcome::Error, "{request:?}");
            assert!(
                refused.doc.message.contains("nothing was sent"),
                "{:?}",
                refused.doc
            );
        }
    }
}
