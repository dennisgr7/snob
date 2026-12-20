use std::time::Duration;

use serde_json::Value;
use snob_engine::api;

use crate::front::ServerEnv;
use crate::tools::cases::Listed;

pub const LISTED: Listed = Listed::NOTHING;

pub async fn job(
    env: &ServerEnv,
    acting: Option<&str>,
    id: &str,
    wait: Duration,
) -> anyhow::Result<Value> {
    super::read::<api::jobs::JobCancel>(
        env,
        acting,
        api::jobs::cancel::Request {
            id: id.to_string(),
            wait,
        },
    )
    .await
}
