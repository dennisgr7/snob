//! `mcp_settings`: the MCP server's settings as kept here, shown or changed.
//! **A change is checked whole before anything is kept**, as each flag checks
//! its value, and a server already running keeps what it started with.
//! Whether one answers at the kept address is looked at on this machine's
//! loopback alone, nothing sent.
//!
//! **An agent changes only what says what agents may do**, never where the
//! server listens or a place on this computer, and **needs a yes for what
//! loosens** (`mcp_server::loosened`), which is recorded as its act; a
//! person's front asks nothing (docs/mcp.md, "Configuration").

use serde::Serialize;
use snob_core::doc::mcp::McpSettings;

use crate::agents::mcp_server::{self, Change};
use crate::api::{
    About, Ahead, AskAt, Before, By, Cx, Failure, Fronts, Question, Run, Sends, Spec, UseCase,
    WhenHeld,
};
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
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = McpSettings;

    /// An agent's change: refused whole when it names what is not an
    /// agent's, else asked about when it loosens. Checked as it will be
    /// kept, so a value refused is refused before anybody is asked.
    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<McpSettings>, Failure> {
        let Request::Change(change) = request else {
            return Ok(Ahead::Go);
        };
        if before.by() != By::Agent {
            return Ok(Ahead::Go);
        }
        if change.downloads_dir.is_some() || change.listen.is_some() || change.public_url.is_some()
        {
            return Err(refused(
                "where downloads go and where the server listens are the person's to set, in \
                 \"snob mcp settings\" or the app; nothing was changed",
            ));
        }
        let paths = before.engine().paths();
        let kept = mcp_server::stored(paths)?;
        let registry = Registry::load(paths).map_err(anyhow::Error::from)?;
        let more = mcp_server::loosened(&kept, change, &registry).map_err(refused)?;
        if more.is_empty() {
            return Ok(Ahead::Go);
        }
        Ok(Ahead::Ask {
            question: Question {
                text: format!(
                    "Let agents {} through snob's MCP server?",
                    said_in_a_row(&more)
                ),
                warning: None,
                about: About::Settings,
            },
            at: AskAt::OfAnAgent,
        })
    }

    fn run(cx: Cx, request: Request) -> Run<McpSettings> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            let paths = engine.paths();
            let mut kept = mcp_server::stored(paths)?;
            if let Request::Change(change) = &request {
                let registry = Registry::load(paths).map_err(anyhow::Error::from)?;
                kept = mcp_server::changed(&kept, change, &registry).map_err(refused)?;
                cx.record_act()?;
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

fn refused(why: impl Into<String>) -> Failure {
    anyhow::Error::from(ExitError::new(Outcome::Error, why.into())).into()
}

/// `parts` as one phrase: "a and b", "a, b, and c".
fn said_in_a_row(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [first @ .., last] => format!("{}, and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use snob_core::doc::error::Reason;
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{AgentYes, Call, Engine, Via, Who, Yes};
    use crate::engine::{EngineConfig, Layout, Transport};
    use crate::store::db::{Store, mcp_acts};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    const A: Pk = Pk::new(11);

    /// An agent changes where the server listens never, what tightens with
    /// no question, and what loosens only after a yes, recorded as its act.
    #[tokio::test]
    async fn an_agent_tightens_freely_and_loosens_after_a_yes() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-mcp-settings-{}", std::process::id()));
        let engine: Engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;
        Registry::update(&paths, |registry| {
            registry.upsert(A, "alice", Epoch::new(1));
            registry.active = Some(A);
        })
        .unwrap();
        let agent = |yes: Option<Yes>| {
            let call = Call::quiet(Who::Pk(A));
            Call {
                by: By::Agent,
                ..match yes {
                    Some(yes) => call.with_yes(yes),
                    None => call,
                }
            }
        };
        let change = |change: Change| Request::Change(change);

        let listen = engine
            .run::<Settings>(
                agent(None),
                change(Change {
                    listen: Some(Some("127.0.0.1:9000".into())),
                    ..Change::default()
                }),
            )
            .await
            .unwrap_err();
        assert_eq!(listen.kind(), Outcome::Error);

        let tighter = engine
            .run::<Settings>(
                agent(None),
                change(Change {
                    max_writes_per_day: Some(Some(3)),
                    card: Some(true),
                    ..Change::default()
                }),
            )
            .await
            .unwrap();
        assert_eq!(tighter.max_writes_per_day, Some(3), "{tighter:?}");

        let looser = || {
            change(Change {
                allow_writes: Some(true),
                allow_likes: Some(true),
                ..Change::default()
            })
        };
        let asked = engine
            .run::<Settings>(agent(None), looser())
            .await
            .unwrap_err();
        assert_eq!(asked.reason(), Some(Reason::ConsentRequired));
        assert!(
            !mcp_server::stored(&paths).unwrap().allow_writes,
            "nothing kept"
        );

        let yes = Yes::Agent(AgentYes {
            via: Via::Form,
            client: None,
            agent: None,
            bound_to: A,
        });
        let given = engine
            .run::<Settings>(agent(Some(yes)), looser())
            .await
            .unwrap();
        assert!(given.allow_writes && given.allow_likes, "{given:?}");
        let store = Store::open(&paths.account(A)).unwrap();
        let acts = mcp_acts::last_day(store.conn(), snob_core::clock::now_ms()).unwrap();
        assert_eq!(acts.len(), 1, "the tightening asked nothing: {acts:?}");
        assert_eq!(acts[0].action, "mcp_settings");
    }
}
