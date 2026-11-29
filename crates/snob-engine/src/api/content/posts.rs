//! `posts`: the posts on an account's grid, or on another of its tabs: the
//! profile, then a page of twelve posts a request (`actions::posts`). A
//! reader that comes back names the newest posts it has, and the read stops
//! at the first page that holds one. **Refused in a cooldown before the
//! account is opened** (`WhenHeld::Refuse`).

use serde::Serialize;
use snob_ig::client::ProfileTab;
use snob_ig::shortcode::MediaPk;

use crate::actions::media;
use crate::actions::posts::{self, Fetched, Listed};
use crate::actions::whose::Whose;
use crate::api::{Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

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
            let viewer = app.viewer().pk;
            let (fetched, read) = match request.tab {
                None => {
                    posts::read_grid(
                        app.client(),
                        &whose.typed,
                        viewer,
                        whose.known,
                        pages,
                        0,
                        &request.until,
                    )
                    .await?
                }
                Some(tab) => {
                    posts::read_tab(
                        app.client(),
                        &whose.typed,
                        viewer,
                        whose.known,
                        tab,
                        pages,
                        0,
                        &request.until,
                    )
                    .await?
                }
            };
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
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
                    media::small_pictures(app.client(), firsts).await?
                }
                _ => Vec::new(),
            };
            Ok(Listed {
                fetched,
                read,
                asked_until: !request.until.is_empty(),
                pictures,
            })
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Posts>())
}
