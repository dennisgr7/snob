//! What the app's post viewer reads (`api::content::PostViewer`), one read
//! at a time as the person goes: a post opened by its code, the page of its
//! comments after the one before, and one thread of replies.
//!
//! **A post is opened as the app opens one** ([`super::open_link`]): its
//! first page of comments, then its info, asked about from `/p/<code>/`, or
//! from `/reel/<code>/` when it was opened from the reels tab
//! (`Post::asked_from`). A page of comments Instagram refuses with the post
//! there leaves the post opened, with no comments and a word that they
//! could not be read.
//!
//! **Each read after the open takes a comment step first, past any rest the
//! account's sitting owes**, as [`super::read_on`] and
//! [`super::read_threads`] do, and no more than [`MOST_COMMENT_PAGES`] pages
//! of one post's comments are read. The request holds everything a read
//! needs, so no read of the post is kept between two. Nothing read here marks
//! anything as seen, plays anything or likes anything
//! (`crates/snob-core/tests/no_seen.rs`).

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;
use snob_core::doc::Document;
use snob_core::doc::posts::PostPage;
use snob_core::model::post::{PostComment, RepliesOf};
use snob_core::outcome::Outcome;
use snob_ig::model::post::comments_cursor_has_its_shape;
use snob_ig::pace::Pace;
use snob_ig::shortcode::{CommentPk, Opens, Shortcode};

use super::comments::{more_comments_on, thread_on};
use super::{
    Comments, MOST_COMMENT_PAGES, Post, PostKind, Thread, comment_document, post_page,
    thread_document,
};
use crate::actions::lists::rest_before_a_page;
use crate::foundations::exit::ExitError;
use crate::session::app::Acting;

/// What one read of the viewer reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Read {
    /// The post, and its first page of comments.
    Open,
    /// The page of comments after `after`, the cursor the read before handed
    /// out ([`Comments::next`]); `page` is its number, the open's being the
    /// first.
    Comments { after: String, page: u32 },
    /// The replies under `comment`, on the person's press.
    Replies { comment: CommentPk },
}

/// What a read of the viewer handed back.
#[derive(Debug, Clone)]
pub enum Viewed {
    /// The post, and its first page of comments: `None` where Instagram
    /// refused that page with the post there.
    Opened {
        post: Box<Post>,
        comments: Option<Comments>,
    },
    /// The page of comments asked for, alone.
    Comments(Comments),
    /// One thread of replies.
    Replies(Thread),
}

/// The post `code` names, asked about from its reel's page when it was
/// opened from the reels tab: refused, before anything is sent, when it is
/// no post's code.
pub fn link(code: &str, from_reels_tab: bool) -> Result<Shortcode> {
    let opens = if from_reels_tab {
        Opens::Reel
    } else {
        Opens::Post
    };
    Shortcode::of_code(code, opens)
        .map_err(|why| ExitError::new(Outcome::Error, format!("{why}; nothing was sent")).into())
}

/// `read`, or its refusal before anything is sent: a page of comments past
/// what the viewer reads of one post, or after a cursor of a shape
/// Instagram never handed out.
pub fn checked(read: &Read) -> Result<()> {
    if let Read::Comments { after, page } = read {
        if !(2..=MOST_COMMENT_PAGES).contains(page) {
            return Err(ExitError::new(
                Outcome::Error,
                format!(
                    "page {page} of a post's comments was asked for, and the viewer reads pages \
                     2 to {MOST_COMMENT_PAGES} after the first; nothing was sent"
                ),
            )
            .into());
        }
        if !comments_cursor_has_its_shape(after) {
            return Err(ExitError::new(
                Outcome::Error,
                "that is no cursor a page of comments handed out; nothing was sent",
            )
            .into());
        }
    }
    Ok(())
}

/// What `read` reads of the post `link` names; `None` when the step or the
/// rest before it was stopped.
pub async fn read(app: &Acting, link: &Shortcode, read: Read) -> Result<Option<Viewed>> {
    checked(&read)?;
    if read != Read::Open {
        let of = if matches!(read, Read::Replies { .. }) {
            "the replies"
        } else {
            "the comments"
        };
        if rest_before_a_page(app, of).await?
            || app.client().step_between(&Pace::for_comments()).await
        {
            return Ok(None);
        }
    }
    let from = link.page();
    Ok(Some(match read {
        Read::Open => {
            let (mut post, comments) = super::open_link(app, link).await?;
            // Asked about from where it was opened, and printed at its own
            // address: a reel's is `/reel/<code>/` wherever it was opened.
            if post.kind == PostKind::Reel {
                post.opens = Opens::Reel;
            }
            let comments = comments
                .inspect_err(|error| {
                    tracing::info!(%error, "a post opened without its comments, which were refused");
                })
                .ok();
            Viewed::Opened {
                post: Box::new(post),
                comments,
            }
        }
        Read::Comments { after, .. } => {
            let mut comments = Comments {
                next: Some(after),
                ..Comments::default()
            };
            more_comments_on(app, link.pk(), &from, &mut comments).await?;
            Viewed::Comments(comments)
        }
        Read::Replies { comment } => {
            Viewed::Replies(thread_on(app, link.pk(), &from, comment).await?)
        }
    }))
}

/// The viewer's document: the opened post's (`doc::posts::PostPage`) with
/// whether its comments could be read, a page of comments with whether more
/// follow, or a thread as `snob post --replies-of` lists it. The cursor, the
/// items' small pictures and the comment authors' are the viewer's alone,
/// and no part of it.
#[derive(Serialize)]
#[serde(untagged)]
enum Printed {
    Opened {
        #[serde(flatten)]
        page: Box<PostPage>,
        comments_read: bool,
    },
    Comments {
        comments: Vec<PostComment>,
        more_comments: bool,
    },
    Replies(RepliesOf),
}

impl Document for Viewed {
    const NAME: &'static str = "post_viewer";
    fn to_json(&self) -> Value {
        let printed = match self {
            Self::Opened { post, comments } => Printed::Opened {
                page: Box::new(post_page(
                    post,
                    comments.as_ref().unwrap_or(&Comments::default()),
                    None,
                )),
                comments_read: comments.is_some(),
            },
            Self::Comments(comments) => Printed::Comments {
                comments: comments.lines.iter().map(comment_document).collect(),
                more_comments: comments.next.is_some(),
            },
            Self::Replies(thread) => Printed::Replies(thread_document(thread)),
        };
        snob_core::doc::json(&printed)
    }
}

/// The sample reel of `posts::populated_page` opened, its next page of
/// comments, and the thread of its first comment.
#[cfg(any(test, feature = "samples"))]
pub fn populated() -> [Viewed; 3] {
    let page = super::populated_page();
    let comments = Comments {
        lines: page.comments.lines[1..].to_vec(),
        next: None,
        total: page.comments.total,
    };
    [
        Viewed::Opened {
            post: Box::new(page.post),
            comments: Some(page.comments),
        },
        Viewed::Comments(comments),
        Viewed::Replies(page.threads[0].clone()),
    ]
}

/// Read by no code: it exists for the documents guard (`snob-core`'s
/// `tests/documents.rs`), which wants a sample beside every `impl Document`,
/// this engine value's included.
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    let [opened, comments, replies]: [Viewed; 3] = populated();
    vec![
        ("post_viewer", opened.to_json()),
        ("post_viewer_comments", comments.to_json()),
        ("post_viewer_replies", replies.to_json()),
    ]
}

#[cfg(test)]
mod tests {
    use snob_core::Pk;
    use snob_ig::pace::PAGES_PER_SITTING;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::session::app::Viewer;

    const CODE: &str = "DYflVZABgAL";
    const PK: &str = "3900000000000000011";

    /// A cursor of the shape a page of comments hands out.
    const CURSOR: &str = r#"{"cached_comments_cursor": "15", "bifilter_token": "KGkA"}"#;

    /// An app signed in as pk 42 whose client sends to `server` without a
    /// page.
    fn opened(server: &MockServer) -> Acting {
        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(url::Url::parse(&server.uri()).unwrap());
        Acting::for_test(
            client,
            crate::store::db::Store::in_memory().unwrap(),
            Viewer {
                pk: Pk::new(42),
                username: Some("me".into()),
            },
        )
    }

    /// A page of comments: one comment with two replies, and a cursor when
    /// `more`.
    fn comments_page(text: &str, more: bool) -> String {
        let mut page = serde_json::json!({
            "comments": [{"pk": "18000000000000001", "text": text, "created_at": 1790000100,
                "user": {"pk": "7", "username": "a"}, "comment_like_count": 3,
                "child_comment_count": 2}],
            "comment_count": 30,
            "has_more_headload_comments": more,
            "status": "ok",
        });
        if more {
            page["next_min_id"] = CURSOR.into();
        }
        page.to_string()
    }

    /// A reel, by its info.
    fn info() -> String {
        format!(
            r#"{{"items":[{{"pk":"{PK}","code":"{CODE}","product_type":"clips","media_type":2,
            "user":{{"pk":"9","username":"someone"}},"comment_count":30,"has_audio":true,
            "video_duration":12.5,
            "image_versions2":{{"candidates":[{{"url":"https://x.cdninstagram.com/c.jpg","width":640}}]}},
            "video_versions":[{{"url":"https://x.cdninstagram.com/r.mp4","width":720,"height":1280}}]}}],
            "status":"ok"}}"#
        )
    }

    async fn mount_the_open(server: &MockServer, from: &str) {
        let referer = format!("https://www.instagram.com{from}");
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/media/{PK}/comments/")))
            .and(query_param("permalink_enabled", "false"))
            .and(header("referer", referer.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_string(comments_page("first", true)))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/media/{PK}/info/")))
            .and(header("referer", referer.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_string(info()))
            .mount(server)
            .await;
    }

    /// A post opened from a grid is asked about from `/p/<code>/`, one opened
    /// from the reels tab from `/reel/<code>/`: its comments, then its info,
    /// and nothing else; and a reel is printed at its reel's address either
    /// way, with what a view fetches each item from.
    #[tokio::test]
    async fn a_post_is_asked_about_from_the_page_it_was_opened_from() {
        for (from_reels_tab, from) in [(false, "/p/DYflVZABgAL/"), (true, "/reel/DYflVZABgAL/")] {
            let server = MockServer::start().await;
            mount_the_open(&server, from).await;
            let app = opened(&server);

            let viewed = read(&app, &link(CODE, from_reels_tab).unwrap(), Read::Open)
                .await
                .unwrap()
                .expect("nothing stopped it");
            let Viewed::Opened { post, comments } = &viewed else {
                panic!("not an open: {viewed:?}");
            };
            assert_eq!(post.page(), from);
            assert_eq!(post.link(), "https://www.instagram.com/reel/DYflVZABgAL/");
            assert_eq!(post.kind, PostKind::Reel);
            let item = &post.items[0];
            assert_eq!(
                item.url.as_deref(),
                Some("https://x.cdninstagram.com/r.mp4")
            );
            assert_eq!(
                item.thumb.as_deref(),
                Some("https://x.cdninstagram.com/c.jpg")
            );
            assert_eq!((item.width, item.height), (Some(720), Some(1280)));
            assert_eq!(item.duration, Some(12.5));
            assert_eq!(item.sound, Some(true));
            let comments = comments.as_ref().expect("read");
            assert_eq!(comments.lines.len(), 1);
            assert_eq!(comments.next.as_deref(), Some(CURSOR));
            assert_eq!(comments.total, Some(30));
            let printed = viewed.to_json();
            assert_eq!(printed["comments_read"], true);
            assert_eq!(printed["more_comments"], true);
            assert!(!printed.to_string().contains("cached_comments_cursor"));

            let asked = server.received_requests().await.unwrap();
            let paths: Vec<&str> = asked.iter().map(|request| request.url.path()).collect();
            assert_eq!(
                paths,
                [
                    format!("/api/v1/media/{PK}/comments/"),
                    format!("/api/v1/media/{PK}/info/")
                ],
                "the comments first, as the app asks"
            );
        }
    }

    /// A page of comments Instagram refuses with the post there opens the
    /// post all the same, with no comments and a word that they could not be
    /// read.
    #[tokio::test]
    async fn a_page_of_comments_refused_leaves_the_post_opened() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/media/{PK}/comments/")))
            .respond_with(
                ResponseTemplate::new(400).set_body_string(
                    r#"{"message":"Media not found or unavailable","status":"fail"}"#,
                ),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/media/{PK}/info/")))
            .respond_with(ResponseTemplate::new(200).set_body_string(info()))
            .mount(&server)
            .await;
        let app = opened(&server);

        let viewed = read(&app, &link(CODE, false).unwrap(), Read::Open)
            .await
            .unwrap()
            .expect("nothing stopped it");
        let Viewed::Opened { post, comments } = &viewed else {
            panic!("not an open: {viewed:?}");
        };
        assert_eq!(post.code, CODE);
        assert!(comments.is_none());
        let printed = viewed.to_json();
        assert_eq!(printed["comments_read"], false);
        assert_eq!(printed["comments"], serde_json::json!([]));
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    /// The next page of comments is one read after the cursor handed out,
    /// asked about from the page the post was opened on, past the rest the
    /// account's sitting owes.
    #[tokio::test]
    async fn the_next_page_of_comments_pays_the_rest_owed_and_asks_after_the_cursor() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/media/{PK}/comments/")))
            .and(query_param("min_id", CURSOR))
            .and(query_param("sort_order", "popular"))
            .and(header(
                "referer",
                "https://www.instagram.com/reel/DYflVZABgAL/",
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(comments_page("second", false)),
            )
            .mount(&server)
            .await;
        let app = opened(&server);
        let pacer = app.client().pacer();
        let now = snob_core::clock::now_ms();
        for _ in 0..PAGES_PER_SITTING {
            pacer.page_walked(&Pace::default(), now).await.unwrap();
        }
        assert!(
            pacer
                .rest_owed(&Pace::default(), now)
                .await
                .unwrap()
                .is_some()
        );

        let next = Read::Comments {
            after: CURSOR.into(),
            page: 2,
        };
        let viewed = read(&app, &link(CODE, true).unwrap(), next)
            .await
            .unwrap()
            .expect("a test server is not waited for");
        let Viewed::Comments(comments) = &viewed else {
            panic!("not a page of comments: {viewed:?}");
        };
        assert_eq!(comments.lines.len(), 1);
        assert_eq!(comments.lines[0].text, "second");
        assert_eq!(comments.next, None);
        assert_eq!(viewed.to_json()["more_comments"], false);
        let now = snob_core::clock::now_ms();
        assert!(
            pacer
                .rest_owed(&Pace::default(), now)
                .await
                .unwrap()
                .is_none(),
            "the rest was paid"
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    /// A thread is one read, under the comment named, of this post's.
    #[tokio::test]
    async fn a_thread_is_one_read_of_the_comment_named() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/api/v1/media/{PK}/comments/18000000000000001/child_comments/"
            )))
            .and(header(
                "referer",
                "https://www.instagram.com/p/DYflVZABgAL/",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"child_comments":[{{"pk":"18100000000000001","text":"a reply",
                "created_at":1790000200,"user":{{"pk":"8","username":"b"}}}}],
                "child_comment_count":1,"has_more_head_child_comments":false,
                "parent_comment":{{"pk":"18000000000000001","media_id":"{PK}"}},"status":"ok"}}"#
            )))
            .mount(&server)
            .await;
        let app = opened(&server);
        let comment = CommentPk::parse("18000000000000001").unwrap();

        let viewed = read(&app, &link(CODE, false).unwrap(), Read::Replies { comment })
            .await
            .unwrap()
            .expect("a test server is not waited for");
        let Viewed::Replies(thread) = &viewed else {
            panic!("not a thread: {viewed:?}");
        };
        assert!(thread.found && !thread.more);
        assert_eq!(thread.replies.len(), 1);
        assert_eq!(thread.replies[0].author, "b");
        let printed = viewed.to_json();
        assert_eq!(printed["comment_pk"], "18000000000000001");
        assert_eq!(printed["replies"][0]["text"], "a reply");
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    /// No code, a link, a page of comments past what the viewer reads and a
    /// cursor no page handed out are refused with nothing sent.
    #[tokio::test]
    async fn what_names_no_post_or_no_page_sends_nothing() {
        for code in [
            "",
            "p/DYflVZABgAL",
            "instagram.com/p/DYflVZABgAL/",
            "AAAAAAAAAAA",
        ] {
            let refused = link(code, false).unwrap_err();
            assert!(
                refused.to_string().contains("nothing was sent"),
                "{refused}"
            );
        }
        let server = MockServer::start().await;
        let app = opened(&server);
        let at = link(CODE, false).unwrap();
        for page in [0, 1, MOST_COMMENT_PAGES + 1] {
            let refused = read(
                &app,
                &at,
                Read::Comments {
                    after: CURSOR.into(),
                    page,
                },
            )
            .await
            .unwrap_err();
            assert!(
                refused.to_string().contains("nothing was sent"),
                "{refused}"
            );
        }
        let unknown = Read::Comments {
            after: "AQHTxyz".into(),
            page: 2,
        };
        assert!(read(&app, &at, unknown).await.is_err());
        assert!(
            checked(&Read::Comments {
                after: CURSOR.into(),
                page: MOST_COMMENT_PAGES
            })
            .is_ok()
        );
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// Through the browser, a reel of an account's reels tab opens from its
    /// reel's page with what a view fetches it from, its comments read on by
    /// the cursor handed out, and a thread under one of them: every read
    /// from that page, as the app sends them.
    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn from_the_browser_a_reel_of_the_reels_tab_is_opened_read_on_and_its_thread_read() {
        use snob_fake_ig::world::{COMMENTS, ME, PostShows, SOMEONE, World, code_of, tab_post_pk};

        let world = World::new();
        world.person(SOMEONE, |someone| someone.tab_posts = 2);
        let media = tab_post_pk(SOMEONE, "reels", 1).unwrap();
        world.post_shows(
            media,
            PostShows {
                seconds: Some(30.0),
                sound: Some(true),
                ..PostShows::default()
            },
        );
        let server = world.serve_web().await;
        let session = snob_core::session::Session::from_sessionid(
            &format!("{ME}%3Aviewer%3A20"),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let tab = snob_fake_ig::tab::TestTab::new(&world, &session);
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(server.uri().parse().unwrap())
            .with_page(std::sync::Arc::new(tab));
        let app = Acting::for_test(
            client,
            crate::store::db::Store::in_memory().unwrap(),
            Viewer {
                pk: Pk::new(ME),
                username: Some("me".into()),
            },
        );
        let code = code_of(media);
        let at = link(&code, true).unwrap();

        let Some(Viewed::Opened { post, comments }) = read(&app, &at, Read::Open).await.unwrap()
        else {
            panic!("not an open");
        };
        assert_eq!(post.kind, PostKind::Reel);
        let item = &post.items[0];
        assert!(item.url.as_deref().is_some_and(|url| url.ends_with(".mp4")));
        assert!(item.thumb.is_some());
        assert_eq!((item.duration, item.sound), (Some(30.0), Some(true)));
        let first = comments.expect("read");
        let after = first.next.clone().expect("a second page");

        let next = Read::Comments { after, page: 2 };
        let Some(Viewed::Comments(second)) = read(&app, &at, next).await.unwrap() else {
            panic!("not a page of comments");
        };
        assert_eq!(first.lines.len() + second.lines.len(), COMMENTS as usize);
        assert_eq!(second.next, None);

        let comment = first.lines[0].comment_pk().expect("its pk");
        let Some(Viewed::Replies(thread)) =
            read(&app, &at, Read::Replies { comment }).await.unwrap()
        else {
            panic!("not a thread");
        };
        assert!(thread.found);
        assert_eq!(thread.replies.len(), 3);

        let page = format!("/reel/{code}/");
        let asked: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| request.url.path().starts_with("/api/v1/media/"))
            .map(|request| {
                let referer = request
                    .headers
                    .get("referer")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or_default();
                assert!(referer.ends_with(&page), "{referer}");
                request.url.path().to_string()
            })
            .collect();
        assert_eq!(
            asked,
            [
                format!("/api/v1/media/{media}/comments/"),
                format!("/api/v1/media/{media}/info/"),
                format!("/api/v1/media/{media}/comments/"),
                format!("/api/v1/media/{media}/comments/18000000000000000/child_comments/"),
            ]
        );
    }

    /// The viewer's document: the opened post's with whether its comments
    /// were read, a page of comments, and a thread as the contract lists one.
    #[test]
    fn what_the_viewer_read_serializes_to_its_shape() {
        let [opened, comments, replies] = populated();
        let page = super::super::populated_page();
        let mut expected = page.to_json();
        expected["comments_read"] = true.into();
        expected.as_object_mut().unwrap().remove("replies_of");
        assert_eq!(opened.to_json(), expected);
        insta::assert_snapshot!(
            "post_viewer",
            serde_json::to_string_pretty(&opened.to_json()).unwrap()
        );
        insta::assert_snapshot!(
            "post_viewer_comments",
            serde_json::to_string_pretty(&comments.to_json()).unwrap()
        );
        insta::assert_snapshot!(
            "post_viewer_replies",
            serde_json::to_string_pretty(&replies.to_json()).unwrap()
        );
        assert_eq!(samples().len(), 3);
    }
}
