//! `confirm_card`: what a front that draws its question shows beside it, for
//! a follow, an unfollow, a like, its undoing, a sign-out or a purge. **From
//! files alone, before any yes**: nothing is sent, no reel is read (none may
//! be marked seen), and no address or path is in it
//! (`actions::writes::facts`). It asks nothing and lets nothing happen: the
//! yes stays the call's own.

use serde::Serialize;
use snob_core::doc::confirm::{CardAction, ConfirmCard};

use crate::actions::writes::{facts, like};
use crate::api::{
    Ahead, Before, By, Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld,
};

pub struct Card;

/// What the card is for.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub action: CardAction,
    /// The account by its username for a follow or an unfollow, the reel by
    /// its link or code for a like or its undoing; none for a sign-out or a
    /// purge, which are of the account the call acts as.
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
            mcp: Offer::No(
                "for an MCP Apps card, drawn by the client and never handed to the model; \
                 the server offers no card yet",
            ),
            app: Offer::No("the app's one write is the heart of the reel its Reels section shows"),
        },
    };
    type Request = Request;
    type Out = ConfirmCard;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<ConfirmCard>, Failure> {
        // What a target may be is checked as the write checks it, so the card
        // names nothing the write would refuse.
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
            .ok_or_else(crate::runtime::sentences::no_session)?;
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
        // Settled ahead, always.
        Box::pin(async { Err(anyhow::anyhow!("a card is made ahead, from files").into()) })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Card>())
}
