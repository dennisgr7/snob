use serde::Serialize;

use crate::actions::media;
use crate::actions::posts::{self, Page, PostQuery, likers};
use crate::api::{Ahead, Before, Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Post;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub link: String,
    pub query: PostQuery,
    pub pictures: bool,
}

impl Request {
    pub fn of(
        link: &crate::foundations::shortcode::Shortcode,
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
                "the app opens a post from a profile's tab by the code the tile holds, and \
                 reads its comments on a page at a time as they are reached: PostViewer",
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
            let (post, first) = posts::open_link(&app, &link).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let Some(mut comments) = posts::read_on(&app, &post, first?, query.comments).await?
            else {
                return Err(Failure::interrupted());
            };
            let Some(threads) =
                posts::read_threads(&app, &post, &mut comments, query.replies, &query.replies_of)
                    .await?
            else {
                return Err(Failure::interrupted());
            };
            let pictures = if request.pictures {
                media::small_pictures(&app, post.thumbs()).await?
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
