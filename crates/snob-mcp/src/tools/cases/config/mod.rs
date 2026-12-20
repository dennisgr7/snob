pub mod change;
pub mod show;

use serde_json::{Map, Value};

use super::Found;
use crate::tools::{Offer, Unplannable};

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    match name {
        "snob_config" => Some(show::planned(args, offer)),
        "snob_config_change" => Some(change::planned(args, offer)),
        _ => None,
    }
}

pub(crate) fn mcp_view(body: Value, accounts: bool) -> Value {
    let mut body = body;
    if !accounts && let Some(fields) = body.as_object_mut() {
        fields.remove("accounts");
        fields.remove("hidden_accounts");
    }
    body
}

pub(crate) fn recording_view(body: &Value) -> Value {
    let mut view = Map::new();
    for key in ["enabled", "off_by", "off_source"] {
        view.insert(key.into(), body.get(key).cloned().unwrap_or(Value::Null));
    }
    Value::Object(view)
}
