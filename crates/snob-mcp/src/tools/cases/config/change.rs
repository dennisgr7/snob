//! `snob_config_change`: one area of what snob is set to do, changed by the
//! use case that keeps it, which asks an agent's yes for what loosens
//! (docs/mcp.md, "Configuration"). The answer is the area as `snob_config`
//! shows it, and when the change applies.

use serde_json::{Map, Value};
use snob_core::Pk;
use snob_core::doc::mcp::{AgentAction, ChatYes, Permission};
use snob_core::flags::Flag;
use snob_engine::agents::mcp_server::Change;
use snob_engine::api::{self, Ahead, Call, Engine, Failure, Run, Spec, Who};

use crate::answer::Answer;
use crate::answer::document::Shape;
use crate::tools::case::{self, Case};
use crate::tools::cases::{Found, Listed};
use crate::tools::config::AREAS;
use crate::tools::{Offer, ToolAction, Unplannable, acting_name, echoed, no_more};

/// It answers with its own object, and a person is asked every time.
pub const LISTED: Listed = Listed::NOTHING.needing_a_person();

/// Which area a change is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Area {
    Mcp,
    Flags,
    Recording,
    App,
}

impl Area {
    fn key(self) -> &'static str {
        match self {
            Self::Mcp => "mcp",
            Self::Flags => "flags",
            Self::Recording => "recording",
            Self::App => "app",
        }
    }

    /// When a change of it reaches this server, and what to tell.
    fn applies(self) -> (&'static str, &'static str) {
        match self {
            Self::Mcp => (
                "next_start",
                "kept; a server reads its settings when it starts, so this one goes on with \
                 what it started with until its client starts it again, but for the accounts \
                 hidden from agents and what agents may do, which every call follows from now \
                 on",
            ),
            Self::Flags | Self::Recording => (
                "now",
                "kept; this server follows it now, and the app and any other snob running \
                 follow it when they start again",
            ),
            Self::App => (
                "next_start",
                "kept; the app reads its look and language when it starts, and follows the \
                 rest as it runs; starting with the system counts from the next sign-in",
            ),
        }
    }
}

pub fn planned(args: &Map<String, Value>, offer: Offer<'_>) -> Result<Found, Unplannable> {
    no_more(args, &["mcp", "flags", "recording", "app", "confirmation"])?;
    let named: Vec<&str> = AREAS
        .into_iter()
        .filter(|area| args.get(*area).is_some_and(|given| !given.is_null()))
        .collect();
    let [area] = named[..] else {
        return Err(Unplannable::Invalid(format!(
            "name one of {} a call",
            AREAS.join(", ")
        )));
    };
    let (area, found) = match area {
        "mcp" => (Area::Mcp, mcp(&args["mcp"], offer)?),
        "flags" => (Area::Flags, flags(&args["flags"])?),
        "app" => (Area::App, app(&args["app"])?),
        _ => (Area::Recording, recording(&args["recording"])?),
    };
    let (ToolAction::Case(inner), plan) = found else {
        unreachable!("a use case is planned as one");
    };
    Ok((
        ToolAction::Case(Box::new(Changing {
            case: inner,
            area,
            accounts: offer.accounts || offer.naming,
        })),
        plan,
    ))
}

fn mcp(given: &Value, offer: Offer<'_>) -> Result<Found, String> {
    let Value::Object(given) = given else {
        return Err("mcp is an object of the settings to change".into());
    };
    no_more(
        given,
        &[
            "allow_writes",
            "allow_follows",
            "allow_likes",
            "max_writes_per_day",
            "confirm_in_chat",
            "any_account",
            "card",
            "expose",
            "hide",
            "permissions",
        ],
    )?;
    if given.is_empty() {
        return Err("mcp names no setting to change".into());
    }
    let flag = |key: &str| -> Result<Option<bool>, String> {
        match given.get(key) {
            None => Ok(None),
            Some(Value::Bool(on)) => Ok(Some(*on)),
            Some(other) => Err(format!("{key} is true or false, not {}", echoed(other))),
        }
    };
    let accounts = |key: &str| -> Result<Vec<String>, String> {
        let Some(named) = given.get(key) else {
            return Ok(Vec::new());
        };
        if !offer.accounts {
            return Err(format!(
                "{key} is taken only by a server that manages the accounts signed in here"
            ));
        }
        let Value::Array(named) = named else {
            return Err(format!("{key} is a list of usernames or pks"));
        };
        named
            .iter()
            .map(|one| {
                one.as_str()
                    .and_then(acting_name)
                    .ok_or_else(|| format!("{} is not a username or a pk", echoed(one)))
            })
            .collect()
    };
    let change = Change {
        allow_writes: flag("allow_writes")?,
        allow_follows: flag("allow_follows")?,
        allow_likes: flag("allow_likes")?,
        max_writes_per_day: match given.get("max_writes_per_day") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(writes) => Some(Some(
                writes
                    .as_u64()
                    .and_then(|writes| u32::try_from(writes).ok())
                    .ok_or_else(|| {
                        format!(
                            "max_writes_per_day is a whole number or null, not {}",
                            echoed(writes)
                        )
                    })?,
            )),
        },
        confirm_in_chat: match given.get("confirm_in_chat") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(what)) => Some(Some(match what.as_str() {
                "none" => ChatYes::None,
                "lists" => ChatYes::Lists,
                "all" => ChatYes::All,
                _ => return Err("confirm_in_chat is none, lists, all or null".into()),
            })),
            Some(_) => return Err("confirm_in_chat is none, lists, all or null".into()),
        },
        any_account: flag("any_account")?,
        card: flag("card")?,
        expose: accounts("expose")?,
        hide: accounts("hide")?,
        permissions: match given.get("permissions") {
            None => Vec::new(),
            Some(Value::Object(states)) => states
                .iter()
                .map(|(action, state)| {
                    let action = AgentAction::parse(action).ok_or_else(|| {
                        format!(
                            "{} is no action an agent takes",
                            echoed(&Value::from(action.as_str()))
                        )
                    })?;
                    let state = state
                        .as_str()
                        .and_then(Permission::parse)
                        .filter(|state| action.states().contains(state))
                        .ok_or_else(|| {
                            format!(
                                "{} is one of {}",
                                action.as_str(),
                                action
                                    .states()
                                    .iter()
                                    .map(|state| state.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        })?;
                    Ok((action, state))
                })
                .collect::<Result<_, String>>()?,
            Some(_) => return Err("permissions is an object of actions and states".into()),
        },
        ..Change::default()
    };
    Ok(case::new::<api::mcp::Settings>(
        api::mcp::settings::Request::Change(change),
        Shape::Whole,
    ))
}

fn flags(given: &Value) -> Result<Found, String> {
    let Value::Object(given) = given else {
        return Err("flags is an object: turn, and the ids".into());
    };
    no_more(given, &["turn", "ids"])?;
    let ids = match given.get("ids") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(ids)) => ids
            .iter()
            .map(|id| {
                id.as_str().and_then(Flag::parse).ok_or_else(|| {
                    format!(
                        "{} is not a flag of this build; it knows {}",
                        echoed(id),
                        crate::tools::config::flag_ids().join(", ")
                    )
                })
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("ids is a list of flags".into()),
    };
    let request = match given.get("turn").and_then(Value::as_str) {
        Some("reset") => api::flags::change::Request::Reset(ids),
        Some(_) if ids.is_empty() => return Err("name the flags to turn on or off".into()),
        Some("on") => api::flags::change::Request::TurnOn(ids),
        Some("off") => api::flags::change::Request::TurnOff(ids),
        _ => return Err("turn is on, off or reset".into()),
    };
    Ok(case::new::<api::flags::FlagChange>(request, Shape::Whole))
}

fn app(given: &Value) -> Result<Found, String> {
    use snob_core::doc::app::{LANGUAGES, Theme};
    use snob_core::telemetry::Depth;

    let Value::Object(given) = given else {
        return Err("app is an object of the settings to change".into());
    };
    no_more(
        given,
        &[
            "theme",
            "language",
            "keep_in_tray",
            "start_with_system",
            "diagnostics",
            "incognito",
        ],
    )?;
    if given.is_empty() {
        return Err("app names no setting to change".into());
    }
    let flag = |key: &str| -> Result<Option<bool>, String> {
        match given.get(key) {
            None => Ok(None),
            Some(Value::Bool(on)) => Ok(Some(*on)),
            Some(other) => Err(format!("{key} is true or false, not {}", echoed(other))),
        }
    };
    let change = api::app::settings::Change {
        theme: match given.get("theme") {
            None => None,
            Some(theme) => Some(
                theme
                    .as_str()
                    .and_then(Theme::parse)
                    .ok_or("theme is system, light or dark")?,
            ),
        },
        language: match given.get("language") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(tag)) if LANGUAGES.contains(&tag.as_str()) => {
                Some(Some(tag.clone()))
            }
            Some(_) => {
                return Err(format!(
                    "language is one of {}, or null for the system's",
                    LANGUAGES.join(", ")
                ));
            }
        },
        keep_in_tray: flag("keep_in_tray")?,
        start_with_system: flag("start_with_system")?,
        diagnostics: match given.get("diagnostics") {
            None => None,
            Some(depth) => Some(
                depth
                    .as_str()
                    .and_then(Depth::parse)
                    .ok_or("diagnostics is stats, failures or full")?,
            ),
        },
        incognito: flag("incognito")?,
    };
    Ok(case::new::<api::app::Settings>(
        api::app::settings::Request::Change(change),
        Shape::Whole,
    ))
}

fn recording(given: &Value) -> Result<Found, String> {
    let request = match given.as_str() {
        Some("on") => api::telemetry::settings::Request::TurnOn,
        Some("off") => api::telemetry::settings::Request::TurnOff,
        _ => return Err("recording is on or off".into()),
    };
    Ok(case::new::<api::telemetry::Settings>(request, Shape::Whole))
}

/// A change, as the account the server resolves: the one its yes is bound
/// to and its act recorded under, nobody when none is chosen.
#[derive(Debug, Clone)]
struct Changing {
    case: Box<dyn Case>,
    area: Area,
    accounts: bool,
}

impl Case for Changing {
    fn spec(&self) -> &'static Spec {
        self.case.spec()
    }

    fn who(&self, given: Who) -> Who {
        match self.case.who(given) {
            Who::Active | Who::Nobody => Who::ActiveIfChosen,
            other => other,
        }
    }

    fn binding(&self, tool: &str, pk: Option<Pk>) -> String {
        self.case.binding(tool, pk)
    }

    fn ahead(&self, engine: &Engine, call: &Call) -> Result<Ahead<Answer>, Failure> {
        self.case.ahead(engine, call)
    }

    fn run(self: Box<Self>, engine: Engine, call: Call) -> Run<Answer> {
        let Self {
            case,
            area,
            accounts,
        } = *self;
        Box::pin(async move {
            let mut told = case.run(engine, call).await?;
            let view = match area {
                Area::Mcp => super::mcp_view(told.body, accounts),
                Area::Flags | Area::App => told.body,
                Area::Recording => super::recording_view(&told.body),
            };
            let (applies, note) = area.applies();
            let mut changed = Map::new();
            changed.insert(area.key().into(), view);
            changed.insert("applies".into(), applies.into());
            changed.insert("note".into(), note.into());
            told.body = Value::Object(changed);
            Ok(told)
        })
    }

    fn clone_box(&self) -> Box<dyn Case> {
        Box::new(self.clone())
    }
}
