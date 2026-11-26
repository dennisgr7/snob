//! Write tools: `snob_follow`, `snob_unfollow`, `snob_like`, `snob_unlike`.

use std::time::Duration;

use anyhow::Result;
use serde_json::{Map, Value, json};
use snob_core::model::printable;
use snob_engine::actions::writes::follow::{self, Outcome as FollowOutcome, Verb as FollowVerb};
use snob_engine::actions::writes::like::{self, Done as LikeDone, Verb as LikeVerb};
use snob_engine::runtime::app::Viewer;
use snob_engine::runtime::ig::a_client_would_use_a_page;
use snob_engine::runtime::mcp_acts::{self, AheadOptions, Confirmation, WaitKind};
use snob_engine::runtime::sentences;

use crate::answer::{self, Answer};
use crate::front::{McpFront, ServerEnv};

use super::{
    About, Confirmed, Offer, Plan, Question, Run, Spec, Spends, account, confirmation, no_more,
};

#[derive(Debug, Clone)]
pub enum WriteCall {
    Follow { verb: FollowVerb, target: String },
    Like { verb: LikeVerb, code: String },
}

pub fn specs() -> [Spec; 4] {
    [
        Spec {
            name: "snob_follow",
            title: "Follow an account",
            description: "Follows one account (for a private one, sends a follow request), only after a \
                          yes from the person for that one call, every time: the client asks, or the \
                          call comes back with status confirmation_required and a question to put to \
                          them, word for word. One account per call: the write budget allows a burst \
                          of three and then one every fifteen minutes, and a call that would wait \
                          longer than the server allows is refused with nothing sent. Agents may \
                          make only a few writes (follows, unfollows and likes) a day on the account \
                          (ten unless the server was started with another --max-writes-per-day); \
                          past that the call \
                          comes back mcp_write_cap with nothing sent, and the person can still make \
                          it in their own terminal. Each one is recorded where the person sees it \
                          (snob status). Following notifies the other person, and unfollowing does \
                          not take that back.",
            input: json!({
                "type": "object",
                "properties": {
                    "account": { "type": "string", "description": "By username." },
                    "confirmation": confirmation()
                },
                "required": ["account"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: true,
        },
        Spec {
            name: "snob_unfollow",
            title: "Unfollow an account",
            description: "Unfollows one account, or withdraws a pending follow request, only after a yes \
                          from the person for that one call, every time, asked as for snob_follow. One \
                          account per call, on the same write budget and the same daily cap as \
                          following.",
            input: json!({
                "type": "object",
                "properties": {
                    "account": { "type": "string", "description": "By username." },
                    "confirmation": confirmation()
                },
                "required": ["account"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: true,
        },
        Spec {
            name: "snob_like",
            title: "Like a reel",
            description: "Likes one reel, named by its link or its code, only after a yes from the \
                          person for that one call, every time: the client asks, or the call comes \
                          back with status confirmation_required and a question to put to them, word \
                          for word. A post is refused with nothing sent, a post's link before \
                          anything is read and any other item once the reel's own page says it is \
                          not a reel (not_a_reel): snob likes reels alone. The reel's page is read \
                          first, then the like goes from snob's browser; one already liked is \
                          answered as such with nothing more sent. A like counts toward the same \
                          daily cap on agents' writes as a follow (mcp_write_cap past it, nothing \
                          sent), and is recorded where the person sees it (snob status). Liking \
                          notifies the reel's author.",
            input: json!({
                "type": "object",
                "properties": {
                    "reel": {
                        "type": "string",
                        "description": "The reel's link (instagram.com/reel/<code>/) or \
                                        its code. A post's link is refused."
                    },
                    "confirmation": confirmation()
                },
                "required": ["reel"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: true,
        },
        Spec {
            name: "snob_unlike",
            title: "Take back a like of a reel",
            description: "Takes back the like of one reel, named by its link or its code, only after \
                          a yes from the person for that one call, every time, asked as for \
                          snob_like. A post is refused as by snob_like, and one not liked is \
                          answered as such with nothing more sent. It counts toward the same daily \
                          cap.",
            input: json!({
                "type": "object",
                "properties": {
                    "reel": {
                        "type": "string",
                        "description": "The reel's link (instagram.com/reel/<code>/) or \
                                        its code. A post's link is refused."
                    },
                    "confirmation": confirmation()
                },
                "required": ["reel"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: true,
            idempotent: true,
            open_world: true,
        },
    ]
}

fn reel(args: &Map<String, Value>) -> Result<String, String> {
    match args.get("reel") {
        None | Some(Value::Null) => Err("\"reel\" is required".into()),
        Some(Value::String(given)) => like::reel_code(given),
        Some(_) => Err("\"reel\" is not a reel's link nor its code".into()),
    }
}

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Result<Option<(WriteCall, Plan)>, super::Unplannable> {
    match name {
        "snob_follow" | "snob_unfollow" => {
            if !offer.writes {
                return Err(super::Unplannable::NoSuchTool(name.into()));
            }
            no_more(args, &["account"])?;
            let target = account(args, true)?.into_iter().next().unwrap();
            let verb = if name == "snob_follow" {
                FollowVerb::Follow
            } else {
                FollowVerb::Unfollow
            };
            let text = match verb {
                FollowVerb::Follow => {
                    format!(
                        "Follow @{target} on Instagram? They will be notified (for a private \
                         account, a follow request is sent)."
                    )
                }
                FollowVerb::Unfollow => format!("Unfollow @{target} on Instagram?"),
            };
            Ok(Some((
                WriteCall::Follow {
                    verb,
                    target: target.clone(),
                },
                Plan {
                    args: vec![verb.present().into(), target, "-y".into(), "--json".into()],
                    ask: Some(Question {
                        text,
                        about: About::Write,
                    }),
                    answers: &[snob_engine::runtime::exit::ExitCode::Ok],
                    spends: Spends::Writes,
                    page: None,
                    run: Run::Inline,
                    acting_as: None,
                    records: true,
                },
            )))
        }
        "snob_like" | "snob_unlike" => {
            if !offer.writes {
                return Err(super::Unplannable::NoSuchTool(name.into()));
            }
            no_more(args, &["reel"])?;
            let code = reel(args)?;
            let verb = if name == "snob_like" {
                LikeVerb::Like
            } else {
                LikeVerb::Unlike
            };
            let text = like::question(verb, &code);
            Ok(Some((
                WriteCall::Like {
                    verb,
                    code: code.clone(),
                },
                Plan {
                    args: vec![verb.present().into(), code, "-y".into(), "--json".into()],
                    ask: Some(Question {
                        text,
                        about: About::Write,
                    }),
                    answers: &[snob_engine::runtime::exit::ExitCode::Ok],
                    spends: Spends::Writes,
                    page: None,
                    run: Run::Inline,
                    acting_as: None,
                    records: true,
                },
            )))
        }
        _ => Ok(None),
    }
}

/// Checks ahead whether a write would be refused or change nothing, before
/// asking the person.
pub fn refused_ahead(
    call: &WriteCall,
    env: &ServerEnv,
    acting_account: Option<&str>,
    writes_a_day: u32,
    max_wait: Duration,
) -> Result<Option<Answer>> {
    let account = env.resolve_account(acting_account)?;
    let secrets = env.secrets.session_of(&account);
    let now = snob_core::clock::now_ms();
    match call {
        WriteCall::Follow { verb, target } => {
            let ahead = mcp_acts::check_ahead(
                &secrets,
                &account,
                now,
                AheadOptions {
                    cooldown_doing: follow::NOTHING_SENT,
                    write_cap: Some(Some(writes_a_day)),
                    wait: WaitKind::Write,
                    max_wait: Some(max_wait),
                },
                |session| {
                    if session.csrftoken.is_none() && !a_client_would_use_a_page() {
                        return Err(follow::cannot_write(*verb));
                    }
                    Ok(())
                },
            )?;
            if *verb == FollowVerb::Follow
                && let Some((user, taken_at)) =
                    follow::followed_ahead(&ahead, account.pk(), target, now.to_epoch())?
            {
                let viewer = Viewer {
                    pk: account.pk(),
                    username: ahead.session.username.clone(),
                };
                return Ok(Some(answer::json_object(json!({
                    "would": "nothing",
                    "action": verb.present(),
                    "target": {
                        "pk": user.pk,
                        "username": printable(&user.username),
                        "is_private": user.is_private,
                    },
                    "outcome": FollowOutcome::AlreadyFollowing.token(),
                    "changed": false,
                    "following": true,
                    "requested": Value::Null,
                    "viewer": viewer.json(),
                    "as_stored": taken_at,
                    "message": format!(
                        "nothing was asked or sent: the following list read at {} (as_stored) \
                         already has this account. If that has changed since, a walk of the \
                         following list reads it again.",
                        sentences::stored_on(taken_at)
                    ),
                }))));
            }
            Ok(None)
        }
        WriteCall::Like { verb, .. } => {
            mcp_acts::check_ahead(
                &secrets,
                &account,
                now,
                AheadOptions {
                    cooldown_doing: like::NOTHING_SENT,
                    write_cap: Some(Some(writes_a_day)),
                    wait: WaitKind::Request,
                    max_wait: Some(max_wait),
                },
                |_| {
                    if !a_client_would_use_a_page() {
                        return Err(like::no_browser(*verb));
                    }
                    Ok(())
                },
            )?;
            Ok(None)
        }
    }
}

pub async fn execute(
    call: WriteCall,
    env: &ServerEnv,
    acting_account: Option<&str>,
    confirmed: Option<&Confirmed<'_>>,
    front: &McpFront,
    max_wait: Duration,
) -> Result<Answer> {
    env.ensure_ready().await?;
    let account = env.resolve_account(acting_account)?;
    let mut app = env
        .open_app(&account, front, max_wait)?
        .ok_or_else(sentences::no_session)?;
    let confirmation = confirmed.map(|c| Confirmation {
        via: c.via,
        client: c.client,
    });
    let write_cap = confirmed.map(|c| c.writes_a_day);

    match call {
        WriteCall::Follow { verb, target } => {
            follow::refuse_ahead(&app, verb, true)?;
            let act = mcp_acts::record(
                &mut app,
                confirmation,
                verb.present(),
                Some(&target),
                write_cap,
            )?;
            let profile = follow::profile_of(&app, &target).await?;
            mcp_acts::resolved(&app, act, profile.id);
            let done = follow::write(&mut app, verb, profile, true).await?;
            let name = printable(&done.profile.username);
            let status = done.status.as_ref();
            let (following, requested) = match status {
                Some(status) => (Some(status.following), Some(status.outgoing_request)),
                None => (
                    done.profile.followed_by_viewer,
                    done.profile.requested_by_viewer,
                ),
            };
            Ok(answer::json_object(json!({
                "action": verb.present(),
                "target": {
                    "pk": done.profile.id,
                    "username": name,
                    "is_private": done.profile.is_private,
                },
                "outcome": done.outcome.token(),
                "changed": done.outcome.changed(),
                "following": following,
                "requested": requested,
                "viewer": Some(app.viewer().json()),
            })))
        }
        WriteCall::Like { verb, code } => {
            let code = like::refuse_ahead(&app, verb, &code, true)?;
            mcp_acts::record(
                &mut app,
                confirmation,
                verb.present(),
                Some(&code),
                write_cap,
            )?;
            let reel = like::reel_by_link(&app, &code).await?;
            let done: LikeDone = like::write(&mut app, verb, reel, true).await?;
            Ok(answer::json_object(json!({
                "action": verb.present(),
                "reel": {
                    "code": done.code,
                    "pk": done.pk.get().to_string(),
                },
                "outcome": done.outcome.token(),
                "changed": done.outcome.changed(),
                "liked": done.liked,
                "viewer": Some(app.viewer().json()),
            })))
        }
    }
}
