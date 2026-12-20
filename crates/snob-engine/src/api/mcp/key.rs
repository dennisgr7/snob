use serde::Serialize;
use snob_core::doc::mcp::{KeyHeld, McpKey};

use crate::agents::mcp_server::key::{self, Looked};
use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Key;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Request;

impl UseCase for Key {
    const SPEC: Spec = Spec {
        name: "mcp_key",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = McpKey;

    fn run(cx: Cx, _: Request) -> Run<McpKey> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            Ok(match key::look(engine.secrets())? {
                Looked::Found(found, source) => McpKey {
                    held: source.held(),
                    fingerprint: found.fingerprint(),
                    key: found.secret(),
                },
                Looked::Nothing => McpKey::none(KeyHeld::Nowhere),
                Looked::NoKeyring => McpKey::none(KeyHeld::Unreadable),
            })
        })
    }
}
