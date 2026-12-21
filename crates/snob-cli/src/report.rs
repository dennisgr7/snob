use snob_core::model::{ListKind, StopReason, User, printable};
use snob_core::outcome::Outcome;
use snob_engine::foundations::exit::{ExitError, Failure};
use snob_engine::foundations::ig::IgError;
use snob_engine::foundations::pager::{Limited, Warning};
use snob_engine::foundations::sentences::{advice_for, and_list, cooldown_ends_at, stored_on};
use snob_engine::session::app::Viewer;

use crate::front::acting_as;
use crate::ui::theme::Role;

pub const NOTHING_CONFIGURED: &str =
    "nothing is configured, so a bare \"snob watch\" has no schedule to run on";

pub const NO_RECORDED_CONSENT: &str =
    "no recorded consent, so an unattended run will refuse to read it";

pub fn print_error(error: &anyhow::Error, wording: Wording) {
    print_error_as(error, wording, acting_as().as_ref());
}

pub(crate) fn print_error_as(error: &anyhow::Error, wording: Wording, viewer: Option<&Viewer>) {
    match wording {
        Wording::Prose => eprint!("{}", rendered(error)),
        Wording::Json => eprintln!("{}", error_json_for(error, viewer)),
    }
}

pub fn asks_for_json(line: impl IntoIterator<Item = std::ffi::OsString>) -> bool {
    let mut after_format = false;
    for word in line {
        let word = word.to_string_lossy();
        if word == "--" {
            return false;
        }
        let format = if after_format {
            Some(word.as_ref())
        } else {
            word.strip_prefix("--format=")
        };
        if word == "--json" || matches!(format, Some("json" | "ndjson")) {
            return true;
        }
        after_format = word == "--format";
    }
    false
}

pub fn usage_json(rendered: &str) -> serde_json::Value {
    let mut lines = rendered
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty());
    let message = lines
        .next()
        .unwrap_or_default()
        .trim_start_matches("error:")
        .trim()
        .to_string();
    let hint = lines.collect::<Vec<_>>().join("\n");
    snob_core::doc::error::ErrorDoc {
        code: Outcome::Error,
        message,
        causes: Vec::new(),
        hint: (!hint.is_empty()).then_some(hint),
        url: None,
        cooldown_until: None,
        retry_at: None,
        reason: Some(snob_core::doc::error::Reason::Usage),
    }
    .printed(serde_json::Value::Null)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wording {
    Prose,
    Json,
}

fn error_json_for(error: &anyhow::Error, viewer: Option<&Viewer>) -> serde_json::Value {
    let mut doc = Failure::read(error);
    if doc.hint.is_none() {
        doc.hint = instagram_in(error)
            .and_then(advice_for)
            .map(|hint| filtered(hint, "\n"));
    }
    doc.printed(viewer.map_or(serde_json::Value::Null, Viewer::json))
}

fn hint_label() -> console::StyledObject<&'static str> {
    console::style("hint:")
        .fg(Role::Info.console())
        .bold()
        .for_stderr()
}

fn rendered(error: &anyhow::Error) -> String {
    let code = snob_engine::foundations::exit::from_chain(error);
    if code == Some(Outcome::Interrupted) {
        return format!("{}\n", filtered(&error.to_string(), "\n"));
    }

    let label = console::style("error:")
        .fg(Role::Error.console())
        .bold()
        .for_stderr();
    let mut out = format!("{label} {}\n", indented(&error.to_string()));

    for cause in error.chain().skip(1) {
        let caused = console::style("caused by:").dim().for_stderr();
        out.push_str(&format!("  {caused} {}\n", indented(&cause.to_string())));
    }

    if let Some(hint) = advice_in(error) {
        let label = hint_label();
        out.push_str(&format!("{label}  {}\n", indented(hint)));
    }

    if let Some(IgError::InCooldown { until_ms }) = instagram_in(error) {
        let label = hint_label();
        out.push_str(&format!(
            "{label}  {}\n",
            indented(&format!("it lifts {}", cooldown_ends_at(*until_ms)))
        ));
    }

    out
}

fn instagram_in(error: &anyhow::Error) -> Option<&IgError> {
    error.chain().find_map(|c| c.downcast_ref())
}

fn advice_in(error: &anyhow::Error) -> Option<&str> {
    error
        .chain()
        .find_map(|c| c.downcast_ref::<ExitError>())
        .and_then(ExitError::hint)
        .or_else(|| instagram_in(error).and_then(advice_for))
}

fn indented(text: &str) -> String {
    filtered(text, "\n       ")
}

fn filtered(text: &str, join: &str) -> String {
    text.split('\n')
        .map(printable)
        .collect::<Vec<_>>()
        .join(join)
}

pub(crate) fn opening(sentence: &str) -> String {
    let mut rest = sentence.chars();
    match rest.next() {
        Some(first) => std::iter::once(first.to_ascii_uppercase())
            .chain(rest)
            .collect(),
        None => String::new(),
    }
}

pub fn spent(n: u32) -> String {
    if n > 0 {
        format!(" - {}", count(n, "request"))
    } else {
        " - without touching the network".to_string()
    }
}

pub fn stored_on_the_older_of(a: snob_core::Epoch, b: snob_core::Epoch) -> String {
    stored_on(a.min(b))
}

pub fn refuse_incomplete(
    list: ListKind,
    outcome: &snob_engine::actions::lists::ListOutcome,
    misreading: &str,
) -> anyhow::Error {
    outcome
        .refusal(format!(
            "the {list} list could not be read in full{}, so the answer would be wrong: \
             the accounts missing from it would appear as if {misreading}.",
            match outcome.limited {
                Some(_) => " (Instagram shows only part of it)",
                None => "",
            }
        ))
        .with_hint(advice_of(outcome))
        .into()
}

pub fn paused_for_the_day(wait: std::time::Duration) -> String {
    let minutes = wait.as_secs().div_ceil(60);
    let when = if minutes < 120 {
        format!("{minutes} minutes")
    } else {
        format!("about {} hours", minutes.div_ceil(60))
    };
    format!(
        "today's account budget is spent; waiting {when} to continue from where it stopped. \
         Ctrl+C stops here, and the next run picks up from the same page"
    )
}

pub fn sent_to(name: &str, destination: &str) -> String {
    format!(
        "What changes in @{}'s lists is sent to {}.",
        printable(snob_engine::actions::lists::target::clean(name)),
        snob_engine::automation::monitor::webhook::shown(destination)
    )
}

pub const BATTERY_CRITICAL_HOLD: &str = "the battery is critical; the run that is due waits \
     until the machine is on power or charged again";

pub fn slept_during_the_walk(slept: std::time::Duration) -> String {
    let minutes = slept.as_secs().div_ceil(60);
    let how_long = if minutes < 120 {
        format!("{minutes} minutes")
    } else {
        format!("about {} hours", minutes.div_ceil(60))
    };
    format!(
        "the computer slept for {how_long}; picking the walk up again where it stopped \
         once the network is back"
    )
}

pub fn walking(kind: ListKind, subject: &str) -> String {
    format!("{subject} {kind}")
}

pub fn counted(shown: usize, kept: usize, total: usize, one: &str, many: &str) -> String {
    let what = if shown == 1 { one } else { many };
    let mut line = format!("{shown} {what}");
    match (kept < total, shown < kept) {
        (false, false) => {}
        (true, false) => line.push_str(&format!(" (of {total}, the rest filtered out)")),
        (false, true) => line.push_str(&format!(" (of {kept}, trimmed by --limit)")),
        (true, true) => line.push_str(&format!(
            " (of {total}: {} filtered out, the rest trimmed by --limit)",
            total - kept
        )),
    }
    line
}

pub fn count<N>(n: N, noun: &str) -> String
where
    N: std::fmt::Display + PartialEq + From<u8> + Copy,
{
    format!("{n} {noun}{}", plural(n))
}

pub fn plural<N: PartialEq + From<u8>>(n: N) -> &'static str {
    if n == N::from(1) { "" } else { "s" }
}

pub fn try_again_advice(reason: StopReason, resumable: bool) -> &'static str {
    match reason {
        StopReason::RateLimit if !resumable => {
            "Run it again once the cooldown lifts; there is nothing stored to continue from, so \
             it starts over."
        }
        StopReason::RateLimit => {
            "Run it again once the cooldown lifts to continue where it left off, within a day \
             and a half of when this walk began; after that it starts over."
        }
        StopReason::SessionInvalid => {
            "Deal with what Instagram asked for first. Running it again before that cannot get \
             any further."
        }
        StopReason::Truncated if !resumable => {
            "Instagram stopped serving this account's list; there is nothing to continue from, \
             so running it again starts over. Try later."
        }
        StopReason::Truncated => {
            "Instagram stopped serving pages. Run it again within a day and a half of when this \
             walk began and it continues from where it stopped; after that it starts over."
        }
        _ if !resumable => {
            "Run it again; there is nothing stored to continue from, so it starts over."
        }
        _ => "Run it again to continue where it left off.",
    }
}

pub const LIMITED_ADVICE: &str = "Instagram said it shows only part of this list, so reading it \
     again is likely to read the same part. What was read is kept, and never taken for the whole \
     list.";

pub fn why_short(outcome: &snob_engine::actions::lists::ListOutcome) -> Option<&'static str> {
    match outcome.limited {
        Some(_) => Some(snob_engine::foundations::sentences::LIMITED_BY_INSTAGRAM),
        None => why_incomplete(outcome.reason),
    }
}

pub fn advice_of(outcome: &snob_engine::actions::lists::ListOutcome) -> &'static str {
    match outcome.limited {
        Some(_) => LIMITED_ADVICE,
        None => try_again_advice(outcome.reason, outcome.resumable),
    }
}

pub fn why_incomplete(reason: StopReason) -> Option<&'static str> {
    match reason {
        StopReason::Completed => None,
        StopReason::PageLimit => Some("cut short by the cap you asked for"),
        StopReason::Canceled => Some("interrupted"),
        StopReason::Truncated => Some("Instagram stopped serving pages"),
        StopReason::RateLimit => Some("Instagram is throttling requests"),
        StopReason::Network => Some("network failure"),
        StopReason::SessionInvalid => Some("the session stopped working"),
    }
}

pub fn pager_warning(warning: Warning) -> String {
    match warning {
        Warning::SameCursorTwice => {
            "Instagram returned the same cursor twice; stopping so the request is not repeated"
                .to_string()
        }
        Warning::TwoEmptyPages => "Instagram returned two empty pages in a row".to_string(),
        Warning::GoingInCircles => {
            "several pages in a row with no new accounts; the list is going in circles".to_string()
        }
        Warning::EmptyAndNoCounter => {
            "the list came back empty and the profile counter could not be read, so there is \
             no way to tell an empty list from one Instagram did not serve; treating it as \
             incomplete rather than risking the comparison"
                .to_string()
        }
        Warning::StoppedShort { walked, declared } => format!(
            "Instagram stopped serving pages at {walked} of the {declared} accounts it declared; \
             the list is incomplete and cannot be compared against"
        ),
        Warning::ShortOfDeclared { walked, declared } => format!(
            "walked {walked} accounts while Instagram declared {declared}; \
             the difference is usually deleted accounts"
        ),
        Warning::Limited(Limited { shown, declared }) => {
            let of = declared.map_or_else(String::new, |declared| {
                format!(" of the {declared} it declared")
            });
            format!(
                "Instagram shows only part of this list: it served {shown} accounts{of} and said \
                 so; the list is incomplete and cannot be compared against"
            )
        }
        Warning::Repeated { repeated, received } => format!(
            "{repeated} of the {received} accounts Instagram served were ones it had already \
             served, more than one in twenty; the list may be missing accounts and cannot be \
             compared against"
        ),
    }
}

pub fn name_a_few(people: &[User], cap: usize) -> Option<String> {
    let shown = cap.max(1).min(people.len());
    if shown == 0 {
        return None;
    }

    let mut parts: Vec<String> = people[..shown]
        .iter()
        .map(|u| format!("@{}", u.safe_username()))
        .collect();
    parts.extend(match people.len() - shown {
        0 => None,
        1 => Some("1 other".to_string()),
        n => Some(format!("{n} others")),
    });

    and_list(&parts)
}

pub fn schedule_clauses(when: &snob_core::watch::schedule::Spec) -> Vec<String> {
    let mut clauses = Vec::new();
    if let Some(every) = when.every {
        clauses.push(format!("every {}", snob_core::duration::format(every)));
    }
    if !when.on.is_empty() {
        clauses.push(format!("on {}", printable(&when.on.join(", "))));
    }
    if !when.days.is_empty() {
        clauses.push(format!(
            "on the {} of the month",
            printable(&when.days.join(", "))
        ));
    }
    if !when.months.is_empty() {
        clauses.push(format!("in {}", printable(&when.months.join(", "))));
    }
    if !when.at.is_empty() {
        clauses.push(format!("at {}", printable(&when.at.join(", "))));
    }
    if let Some(cron) = &when.cron {
        clauses.push(format!("on the schedule \"{}\"", printable(cron)));
    }
    clauses
}

pub fn jitter_sentence(jitter: std::time::Duration) -> Option<String> {
    (!jitter.is_zero()).then(|| {
        format!(
            "Each run is pushed up to {} later, so it does not land on the same second every \
             time.",
            snob_core::duration::format(jitter)
        )
    })
}

#[cfg(test)]
mod tests;
