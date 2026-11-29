//! `post`: one post or reel by its link, with its comments: the comments
//! first, as the app asks them, then the post, more pages of comments and
//! the threads of replies asked for (`actions::posts`). **What it asks for
//! is checked before anything is opened** (`PostQuery::checked`), and it is
//! refused in a cooldown before the account is (`WhenHeld::Refuse`).

use serde::Serialize;

use crate::actions::media;
use crate::actions::posts::{self, Page, PostQuery, likers};
use crate::api::{
    Ahead, Before, Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld,
};

pub struct Post;

/// Which post, and what is read of it beyond its first page of comments.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The post's own address ([`Request::of`]), or its code.
    pub link: String,
    pub query: PostQuery,
    /// A small picture of each of its items beside it.
    pub pictures: bool,
}

impl Request {
    /// The request for the post `link` names: **its own address and
    /// nothing else of a pasted link**, not where it was shared from nor
    /// its share token. A reel stays a reel, as the page it opens on.
    pub fn of(
        link: &crate::runtime::shortcode::Shortcode,
        query: PostQuery,
        pictures: bool,
    ) -> Self {
        Self {
            link: format!("https://www.instagram.com{}", link.page()),
            query,
            pictures,
        }
    }
}

impl UseCase for Post {
    const SPEC: Spec = Spec {
        name: "post",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app opens a post from its grid with the comments it scrolls through, \
                 read on as they are reached",
            ),
        },
    };
    type Request = Request;
    type Out = Page;

    fn ahead(_: &Before<'_>, request: &Request) -> Result<Ahead<Page>, Failure> {
        likers::link(&request.link)?;
        request.query.clone().checked()?;
        Ok(Ahead::Go)
    }

    fn run(mut cx: Cx, request: Request) -> Run<Page> {
        Box::pin(async move {
            let link = likers::link(&request.link)?;
            let query = request.query.checked()?;
            let app = cx.account()?;
            let (post, first) = posts::open_link(app.client(), &link).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let Some(mut comments) =
                posts::read_on(app.client(), &post, first?, query.comments).await?
            else {
                return Err(Failure::interrupted());
            };
            let Some(threads) = posts::read_threads(
                app.client(),
                &post,
                &mut comments,
                query.replies,
                &query.replies_of,
            )
            .await?
            else {
                return Err(Failure::interrupted());
            };
            let pictures = if request.pictures {
                media::small_pictures(app.client(), post.thumbs()).await?
            } else {
                Vec::new()
            };
            Ok(Page {
                post,
                comments,
                threads,
                named: !query.replies_of.is_empty(),
                pictures,
            })
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Post>())
}
