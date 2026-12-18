//! What the server records of its use (docs/mcp.md, "What is recorded"): a
//! tool by its name, the names of the arguments a call carried and never
//! their values, how the call came out and how long it took, how a yes was
//! asked and answered, and a limit that refused a call. The server records
//! and never shows or exports: that is the person's, on the command line and
//! in the app.
//!
//! **The one file that maps the server's words to `snob_core::telemetry`.**

use std::time::Duration;

use rmcp::ErrorData as McpError;
use rmcp::RoleServer;
use rmcp::model::{CallToolResponse, ErrorCode, JsonObject};
use rmcp::service::RequestContext;
use serde_json::Value;
use snob_core::doc::error::Reason;
use snob_core::outcome::Outcome;
use snob_core::telemetry::{
    Event, Front, McpArg, McpLimit, McpTool, McpTransport, Process, Role, ToolOutcome, YesAnswer,
    YesVia,
};
use snob_engine::telemetry::notice;

use crate::args::ConfirmedVia;
use crate::limits::Busy;

/// Begins recording for a server serving as `role`, unless the host began
/// already (the first wins), opens its engine as that process, and says the
/// notice once on standard error.
pub(crate) fn serving(config: &mut snob_engine::EngineConfig, role: Role) {
    let process = Process {
        front: Front::Mcp,
        role,
    };
    snob_engine::telemetry::begin(&config.paths, process.clone());
    config.process = process;
    if notice::due(&config.paths, Front::Mcp) {
        crate::ui::info(notice::TEXT);
        notice::shown(&config.paths, Front::Mcp);
    }
}

/// The tool named `name`, when the vocabulary has it: a name a client made
/// up is not recorded at all.
pub(crate) fn tool(name: &str) -> Option<McpTool> {
    McpTool::parse(name)
}

/// The arguments a call named, each once, and how many names it carried that
/// no tool declares: never a value.
pub(crate) fn args(arguments: Option<&JsonObject>) -> (Vec<McpArg>, u8) {
    let mut named = Vec::new();
    let mut unknown = 0u8;
    for name in arguments.into_iter().flat_map(JsonObject::keys) {
        match McpArg::parse(name) {
            Some(arg) => named.push(arg),
            None => unknown = unknown.saturating_add(1),
        }
    }
    named.sort_by_key(|arg| arg.as_str());
    named.dedup();
    (named, unknown)
}

/// Over which transport the request `context` came.
pub(crate) fn transport(context: &RequestContext<RoleServer>) -> McpTransport {
    #[cfg(feature = "http")]
    if context.extensions.get::<::http::request::Parts>().is_some() {
        return McpTransport::Http;
    }
    let _ = context;
    McpTransport::Stdio
}

/// What a call came to, read off what it answered.
pub(crate) fn outcome(answered: &Result<CallToolResponse, McpError>) -> ToolOutcome {
    let result = match answered {
        Err(error) if error.code == ErrorCode::INVALID_PARAMS => return ToolOutcome::UnknownTool,
        Err(_) => return ToolOutcome::Failed,
        Ok(CallToolResponse::InputRequired(_)) => return ToolOutcome::Asked,
        Ok(CallToolResponse::Complete(result)) => result,
        // A task the client polls: the walk started.
        Ok(_) => return ToolOutcome::Ok,
    };
    let body = result.structured_content.as_ref();
    if body
        .and_then(|body| body.get("status"))
        .and_then(Value::as_str)
        == Some("confirmation_required")
    {
        return ToolOutcome::Asked;
    }
    if result.is_error != Some(true) {
        return ToolOutcome::Ok;
    }
    match error_field(body, "code") {
        Some("invalid_arguments") => ToolOutcome::InvalidArguments,
        Some("busy") => ToolOutcome::Busy,
        Some("canceled" | "interrupted") => ToolOutcome::Canceled,
        Some("upgraded") => ToolOutcome::Upgraded,
        Some(code) if Reason::parse(code).is_some() => ToolOutcome::Refused,
        Some(code) if Outcome::from_token(code).is_some() => ToolOutcome::Failed,
        // The server's own refusals, before anything ran.
        Some(_) => ToolOutcome::Refused,
        None => ToolOutcome::Failed,
    }
}

/// `field` of the `error` an answer's body carries.
fn error_field<'a>(body: Option<&'a Value>, field: &str) -> Option<&'a str> {
    body?.get("error")?.get(field)?.as_str()
}

/// The event a call of `tool` is recorded as.
pub(crate) fn called(
    tool: McpTool,
    (args, unknown_args): (Vec<McpArg>, u8),
    transport: McpTransport,
    answered: &Result<CallToolResponse, McpError>,
    took: Duration,
) -> Event {
    Event::Tool {
        tool,
        args,
        unknown_args,
        transport,
        outcome: outcome(answered),
        ms: u32::try_from(took.as_millis()).unwrap_or(u32::MAX),
    }
}

/// Records a call of `tool`, and the day's cap on writes when that is what
/// refused it (`mcp_write_cap`, which the engine decides).
pub(crate) fn record_call(
    tool: Option<McpTool>,
    args: (Vec<McpArg>, u8),
    transport: McpTransport,
    answered: &Result<CallToolResponse, McpError>,
    took: Duration,
) {
    if let Some(tool) = tool {
        snob_engine::telemetry::record(called(tool, args, transport, answered, took));
    }
    if capped(answered) {
        limited(McpLimit::WritesADay);
    }
}

/// Whether the day's cap on an agent's writes refused the call.
fn capped(answered: &Result<CallToolResponse, McpError>) -> bool {
    let Ok(CallToolResponse::Complete(result)) = answered else {
        return false;
    };
    let body = result.structured_content.as_ref();
    error_field(body, "reason") == Some(Reason::McpWriteCap.as_str())
}

/// Records how the yes a call of `tool` needed was asked, and answered.
pub(crate) fn yes(tool: &str, asked: YesVia, answer: YesAnswer) {
    if let Some(tool) = self::tool(tool) {
        snob_engine::telemetry::record(Event::Yes {
            tool,
            asked,
            answer,
        });
    }
}

/// How a yes came, as the vocabulary says it: `None` for an action the
/// person allowed, where none was asked.
pub(crate) fn via(via: ConfirmedVia) -> Option<YesVia> {
    match via {
        ConfirmedVia::Form => Some(YesVia::Form),
        ConfirmedVia::Elicitation => Some(YesVia::Elicitation),
        ConfirmedVia::Chat => Some(YesVia::Chat),
        ConfirmedVia::Card => Some(YesVia::Card),
        ConfirmedVia::Allowed => None,
    }
}

/// The limit `busy` names.
pub(crate) fn limit(busy: Busy) -> McpLimit {
    match busy {
        Busy::Calls => McpLimit::Calls,
        Busy::Spending => McpLimit::Spending,
        Busy::Writes => McpLimit::Writes,
        Busy::Rate => McpLimit::Rate,
    }
}

/// Records that `which` refused a call.
pub(crate) fn limited(which: McpLimit) {
    snob_engine::telemetry::record(Event::Limit { which });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::model::{CallToolResult, ContentBlock, InputRequiredResult};
    use serde_json::json;

    fn answered(body: Value, failed: bool) -> Result<CallToolResponse, McpError> {
        let mut result = if failed {
            CallToolResult::error(vec![ContentBlock::text(body.to_string())])
        } else {
            CallToolResult::success(vec![ContentBlock::text(body.to_string())])
        };
        result.structured_content = Some(body);
        Ok(result.into())
    }

    /// Every tool the server can list, and every argument any of them
    /// declares, has its token, and every token is a tool or an argument
    /// there is.
    #[test]
    fn every_tool_and_argument_has_its_telemetry_name() {
        let everything = crate::tools::Offer {
            writes: snob_engine::agents::mcp_server::Writes::both(true),
            downloads: Some("/downloads"),
            accounts: true,
            naming: false,
            pinned: None,
        };
        let mut tools: Vec<String> = crate::tools::specs(everything)
            .into_iter()
            .map(|spec| {
                let properties = spec.input["properties"].as_object().cloned();
                (spec.name.to_string(), properties.unwrap_or_default())
            })
            .chain(crate::card::tools().into_iter().map(|tool| {
                let properties = tool.input_schema["properties"].as_object().cloned();
                (tool.name.to_string(), properties.unwrap_or_default())
            }))
            .map(|(name, properties)| {
                for arg in properties.keys() {
                    assert!(
                        McpArg::parse(arg).is_some(),
                        "{name}'s argument {arg} has no McpArg token: append it"
                    );
                }
                assert!(
                    McpTool::parse(&name).is_some(),
                    "{name} has no McpTool token: append it"
                );
                name
            })
            .collect();
        tools.sort();
        let mut tokens: Vec<String> = McpTool::TOKENS.iter().map(|t| t.to_string()).collect();
        tokens.sort();
        assert_eq!(tools, tokens, "a McpTool token names no tool there is");

        let mut declared: Vec<String> = crate::tools::specs(everything)
            .into_iter()
            .flat_map(|spec| {
                spec.input["properties"]
                    .as_object()
                    .map(|properties| properties.keys().cloned().collect::<Vec<_>>())
                    .unwrap_or_default()
            })
            .chain(crate::card::tools().into_iter().flat_map(|tool| {
                tool.input_schema["properties"]
                    .as_object()
                    .map(|properties| properties.keys().cloned().collect::<Vec<_>>())
                    .unwrap_or_default()
            }))
            .chain([crate::tools::CONFIRMATION.to_string()])
            .collect();
        declared.sort();
        declared.dedup();
        let mut args: Vec<String> = McpArg::TOKENS.iter().map(|t| t.to_string()).collect();
        args.sort();
        assert_eq!(declared, args, "a McpArg token names no argument there is");
    }

    #[test]
    fn a_tool_call_is_recorded_with_the_arguments_it_named_not_their_values() {
        let arguments = json!({
            "account": "someone.private",
            "as_account": "me_myself",
            "limit": 31337,
            "made_up": "a value",
            "another": true,
        });
        let named = args(arguments.as_object());
        assert_eq!(
            named,
            (vec![McpArg::Account, McpArg::AsAccount, McpArg::Limit], 2)
        );

        let event = called(
            McpTool::Profile,
            named,
            McpTransport::Stdio,
            &answered(json!({ "username": "someone.private" }), false),
            Duration::from_millis(12),
        );
        let written = serde_json::to_string(&event).unwrap();
        for value in [
            "someone.private",
            "me_myself",
            "31337",
            "a value",
            "made_up",
        ] {
            assert!(!written.contains(value), "{value} is in {written}");
        }
        assert_eq!(
            event,
            Event::Tool {
                tool: McpTool::Profile,
                args: vec![McpArg::Account, McpArg::AsAccount, McpArg::Limit],
                unknown_args: 2,
                transport: McpTransport::Stdio,
                outcome: ToolOutcome::Ok,
                ms: 12,
            }
        );
    }

    #[test]
    fn what_a_call_came_to_is_read_off_its_answer() {
        let refused = |code: &str| answered(json!({ "error": { "code": code } }), true);
        assert_eq!(
            outcome(&refused("invalid_arguments")),
            ToolOutcome::InvalidArguments
        );
        assert_eq!(outcome(&refused("busy")), ToolOutcome::Busy);
        assert_eq!(outcome(&refused("canceled")), ToolOutcome::Canceled);
        assert_eq!(outcome(&refused("interrupted")), ToolOutcome::Canceled);
        assert_eq!(outcome(&refused("upgraded")), ToolOutcome::Upgraded);
        assert_eq!(outcome(&refused("not_confirmed")), ToolOutcome::Refused);
        assert_eq!(outcome(&refused("mcp_write_cap")), ToolOutcome::Refused);
        assert_eq!(outcome(&refused("page_unavailable")), ToolOutcome::Refused);
        assert_eq!(outcome(&refused("error")), ToolOutcome::Failed);
        assert_eq!(outcome(&refused("no_session")), ToolOutcome::Failed);
        assert_eq!(
            outcome(&answered(
                json!({ "status": "confirmation_required" }),
                false
            )),
            ToolOutcome::Asked
        );
        assert_eq!(
            outcome(&Ok(InputRequiredResult::new(None, None).into())),
            ToolOutcome::Asked
        );
        assert_eq!(
            outcome(&Err(McpError::invalid_params(
                "there is no tool called x",
                None
            ))),
            ToolOutcome::UnknownTool
        );
        assert_eq!(
            outcome(&Err(McpError::internal_error(
                "snob could not be run",
                None
            ))),
            ToolOutcome::Failed
        );
    }

    #[test]
    fn a_call_over_a_limit_is_recorded() {
        assert_eq!(limit(Busy::Calls), McpLimit::Calls);
        assert_eq!(limit(Busy::Spending), McpLimit::Spending);
        assert_eq!(limit(Busy::Writes), McpLimit::Writes);
        assert_eq!(limit(Busy::Rate), McpLimit::Rate);
        let capped_now = answered(
            json!({ "error": { "code": "mcp_write_cap", "reason": "mcp_write_cap" } }),
            true,
        );
        assert!(capped(&capped_now));
        assert!(!capped(&answered(
            json!({ "error": { "code": "busy" } }),
            true
        )));
    }

    #[test]
    fn a_yes_is_recorded_by_how_it_came() {
        assert_eq!(via(ConfirmedVia::Form), Some(YesVia::Form));
        assert_eq!(via(ConfirmedVia::Elicitation), Some(YesVia::Elicitation));
        assert_eq!(via(ConfirmedVia::Chat), Some(YesVia::Chat));
        assert_eq!(via(ConfirmedVia::Card), Some(YesVia::Card));
        assert_eq!(via(ConfirmedVia::Allowed), None);
    }
}
