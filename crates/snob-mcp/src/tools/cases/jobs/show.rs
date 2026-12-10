//! `snob_job`: one job, how it stands or what it found, read through
//! `api::jobs::JobShow` and answered on the server's own path (`jobs/mod.rs`).

use std::time::Duration;

use serde_json::Value;
use snob_engine::api;

use crate::front::ServerEnv;
use crate::tools::cases::Listed;

/// Its answer is the walk's, not a document of its own.
pub const LISTED: Listed = Listed::NOTHING;

/// The job `id` of the account `acting` names, waited for up to `wait`.
pub async fn job(
    env: &ServerEnv,
    acting: Option<&str>,
    id: &str,
    wait: Duration,
) -> anyhow::Result<Value> {
    super::read::<api::jobs::JobShow>(
        env,
        acting,
        api::jobs::show::Request {
            id: id.to_string(),
            wait,
        },
    )
    .await
}
