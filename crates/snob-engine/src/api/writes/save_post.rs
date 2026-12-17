//! `save_post`: the save or its undo of one post of the home feed, by its pk. **A post the
//! home tab's feed served**: the tab refuses any other with nothing sent.
//! Checked from files first (the session, its CSRF token, the browser it
//! goes from, a cooldown, and for an agent the day's cap on its writes).
//! **The person's pace and no write bucket** (`actions::writes::post`).
//! A person's press is their yes; only an agent's call needs one.

use serde::Serialize;
use snob_core::doc::mcp::AgentAction;
use snob_core::doc::writes::PostWritten;

use crate::actions::writes::post::{self, Verb};
use crate::api::{
    About, Act, Ahead, AskAt, Before, Cx, Failure, Fronts, Offer, Question, Run, Sends, Spec,
    UseCase, WhenHeld,
};

pub struct SavePost;

/// One post to save or take out of the saved.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// `save` or `unsave`.
    pub verb: Verb,
    /// The post, by its pk, as the home feed served it.
    pub post: String,
}

impl Request {
    /// The post's pk, or why the request names none, or names another
    /// write.
    fn post(&self) -> Result<snob_ig::shortcode::MediaPk, Failure> {
        super::like_post::post_of(&self.post, self.verb, &[Verb::Save, Verb::Unsave])
    }
}

impl UseCase for SavePost {
    const SPEC: Spec = Spec {
        name: "save_post",
        sends: Sends::Writes,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            app: Offer::Yes,
            cli: Offer::No(
                "it acts on a post the app's feed shows; from a post's link the request is not \
                 recorded yet",
            ),
            mcp: Offer::No(
                "it acts on a post the app's feed shows; from a post's link the request is not \
                 recorded yet",
            ),
        },
    };
    type Request = Request;
    type Out = PostWritten;

    fn agents_actions(_: &Request) -> &'static [AgentAction] {
        &[AgentAction::Save]
    }

    /// `mcp_acts` counts a write by its verb, and names it by its post.
    fn act(request: &Request) -> Act {
        Act {
            action: request.verb.present(),
            target: Some(request.post.clone()),
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<PostWritten>, Failure> {
        let pk = request.post()?;
        let viewer = before
            .viewer()
            .ok_or_else(crate::foundations::sentences::no_session)?;
        super::follow::cleared(before, viewer, |gate| post::clear_ahead(gate, request.verb))?;
        Ok(Ahead::Ask {
            question: Question {
                text: super::like_post::question(request.verb, pk),
                warning: None,
                about: About::Write,
            },
            at: AskAt::OfAnAgent,
        })
    }

    fn run(mut cx: Cx, request: Request) -> Run<PostWritten> {
        Box::pin(async move {
            let pk = request.post()?;
            let app = cx.account()?;
            let done = post::write(&app, request.verb, pk).await?;
            Ok(post::written(request.verb, &done, app.viewer()))
        })
    }
}
