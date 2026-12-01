//! `profile_page`: an account as the app's page draws it. `profile`'s own
//! read, less the stories and the mutual list (left for a click), with its
//! small picture and its highlights' covers **kept in the account's cache as
//! files** (`actions::profile::page`), from the CDN, which Instagram's pace
//! does not count. **Refused in a cooldown before the account is opened**, as
//! `profile` is.

use serde::Serialize;
use snob_core::Pk;

use crate::actions::profile::{self, MutualPolicy, Page, Read, Reads};
use crate::actions::whose::Whose;
use crate::api::{Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct ProfilePage;

/// Whose page.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account's name, as the page holds it.
    pub target: String,
    /// Its pk, which the page holds: it spares the look-up of the name.
    pub known: Option<Pk>,
}

impl UseCase for ProfilePage {
    const SPEC: Spec = Spec {
        name: "profile_page",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::No(
                "a page's pictures are files kept for the app to draw: `snob profile` prints \
                 the same read, and `snob pfp` saves the picture",
            ),
            mcp: Offer::No(
                "a page's pictures are paths on this computer, which never reach an agent: \
                 `snob_profile` answers the same read",
            ),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = Page;

    fn run(mut cx: Cx, request: Request) -> Run<Page> {
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, Some(&request.target)).await?;
            let reads = Reads {
                mutual: MutualPolicy::Defer,
                stories: false,
            };
            let known = request.known.or(whose.known);
            let read = profile::read(&app, &whose.typed, reads, known).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let read = Read {
                profile: read,
                requests: app.client().pacer().spent(),
            };
            Ok(profile::page(&app, read).await)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<ProfilePage>())
}
