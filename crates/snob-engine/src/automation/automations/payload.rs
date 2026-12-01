//! Wire payloads for automations' actions other than lists and posts.

use snob_core::Epoch;
use snob_core::automation::Automation;
use snob_core::model::{User, printable};

use super::read::{Changes, Found};
use crate::automation::monitor::payload::{SENT_SCHEMA, account_json};
use crate::session::app::Viewer;

/// How many accounts a report of an action names at most, the rest counted.
const FOUND_MOST: usize = 1_000;

/// The event an automation's report of an action other than lists and posts
/// goes as.
pub fn found_event(news: bool) -> &'static str {
    if news {
        "automation.found"
    } else {
        "automation.heartbeat"
    }
}

/// What an automation's action other than lists and posts reports: which
/// automation and action, as whom, what it found after its filters, and
/// what changed since the last report when a filter asks for it.
///
/// **This is protocol**, as `monitor::payload::payload` is.
pub fn found_payload(
    automation: &Automation,
    found: &Found,
    viewer: &Viewer,
    run_id: &str,
    event: &str,
    at: Epoch,
) -> serde_json::Value {
    let accounts = |users: &[User]| -> Vec<serde_json::Value> {
        users.iter().take(FOUND_MOST).map(account_json).collect()
    };
    let changes = match &found.changes {
        None => serde_json::Value::Null,
        Some(Changes::Baseline) => serde_json::json!({ "baseline": true }),
        Some(Changes::Since {
            since,
            added,
            removed,
        }) => serde_json::json!({
            "baseline": false,
            "since": since,
            "added": accounts(added),
            "removed": accounts(removed),
            "complete": added.len() <= FOUND_MOST && removed.len() <= FOUND_MOST,
        }),
    };
    serde_json::json!({
        "schema": SENT_SCHEMA,
        "event": event,
        "run": {
            "id": run_id,
            "at": at,
            "tool": { "name": "snob", "version": env!("CARGO_PKG_VERSION") },
        },
        "automation": { "id": automation.id, "name": printable(&automation.name) },
        "action": {
            "step": found.node,
            "what": found.what.as_str(),
            "account": found.username.as_deref().map(printable),
        },
        "viewer": viewer.json(),
        "total": found.total,
        "count": found.accounts.len(),
        "accounts": accounts(&found.accounts),
        "complete": found.accounts.len() <= FOUND_MOST,
        "changes": changes,
        "stored_since": found.stored_since,
        "picture": found.picture.as_ref().map(|picture| serde_json::json!({
            "path": picture.path.as_ref().map(|path| printable(&path.to_string_lossy())),
            "new": picture.new,
        })),
    })
}
