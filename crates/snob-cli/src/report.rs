//! The sentences the commands share, and how a failure is printed. The
//! sentences the engine returns are its own (`sentences`), named here too.

use snob_core::model::{ListKind, StopReason, User, printable};
use snob_core::outcome::Outcome;
use snob_engine::foundations::exit::{ExitError, Failure};
use snob_engine::foundations::ig::IgError;
use snob_engine::foundations::pager::{Limited, Warning};
use snob_engine::foundations::sentences::{advice_for, and_list, cooldown_ends_at, stored_on};
use snob_engine::session::app::Viewer;

use crate::front::acting_as;
use crate::ui::theme::Role;

/// What a machine with no `watch.toml` is told, by both things that look: `snob
/// watch check`, through `commands::watch::say::problem_line`, and
/// `watch::status::health`.
pub const NOTHING_CONFIGURED: &str =
    "nothing is configured, so a bare \"snob watch\" has no schedule to run on";

/// What a missing consent means for a run with nobody at the keyboard.
pub const NO_RECORDED_CONSENT: &str =
    "no recorded consent, so an unattended run will refuse to read it";

/// Prints a failed run's error, as one message rather than as several.
pub fn print_error(error: &anyhow::Error, wording: Wording) {
    print_error_as(error, wording, acting_as().as_ref());
}

/// [`print_error`] for a failure met while acting as `viewer`, which a run
/// over several accounts knows better than the account acting last.
pub(crate) fn print_error_as(error: &anyhow::Error, wording: Wording, viewer: Option<&Viewer>) {
    match wording {
        Wording::Prose => eprint!("{}", rendered(error)),
        Wording::Json => eprintln!("{}", error_json_for(error, viewer)),
    }
}

/// How a failure is told: to a person, or to a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wording {
    Prose,
    Json,
}

/// The failure as one JSON object, for a caller that asked for JSON.
///
/// The failure's document (`Failure::read`), with the advice a person is
/// given for what Instagram said when the failure carries none of its own.
fn error_json_for(error: &anyhow::Error, viewer: Option<&Viewer>) -> serde_json::Value {
    let mut doc = Failure::read(error);
    if doc.hint.is_none() {
        doc.hint = instagram_in(error)
            .and_then(advice_for)
            .map(|hint| filtered(hint, "\n"));
    }
    doc.printed(viewer.map_or(serde_json::Value::Null, Viewer::json))
}

/// `hint:` as every hint is labeled: bold, in the color of an aside.
fn hint_label() -> console::StyledObject<&'static str> {
    console::style("hint:")
        .fg(Role::Info.console())
        .bold()
        .for_stderr()
}

/// The block `print_error` writes, built rather than printed, so a test can
/// assert on every branch of it, the filter included, from inside the process.
fn rendered(error: &anyhow::Error) -> String {
    let code = snob_engine::foundations::exit::from_chain(error);
    if code == Some(Outcome::Interrupted) {
        // No label, so nothing to indent under — but the filter is not the
        // label's business.
        return format!("{}\n", filtered(&error.to_string(), "\n"));
    }

    // The same roles the views draw in (`ui::theme`), so an error is one red
    // and a hint one cyan wherever this program says them.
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

    // The backstop in `Pacer::clear` answers with the epoch and no wording,
    // because when a cooldown lifts is a date and `snob-ig` has no business
    // formatting one.
    if let Some(IgError::InCooldown { until_ms }) = instagram_in(error) {
        let label = hint_label();
        out.push_str(&format!(
            "{label}  {}\n",
            indented(&format!("it lifts {}", cooldown_ends_at(*until_ms)))
        ));
    }

    out
}

/// The first thing Instagram's client said, anywhere in the chain.
fn instagram_in(error: &anyhow::Error) -> Option<&IgError> {
    error.chain().find_map(|c| c.downcast_ref())
}

/// The one piece of advice a failure carries, read the same way by the prose
/// and by the JSON so the two shapes cannot disagree.
fn advice_in(error: &anyhow::Error) -> Option<&str> {
    error
        .chain()
        .find_map(|c| c.downcast_ref::<ExitError>())
        .and_then(ExitError::hint)
        .or_else(|| instagram_in(error).and_then(advice_for))
}

/// Lines after the first start under the label rather than at column zero.
fn indented(text: &str) -> String {
    filtered(text, "\n       ")
}

/// The filter every string this module prints goes through, which makes it the
/// boundary the rule asks for: a name is filtered before anything draws it,
/// whoever it came from.
///
/// **Line by line, not over the whole string.**
fn filtered(text: &str, join: &str) -> String {
    text.split('\n')
        .map(printable)
        .collect::<Vec<_>>()
        .join(join)
}

/// `sentence` with its first letter raised, to open a line with. By
/// character: cut by bytes, a sentence opening on anything past ASCII is a
/// panic.
pub(crate) fn opening(sentence: &str) -> String {
    let mut rest = sentence.chars();
    match rest.next() {
        Some(first) => std::iter::once(first.to_ascii_uppercase())
            .chain(rest)
            .collect(),
        None => String::new(),
    }
}

/// The requests half of a summary line: what was spent, or the promise that
/// nothing was.
pub fn spent(n: u32) -> String {
    if n > 0 {
        format!(" - {}", requests(n))
    } else {
        " - without touching the network".to_string()
    }
}

/// The date a crossing's summary names: the older of the two captures, because
/// a crossing is only as recent as its staler half.
pub fn stored_on_the_older_of(a: snob_core::Epoch, b: snob_core::Epoch) -> String {
    stored_on(a.min(b))
}

/// The refusal shared by the crossings and the summary.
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

/// The walk is asleep on the day's accounts and will go on by itself.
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

/// What `snob watch once <name> --webhook ...` says before it asks about
/// `name`'s lists: that what changes in them goes to `destination`, shown as
/// every address is (`webhook::shown`).
pub fn sent_to(name: &str, destination: &str) -> String {
    format!(
        "What changes in @{}'s lists is sent to {}.",
        printable(snob_engine::actions::lists::target::clean(name)),
        snob_engine::automation::monitor::webhook::shown(destination)
    )
}

/// What the scheduled monitor says when the run that is due waits for power.
pub const BATTERY_CRITICAL_HOLD: &str = "the battery is critical; the run that is due waits \
     until the machine is on power or charged again";

/// What a walk says when it finds the machine slept in the middle of it.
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

/// "@someone followers" — what a run is walking, said the same way by every
/// command that walks something.
pub fn walking(kind: ListKind, subject: &str) -> String {
    format!("{subject} {kind}")
}

/// "3 unfollowers", plus what took the others away when anything did.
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

/// "1 answer", "12 answers": how many answers of the API `snob status`
/// counted.
pub fn answers(n: u32) -> String {
    match n {
        1 => "1 answer".to_string(),
        n => format!("{n} answers"),
    }
}

/// "1 account" / "12 accounts", for the headings and notes of the views.
pub fn accounts(n: usize) -> String {
    match n {
        1 => "1 account".to_string(),
        n => format!("{n} accounts"),
    }
}

/// "1 request" / "7 requests".
pub fn requests(n: u32) -> String {
    if n == 1 {
        "1 request".to_string()
    } else {
        format!("{n} requests")
    }
}

/// The closing advice for a message about an incomplete walk.
///
/// The other four — the hard page cap, a cursor that came back unchanged, two
/// empty pages, and several pages with nothing new — stop in the **middle** of
/// the pagination with a cursor stored.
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

/// The closing advice for a walk Instagram said it shows only part of.
pub const LIMITED_ADVICE: &str = "Instagram said it shows only part of this list, so reading it \
     again is likely to read the same part. What was read is kept, and never taken for the whole \
     list.";

/// [`why_incomplete`] of a walk's outcome: Instagram's limit when a page
/// said it ([`snob_engine::actions::lists::ListOutcome::limited`]).
pub fn why_short(outcome: &snob_engine::actions::lists::ListOutcome) -> Option<&'static str> {
    match outcome.limited {
        Some(_) => Some(snob_engine::foundations::sentences::LIMITED_BY_INSTAGRAM),
        None => why_incomplete(outcome.reason),
    }
}

/// [`try_again_advice`] of a walk's outcome, [`LIMITED_ADVICE`] when
/// Instagram said it shows only part of the list.
pub fn advice_of(outcome: &snob_engine::actions::lists::ListOutcome) -> &'static str {
    match outcome.limited {
        Some(_) => LIMITED_ADVICE,
        None => try_again_advice(outcome.reason, outcome.resumable),
    }
}

/// Why a walk did not finish, in the words the summary uses.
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

/// What the walker noticed, in the words the person watching it reads.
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

/// "pepito, carlos and 4 others", or `None` when there is nobody to name.
pub fn name_a_few(people: &[User], cap: usize) -> Option<String> {
    // A cap of zero would name nobody and count everybody, which is not a
    // sentence anyone wants to read. At least one name, always.
    let shown = cap.max(1).min(people.len());
    if shown == 0 {
        return None;
    }

    // Filtered here rather than at each consumer: this line is the first thing
    // `snob scan` prints, with no flag needed, and it also goes into the
    // markdown summary, whose escaping is about table cells rather than about
    // what a terminal obeys.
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

/// A schedule as clauses, ready to be joined into a sentence.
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

/// What the jitter does, or nothing at all when there is none.
///
/// **The wording is shared and the number is not.**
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
