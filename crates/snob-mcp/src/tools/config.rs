//! How the configuration tools are told to a client: `snob_config`, what snob
//! is set to do, and `snob_config_change`, which changes one area of it. They
//! run as use cases (`cases/config/`). **What snob is set to do is not how
//! things stand**, which is `snob_status`'s.

use serde_json::{Value, json};
use snob_core::flags::Flag;
use snob_engine::agents::mcp_acts::MOST_WRITES_A_DAY;

use super::{Spec, confirmation};

/// The areas a change names, one a call.
pub const AREAS: [&str; 4] = ["mcp", "flags", "recording", "app"];

pub fn specs() -> [Spec; 2] {
    [
        Spec {
            name: "snob_config",
            title: "What snob is set to do",
            description: "What snob is set to do, not how things stand (snob_status). \
                          Sends nothing.",
            input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            read_only: true,
            destructive: false,
            idempotent: true,
            open_world: false,
        },
        Spec {
            name: "snob_config_change",
            title: "Change what snob is set to do",
            description: "Changes one area of snob_config. Letting agents do more, and \
                          flags or recording, needs the person's yes.",
            input: json!({
                "type": "object",
                "properties": {
                    "mcp": {
                        "type": "object",
                        "description": "The MCP server's settings to change, each left out \
                                        as it is. A server reads them when it starts: the \
                                        answer says so.",
                        "properties": {
                            "allow_writes": {
                                "type": "boolean",
                                "description": "Follows, unfollows and likes together; \
                                                allow_follows and allow_likes beside it win."
                            },
                            "allow_follows": {
                                "type": "boolean",
                                "description": "Follow and unfollow, each after a yes."
                            },
                            "allow_likes": {
                                "type": "boolean",
                                "description": "A reel's like and taking it back, each after \
                                                a yes."
                            },
                            "permissions": {
                                "type": "object",
                                "description": "What agents may do, action by action: ask \
                                                (a yes each time), allow (no yes, still in \
                                                the day's cap) or block. Allowing more \
                                                needs the person's yes.",
                                "propertyNames": {
                                    "enum": ["like_post", "like_story", "like_reel", "save",
                                             "repost", "undo_repost", "follow", "unfollow",
                                             "withdraw", "incognito_off"]
                                },
                                "additionalProperties": {
                                    "enum": ["ask", "allow", "block"]
                                }
                            },
                            "max_writes_per_day": {
                                "type": ["integer", "null"],
                                "minimum": 1,
                                "maximum": MOST_WRITES_A_DAY,
                                "description": "The writes agents may make in any 24 hours; \
                                                null is the default."
                            },
                            "confirm_in_chat": {
                                "type": ["string", "null"],
                                "enum": ["none", "lists", "all", null],
                                "description": "What a yes relayed from the chat may \
                                                confirm, for a client that cannot show a \
                                                form; null is each transport's own."
                            },
                            "any_account": {
                                "type": "boolean",
                                "description": "A call may name the account it acts as, \
                                                and the tools that manage accounts are \
                                                offered."
                            },
                            "card": {
                                "type": "boolean",
                                "description": "Whether a client that draws MCP Apps is \
                                                shown the card a write's yes is asked on."
                            },
                            "expose": accounts_property("Accounts agents may reach again"),
                            "hide": accounts_property("Accounts agents may no longer reach"),
                        },
                        "minProperties": 1,
                        "additionalProperties": false
                    },
                    "flags": {
                        "type": "object",
                        "description": "Development flags turned on, off, or back to what \
                                        this build ships.",
                        "properties": {
                            "turn": {
                                "type": "string",
                                "enum": ["on", "off", "reset"]
                            },
                            "ids": {
                                "type": "array",
                                "items": { "type": "string", "enum": flag_ids() },
                                "uniqueItems": true,
                                "description": "The flags; with reset, every flag when left \
                                                out."
                            }
                        },
                        "required": ["turn"],
                        "additionalProperties": false
                    },
                    "recording": {
                        "type": "string",
                        "enum": ["on", "off"],
                        "description": "Whether snob records its own use on this computer."
                    },
                    "app": {
                        "type": "object",
                        "description": "The desktop app's settings to change, each left out as \
                                        it is; taken only where the app is installed.",
                        "properties": {
                            "theme": {
                                "type": "string",
                                "enum": ["system", "light", "dark"]
                            },
                            "language": {
                                "type": ["string", "null"],
                                "enum": app_languages(),
                                "description": "The language the app speaks; null is the \
                                                system's."
                            },
                            "keep_in_tray": {
                                "type": "boolean",
                                "description": "Closing the window leaves the app running in \
                                                the notification area."
                            },
                            "start_with_system": {
                                "type": "boolean",
                                "description": "The app starts, hidden, at the person's \
                                                sign-in; after a yes."
                            },
                            "diagnostics": {
                                "type": "string",
                                "enum": ["stats", "failures", "full"],
                                "description": "How much the diagnostic data the person hands \
                                                over holds; more after a yes."
                            },
                            "incognito": {
                                "type": "boolean",
                                "description": "On, as it ships, the desktop app tells nobody \
                                                the person saw their story; off, it marks each \
                                                story of Home's tray it shows as seen, as \
                                                Instagram's app does. It changes only what the \
                                                desktop app sends: the command line and these \
                                                tools never mark anything as seen, whatever it \
                                                says."
                            }
                        },
                        "minProperties": 1,
                        "additionalProperties": false
                    },
                    "confirmation": confirmation()
                },
                "additionalProperties": false
            }),
            read_only: false,
            destructive: false,
            idempotent: true,
            open_world: false,
        },
    ]
}

fn accounts_property(what: &str) -> Value {
    json!({
        "type": "array",
        "items": { "type": "string" },
        "minItems": 1,
        "maxItems": 20,
        "uniqueItems": true,
        "description": format!(
            "{what}, each by username or pk; taken only by a server that manages the \
             accounts signed in here."
        )
    })
}

/// The languages the app speaks, and null for the system's.
fn app_languages() -> Value {
    snob_core::doc::app::LANGUAGES
        .into_iter()
        .map(Value::from)
        .chain(std::iter::once(Value::Null))
        .collect()
}

/// Every flag this build knows, by id.
pub fn flag_ids() -> Vec<&'static str> {
    Flag::ALL.into_iter().map(Flag::id).collect()
}
