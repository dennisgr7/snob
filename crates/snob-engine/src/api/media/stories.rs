//! `stories`: what an account has up right now, its profile and then its
//! reel (`actions::stories`). **Reading a story does not mark it as seen**,
//! and it asks no consent: a story is what its account shows whoever opens
//! the profile. **Refused in a cooldown before the account is opened**
//! (`WhenHeld::Refuse`).

use serde::Serialize;

use crate::actions::media;
use crate::actions::stories::{self, Listed};
use crate::actions::whose::Whose;
use crate::api::{Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Stories;

/// Whose stories.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// A small picture of each story beside the listing.
    pub pictures: bool,
}

impl UseCase for Stories {
    const SPEC: Spec = Spec {
        name: "stories",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("the app reads an account's stories with its page: ProfilePage"),
        },
    };
    type Request = Request;
    type Out = Listed;

    fn run(mut cx: Cx, request: Request) -> Run<Listed> {
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, request.target.as_deref()).await?;
            let stories = stories::named(app.client(), &whose.typed, whose.known).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let pictures = if request.pictures {
                let thumbs = stories
                    .items
                    .iter()
                    .enumerate()
                    .map(|(index, story)| (index + 1, story.thumb.clone()))
                    .collect();
                media::small_pictures(app.client(), thumbs).await?
            } else {
                Vec::new()
            };
            Ok(Listed { stories, pictures })
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Stories>())
}
