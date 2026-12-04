//! `mcp_settings`: the MCP server's settings as kept here, shown or changed.
//! **A change is checked whole before anything is kept**, as each flag checks
//! its value, and a server already running keeps what it started with.
//! Whether one answers at the kept address is looked at on this machine's
//! loopback alone, nothing sent.

use serde::Serialize;
use snob_core::doc::mcp::McpSettings;

use crate::agents::mcp_server::{self, Change};
use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::foundations::exit::ExitError;
use crate::session::account::Registry;
use snob_core::outcome::Outcome;

pub struct Settings;

/// What is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    Show,
    Change(Change),
}

impl UseCase for Settings {
    const SPEC: Spec = Spec {
        name: "mcp_settings",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = McpSettings;

    fn run(cx: Cx, request: Request) -> Run<McpSettings> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            let paths = engine.paths();
            let mut kept = mcp_server::stored(paths)?;
            if let Request::Change(change) = &request {
                let registry = Registry::load(paths).map_err(anyhow::Error::from)?;
                kept = mcp_server::changed(&kept, change, &registry)
                    .map_err(|why| anyhow::Error::from(ExitError::new(Outcome::Error, why)))?;
                mcp_server::keep(paths, &kept)?;
            }
            let mut told = mcp_server::document(&kept, engine.secrets(), paths);
            told.downloads_dir = told
                .downloads_dir
                .or_else(|| mcp_server::system_downloads(paths));
            told.listening = mcp_server::listening(&kept).await;
            Ok(told)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Settings>())
}
