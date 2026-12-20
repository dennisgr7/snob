use serde::Serialize;
use snob_core::doc::confirm::{CardAction, ConfirmCard};

use crate::actions::writes::{facts, like};
use crate::api::{
    Ahead, Before, By, Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld,
};

pub struct Card;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub action: CardAction,
    pub target: Option<String>,
}

impl UseCase for Card {
    const SPEC: Spec = Spec {
        name: "confirm_card",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::No(
                "a person at a terminal is asked the question itself, and the profile a \
                 follow reads before it",
            ),
            mcp: Offer::Yes,
            app: Offer::No("the app's one write is the heart of the reel its Reels section shows"),
        },
    };
    type Request = Request;
    type Out = ConfirmCard;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<ConfirmCard>, Failure> {
        let target = match request.action {
            CardAction::Follow | CardAction::Unfollow => {
                let typed = request.target.as_deref().unwrap_or_default();
                super::follow::refuse_unless_a_username(typed)?;
                Some(crate::actions::lists::target::clean(typed).to_string())
            }
            CardAction::Like | CardAction::Unlike => Some(
                like::reel_code(request.target.as_deref().unwrap_or_default())
                    .map_err(like::not_a_reel)?,
            ),
            CardAction::Logout | CardAction::Purge => None,
        };
        let viewer = before
            .viewer()
            .ok_or_else(crate::foundations::sentences::no_session)?;
        let writes_a_day = (before.by() == By::Agent).then(|| before.engine().writes_a_day());
        let paths = before.engine().paths().account(viewer.pk);
        let card = facts::card(
            &paths,
            viewer,
            request.action,
            target.as_deref(),
            writes_a_day,
        )?;
        Ok(Ahead::Settled(card))
    }

    fn run(_: Cx, _: Request) -> Run<ConfirmCard> {
        Box::pin(async { Err(anyhow::anyhow!("a card is made ahead, from files").into()) })
    }
}
