//! `pfp`: an account's profile picture at the best size the web serves
//! (`actions::profile`), saved into a directory when one is given, under
//! `<account>-<digest>` and never over a file there. **An agent is told the
//! file's name and never where it is on this computer** (`Cx::by`).
//! **Refused in a cooldown before the account is opened**
//! (`WhenHeld::Refuse`).

use std::path::PathBuf;

use serde::Serialize;

use crate::actions::media;
use crate::actions::profile::{self, Pictured};
use crate::actions::whose::Whose;
use crate::api::{By, Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Pfp;

/// Whose picture, and the directory it is saved into.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account as typed.
    pub target: String,
    /// The directory the picture is saved into, made when it is not there;
    /// `None` saves nothing, and the front has the picture itself.
    pub into: Option<PathBuf>,
}

impl UseCase for Pfp {
    const SPEC: Spec = Spec {
        name: "pfp",
        sends: Sends::Reads,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("the app saves the picture its page already shows: ProfilePage"),
        },
    };
    type Request = Request;
    type Out = Pictured;

    fn run(mut cx: Cx, request: Request) -> Run<Pictured> {
        let by = cx.by();
        Box::pin(async move {
            let app = cx.account()?;
            let whose = Whose::of(&app, Some(&request.target)).await?;
            let picture = profile::picture_named(app.client(), &whose.typed, whose.known).await?;
            if app.cancel().is_canceled() {
                return Err(Failure::interrupted());
            }
            let saved = match request.into {
                None => None,
                Some(dir) => {
                    let username = picture.username.clone();
                    let bytes = picture.bytes.clone();
                    // A megabyte written while the engine's one thread has
                    // other calls to answer.
                    let mut saved = tokio::task::spawn_blocking(move || {
                        let outcome = media::save_picture(&username, &bytes, &dir);
                        if by == By::Agent {
                            outcome.map_err(|error| media::without_dir_error(error, &dir))
                        } else {
                            outcome
                        }
                    })
                    .await
                    .map_err(anyhow::Error::from)??;
                    if by == By::Agent {
                        saved.directory = None;
                    }
                    Some(saved)
                }
            };
            Ok(Pictured { picture, saved })
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Pfp>())
}
