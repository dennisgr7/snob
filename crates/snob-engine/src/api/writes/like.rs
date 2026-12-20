use serde::Serialize;
use snob_core::doc::mcp::AgentAction;
use snob_core::doc::writes::Liked;

use crate::actions::writes::like::{self, Verb};
use crate::api::{
    About, Act, Ahead, AskAt, Before, Cx, Failure, Fronts, Offer, Question, Run, Sends, Spec,
    UseCase, WhenHeld,
};

pub struct Like;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub verb: Verb,
    pub reel: String,
}

impl Request {
    fn code(&self) -> Result<String, Failure> {
        like::reel_code(&self.reel).map_err(|why| like::not_a_reel(why).into())
    }
}

impl UseCase for Like {
    const SPEC: Spec = Spec {
        name: "like",
        sends: Sends::Writes,
        held: WhenHeld::Refuse,
        fronts: Fronts {
            app: Offer::No(
                "the app likes the reel its Reels section shows, by its heart \
                 (`like::Heart`, `like::send`), never one named by a link",
            ),
            ..Fronts::ALL
        },
    };
    type Request = Request;
    type Out = Liked;

    fn agents_actions(_: &Request) -> &'static [AgentAction] {
        &[AgentAction::LikeReel]
    }

    fn act(request: &Request) -> Act {
        Act {
            action: request.verb.present(),
            target: Some(request.code().unwrap_or_else(|_| request.reel.clone())),
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Liked>, Failure> {
        let code = request.code()?;
        let viewer = before
            .viewer()
            .ok_or_else(crate::foundations::sentences::no_session)?;
        let budget = super::follow::cleared(before, viewer, |gate| {
            let cleared = like::clear_ahead(gate, request.verb)?;
            super::follow::facts_budget(gate, &cleared)
        })?;
        Ok(Ahead::Ask {
            question: Question {
                text: like::question(request.verb, &code, budget),
                warning: None,
                about: About::Write,
            },
            at: AskAt::Inside,
        })
    }

    fn run(mut cx: Cx, request: Request) -> Run<Liked> {
        Box::pin(async move {
            let code = request.code()?;
            let mut app = cx.account()?;
            let reel = like::reel_by_link(&app, &code).await?;
            let done = like::write(&mut app, request.verb, reel, cx.confirmed()).await?;
            Ok(like::liked(request.verb, &done, app.viewer()))
        })
    }
}
