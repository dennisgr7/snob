//! `mcp_key`: the key a client presents to `snob mcp --listen`, for a person
//! to copy. **Never in a document's JSON, a log or a file of snob's**: it
//! rides beside the document (`McpKey::key`), and the front hands it to the
//! person alone. Where there is none, or no keyring to hold one, that is the
//! answer (`McpKey::held`); a key that is not in snob's form is a failure.

use serde::Serialize;
use snob_core::doc::mcp::{KeyHeld, McpKey};

use crate::agents::mcp_server::key::{self, Looked};
use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Key;

/// Nothing to say: there is one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Request;

impl UseCase for Key {
    const SPEC: Spec = Spec {
        name: "mcp_key",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::No(
                "\"snob mcp key show --reveal\" prints it, and only to a terminal unless told \
                 otherwise",
            ),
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

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Key>())
}
