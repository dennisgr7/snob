use serde::Serialize;
use snob_core::doc::mcp::AgentAction;
use snob_core::doc::writes::StoryLiked;

use crate::actions::writes::story::{self, Verb};
use crate::api::{
    About, Act, Ahead, AskAt, Before, Cx, Failure, Fronts, Offer, Question, Run, Sends, Spec,
    UseCase, WhenHeld,
};
use crate::foundations::exit::ExitError;
use snob_ig::shortcode::MediaPk;

pub struct LikeStory;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub verb: Verb,
    pub story: String,
    pub owner: String,
}

impl Request {
    fn story(&self) -> Result<MediaPk, Failure> {
        let refused = |what: &str| -> Failure {
            anyhow::Error::from(ExitError::new(
                snob_core::outcome::Outcome::Error,
                format!("{what}, so nothing was asked or sent"),
            ))
            .into()
        };
        if !snob_ig::allowlist::profile_name(&self.owner) {
            return Err(refused("that is not an account's name"));
        }
        let typed = &self.story;
        typed
            .parse::<u64>()
            .ok()
            .filter(|_| {
                (1..=20).contains(&typed.len()) && typed.bytes().all(|b| b.is_ascii_digit())
            })
            .map(MediaPk::new)
            .ok_or_else(|| refused("that is not a story's pk"))
    }
}

const VIEWER_ONLY: &str = "a story is liked from the viewer that shows it, which only the app has";

impl UseCase for LikeStory {
    const SPEC: Spec = Spec {
        name: "like_story",
        sends: Sends::Writes,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            app: Offer::Yes,
            cli: Offer::No(VIEWER_ONLY),
            mcp: Offer::No(VIEWER_ONLY),
        },
    };
    type Request = Request;
    type Out = StoryLiked;

    fn agents_actions(_: &Request) -> &'static [AgentAction] {
        &[AgentAction::LikeStory]
    }

    fn act(request: &Request) -> Act {
        Act {
            action: request.verb.present(),
            target: Some(request.story.clone()),
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<StoryLiked>, Failure> {
        let pk = request.story()?;
        let viewer = before
            .viewer()
            .ok_or_else(crate::foundations::sentences::no_session)?;
        super::follow::cleared(before, viewer, |gate| {
            story::clear_ahead(gate, request.verb)
        })?;
        let text = match request.verb {
            Verb::Like => format!("Like the story {} on Instagram?", pk.get()),
            Verb::Unlike => format!(
                "Take back your like of the story {} on Instagram?",
                pk.get()
            ),
        };
        Ok(Ahead::Ask {
            question: Question {
                text,
                warning: None,
                about: About::Write,
            },
            at: AskAt::OfAnAgent,
        })
    }

    fn run(mut cx: Cx, request: Request) -> Run<StoryLiked> {
        Box::pin(async move {
            let pk = request.story()?;
            let app = cx.account()?;
            let now = story::write(&app, request.verb, &request.owner, pk).await?;
            Ok(story::written(request.verb, pk, now, app.viewer()))
        })
    }
}
