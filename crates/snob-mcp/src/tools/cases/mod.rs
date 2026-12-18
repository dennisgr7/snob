//! The tools that run as use cases of `snob_engine::api`, one file a tool
//! under the directory of its area.
//!
//! **Consulted before the legacy arms** (`tools::parse_action`): a tool whose
//! file answers is planned from its use case, and its arm in `tools/*.rs` is
//! never reached. Every file answers `None` until its tool moves.

pub mod accounts;
pub mod automations;
pub mod config;
pub mod content;
pub mod history;
pub mod jobs;
pub mod lists;
pub mod media;
pub mod writes;

use serde_json::{Map, Value};

use super::{Offer, Plan, ToolAction, Unplannable};

/// What a case's file makes of the call it takes.
pub type Found = (ToolAction, Plan);

/// What `tools/list` says of a tool beside its spec, as the file of its use
/// case declares it (`LISTED`).
#[derive(Debug, Clone, Copy)]
pub struct Listed {
    /// The shape of its answers (`outputSchema`): the document it answers
    /// with, as an agent is handed it (`answer::document::schema`).
    pub output: Option<fn() -> Value>,
    /// Claude Code asks the person before every call of it, whatever their
    /// allow rules and mode (`_meta["anthropic/requiresUserInteraction"]`):
    /// on what changes something and already needs a yes.
    pub needs_a_person: bool,
}

impl Listed {
    pub const NOTHING: Self = Self {
        output: None,
        needs_a_person: false,
    };

    pub const fn answering(output: fn() -> Value) -> Self {
        Self {
            output: Some(output),
            needs_a_person: false,
        }
    }

    #[must_use]
    pub const fn needing_a_person(self) -> Self {
        Self {
            needs_a_person: true,
            ..self
        }
    }
}

/// What `tools/list` says of the tool called `name` beside its spec, when
/// `name` runs as a use case of `snob_engine::api`.
fn listed_use_case(name: &str) -> Option<Listed> {
    Some(match name {
        "snob_whoami" => accounts::whoami::LISTED,
        "snob_status" => accounts::status::LISTED,
        "snob_accounts" => accounts::accounts::LISTED,
        "snob_account_use" => accounts::use_account::LISTED,
        "snob_logout" | "snob_logout_all" => accounts::sign_out::LISTED,
        "snob_purge" => accounts::purge::LISTED,
        "snob_login" => accounts::sign_in::LISTED,
        "snob_list" => lists::list::LISTED,
        "snob_scan" => lists::scan::LISTED,
        "snob_snapshots" => history::snapshots::LISTED,
        "snob_scans" => history::scans::LISTED,
        "snob_changes" => history::changes::LISTED,
        "snob_profile" => content::profile::LISTED,
        "snob_posts" => content::posts::LISTED,
        "snob_post" => content::post::LISTED,
        "snob_post_likers" => content::likers::LISTED,
        "snob_home_feed" => content::home_feed::LISTED,
        "snob_stories" => media::stories::LISTED,
        "snob_stories_tray" => media::stories_tray::LISTED,
        "snob_highlights" => media::highlights::LISTED,
        "snob_pfp" => media::pfp::LISTED,
        "snob_fetch" => media::fetch::LISTED,
        "snob_post_download" => media::download_post::LISTED,
        "snob_stories_download" => media::download_stories::LISTED,
        "snob_highlights_download" => media::download_highlights::LISTED,
        "snob_follow" | "snob_unfollow" => writes::follow::LISTED,
        "snob_like" | "snob_unlike" => writes::like::LISTED,
        "snob_automations" => automations::list::LISTED,
        "snob_automation_run" => automations::start::LISTED,
        "snob_job" => jobs::show::LISTED,
        "snob_jobs" => jobs::list::LISTED,
        "snob_job_cancel" => jobs::cancel::LISTED,
        "snob_config" => config::show::LISTED,
        "snob_config_change" => config::change::LISTED,
        _ => return None,
    })
}

/// What `tools/list` says of the tool called `name` beside its spec.
pub fn listed(name: &str) -> Listed {
    listed_use_case(name).unwrap_or(Listed::NOTHING)
}

/// Whether `name` runs as a use case of `snob_engine::api`.
#[cfg(test)]
pub fn is_use_case(name: &str) -> bool {
    listed_use_case(name).is_some()
}

/// The call as a use case, when one of the files takes it.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Result<Option<Found>, Unplannable> {
    accounts::parse(name, args, offer)
        .or_else(|| lists::parse(name, args, offer))
        .or_else(|| history::parse(name, args, offer))
        .or_else(|| content::parse(name, args, offer))
        .or_else(|| media::parse(name, args, offer))
        .or_else(|| writes::parse(name, args, offer))
        .or_else(|| automations::parse(name, args, offer))
        .or_else(|| jobs::parse(name, args, offer))
        .or_else(|| config::parse(name, args, offer))
        .transpose()
}
