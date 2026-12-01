//! `--dry-run` on the list commands: what the walks would cost, against what
//! today has left, said and not done, as the engine's use case prices them
//! (`api::lists::DryRun`).
//!
//! **Nothing is sent, nobody is asked, and nothing stored is changed.**

use anyhow::{Result, anyhow};
use snob_core::model::ListKind;
use snob_engine::actions::lists::estimate::{Estimate, Fate};
use snob_engine::actions::lists::target;
use snob_engine::api::{self, Document as _};
use snob_engine::foundations::exit::ExitCode;
use snob_engine::foundations::pager::HARD_PAGE_CAP;
use snob_engine::foundations::sentences;
use snob_engine::session::budget::DAILY_EMISSION_MS;

use crate::cli::{Format, OutputArgs, WalkArgs};
use crate::commands::common;
use crate::output::{self, Rendered};

/// Estimates the walks of `walks`, in the order the command makes them, of
/// `target` or of the viewer, and prints the estimate where the result would
/// have gone. Exits 5 in a cooldown, as `snob status` does.
pub async fn run(
    walk: &WalkArgs,
    target: &Option<String>,
    output: &OutputArgs,
    walks: api::lists::dry_run::Walks,
) -> Result<ExitCode> {
    // Before anything is read: an estimate is said, or it is an object.
    let destination = output.path.as_deref();
    let format = output::effective_format(output.format, destination);
    if matches!(format, Format::Csv | Format::Xlsx | Format::Md) {
        return Err(anyhow!(
            "an estimate has no {} form; it can be a table (the sentences), json or ndjson",
            format!("{format:?}").to_ascii_lowercase()
        ));
    }

    let priced = crate::case::run::<api::lists::DryRun>(
        api::lists::dry_run::Request {
            walks,
            walk: common::walk_of(target, walk),
        },
        None,
    )
    .await?;
    crate::front::act_as(priced.viewer.clone());

    let rendered = match format {
        Format::Json => format!("{}\n", serde_json::to_string_pretty(&priced.to_json())?),
        Format::Ndjson => format!("{}\n", serde_json::to_string(&priced.to_json())?),
        _ => {
            let subject = target::label_for(&priced.viewer, target.as_deref());
            format!("{}\n", as_text(&priced.estimate, &subject))
        }
    };
    output::write_rendered(&Rendered::Text(rendered), destination)?;
    Ok(priced.outcome())
}

fn as_text(estimate: &Estimate, subject: &str) -> String {
    let mut lines = vec![format!("A dry run for {subject}: nothing was sent.")];
    lines.push(match estimate.to_find {
        0 => "Finding the account: nothing, it is yours.".to_string(),
        n => format!(
            "Finding the account and opening its profile: {}.",
            requests(n)
        ),
    });
    for list in &estimate.lists {
        let name = match list.kind {
            ListKind::Followers => "Followers",
            ListKind::Following => "Following",
        };
        let walk = format!(
            "about {} accounts to read, {}",
            list.to_read,
            pages(list.pages)
        );
        lines.push(match list.fate {
            Fate::ReusedUnlessMoved => format!(
                "{name}: stored {}; {} if its count has not moved, {} if it has ({walk}).",
                list.taken_at.map_or("earlier".into(), sentences::stored_on),
                requests(list.requests.0),
                requests(list.requests.1)
            ),
            Fate::Walked => format!("{name}: a walk, {walk}; {}.", range(list.requests)),
            Fate::Unknown => format!(
                "{name}: never read here, so its size is not known; a walk of every page it \
                 has, {} for its first.",
                requests(list.requests.0)
            ),
            Fate::Refused => format!(
                "{name}: another snob is walking it right now; a run would spend {} and stop \
                 rather than walk it twice.",
                requests(list.requests.0)
            ),
            Fate::NotReached => {
                format!("{name}: not reached, since the run stops at the list before it.")
            }
        });
        if let Some(limited) = list.limited
            && matches!(list.fate, Fate::Walked | Fate::ReusedUnlessMoved)
        {
            lines.push(format!(
                "  {}; it is counted as that one page.",
                capitalized(&sentences::limited_before(
                    list.kind,
                    limited.shown,
                    limited.declared,
                    limited.taken_at,
                ))
            ));
        }
        if list.truncated {
            lines.push(format!(
                "  Past {} pages a walk stops there as truncated, and a list cut short is \
                 not crossed against.",
                HARD_PAGE_CAP
            ));
        }
    }
    let unknown = if estimate.unknown() {
        ", and the pages of the lists not known here"
    } else {
        ""
    };
    lines.push(format!(
        "In all: {}{unknown}, up to {} accounts read, in {}.",
        range(estimate.requests),
        estimate.accounts,
        span(estimate.seconds)
    ));
    if estimate.rest_owed > 0 && estimate.lists.iter().any(|list| list.pages.1 > 0) {
        lines.push(format!(
            "A rest between sittings is still owed, {} of it: a walk waits for it before its \
             first page, and the time above counts it.",
            sentences::rest_left(std::time::Duration::from_secs(estimate.rest_owed))
        ));
    }
    lines.push(format!(
        "Today has {} requests and {} accounts left.",
        estimate.requests_left, estimate.accounts_left
    ));
    if estimate.requests.1 > estimate.requests_left {
        lines.push(format!(
            "More requests than that: past it the day's budget lets one through every {} \
             seconds, which the time above counts.",
            DAILY_EMISSION_MS / 1000
        ));
    }
    if estimate.pauses {
        lines.push(format!(
            "More accounts than that: {}; the time above does not count the pause.",
            sentences::PAUSING_BY_DEFAULT
        ));
    } else if estimate.same_day && estimate.accounts > estimate.accounts_left {
        lines.push(
            "More accounts than that, and --same-day reads past them: only the request \
             budget stops it."
                .to_string(),
        );
    }
    if let Some(until) = estimate.held {
        lines.push(format!(
            "The account is in cooldown until {}: a run now sends nothing and exits 5; the \
             cost above is once it ends.",
            sentences::stored_on(until.to_epoch_not_before())
        ));
    }
    lines.join("\n")
}

fn capitalized(sentence: &str) -> String {
    let mut chars = sentence.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn requests(n: u64) -> String {
    match n {
        1 => "1 request".to_string(),
        n => format!("{n} requests"),
    }
}

/// "12 requests", or "12 to 18 requests".
fn range((least, most): (u64, u64)) -> String {
    if least == most {
        requests(most)
    } else {
        format!("{least} to {}", requests(most))
    }
}

/// "10 pages", or "10 to 15 pages".
fn pages((least, most): (u64, u64)) -> String {
    match (least, most) {
        (1, 1) => "1 page".to_string(),
        (least, most) if least == most => format!("{most} pages"),
        (least, most) => format!("{least} to {most} pages"),
    }
}

/// "under a minute", "about 12 minutes", "12 to 40 minutes".
fn span((least, most): (u64, u64)) -> String {
    let minutes = |seconds: u64| seconds.div_ceil(60);
    if most < 60 {
        "under a minute".to_string()
    } else if minutes(least) == minutes(most) {
        format!("about {} minutes", minutes(most))
    } else {
        format!("{} to {} minutes", minutes(least), minutes(most))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_is_said_in_minutes() {
        assert_eq!(span((0, 30)), "under a minute");
        assert_eq!(span((100, 100)), "about 2 minutes");
        assert_eq!(span((0, 1_200)), "0 to 20 minutes");
    }

    #[test]
    fn a_range_is_one_number_when_it_is_one() {
        assert_eq!(range((3, 3)), "3 requests");
        assert_eq!(range((1, 1)), "1 request");
        assert_eq!(range((2, 9)), "2 to 9 requests");
        assert_eq!(pages((10, 15)), "10 to 15 pages");
        assert_eq!(pages((1, 1)), "1 page");
    }
}
