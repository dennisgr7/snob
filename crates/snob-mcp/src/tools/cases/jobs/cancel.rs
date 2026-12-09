//! `snob_job_cancel`: one job asked to stop, through `api::jobs::JobCancel`,
//! answered on the server's own path (`jobs/mod.rs`).

use std::time::Duration;

use serde_json::Value;
use snob_engine::api;

use crate::front::ServerEnv;
use crate::tools::cases::Listed;

/// Its answer is how the job stands, not a document of its own.
pub const LISTED: Listed = Listed::NOTHING;

/// The job `id` of the account `acting` names, asked to stop, waited for up
/// to `wait` to have.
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
