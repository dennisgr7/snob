use serde::Serialize;
use snob_core::doc::mcp::AgentAction;
use snob_core::doc::writes::PostWritten;

use crate::actions::writes::post::{self, Verb};
use crate::api::{
    About, Act, Ahead, AskAt, Before, Cx, Failure, Fronts, Offer, Question, Run, Sends, Spec,
    UseCase, WhenHeld,
};
use crate::foundations::exit::ExitError;
use snob_ig::shortcode::MediaPk;

pub struct LikePost;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub verb: Verb,
    pub post: String,
}

impl Request {
    fn post(&self) -> Result<snob_ig::shortcode::MediaPk, Failure> {
        super::like_post::post_of(&self.post, self.verb, &[Verb::Like, Verb::Unlike])
    }
}

impl UseCase for LikePost {
    const SPEC: Spec = Spec {
        name: "like_post",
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
        &[AgentAction::LikePost]
    }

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

pub(super) fn post_of(typed: &str, verb: Verb, verbs: &[Verb]) -> Result<MediaPk, Failure> {
    let refused = |what: &str| -> Failure {
        anyhow::Error::from(ExitError::new(
            snob_core::outcome::Outcome::Error,
            format!("{what}, so nothing was asked or sent"),
        ))
        .into()
    };
    if !verbs.contains(&verb) {
        return Err(refused(&format!("this does not {}", verb.present())));
    }
    let pk = typed
        .parse::<u64>()
        .ok()
        .filter(|_| (1..=20).contains(&typed.len()) && typed.bytes().all(|b| b.is_ascii_digit()))
        .ok_or_else(|| refused("that is not a post's pk"))?;
    Ok(MediaPk::new(pk))
}

pub(super) fn question(verb: Verb, post: MediaPk) -> String {
    let post = post.get();
    match verb {
        Verb::Like => format!("Like the post {post} on Instagram?"),
        Verb::Unlike => format!("Take back your like of the post {post} on Instagram?"),
        Verb::Save => format!("Save the post {post} on Instagram?"),
        Verb::Unsave => format!("Take the post {post} out of your saved on Instagram?"),
        Verb::Repost => format!("Repost the post {post} on Instagram? Your followers will see it."),
        Verb::UndoRepost => format!("Take back your repost of the post {post} on Instagram?"),
    }
}
