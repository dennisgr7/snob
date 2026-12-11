//! `snob mcp grants`: the engine's use cases (`api::mcp::Grants`,
//! `api::mcp::GrantChange`) and what the command line says of them.
//!
//! **A client is allowed only by a person at a terminal** ([`approve`]):
//! this is the one place a grant is made, the consent page being reachable
//! by anybody, so there is no flag that answers the question for a program
//! that runs this, and the question says what the page cannot be trusted to:
//! who the client is by what can be checked, and where its code is sent.

use anyhow::Result;
use snob_core::doc::mcp::{AgentKind, McpGrant, McpGrantAsked, McpGrants};
use snob_core::outcome::Outcome;
use snob_engine::api;
use snob_engine::api::mcp::grant_change::Request;
use snob_engine::foundations::exit::ExitError;
use snob_engine::foundations::sentences::stored_on;

use crate::cli::{McpGrantsArgs, McpGrantsCommand};
use crate::ui;

pub async fn run(args: &McpGrantsArgs) -> Result<Outcome> {
    match &args.command {
        None => list(args.json).await,
        Some(McpGrantsCommand::Approve { code }) => approve(code).await,
        Some(McpGrantsCommand::Deny { code }) => {
            let changed = change(Request::Deny { code: code.clone() }).await?;
            if let Some(denied) = &changed.denied {
                ui::info(&format!("Refused: {}.", client(denied)));
            }
            Ok(Outcome::Ok)
        }
        Some(McpGrantsCommand::Revoke { id, all }) => {
            let request = match id {
                Some(id) if !all => Request::Revoke { id: id.clone() },
                _ => Request::RevokeAll,
            };
            let changed = change(request).await?;
            if changed.revoked.is_empty() {
                ui::info("There was no grant to end.");
            }
            for grant in &changed.revoked {
                ui::info(&format!(
                    "Ended {}: {} is no longer let in.",
                    grant.id,
                    who(grant.agent)
                ));
            }
            Ok(Outcome::Ok)
        }
    }
}

async fn look(code: Option<&str>) -> Result<McpGrants> {
    let request = api::mcp::grants::Request {
        code: code.map(str::to_string),
    };
    crate::case::run::<api::mcp::Grants>(request, None).await
}

async fn change(request: Request) -> Result<snob_core::doc::mcp::McpGrantChanged> {
    crate::case::run::<api::mcp::GrantChange>(request, None).await
}

async fn list(json: bool) -> Result<Outcome> {
    let told = look(None).await?;
    if json {
        crate::case::print_json(&told)?;
        return Ok(Outcome::Ok);
    }
    if told.grants.is_empty() {
        ui::say!("No client is allowed over OAuth.");
    }
    for grant in &told.grants {
        ui::say!("{}", granted(grant));
    }
    for asking in told.asking.iter().filter(|asking| !asking.approved) {
        ui::info(&format!(
            "Asking since {}: {}. Its page shows the code \"snob mcp grants approve\" takes.",
            stored_on(asking.asked_at.to_epoch()),
            client(asking)
        ));
    }
    Ok(Outcome::Ok)
}

/// One grant, on a line.
fn granted(grant: &McpGrant) -> String {
    let used = match grant.last_used_at {
        Some(at) => format!("last used {}", stored_on(at.to_epoch())),
        None => "not used yet".to_owned(),
    };
    format!(
        "{}  {}, answered at {}, allowed {}, {used}",
        grant.id,
        who(grant.agent),
        grant.sends_to,
        stored_on(grant.granted_at.to_epoch()),
    )
}

fn who(agent: AgentKind) -> &'static str {
    match agent {
        AgentKind::Agent => "an agent snob does not know",
        known => known.name(),
    }
}

/// Who is asking and where its code goes, as the question and the list say
/// it.
fn client(asked: &McpGrantAsked) -> String {
    let to = if asked.loopback {
        format!(
            "a program on the computer the browser runs on ({})",
            asked.sends_to
        )
    } else {
        asked.sends_to.clone()
    };
    format!("{}, its authorization code sent to {to}", who(asked.agent))
}

async fn approve(code: &str) -> Result<Outcome> {
    let told = look(Some(code)).await?;
    let Some(asked) = told.asking.first() else {
        return Err(
            ExitError::new(Outcome::Error, "no client is asking under that code")
                .with_hint(
                    "a code lasts ten minutes and is answered once; go back to your agent and \
                 connect again",
                )
                .into(),
        );
    };
    if !ui::can_be_asked() {
        return Err(ExitError::new(
            Outcome::Error,
            "a client is allowed only by a person, in a terminal",
        )
        .with_hint("run \"snob mcp grants approve\" in a terminal yourself")
        .into());
    }
    ui::info(&format!("Asking: {}.", client(asked)));
    if asked.agent == AgentKind::Agent {
        ui::warn(
            "snob does not know this client: whoever runs what answers there gets what the \
             server offers of your account.",
        );
    }
    ui::info(
        "Allow it only if you opened the page that shows this code yourself, just now, by \
         adding snob to your agent. A code somebody sent you is for their client.",
    );
    if !ui::confirm("Allow it?", false)? {
        ui::info("Nothing was allowed; \"snob mcp grants deny\" refuses it now.");
        return Ok(Outcome::Ok);
    }
    let changed = change(Request::Approve {
        code: code.to_string(),
    })
    .await?;
    if changed.approved.is_some() {
        ui::info(
            "Allowed. Its page goes on by itself within a few seconds; \"snob mcp grants\" \
             lists it once the client has collected its token.",
        );
    }
    Ok(Outcome::Ok)
}

#[cfg(test)]
mod tests {
    use snob_core::EpochMs;

    use super::*;

    /// What the question says of a client is what can be checked of it:
    /// never a name it gave, and a code sent to the browser's own computer
    /// said as that.
    #[test]
    fn the_question_names_where_the_code_goes() {
        let asked = |agent, sends_to: &str, loopback| McpGrantAsked {
            id: "9b1d3e5f7a2c".into(),
            agent,
            client_id: "https://evil.example/Claude".into(),
            sends_to: sends_to.into(),
            loopback,
            asked_at: EpochMs::new(0),
            expires_at: EpochMs::new(0),
            approved: false,
        };
        assert_eq!(
            client(&asked(AgentKind::Claude, "claude.ai", false)),
            "Claude, its authorization code sent to claude.ai"
        );
        let unknown = client(&asked(AgentKind::Agent, "evil.example", false));
        assert_eq!(
            unknown,
            "an agent snob does not know, its authorization code sent to evil.example"
        );
        let local = client(&asked(AgentKind::Agent, "localhost", true));
        assert!(local.contains("a program on the computer the browser runs on (localhost)"));
    }
}
