//! `highlights`: the reels an account kept on its profile, its tray or what
//! one of its highlights holds (`actions::highlights`). **Reading a
//! highlight does not mark it as seen**, a private account the viewer does
//! not follow is told apart from one with nothing kept, and on an empty
//! tray a highlight's number is set aside. **Refused in a cooldown before
//! the account is opened** (`WhenHeld::Refuse`).

use serde::Serialize;

use crate::actions::highlights::{self, Listed};
use crate::actions::whose::Whose;
use crate::api::{Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Highlights;

/// Whose highlights, and which one is looked into.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// A highlight by its number in the tray, from 1; `None` is the tray.
    pub highlight: Option<usize>,
    /// A small picture of each highlight's cover, or of each item, beside
    /// the listing.
    pub pictures: bool,
}

impl UseCase for Highlights {
    const SPEC: Spec = Spec {
        name: "highlights",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("the app reads an account's highlights with its page: ProfilePage"),
        },
    };
    type Request = Request;
    type Out = Listed;

    fn run(mut cx: Cx, request: Request) -> Run<Listed> {
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, request.target.as_deref()).await?;
            let listed = highlights::read(
                app.client(),
                &whose.typed,
                app.viewer().pk,
                whose.known,
                request.highlight,
                || app.cancel().is_canceled(),
            )
            .await?
            .ok_or_else(Failure::interrupted)?;
            if !request.pictures {
                return Ok(listed);
            }
            Ok(highlights::pictured(app.client(), listed).await?)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Highlights>())
}
