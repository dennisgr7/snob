//! `mcp_key`: the key a client presents to `snob mcp --listen`, for a person
//! to copy. **Never in a document's JSON, a log or a file of snob's**: it
//! rides beside the document (`McpKey::key`), and the front hands it to the
//! person alone.

use serde::Serialize;
use snob_core::doc::mcp::McpKey;

use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::runtime::exit::{ExitCode, ExitError};
use crate::runtime::mcp_server::key;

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
            app: Offer::No(super::NOT_IN_THE_APP_YET),
        },
    };
    type Request = Request;
    type Out = McpKey;

    fn run(cx: Cx, _: Request) -> Run<McpKey> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            let Some((found, source)) = key::load(engine.secrets())? else {
                return Err(anyhow::Error::from(
                    ExitError::new(ExitCode::Error, "there is no MCP key")
                        .with_hint("make one with \"snob mcp key new\""),
                )
                .into());
            };
            Ok(McpKey {
                held: source.held(),
                fingerprint: found.fingerprint(),
                key: found.secret(),
            })
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Key>())
}
