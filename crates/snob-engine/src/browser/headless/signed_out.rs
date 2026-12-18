//! A profile's document as it is served to nobody signed in
//! ([`snob_ig::web::Ask::SignedOut`]): loaded in a tab of its own, in a
//! browser context of its own that holds no cookie and runs no script, and
//! closed with that context once read. With scripts off the app never
//! starts, so the document is all that goes to Instagram's own; the tab
//! carries the account tab's identity and guard (docs/instagram.md,
//! "Transport").
//!
//! **What it hears is never the account's push-back**: nothing here is
//! listened to or latched. A refusal (a 429, a redirect to the login or the
//! challenge page) is a verdict nobody can read, and the browser loads no
//! other signed-out document for the rest of its life ([`Live::signed_out_held`]).

use serde_json::{Value, json};
use snob_ig::client::page::{Method, PageError, PageRequest, PageResponse, Tab};
use snob_ig::model::web::RouteAnswer;
use snob_ig::web::{Call, Told, signed_out_verdict};

use snob_ig::allowlist::Rediscovered;

use super::answer::refuse_from;
use super::live::{Live, TabState};
use super::{COMMAND_TIMEOUT, broken, tab};

/// The answer to a signed-out look at `name`: the pk its document names,
/// that it is none, or that nobody can tell. The body stays here.
pub(super) async fn signed_out(
    live: &mut Live,
    call: &Call,
    name: &str,
) -> Result<Told, PageError> {
    if live.signed_out_held {
        return Err(PageError::NotReady(
            "a signed-out page: Instagram refused one before, so none is loaded again".into(),
        ));
    }
    let path = format!("/{name}/");
    let url = format!("{}{path}", call.origin);
    let request = PageRequest {
        method: Method::Get,
        url: url.clone(),
        headers: Vec::new(),
        referrer: String::new(),
        body: None,
        navigate: true,
        cap: call.cap,
        timeout_ms: call.timeout_ms,
    };
    refuse_from(Tab::Account, &request, &Rediscovered::default())?;
    if let Some(left) = live.signed_out_context.take() {
        dispose(live, &left).await;
    }
    let context = live
        .cdp
        .browser_call("Target.createBrowserContext", json!({}))
        .await
        .map_err(broken)?
        .get("browserContextId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| PageError::Browser("the browser made no context of its own".into()))?;
    live.signed_out_context = Some(context.clone());
    let read = loaded(live, &context, &url).await;
    live.signed_out_context = None;
    dispose(live, &context).await;
    let mut answer = read?;
    let pk = signed_out_verdict(&answer, &path);
    if pk == RouteAnswer::Error && (answer.status == 429 || answer.redirected) {
        tracing::debug!(
            status = answer.status,
            redirected = answer.redirected,
            "Instagram refused a signed-out page: none is loaded again"
        );
        live.signed_out_held = true;
    }
    answer.body.clear();
    Ok(Told::Pk { answer, pk })
}

/// Closes `context` and its tab.
async fn dispose(live: &Live, context: &str) {
    if let Err(e) = live
        .cdp
        .browser_call(
            "Target.disposeBrowserContext",
            json!({ "browserContextId": context }),
        )
        .await
    {
        tracing::debug!(error = %e, "the signed-out context would not close");
    }
}

/// `url`, loaded in a new tab of `context` with the account tab's identity
/// and guard and no scripts.
async fn loaded(live: &Live, context: &str, url: &str) -> Result<PageResponse, PageError> {
    let created = live
        .cdp
        .browser_call(
            "Target.createTarget",
            json!({ "url": "about:blank", "browserContextId": context, "background": true }),
        )
        .await
        .map_err(broken)?;
    let target = created
        .get("targetId")
        .and_then(Value::as_str)
        .ok_or_else(|| PageError::Browser("the browser opened no signed-out tab".into()))?;
    let session = live
        .cdp
        .browser_call(
            "Target.attachToTarget",
            json!({ "targetId": target, "flatten": true }),
        )
        .await
        .map_err(broken)?
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            PageError::Browser("the browser would not attach to the signed-out tab".into())
        })?;
    let mut commands = live.dress.clone();
    commands.push((
        "Emulation.setScriptExecutionDisabled",
        json!({ "value": true }),
    ));
    commands.push((
        "Target.setAutoAttach",
        json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
    ));
    for (method, params) in commands {
        live.cdp
            .page_call(&session, method, params, COMMAND_TIMEOUT)
            .await
            .map_err(broken)?;
    }
    let mut state = TabState::new(session);
    tab::navigate_and_read(&live.cdp, &live.listened, &mut state, url).await
}
