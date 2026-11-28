//! Account, session, and status tools: `snob_status`, `snob_whoami`,
//! `snob_accounts`, `snob_account_use`, `snob_logout`, `snob_logout_all`,
//! `snob_purge`.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde_json::{Map, Value, json};
use snob_core::Epoch;
use snob_core::model::printable;
use snob_engine::automation::jobs::{self, show};
use snob_engine::browser::owner;
use snob_engine::runtime::account::{
    self, AccountRow, Registry, Unresolved, resolve_if_any, use_account,
};
use snob_engine::runtime::app::{self, Viewer};
use snob_engine::runtime::budget::BucketState;
use snob_engine::runtime::exit::{self, ExitCode, ExitError};
use snob_engine::runtime::host::Notices;
use snob_engine::runtime::ig::IgClient;
use snob_engine::runtime::logout::{self, Left, Who};
use snob_engine::runtime::purge;
use snob_engine::runtime::sentences;
use snob_engine::runtime::status::{self, Sections, Snapshot, Status};

use crate::answer::{self, Answer};
use crate::front::{McpFront, ServerEnv};

use super::{
    About, Offer, Plan, Question, Run, Spec, Spends, acting_name, confirmation, echoed, flag,
    no_more,
};

#[derive(Debug, Clone)]
pub enum AccountCall {
    Status,
    Whoami { offline: bool },
    Accounts,
    AccountUse { target: String },
    Logout { target: String },
    LogoutAll,
    Purge { target: Option<String> },
}

pub fn core_specs() -> Vec<Spec> {
    vec![
        Spec {
            name: "snob_status",
            title: "Session, budget and cooldown",
            description: "What snob knows without asking Instagram anything: whether a session \
                          is stored, how much of today's request budget is left, whether the \
                          account is cooling down after a push-back and until when, how long \
                          Instagram's answers have been taking, and which lists are stored and \
                          how old they are. Sends no request. Call it \
                          before anything that walks a list.",
            input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            read_only: true,
            destructive: false,
            idempotent: true,
            open_world: false,
        },
        Spec {
            name: "snob_whoami",
            title: "Whether the session still works",
            description: "Whose session is stored here and whether Instagram still takes it: \
                          the account (pk and username), where the session came from, when it \
                          was stored and last checked, and alive, which is true when \
                          Instagram answered the check, false when it refused the session, \
                          and null when nothing was checked (not_checked says why: offline, \
                          cooldown, or signed_out). One request to Instagram, none in a \
                          cooldown or with offline, which answers from what is stored. A \
                          session that no longer works comes back as an answer with alive \
                          false and an error, not as a failure: the person signs in again with \
                          \"snob login\" in their own terminal, which you cannot do for them. \
                          Call it before a long walk when snob_status says a session is stored \
                          but nothing has used it for a while.",
            input: json!({
                "type": "object",
                "properties": {
                    "offline": {
                        "type": "boolean",
                        "default": false,
                        "description": "Do not ask Instagram: say only what is stored. Sends \
                                        nothing."
                    }
                },
                "additionalProperties": false
            }),
            read_only: true,
            destructive: false,
            idempotent: true,
            open_world: true,
        },
    ]
}

pub fn logout_spec() -> Spec {
    Spec {
        name: "snob_logout",
        title: "Sign an account out of snob",
        description: "Signs one account out of snob on this machine, only after a yes from \
                      the person for that one call: the client asks, or the call comes back \
                      with status confirmation_required and a question to put to them, word \
                      for word. snob deletes the account's stored session and its browser \
                      profile and stops its running walks; what it stored of the account's \
                      lists stays. Nothing is closed on Instagram's side, where the session \
                      stays active until the person ends it under \"Active sessions\" in the \
                      app. After it, nothing can act as the account until the person signs \
                      in again with \"snob login\" in their own terminal, which you cannot \
                      do for them. Name the account: snob_status says which one is signed \
                      in. A server not started for any account signs out only the one it \
                      acts as, and refuses another with not_this_account.",
        input: json!({
            "type": "object",
            "properties": {
                "account": {
                    "type": "string",
                    "description": "The account to sign out, by username or pk."
                },
                "confirmation": confirmation()
            },
            "required": ["account"],
            "additionalProperties": false
        }),
        read_only: false,
        destructive: true,
        idempotent: true,
        // It changes what is on this machine, and reaches nobody.
        open_world: false,
    }
}

pub fn accounts_list_spec() -> Spec {
    Spec {
        name: "snob_accounts",
        title: "The accounts signed in here",
        description: "The accounts signed in to snob on this machine: each one's pk and \
                      username, whether it is the active one (the one a call acts as \
                      when it names none), whether a session is stored for it (session: \
                      null means it was signed out and can act as nobody until the \
                      person signs in again), and when it was last used. Sends nothing. \
                      Pass a username or a pk from here as as_account on any other \
                      tool to act as that account for that call; nothing here changes \
                      which one is active.",
        input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: false,
    }
}

/// The tools that change which accounts are here ([`super::ACCOUNT_TOOLS`]).
pub fn account_specs() -> [Spec; 3] {
    [
        Spec {
            name: "snob_account_use",
            title: "Make another account the active one",
            description: "Makes one of the accounts signed in here the active one: the \
                          account every later call that names none acts as, here and in the \
                          person's own terminal. Only after a yes from the person for that \
                          one call: the client asks, or the call comes back with status \
                          confirmation_required and a question to put to them, word for \
                          word. Sends nothing to Instagram. snob_accounts lists the accounts; \
                          to act as one for a single call, pass as_account instead.",
            input: json!({
                "type": "object",
                "properties": {
                    "account": {
                        "type": "string",
                        "description": "The account to make active, by username or pk, as \
                                        snob_accounts lists it."
                    },
                    "confirmation": confirmation()
                },
                "required": ["account"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: false,
            idempotent: true,
            open_world: false,
        },
        Spec {
            name: "snob_logout_all",
            title: "Sign every account out of snob",
            description: "Signs every account out of snob on this machine, as snob_logout \
                          does one: their stored sessions and browser profiles are deleted \
                          and their running walks stopped; what was stored of their lists \
                          stays. Only after a yes from the person for that one call: the \
                          client asks, or the call comes back with status \
                          confirmation_required and a question to put to them, word for \
                          word. Nothing is closed on Instagram's side. After it, nothing can \
                          act as any account until the person signs in again with \"snob \
                          login\" in their own terminal, which you cannot do for them.",
            input: json!({
                "type": "object",
                "properties": { "confirmation": confirmation() },
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: false,
        },
        Spec {
            name: "snob_purge",
            title: "Delete what snob keeps on this machine",
            description: "Deletes what snob keeps on this machine: with account, that \
                          account's session, stored lists, jobs and browser profile; without, \
                          everything, every account's, the settings, the monitor's \
                          configuration and secrets, and the MCP key, which may end what this \
                          server accepts. Only the program stays. It cannot be undone. Only \
                          after a yes from the person for that one call: the client asks, or \
                          the call comes back with status confirmation_required and a \
                          question to put to them, word for word. Sends nothing to \
                          Instagram, where sessions stay active until the person ends them.",
            input: json!({
                "type": "object",
                "properties": {
                    "account": {
                        "type": "string",
                        "description": "The one account whose data to delete, by username \
                                        or pk. Leave it out to delete everything."
                    },
                    "confirmation": confirmation()
                },
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: false,
        },
    ]
}

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Result<Option<(AccountCall, Plan)>, super::Unplannable> {
    match name {
        "snob_status" => {
            no_more(args, &[])?;
            Ok(Some((
                AccountCall::Status,
                Plan {
                    args: vec!["status".into(), "--json".into()],
                    ask: None,
                    answers: &[ExitCode::Ok, ExitCode::NoSession, ExitCode::RateLimited],
                    spends: Spends::Nothing,
                    page: None,
                    run: Run::Inline,
                    acting_as: None,
                    records: true,
                },
            )))
        }
        "snob_whoami" => {
            no_more(args, &["offline"])?;
            let offline = flag(args, "offline")?;
            let mut command = vec!["whoami".to_string(), "--json".into()];
            command.extend(offline.then(|| "--offline".to_string()));
            Ok(Some((
                AccountCall::Whoami { offline },
                Plan {
                    args: command,
                    ask: None,
                    answers: &[
                        ExitCode::Ok,
                        ExitCode::NoSession,
                        ExitCode::Challenge,
                        ExitCode::RateLimited,
                    ],
                    spends: if offline {
                        Spends::Nothing
                    } else {
                        Spends::Reads
                    },
                    page: None,
                    run: Run::Inline,
                    acting_as: None,
                    records: true,
                },
            )))
        }
        "snob_accounts" => {
            if !offer.accounts {
                return Err(super::Unplannable::NoSuchTool(name.into()));
            }
            no_more(args, &[])?;
            Ok(Some((
                AccountCall::Accounts,
                Plan {
                    args: vec!["account".into(), "list".into(), "--json".into()],
                    ask: None,
                    answers: &[ExitCode::Ok],
                    spends: Spends::Nothing,
                    page: None,
                    run: Run::Inline,
                    acting_as: None,
                    records: false,
                },
            )))
        }
        "snob_logout" => {
            let (call, plan) = parse_logout(args, offer)?;
            Ok(Some((call, plan)))
        }
        "snob_account_use" | "snob_logout_all" | "snob_purge" => {
            if !offer.accounts {
                return Err(super::Unplannable::NoSuchTool(name.into()));
            }
            let (call, plan) = parse_account_change(name, args)?;
            Ok(Some((call, plan)))
        }
        _ => Ok(None),
    }
}

fn parse_account_change(
    name: &str,
    args: &Map<String, Value>,
) -> Result<(AccountCall, Plan), String> {
    let named = |required: bool| -> Result<Option<String>, String> {
        match args.get("account") {
            None | Some(Value::Null) if required => Err("\"account\" is required".into()),
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(given)) => acting_name(given)
                .map(Some)
                .ok_or_else(|| "account is a username or a pk, as snob_accounts lists it".into()),
            Some(other) => Err(format!(
                "account {} is not a username or a pk",
                echoed(other)
            )),
        }
    };
    let (call, cmd, text, acting_as) = match name {
        "snob_account_use" => {
            no_more(args, &["account"])?;
            let account = named(true)?.expect("required");
            (
                AccountCall::AccountUse {
                    target: account.clone(),
                },
                vec!["account".to_string(), "use".into(), account.clone()],
                format!(
                    "Make {account} the active account of snob on this computer? Every later \
                     call that names no account, here and in the terminal, acts as it."
                ),
                None,
            )
        }
        "snob_logout_all" => {
            no_more(args, &[])?;
            (
                AccountCall::LogoutAll,
                vec!["logout".to_string(), "--all".into()],
                "Sign every account out of snob on this computer? Their stored sessions and \
                 browser profiles are deleted and their running walks stopped; signing in \
                 again is done with \"snob login\" in a terminal."
                    .to_string(),
                None,
            )
        }
        _ => {
            no_more(args, &["account"])?;
            let account = named(false)?;
            let text = match &account {
                Some(account) => format!(
                    "Delete everything snob keeps on this computer of the account {account}: \
                     its session, its stored lists, its jobs and its browser profile? It \
                     cannot be undone."
                ),
                None => "Delete everything snob keeps on this computer: every account's \
                         session, stored lists, jobs and browser profile, the settings, the \
                         monitor's configuration and secrets, and the MCP key? It cannot be \
                         undone."
                    .to_string(),
            };
            (
                AccountCall::Purge {
                    target: account.clone(),
                },
                vec!["purge".to_string(), "--yes".into()],
                text,
                account,
            )
        }
    };
    Ok((
        call,
        Plan {
            args: cmd,
            ask: Some(Question {
                text,
                about: About::Accounts,
            }),
            answers: &[ExitCode::Ok],
            spends: Spends::Nothing,
            page: None,
            run: Run::Inline,
            acting_as,
            records: false,
        },
    ))
}

fn parse_logout(
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Result<(AccountCall, Plan), String> {
    no_more(args, &["account"])?;
    let account = match args.get("account") {
        None | Some(Value::Null) => return Err("\"account\" is required".into()),
        Some(Value::String(given)) => acting_name(given).ok_or_else(|| {
            "account is the username or the pk of the account to sign out".to_string()
        })?,
        Some(other) => {
            return Err(format!(
                "account {} is not a username or a pk",
                echoed(other)
            ));
        }
    };
    let acting_as = match offer.pinned {
        Some(pinned) if pinned == account => None,
        Some(pinned) => {
            return Err(format!(
                "this server was started for the account {pinned} and signs out no other"
            ));
        }
        None if offer.accounts => Some(account.clone()),
        None => None,
    };
    Ok((
        AccountCall::Logout {
            target: account.clone(),
        },
        Plan {
            args: vec!["logout".into(), account.clone()],
            ask: Some(Question {
                text: format!(
                    "Sign the account {account} out of snob on this computer? Its stored session \
                     and browser profile are deleted and its running walks stopped; signing in \
                     again is done with \"snob login\" in a terminal."
                ),
                about: About::SignOut,
            }),
            answers: &[ExitCode::Ok],
            spends: Spends::Nothing,
            page: None,
            run: Run::Inline,
            acting_as,
            records: false,
        },
    ))
}

pub async fn execute(
    call: AccountCall,
    env: &ServerEnv,
    acting_account: Option<&str>,
    pinned: Option<&str>,
    front: &McpFront,
    max_wait: Duration,
) -> Result<Answer> {
    match call {
        AccountCall::Status => run_status(env, acting_account),
        AccountCall::Whoami { offline } => {
            run_whoami(offline, env, acting_account, front, max_wait).await
        }
        AccountCall::Accounts => run_accounts(env, pinned),
        AccountCall::AccountUse { target } => run_account_use(env, &target),
        AccountCall::Logout { target } => Ok(said_left(
            run_logout_one(env, &target, acting_account).await,
            front,
        )),
        AccountCall::LogoutAll => Ok(said_left(run_logout_all(env).await, front)),
        AccountCall::Purge { target } => {
            Ok(said_left(run_purge(env, target.as_deref()).await, front))
        }
    }
}

/// A sign-out's or a purge's answer, failed or not, with what the engine
/// warned of while it went: what could not be removed and why, a job that
/// did not stop in time. **The agent is told what was left behind**, as the
/// person at the terminal is.
fn said_left(outcome: Result<Answer>, front: &McpFront) -> Answer {
    let told = outcome.unwrap_or_else(|error| answer::from_error(&error, &[], None));
    answer::with_warnings(told, &front.notices.warnings())
}

fn resolve_viewer(env: &ServerEnv, acting_account: Option<&str>) -> Result<Option<Viewer>> {
    let registry = Registry::load(&env.paths)?;
    resolve_if_any(acting_account, None, &registry)
}

fn run_status(env: &ServerEnv, acting_account: Option<&str>) -> Result<Answer> {
    let viewer = resolve_viewer(env, acting_account)?;
    let account = viewer.as_ref().map(|v| env.paths.account(v.pk));
    let sections = Sections::all();
    // Every section, and so whether an update waits, as `snob status --json`
    // says it when no section is named.
    let read = status::read(
        &env.secrets,
        &env.paths,
        account.as_ref(),
        sections,
        true,
        env.isolated,
    )?;
    let viewer_json = viewer.as_ref().map(Viewer::json).unwrap_or(Value::Null);
    match read {
        Status::NoSession { why, update } => {
            let mut out = serde_json::Map::new();
            for key in sections.names() {
                out.insert(key.into(), Value::Null);
            }
            out.insert(
                "error".into(),
                json!({
                    "code": ExitCode::NoSession.as_str(),
                    "message": why,
                }),
            );
            out.insert("viewer".into(), viewer_json);
            if let Some(update) = update {
                out.insert("update".into(), update);
            }
            Ok(answer::status_result(
                Value::Object(out),
                ExitCode::NoSession,
            ))
        }
        Status::Ready(snapshot) => {
            let exit = if snapshot.held.is_some() {
                ExitCode::RateLimited
            } else {
                ExitCode::Ok
            };
            let mut doc = status_json(&snapshot);
            if let Some(obj) = doc.as_object_mut() {
                obj.insert("viewer".into(), viewer_json);
                if let Some(update) = snapshot.update {
                    obj.insert("update".into(), update);
                }
            }
            Ok(answer::status_result(doc, exit))
        }
    }
}

fn status_json(snapshot: &Snapshot) -> Value {
    let mut out = serde_json::Map::new();
    if snapshot.sections.session {
        out.insert(
            "session".into(),
            json!({
                "pk": snapshot.session.ds_user_id,
                "username": snapshot.session.username,
                "origin": snapshot.session.origin.as_str(),
                "storage": snapshot.storage,
                "created_at": snapshot.session.created_at,
                "validated_at": snapshot.session.validated_at,
            }),
        );
    }
    if snapshot.sections.budget {
        let b = &snapshot.budget;
        let bucket = |s: &BucketState| {
            json!({
                "left": s.left,
                "most": s.most,
                "free_at": s.free_at.to_epoch_not_before(),
            })
        };
        out.insert(
            "budget".into(),
            json!({
                "requests_now": b.requests_now(),
                "next_request_at": b.next_request_at().to_epoch_not_before(),
                "pace": bucket(&b.pace),
                "day": bucket(&b.daily),
                "writes": bucket(&b.writes),
                "next_write_at": b.next_write_at.to_epoch_not_before(),
                "accounts_read": b.accounts_read,
                "accounts_ceiling": b.accounts_ceiling,
                "accounts_left": b.accounts_left(),
            }),
        );
    }
    if snapshot.sections.answers {
        let day = &snapshot.answered.day;
        let ms = |wait: Option<Duration>| wait.map(|w| w.as_millis() as u64);
        out.insert(
            "answers".into(),
            json!({
                "count": day.answers,
                "refused": day.refused,
                "median_ms": ms(day.median),
                "p95_ms": ms(day.p95),
                "slowest_ms": ms(day.slowest),
                "via": day.via.map(snob_core::budget::Via::as_str),
                "load": day.load.as_ref().map(|(value, at)| json!({
                    "value": printable(value),
                    "at": at.to_epoch(),
                })),
                "slowing_ms": ms(snapshot.answered.slowing),
            }),
        );
    }
    if snapshot.sections.cooldown {
        let last = snapshot.budget.last_cooldown.as_ref().map(|c| {
            json!({
                "until": c.until.to_epoch_not_before(),
                "set_at": c.set_at.to_epoch(),
                "reason": c.reason,
                "strikes": c.strikes,
                "escalates_until": c.escalates_until().to_epoch_not_before(),
            })
        });
        let brake = snapshot
            .budget
            .brake
            .as_ref()
            .map(|b| json!({ "until": b.until.to_epoch_not_before(), "accounts": b.accounts }));
        out.insert(
            "cooldown".into(),
            json!({
                "active": snapshot.held.is_some(),
                "until": snapshot.held.map(snob_core::EpochMs::to_epoch_not_before),
                "last": last,
                "brake": brake,
            }),
        );
    }
    if snapshot.sections.lists {
        let mut lists = serde_json::Map::new();
        for list in &snapshot.lists {
            lists.insert(
                list.kind.as_str().into(),
                json!({
                    "taken_at": list.latest.as_ref().and_then(|s| s.taken_at),
                    "members": list.latest.as_ref().map(|s| s.member_count),
                    "declared": list.latest.as_ref().and_then(|s| s.declared_count),
                    "resumable": list.resumable,
                    "counter": list.counter,
                    "polled_at": list.polled_at,
                }),
            );
        }
        out.insert("lists".into(), Value::Object(lists));
    }
    if snapshot.sections.watch {
        let runs: Vec<Value> = snapshot
            .runs
            .iter()
            .map(|(run, name)| {
                json!({
                    "pk": run.account_pk,
                    "username": name.as_deref().map(printable),
                    "at": run.started_at,
                    "outcome": run.outcome.as_ref().map(|o| o.as_str()),
                    "requests": run.requests,
                    "changes": run.changes,
                })
            })
            .collect();
        out.insert("watch".into(), json!({ "last_runs": runs }));
    }
    if snapshot.sections.agents {
        let acts: Vec<Value> = snapshot
            .acts
            .iter()
            .map(|act| {
                let code = matches!(act.action.as_str(), "like" | "unlike")
                    .then_some(act.target_name.as_deref())
                    .flatten();
                let username = match code {
                    Some(_) => None,
                    None => act.target_name.as_deref().map(printable),
                };
                json!({
                    "at": act.at.to_epoch(),
                    "action": act.action,
                    "write": act.is_write(),
                    "target": {
                        "pk": act.target_pk,
                        "username": username,
                    },
                    "reel": code.map(|code| json!({ "code": printable(code) })),
                    "via": act.via,
                    "client": act.client.as_deref().map(printable),
                })
            })
            .collect();
        out.insert(
            "agents".into(),
            json!({ "writes": snapshot.agent_writes(), "acts": acts }),
        );
    }
    if snapshot.sections.jobs {
        let running: Vec<Value> = snapshot
            .jobs
            .iter()
            .map(|seen| {
                let record = show::record(seen, snapshot.now.get(), jobs::line::read);
                let mut kept = serde_json::Map::new();
                for key in [
                    "job_id",
                    "status",
                    "command",
                    "account",
                    "created_at",
                    "started_by",
                    "progress",
                    "eta_seconds",
                ] {
                    kept.insert(key.into(), record[key].clone());
                }
                Value::Object(kept)
            })
            .collect();
        out.insert("jobs".into(), json!({ "running": running }));
    }
    Value::Object(out)
}

async fn run_whoami(
    offline: bool,
    env: &ServerEnv,
    acting_account: Option<&str>,
    front: &McpFront,
    max_wait: Duration,
) -> Result<Answer> {
    let viewer = resolve_viewer(env, acting_account)?;
    let account = viewer.as_ref().map(|v| env.paths.account(v.pk));
    let viewer_json = viewer.as_ref().map(Viewer::json);
    let store = account.as_ref().map(|paths| env.secrets.session_of(paths));
    let found = match &store {
        Some(store) => store.load_located()?,
        None => None,
    };
    let (Some((mut session, kept_in)), Some(store), Some(paths)) = (found, &store, &account) else {
        return Ok(answer::whoami_result(
            json!({
                "pk": Value::Null,
                "username": Value::Null,
                "origin": Value::Null,
                "storage": env.secrets.backend().as_str(),
                "created_at": Value::Null,
                "validated_at": Value::Null,
                "alive": false,
                "not_checked": "no_session",
                "cooldown_until": Value::Null,
                "error": {
                    "code": ExitCode::NoSession.as_str(),
                    "message": "no session is stored on this computer",
                },
                "viewer": viewer_json,
            }),
            ExitCode::NoSession,
        ));
    };

    let mut alive = None;
    let mut cooldown_until: Option<Epoch> = None;
    let mut failure: Option<Value> = None;
    let mut code = ExitCode::Ok;

    let signed_out = owner::signed_out(paths, &session);
    if signed_out {
        alive = Some(false);
        code = ExitCode::NoSession;
        failure = Some(json!({
            "code": code.as_str(),
            "url": Value::Null,
            "message": sentences::SIGNED_OUT_HERE,
        }));
    } else if !offline {
        let pacer = app::pacer_saying_a_line(
            paths,
            front.cancel.clone(),
            Some(max_wait),
            Arc::clone(&front.notices) as Arc<dyn Notices>,
        )?;
        if let Some(held) = app::held(&pacer, Some(paths))? {
            cooldown_until = Some(held.until_ms.to_epoch());
        } else {
            let _alone = app::hold_alone(paths, true)?;
            let client = IgClient::new(session.clone(), pacer)?;
            match client.whoami().await {
                Ok(identity) => {
                    alive = Some(true);
                    if identity.username.is_some() && identity.username != session.username {
                        session.username = identity.username;
                    }
                    session.mark_validated();
                    if let Err(e) = store.save_in(kept_in, &session) {
                        front.notices.warn(&format!(
                            "the session could not be updated, so the account name will be \
                             looked up again next time: {e}"
                        ));
                    }
                }
                Err(e) => {
                    alive = Some(false);
                    code = exit::from_ig_error(&e);
                    let said = sentences::what_instagram_said(&e);
                    failure = Some(json!({
                        "code": code.as_str(),
                        "url": e.challenge_url(),
                        "message": said,
                    }));
                }
            }
        }
    }

    let not_checked = if signed_out {
        Some("signed_out")
    } else if offline {
        Some("offline")
    } else if cooldown_until.is_some() {
        Some("cooldown")
    } else {
        None
    };

    let out = json!({
        "pk": session.ds_user_id,
        "username": session.username,
        "origin": session.origin.as_str(),
        "storage": kept_in.as_str(),
        "created_at": session.created_at,
        "validated_at": session.validated_at,
        "alive": alive,
        "not_checked": not_checked,
        "cooldown_until": cooldown_until,
        "error": failure,
        "viewer": viewer_json,
    });
    Ok(answer::whoami_result(out, code))
}

fn run_accounts(env: &ServerEnv, pinned: Option<&str>) -> Result<Answer> {
    let listed = env.list_accounts(pinned)?;
    let rows: Vec<Value> = listed
        .accounts
        .iter()
        .map(|row: &AccountRow| {
            json!({
                "pk": row.pk,
                "username": row.username,
                "active": row.active,
                "session": row.session,
                "last_used": row.last_used,
            })
        })
        .collect();
    Ok(answer::json_object(json!({
        "active": listed.active,
        "accounts": rows,
        "viewer": listed.viewer.as_ref().map(Viewer::json),
    })))
}

fn run_account_use(env: &ServerEnv, target: &str) -> Result<Answer> {
    let used = use_account(target, &env.secrets, &env.paths)?;
    let now = used.chosen.label();
    let mut text = match used
        .previous
        .filter(|previous| previous.pk != used.chosen.pk)
    {
        Some(previous) => format!("Active account: {now} (was {})", previous.label()),
        None => format!("Active account: {now}"),
    };
    if !used.has_session {
        text.push_str(&format!(
            "\n{now} has no session stored here; sign in as it with \"snob login --account {}\"",
            used.chosen.pk
        ));
    }
    Ok(answer::text_result(&text))
}

/// What can be refused of a call before the person is asked, sending
/// nothing: a sign-out this server could not act on, yes or not.
pub fn refused_ahead(
    call: &AccountCall,
    env: &ServerEnv,
    acting_account: Option<&str>,
) -> Result<Option<Answer>> {
    match call {
        AccountCall::Logout { target } => {
            leaving(env, target, acting_account)?;
            Ok(None)
        }
        _ => Ok(None),
    }
}

/// The account `target` names, when it is the one the call acts as: the one
/// it named (`--any-account`), the server's own, else the active one. **A
/// server signs out no account it does not act as**, a yes or not, and **a
/// name that is no account's signs out nobody** (`Who::named`).
fn leaving(env: &ServerEnv, target: &str, acting_account: Option<&str>) -> Result<Who> {
    let who = Who::named(&env.paths, target)?;
    let registry = Registry::load(&env.paths)?;
    let acting = resolve_if_any(acting_account, None, &registry)?.map(|viewer| viewer.pk);
    if acting.is_none() || who.leaving != acting.into_iter().collect::<Vec<_>>() {
        return Err(ExitError::new(
            ExitCode::Error,
            "This server acts as another account than the one it was asked to sign out. \
             Nothing was signed out.",
        )
        .with_reason("not_this_account")
        .into());
    }
    Ok(who)
}

/// Signs `target` out, checked again as [`refused_ahead`] checked it before
/// the person was asked.
async fn run_logout_one(
    env: &ServerEnv,
    target: &str,
    acting_account: Option<&str>,
) -> Result<Answer> {
    let who = leaving(env, target, acting_account)?;
    run_logout_who(env, &who).await
}

async fn run_logout_all(env: &ServerEnv) -> Result<Answer> {
    let who = Who::of(&env.paths, None, true);
    run_logout_who(env, &who).await
}

async fn run_logout_who(env: &ServerEnv, who: &Who) -> Result<Answer> {
    let (stopping, settled) = jobs::stop_every_job(who.accounts(&env.paths)).await?;
    if !settled {
        snob_engine::runtime::host::warn(
            "a job did not stop in time; what it holds may not all go",
        );
    }
    let Left {
        had_session,
        sessions,
        profiles_deleted,
        too_close,
        profile_failure,
    } = logout::sign_out(&env.secrets, &env.paths, who, &stopping).await;

    for profile in too_close {
        snob_engine::runtime::host::warn(&format!(
            "{} is too close to the root to remove; delete it by hand",
            profile.display()
        ));
    }
    if sessions.is_err()
        && let Some((profile, io)) = &profile_failure
    {
        snob_engine::runtime::host::warn(&format!(
            "{} could not be removed either: {io}",
            profile.display()
        ));
    }
    sessions?;
    if let Some((profile, e)) = profile_failure {
        return Err(
            anyhow::Error::new(e).context(format!("{} could not be removed", profile.display()))
        );
    }
    let mut lines = Vec::new();
    lines.push(if had_session {
        "Session deleted."
    } else {
        "There was no session stored."
    });
    if profiles_deleted {
        lines.push(if who.sweep {
            "Browser profiles deleted."
        } else {
            "Browser profile deleted."
        });
    }
    Ok(answer::text_result(&lines.join("\n")))
}

async fn run_purge(env: &ServerEnv, target: Option<&str>) -> Result<Answer> {
    let (plan, outcome) = match target {
        Some(name) => {
            let viewer = account::named(name, &Registry::load(&env.paths)?)
                .map_err(Unresolved::into_error)?;
            let pk = viewer.pk;
            let plan = purge::survey_account(&env.secrets, &env.paths, viewer);
            if plan.is_empty() {
                return Ok(answer::text_result(
                    "There is nothing of snob's stored on this computer.",
                ));
            }
            let outcome = purge::purge_account(&plan, &env.secrets, &env.paths, pk).await?;
            (plan, outcome)
        }
        None => {
            let plan = purge::survey(&env.secrets, &env.paths);
            if plan.is_empty() {
                return Ok(answer::text_result(
                    "There is nothing of snob's stored on this computer.",
                ));
            }
            let outcome = purge::purge_everything(&plan, &env.secrets, &env.paths).await?;
            (plan, outcome)
        }
    };
    let _ = plan;
    if !outcome.jobs_settled {
        snob_engine::runtime::host::warn(
            "a job did not stop in time; what it holds may not all go",
        );
    }
    for failure in &outcome.failures {
        snob_engine::runtime::host::warn(&format!(
            "could not remove {}: {}",
            failure.what, failure.why
        ));
    }
    if !outcome.failures.is_empty() {
        return Err(ExitError::new(ExitCode::Error, "some of it could not be removed").into());
    }
    Ok(answer::text_result("Done."))
}
