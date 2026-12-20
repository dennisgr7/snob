use jiff::tz::TimeZone;
use snob_core::model::{ListKind, printable};
use snob_core::{Epoch, EpochMs, Pk};

use crate::foundations::exit::ExitError;
use crate::foundations::facts::{ConsentInAdvance, Held, Provenance};
use snob_core::outcome::Outcome;

pub const SIGNED_OUT_HERE: &str = "the session stored was signed out on this computer (a \
     logout or a purge, or its data was removed), so nothing is sent as it";

pub const SIGN_IN_AGAIN: &str = "run \"snob login\"";

pub fn label(pk: Pk, username: Option<&str>) -> String {
    match username {
        Some(name) => format!("@{}", printable(name)),
        None => format!("account {pk}"),
    }
}

pub fn target_label(target: Option<&str>) -> String {
    match target {
        Some(name) => format!("@{}", printable(name)),
        None => "your account".to_string(),
    }
}

pub fn stored_on(taken_at: Epoch) -> String {
    format_epoch(taken_at, "earlier")
}

pub fn dated(at: Epoch) -> String {
    wall_clock(at, &TimeZone::system())
        .map(|t| t.strftime("%b %-d, %Y").to_string())
        .unwrap_or_else(|| "sometime".to_string())
}

pub fn cooldown_ends_at(until_ms: EpochMs) -> String {
    format_epoch(until_ms.to_epoch(), "later")
}

pub fn held_until(held: &Held) -> String {
    if held.braked.is_empty() {
        format!(
            "the account is in cooldown until {}",
            cooldown_ends_at(held.until_ms)
        )
    } else {
        brake_sentence(held.until_ms, &held.braked)
    }
}

pub fn refuse_held(held: &Held, doing: &str) -> anyhow::Error {
    ExitError::new(
        Outcome::RateLimited,
        format!("{}, so {doing}", held_until(held)),
    )
    .with_cooldown_until(held.until_ms)
    .into()
}

fn brake_sentence(until_ms: EpochMs, accounts: &[String]) -> String {
    let named = and_list(accounts).unwrap_or_else(|| "more than one account".to_string());
    format!(
        "every account is paused until {} because Instagram pushed back on {named} \
         within an hour",
        cooldown_ends_at(until_ms)
    )
}

fn format_epoch(at: Epoch, unknown: &str) -> String {
    format_epoch_in(at, unknown, &TimeZone::system())
}

pub fn format_epoch_in(at: Epoch, unknown: &str, zone: &TimeZone) -> String {
    wall_clock(at, zone)
        .map(|t| t.strftime("%b %-d at %H:%M").to_string())
        .unwrap_or_else(|| unknown.to_string())
}

fn wall_clock(at: Epoch, zone: &TimeZone) -> Option<jiff::civil::DateTime> {
    jiff::Timestamp::from_second(at.get())
        .ok()
        .map(|at| zone.to_datetime(at))
}

pub fn refuse_different_moments(
    a: Provenance,
    b: Provenance,
    a_at: Epoch,
    b_at: Epoch,
) -> anyhow::Error {
    let either = |wanted: Provenance| a == wanted || b == wanted;
    let (code, hint, reason) = if either(Provenance::Cooldown) {
        (
            Outcome::RateLimited,
            "Run it again once the cooldown lifts.",
            DIFFERENT_MOMENTS,
        )
    } else if either(Provenance::CacheFlag) {
        (
            Outcome::Error,
            "Run it again without --offline, so both lists are checked against the account.",
            STORED_MOMENTS,
        )
    } else {
        (
            Outcome::Error,
            "Instagram could not be reached to check either list. Run it again in a while.",
            DIFFERENT_MOMENTS,
        )
    };

    ExitError::new(
        code,
        format!(
            "the two stored lists are from different moments ({} and {}), so crossing \
             them would invent results.",
            stored_on(a_at),
            stored_on(b_at)
        ),
    )
    .with_hint(hint)
    .with_reason(reason)
    .into()
}

pub const STORED_MOMENTS: &str = "stored_moments";

pub const DIFFERENT_MOMENTS: &str = "different_moments";

#[derive(Debug, Clone, Copy)]
pub enum Blocked<'a> {
    RefreshWanted,
    AccountUnknown(&'a str),
    NothingStored(ListKind),
}

pub fn refuse_in_cooldown(held: &Held, blocked: Blocked<'_>) -> anyhow::Error {
    let lifts = held.until_ms;
    let held = held_until(held);
    let detail = match blocked {
        Blocked::RefreshWanted => format!("{held}; --refresh cannot walk until it lifts"),
        Blocked::AccountUnknown(name) => format!(
            "{held}, and no list of @{} is stored to serve in the meantime",
            printable(name)
        ),
        Blocked::NothingStored(kind) => format!(
            "{held}, and no complete snapshot of the {kind} list is stored, so there \
             is nothing to serve"
        ),
    };
    ExitError::new(Outcome::RateLimited, detail)
        .with_cooldown_until(lifts)
        .into()
}

pub fn refuse_cooldown_mid_walk(held: &Held) -> anyhow::Error {
    ExitError::new(
        Outcome::RateLimited,
        format!("{}; nothing can be walked until it lifts", held_until(held)),
    )
    .with_cooldown_until(held.until_ms)
    .into()
}

pub fn walked_elsewhere(target: Option<&str>, kind: ListKind) -> anyhow::Error {
    let who = target_label(target);
    let minutes = crate::store::db::snapshots::CLAIM_TTL_SECS / 60;
    ExitError::new(
        Outcome::Error,
        format!(
            "another snob is walking {who}'s {kind} list right now; run this again \
             once it has finished, and it will use what that walk stored.\n\
             A walk that stopped without letting go is taken over after {minutes} minutes."
        ),
    )
    .with_reason("walked_elsewhere")
    .into()
}

pub const READING_SOMEBODY_ELSES_LIST: &str = "this reads a list that belongs to somebody else, and lands their followers \
     in your local database. It is also a heavier request than reading your own, \
     and Instagram is readier to refuse it";

pub fn over_the_day(needed: u64, left: u64) -> String {
    format!(
        "the rest of this list is about {needed} accounts and today's budget has {left} left. \
         Reading more than that in a day is the pattern Instagram answers with an \
         automated-activity warning"
    )
}

pub const LIMITED_BY_INSTAGRAM: &str = "Instagram shows only part of this list";

pub const LIMITED_REASON: &str = "list_limited";

pub fn limited_before(kind: ListKind, shown: u64, declared: Option<u64>, on: Epoch) -> String {
    let of = match declared {
        Some(declared) => format!(" of the {declared} it declares"),
        None => String::new(),
    };
    format!(
        "when this {kind} list was last read, on {}, Instagram showed only {shown} accounts{of} \
         and said it shows only part of it; this walk is likely to read the same part, which is \
         kept but never taken for the whole list",
        stored_on(on)
    )
}

pub const PAUSING_BY_DEFAULT: &str = "it will pause when the budget runs out and continue on \
     its own; --same-day finishes it today instead";

pub const BATTERY_CRITICAL_STOP: &str = "the battery is critical; the walk stops here, \
     and the next run picks it up from this page";

pub const BATTERY_CRITICAL_SKIP: &str =
    "the battery is critical; this run reads no more lists, and the next run reads them";

pub fn rest_left(left: std::time::Duration) -> String {
    match left.as_secs().div_ceil(60) {
        1 => "1 minute".to_string(),
        minutes => format!("{minutes} minutes"),
    }
}

pub fn time_left(least: u64, most: u64) -> String {
    let (least, most) = (least.min(most), least.max(most));
    let minutes = |n: u64| {
        if n == 1 {
            "1 minute".to_string()
        } else {
            format!("{n} minutes")
        }
    };
    match (least.div_ceil(60), most.div_ceil(60)) {
        (_, 0) => "under a minute".to_string(),
        (low, high) if low == high => format!("about {}", minutes(high)),
        (0, high) => format!("up to {}", minutes(high)),
        (low, high) => format!("about {low} to {high} minutes"),
    }
}

pub fn ask_to_continue(shown: &str) -> String {
    format!("Continue with {shown}?")
}

pub fn refuse_unattended(refused: String, in_advance: String) -> anyhow::Error {
    ExitError::new(
        Outcome::Interrupted,
        format!("{refused}, and there is no terminal to ask at. {in_advance}"),
    )
    .with_reason("consent_required")
    .into()
}

pub fn refuse_unconsented(shown: &str, in_advance: ConsentInAdvance) -> anyhow::Error {
    let in_advance = match in_advance {
        ConsentInAdvance::Flag => "Pass -y to confirm in advance.".to_string(),
        ConsentInAdvance::WatchConfig => format!(
            "Run \"snob watch setup\" to answer it once, or ask about {shown} \
             while you are here."
        ),
    };
    refuse_unattended(
        format!("reading {shown}'s lists needs confirmation"),
        in_advance,
    )
}

pub fn refuse_declined(shown: &str) -> anyhow::Error {
    ExitError::new(
        Outcome::Interrupted,
        format!("nothing was done: {shown} was not confirmed"),
    )
    .with_reason("declined")
    .into()
}

pub fn own_writes_applied(
    taken_at: Epoch,
    applied: &[crate::store::db::own_writes::Applied],
) -> String {
    use crate::store::db::own_writes::Verb;
    let named = |verb: Verb| -> Vec<String> {
        applied
            .iter()
            .filter(|change| change.verb == verb)
            .map(|change| match &change.username {
                Some(name) => format!("@{}", printable(name)),
                None => format!("account {}", change.pk),
            })
            .collect()
    };
    let mut done = Vec::new();
    if let Some(names) = and_list(&named(Verb::Unfollow)) {
        done.push(format!("unfollowed {names}"));
    }
    if let Some(names) = and_list(&named(Verb::Follow)) {
        done.push(format!("followed {names}"));
    }
    if let Some(names) = and_list(&named(Verb::Request)) {
        done.push(format!("only requested {names}"));
    }
    let changes = if applied.len() == 1 {
        "1 change".to_string()
    } else {
        format!("{} changes", applied.len())
    };
    format!(
        "the following list stored on {} is shown with {changes} you made through snob \
         since ({}); it was not read again",
        stored_on(taken_at),
        done.join(" and ")
    )
}

pub fn serving_stored_in_cooldown(held: &Held, kind: ListKind, taken_at: Epoch) -> String {
    format!(
        "{}; serving the {kind} list stored on {}",
        held_until(held),
        stored_on(taken_at)
    )
}

pub fn poll_failed_serving_stored(error: &anyhow::Error) -> String {
    format!(
        "could not check for changes ({}); using the stored list",
        what_went_wrong(error)
    )
}

pub fn poll_failed(error: &anyhow::Error) -> String {
    format!("could not read the profile ({})", what_went_wrong(error))
}

fn what_went_wrong(error: &anyhow::Error) -> String {
    match error
        .chain()
        .next()
        .and_then(|head| head.downcast_ref::<snob_ig::error::IgError>())
    {
        Some(instagram) => what_instagram_said(instagram),
        None => error.to_string(),
    }
}

pub fn refuse_private(username: &str, requested: bool) -> anyhow::Error {
    if requested {
        return anyhow::anyhow!(
            "@{} is private and your follow request has not been accepted yet, \
             so its lists cannot be read",
            printable(username)
        );
    }
    anyhow::anyhow!(
        "@{} is a private account you do not follow, so its lists cannot be read",
        printable(username)
    )
}

pub fn counters_unknowable(username: &str) -> String {
    format!(
        "Instagram would not serve the profile of @{}, so its id came from search \
         instead. That route carries no follower or following counts, so this run \
         cannot tell a truncated list from a complete one, and cannot judge whether \
         a cached list is still current.",
        printable(username)
    )
}

pub fn refuse_nothing_looked_at(name: &str, code: Outcome) -> anyhow::Error {
    ExitError::new(
        code,
        format!(
            "nothing could be looked at for @{} this time, and nothing is stored \
             about that account yet to report against",
            printable(name)
        ),
    )
    .into()
}

pub fn refuse_never_walked(name: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "nothing is stored about @{}. Run \"snob followers {}\" once and the monitor \
         will have something to compare against from then on.",
        printable(name),
        printable(name),
    )
}

pub fn advice_for(error: &snob_ig::error::IgError) -> Option<&'static str> {
    use snob_ig::error::IgError;
    match error {
        IgError::SessionExpired => Some("run \"snob login\" again"),
        IgError::SignedOutHere => Some(SIGN_IN_AGAIN),
        IgError::WaitTooLong { .. } => Some(
            "run it again later, or with a longer --max-wait; \"snob status --budget\" says \
             when the budget has room",
        ),
        IgError::BrowserOnly { .. } => {
            Some("run it again without SNOB_NO_BROWSER, which keeps snob's browser closed")
        }
        IgError::NoCsrfToken => Some(
            "run \"snob login --browser\", or, with SNOB_NO_BROWSER, pass the token with \
             \"snob login --paste --csrftoken\"",
        ),
        _ => None,
    }
}

pub fn what_instagram_said(error: &snob_ig::error::IgError) -> String {
    match advice_for(error) {
        Some(advice) => format!("{error}; {advice}"),
        None => error.to_string(),
    }
}

pub fn refuse_nothing_stored(kind: ListKind, target: Option<&str>) -> anyhow::Error {
    let target = target.map(|name| printable(name.strip_prefix('@').unwrap_or(name)));
    let (of, command) = match &target {
        Some(name) => (format!(" of @{name}"), format!("snob {kind} {name}")),
        None => (String::new(), format!("snob {kind}")),
    };
    ExitError::new(Outcome::Error, format!("no {kind} list{of} is stored"))
        .with_reason("nothing_stored")
        .with_hint(format!(
            "run \"{command}\" once, or drop --offline, which says not to look for one"
        ))
        .into()
}

pub fn and_list(names: &[String]) -> Option<String> {
    match names.split_last()? {
        (last, []) => Some(last.clone()),
        (last, rest) => Some(format!("{} and {last}", rest.join(", "))),
    }
}

pub fn no_session() -> anyhow::Error {
    ExitError::new(Outcome::NoSession, "no session is stored")
        .with_hint("run \"snob login\"")
        .into()
}

pub fn signed_out_here() -> anyhow::Error {
    ExitError::new(Outcome::NoSession, SIGNED_OUT_HERE)
        .with_hint(SIGN_IN_AGAIN)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn naming_a_target_takes_out_what_a_terminal_would_obey() {
        let shown = target_label(Some("friend\u{1b}[2K"));
        assert!(!shown.contains('\x1b'), "{shown:?}");
        assert_eq!(shown, "@friend[2K");

        assert_eq!(target_label(None), "your account");
    }

    #[test]
    fn the_time_left_is_one_figure_when_both_ends_are_the_same_minute() {
        assert_eq!(time_left(0, 0), "under a minute");
        assert_eq!(time_left(3, 10), "about 1 minute");
        assert_eq!(time_left(61, 90), "about 2 minutes");
        assert_eq!(time_left(30, 200), "about 1 to 4 minutes");
        assert_eq!(time_left(0, 200), "up to 4 minutes");
        assert_eq!(time_left(0, 45), "up to 1 minute");
        assert_eq!(
            time_left(400, 130),
            "about 3 to 7 minutes",
            "in either order"
        );
    }

    #[test]
    fn the_rest_left_is_said_in_minutes_rounded_up() {
        let secs = std::time::Duration::from_secs;
        assert_eq!(rest_left(secs(1)), "1 minute");
        assert_eq!(rest_left(secs(60)), "1 minute");
        assert_eq!(rest_left(secs(61)), "2 minutes");
        assert_eq!(rest_left(secs(483)), "9 minutes");
    }

    #[test]
    fn a_date_out_of_range_still_reads_as_something() {
        assert_eq!(stored_on(Epoch::new(i64::MAX)), "earlier");
        assert_eq!(cooldown_ends_at(EpochMs::new(i64::MAX)), "later");
        assert_eq!(
            format_epoch_in(Epoch::new(1_722_700_000), "earlier", &TimeZone::UTC),
            "Aug 3 at 15:46"
        );
        assert_eq!(
            format_epoch_in(
                EpochMs::new(1_722_700_000_000).to_epoch(),
                "later",
                &TimeZone::UTC
            ),
            "Aug 3 at 15:46"
        );
    }

    #[test]
    fn a_moment_is_printed_in_the_zone_the_reader_is_in() {
        let madrid_in_august = TimeZone::fixed(jiff::tz::offset(2));
        assert_eq!(
            format_epoch_in(Epoch::new(1_722_700_000), "earlier", &madrid_in_august),
            "Aug 3 at 17:46"
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_machine_s_zone_is_found_with_nothing_beside_the_binary() {
        let zone = TimeZone::try_system().expect("the zone Windows is set to");
        assert!(zone.iana_name().is_some(), "{zone:?}");
    }

    #[test]
    fn a_moment_names_its_month_and_does_not_pad_its_day() {
        let zone = TimeZone::UTC;
        assert_eq!(
            format_epoch_in(Epoch::new(1_722_700_000 - 2 * 86_400), "earlier", &zone),
            "Aug 1 at 15:46"
        );
        assert_eq!(
            format_epoch_in(Epoch::new(0), "earlier", &zone),
            "Jan 1 at 00:00"
        );
    }

    #[test]
    fn names_are_joined_as_a_sentence_says_them() {
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(and_list(&[]), None);
        assert_eq!(and_list(&names(&["@a"])).as_deref(), Some("@a"));
        assert_eq!(
            and_list(&names(&["@a", "@b"])).as_deref(),
            Some("@a and @b")
        );
        assert_eq!(
            and_list(&names(&["@a", "@b", "@c"])).as_deref(),
            Some("@a, @b and @c")
        );
    }

    #[test]
    fn the_brake_names_the_accounts_behind_it() {
        let held = Held {
            until_ms: EpochMs::new(1_722_700_000_000),
            braked: vec!["@one".to_string(), "@two".to_string()],
        };
        let error = refuse_in_cooldown(&held, Blocked::NothingStored(ListKind::Followers));
        let text = error.to_string();
        assert!(text.starts_with("every account is paused until"), "{text}");
        assert!(
            text.contains("pushed back on @one and @two within an hour"),
            "{text}"
        );
        assert_eq!(
            crate::foundations::exit::from_chain(&error),
            Some(Outcome::RateLimited)
        );

        let three = ["@a", "@b", "@c"].map(String::from);
        assert!(
            brake_sentence(held.until_ms, &three).contains("@a, @b and @c"),
            "three accounts are listed as a sentence would"
        );
    }
}
