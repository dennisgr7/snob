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

pub type Found = (ToolAction, Plan);

#[derive(Debug, Clone, Copy)]
pub struct Listed {
    pub output: Option<fn() -> Value>,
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

pub fn listed(name: &str) -> Listed {
    listed_use_case(name).unwrap_or(Listed::NOTHING)
}

#[cfg(test)]
pub fn is_use_case(name: &str) -> bool {
    listed_use_case(name).is_some()
}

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
