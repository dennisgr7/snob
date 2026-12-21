use super::*;
use snob_core::Pk;
use snob_core::{Epoch, EpochMs};
use snob_engine::actions::lists::{ListOutcome, Provenance};
use snob_engine::foundations::sentences::{
    Blocked, refuse_cooldown_mid_walk, refuse_different_moments, refuse_in_cooldown,
    refuse_nothing_stored, what_instagram_said,
};
use snob_engine::session::app::Held;

#[test]
fn the_destination_is_said_without_its_secret() {
    let said = sent_to("@friend", "https://hooks.slack.com/services/T0/B0/secret");
    assert!(said.contains("@friend's lists"), "{said}");
    assert!(said.contains("hooks.slack.com"), "{said}");
    assert!(!said.contains("secret"), "{said}");
}

#[test]
fn nothing_stored_names_whose_list_it_is() {
    let theirs = refuse_nothing_stored(ListKind::Followers, Some("@user3"));
    let json = error_json_for(&theirs, None);
    assert_eq!(json["error"]["reason"], "nothing_stored");
    assert_eq!(
        json["error"]["message"],
        "no followers list of @user3 is stored"
    );
    let hint = json["error"]["hint"].as_str().unwrap();
    assert!(hint.contains("run \"snob followers user3\" once"), "{hint}");
    let own = refuse_nothing_stored(ListKind::Following, None);
    let json = error_json_for(&own, None);
    assert!(
        json["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("run \"snob following\" once"),
        "{json}"
    );
}

#[test]
fn a_cooldown_refusal_says_when_it_lifts_in_its_json() {
    let held = Held {
        until_ms: EpochMs::new(1_700_000_000_000),
        braked: Vec::new(),
    };
    for refused in [
        refuse_in_cooldown(&held, Blocked::RefreshWanted),
        refuse_in_cooldown(&held, Blocked::NothingStored(ListKind::Followers)),
        refuse_cooldown_mid_walk(&held),
    ] {
        let json = error_json_for(&refused, None);
        assert_eq!(
            json["error"]["cooldown_until"],
            serde_json::json!(held.until_ms.to_epoch()),
            "{json}"
        );
        assert_eq!(json["error"]["code"], "rate_limited");
    }
}

#[test]
fn a_refusal_by_the_write_cap_says_when_it_frees_in_its_json() {
    let free_at = EpochMs::new(1_700_000_000_500);
    let refused = snob_engine::agents::mcp_acts::write_cap_reached(10, free_at);
    let json = error_json_for(&refused, None);
    assert_eq!(
        json["error"]["retry_at"],
        serde_json::json!(free_at.to_epoch_not_before()),
        "{json}"
    );
    assert_eq!(json["error"]["reason"], "mcp_write_cap");
    assert!(json["error"]["cooldown_until"].is_null(), "{json}");
}

#[test]
fn a_wait_past_the_limit_has_a_reason_of_its_own() {
    let error = anyhow::Error::new(IgError::WaitTooLong {
        wait: std::time::Duration::from_secs(900),
        limit: std::time::Duration::from_secs(300),
    });
    let json = error_json_for(&error, None);
    assert_eq!(json["error"]["code"], "interrupted");
    assert_eq!(json["error"]["reason"], "budget_wait");
}

#[test]
fn the_layout_survives_the_filter_and_an_escape_sequence_does_not() {
    let hostile = "first line\u{1b}[2K\u{1b}[A\nsecond line";
    let out = indented(hostile);

    assert!(
        !out.chars().any(|c| c.is_control() && c != '\n'),
        "{out:?} reaches a terminal"
    );
    assert_eq!(
        out.lines().count(),
        2,
        "the deliberate break between sentences is not the filter's business: {out:?}"
    );
    assert!(out.starts_with("first line"));
    assert!(out.trim_end().ends_with("second line"));
}

fn people(names: &[&str]) -> Vec<User> {
    names
        .iter()
        .enumerate()
        .map(|(i, name)| User {
            pk: Pk::new(i as u64 + 1),
            username: (*name).into(),
            full_name: None,
            is_private: None,
            is_verified: None,
            pfp_url: None,
            pfp_anonymous: None,
            you_follow: None,
            you_requested: None,
        })
        .collect()
}

#[test]
fn nobody_is_not_a_sentence() {
    assert_eq!(name_a_few(&[], 3), None);
}

#[test]
fn a_hostile_name_cannot_drive_the_terminal() {
    let hostile = people(&["ana\u{1b}[2K", "lu\u{202e}is"]);
    let line = name_a_few(&hostile, 3).unwrap();
    assert!(!line.contains('\u{1b}'), "{line:?}");
    assert!(!line.contains('\u{202e}'), "{line:?}");
    assert_eq!(line, "@ana[2K and @luis");
}

#[test]
fn one_name_stands_alone() {
    assert_eq!(name_a_few(&people(&["ana"]), 3).unwrap(), "@ana");
}

#[test]
fn the_last_one_joins_with_and() {
    assert_eq!(
        name_a_few(&people(&["ana", "luis"]), 3).unwrap(),
        "@ana and @luis"
    );
    assert_eq!(
        name_a_few(&people(&["ana", "luis", "eva"]), 3).unwrap(),
        "@ana, @luis and @eva"
    );
}

#[test]
fn past_the_cap_the_rest_are_counted() {
    let five = people(&["ana", "luis", "eva", "juan", "sara"]);
    assert_eq!(
        name_a_few(&five, 3).unwrap(),
        "@ana, @luis, @eva and 2 others"
    );
    assert_eq!(
        name_a_few(&five, 4).unwrap(),
        "@ana, @luis, @eva, @juan and 1 other"
    );
    assert_eq!(
        name_a_few(&five, 5).unwrap(),
        "@ana, @luis, @eva, @juan and @sara"
    );
}

#[test]
fn a_stopped_run_is_filtered_even_though_it_carries_no_label() {
    let hostile = "gh\u{1b}[2K\u{1b}[A";
    let error: anyhow::Error = ExitError::new(
        Outcome::Interrupted,
        format!(
            "reading @{hostile}'s lists needs confirmation, and a scheduled run has \
                 nobody to ask.\nRun \"snob watch setup\" to answer it once."
        ),
    )
    .into();

    let out = rendered(&error);

    assert!(
        !out.chars().any(|c| c.is_control() && c != '\n'),
        "{out:?} reaches a terminal"
    );
    assert!(out.contains("@gh"), "the name is still shown: {out}");
    assert!(
        !out.contains("error:"),
        "stopping a run is not a failure to report: {out}"
    );
    let mut lines = out.lines();
    assert!(lines.next().is_some_and(|l| l.starts_with("reading @gh")));
    assert_eq!(
        lines.next(),
        Some("Run \"snob watch setup\" to answer it once.")
    );
    assert_eq!(lines.next(), None);
}

#[test]
fn a_cooldown_refusal_cannot_be_made_to_erase_the_line_above_it() {
    let name = "gh\u{1b}[2K\u{1b}[A";
    let error = refuse_in_cooldown(&own_cooldown(1_000), Blocked::AccountUnknown(name));
    let message = error.to_string();

    assert!(
        !message.chars().any(|c| c.is_control()),
        "{message:?} is printed to a terminal"
    );
    assert!(
        message.contains("@gh"),
        "the name is still shown: {message}"
    );
}

fn stopped(reason: StopReason, stopped_by: Option<Outcome>) -> ListOutcome {
    ListOutcome {
        stopped_by,
        ..ListOutcome::for_test(Provenance::Walked, reason)
    }
}

#[test]
fn a_failure_in_json_carries_the_code_the_hint_and_the_address() {
    let hostile = "gh\u{1b}[2K";
    let error: anyhow::Error = anyhow::Error::new(IgError::Challenge {
        url: Some("https://www.instagram.com/challenge/".into()),
    })
    .context(format!("could not read @{hostile}'s followers list"));
    let json = error_json_for(&error, None);
    let error = &json["error"];

    assert_eq!(error["code"], "challenge");
    assert_eq!(error["exit"], 4);
    assert_eq!(error["message"], "could not read @gh[2K's followers list");
    assert_eq!(error["url"], "https://www.instagram.com/challenge/");
    assert_eq!(error["causes"].as_array().map(Vec::len), Some(1));

    let advised: anyhow::Error = ExitError::new(Outcome::NoSession, "no session")
        .with_hint("run \"snob login\"")
        .into();
    let json = error_json_for(&advised, None);
    assert_eq!(json["error"]["code"], "no_session");
    assert_eq!(json["error"]["hint"], "run \"snob login\"");
    assert!(json["error"]["url"].is_null());
    assert!(json["error"]["reason"].is_null());

    let busy: anyhow::Error = ExitError::new(Outcome::Error, "held elsewhere")
        .with_reason("busy")
        .into();
    let json = error_json_for(&busy, None);
    assert_eq!(json["error"]["code"], "error");
    assert_eq!(json["error"]["reason"], "busy");
}

#[test]
fn a_failure_in_json_names_the_account_it_acted_as() {
    let error = anyhow::anyhow!("it failed");
    assert!(error_json_for(&error, None)["viewer"].is_null());

    let viewer = Viewer {
        pk: snob_core::Pk::new(42),
        username: Some("me\u{1b}[2K".into()),
    };
    let json = error_json_for(&error, Some(&viewer));
    assert_eq!(json["viewer"]["pk"], 42);
    assert_eq!(json["viewer"]["username"], "me[2K");
    assert_eq!(json["error"]["message"], "it failed");
}

#[test]
fn refusing_names_the_list_the_misreading_and_the_code() {
    let error = refuse_incomplete(
        ListKind::Followers,
        &stopped(StopReason::RateLimit, None),
        "they did not follow you",
    );
    let text = error.to_string();
    assert!(text.contains("followers list"), "{text}");
    assert!(text.contains("they did not follow you"), "{text}");
    assert!(hint_of(&error).unwrap().contains("starts over"));

    assert_eq!(
        snob_engine::foundations::exit::from_chain(&error),
        Some(Outcome::RateLimited)
    );
}

#[test]
fn a_refusal_carries_the_code_of_whatever_stopped_the_walk() {
    for (reason, expected) in [
        (StopReason::Canceled, Outcome::Interrupted),
        (StopReason::RateLimit, Outcome::RateLimited),
        (StopReason::SessionInvalid, Outcome::NoSession),
        (StopReason::Truncated, Outcome::Error),
    ] {
        let error = refuse_incomplete(ListKind::Following, &stopped(reason, None), "whatever");
        assert_eq!(
            snob_engine::foundations::exit::from_chain(&error),
            Some(expected),
            "{reason:?}"
        );
    }
}

#[test]
fn a_challenge_keeps_its_own_code_under_a_session_invalid_stop() {
    let error = refuse_incomplete(
        ListKind::Followers,
        &stopped(StopReason::SessionInvalid, Some(Outcome::Challenge)),
        "whatever",
    );
    assert_eq!(
        snob_engine::foundations::exit::from_chain(&error),
        Some(Outcome::Challenge)
    );
}

#[test]
fn a_dead_session_is_not_told_to_try_again() {
    for resumable in [false, true] {
        let advice = try_again_advice(StopReason::SessionInvalid, resumable);
        assert!(!advice.contains("continue where it left off"), "{advice}");
        assert!(advice.contains("Instagram asked for"), "{advice}");
    }
}

fn hint_of(error: &anyhow::Error) -> Option<String> {
    error
        .chain()
        .find_map(|c| c.downcast_ref::<ExitError>())
        .and_then(ExitError::hint)
        .map(str::to_string)
}

#[test]
fn a_refusal_keeps_its_advice_apart_from_what_happened() {
    let error = refuse_incomplete(
        ListKind::Followers,
        &stopped(StopReason::RateLimit, None),
        "they did not follow you",
    );
    assert!(error.to_string().contains("would be wrong"), "{error}");
    assert!(
        !error.to_string().contains("Run it again"),
        "the advice is not part of what happened: {error}"
    );
    assert!(hint_of(&error).unwrap().contains("starts over"));
}

#[test]
fn different_moments_are_explained_by_why_nobody_checked() {
    let throttled = refuse_different_moments(
        Provenance::Cooldown,
        Provenance::Cooldown,
        Epoch::new(0),
        Epoch::new(1),
    );
    assert!(hint_of(&throttled).unwrap().contains("cooldown lifts"));
    assert_eq!(
        snob_engine::foundations::exit::from_chain(&throttled),
        Some(Outcome::RateLimited)
    );

    let asked_for = refuse_different_moments(
        Provenance::CacheFlag,
        Provenance::CacheFlag,
        Epoch::new(0),
        Epoch::new(1),
    );
    let hint = hint_of(&asked_for).unwrap();
    assert!(hint.contains("--offline"), "{hint}");
    assert!(!hint.contains("cooldown"), "{hint}");
    assert_eq!(
        snob_engine::foundations::exit::from_chain(&asked_for),
        Some(Outcome::Error)
    );
    let reason = |error: &anyhow::Error| {
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<ExitError>())
            .and_then(ExitError::reason)
    };
    assert_eq!(reason(&asked_for), Some("stored_moments"));
    assert_eq!(reason(&throttled), Some("different_moments"));

    let nobody_could_check = refuse_different_moments(
        Provenance::PollFailed,
        Provenance::PollFailed,
        Epoch::new(0),
        Epoch::new(1),
    );
    assert_eq!(reason(&nobody_could_check), Some("different_moments"));
    let hint = hint_of(&nobody_could_check).unwrap();
    assert!(!hint.contains("--offline"), "{hint}");
    assert!(!hint.contains("cooldown"), "{hint}");
    assert_eq!(
        snob_engine::foundations::exit::from_chain(&nobody_could_check),
        Some(Outcome::Error)
    );

    for error in [&throttled, &asked_for, &nobody_could_check] {
        assert!(error.to_string().contains("different moments"), "{error}");
    }
}

#[test]
fn a_cooldown_refusal_names_what_is_missing() {
    let cases = [
        (Blocked::RefreshWanted, "--refresh"),
        (Blocked::AccountUnknown("someone"), "@someone"),
        (Blocked::NothingStored(ListKind::Followers), "followers"),
    ];
    for (blocked, expected) in cases {
        let error = refuse_in_cooldown(&own_cooldown(1_722_700_000_000), blocked);
        let text = error.to_string();
        assert!(text.contains(expected), "{text}");
        assert!(text.contains("in cooldown until"), "{text}");
        assert_eq!(
            snob_engine::foundations::exit::from_chain(&error),
            Some(Outcome::RateLimited)
        );
    }
}

fn own_cooldown(until_ms: i64) -> Held {
    Held {
        until_ms: EpochMs::new(until_ms),
        braked: Vec::new(),
    }
}

#[test]
fn continuation_lines_sit_under_the_label() {
    let indented = indented(
        "first
second
third",
    );
    assert_eq!(
        indented,
        "first
       second
       third"
    );
    assert_eq!(super::indented("only one"), "only one");
}

#[test]
fn the_count_only_mentions_filtering_when_something_was_filtered() {
    assert_eq!(
        counted(3, 3, 3, "unfollower", "unfollowers"),
        "3 unfollowers"
    );
    assert_eq!(
        counted(3, 3, 10, "unfollower", "unfollowers"),
        "3 unfollowers (of 10, the rest filtered out)"
    );
}

#[test]
fn a_cap_is_reported_as_a_cap() {
    assert_eq!(
        counted(3, 10, 10, "unfollower", "unfollowers"),
        "3 unfollowers (of 10, trimmed by --limit)"
    );
    assert_eq!(
        counted(2, 4, 10, "unfollower", "unfollowers"),
        "2 unfollowers (of 10: 6 filtered out, the rest trimmed by --limit)"
    );
}

#[test]
fn a_count_of_one_reads_as_one() {
    assert_eq!(
        counted(1, 1, 1, "unfollower", "unfollowers"),
        "1 unfollower"
    );
    assert_eq!(
        counted(1, 1, 9, "unfollower", "unfollowers"),
        "1 unfollower (of 9, the rest filtered out)"
    );
    assert_eq!(
        counted(0, 0, 0, "unfollower", "unfollowers"),
        "0 unfollowers"
    );
}

#[test]
fn the_request_count_is_pluralized() {
    assert_eq!(count(0_u32, "request"), "0 requests");
    assert_eq!(count(1_u32, "request"), "1 request");
    assert_eq!(count(2_usize, "request"), "2 requests");
    assert_eq!(plural(1_u64), "");
    assert_eq!(plural(0_u64), "s");
}

#[test]
fn the_advice_depends_on_the_stop_reason() {
    assert!(try_again_advice(StopReason::RateLimit, false).contains("starts over"));
    for reason in [
        StopReason::Canceled,
        StopReason::PageLimit,
        StopReason::Network,
        StopReason::RateLimit,
    ] {
        assert!(try_again_advice(reason, true).contains("continue where it left off"));
    }
}

fn offers_a_continuation(advice: &str) -> bool {
    advice.contains("continue where it left off") || advice.contains("continues from")
}

#[test]
fn nothing_is_offered_to_continue_when_there_is_nothing_stored() {
    for reason in [
        StopReason::Canceled,
        StopReason::PageLimit,
        StopReason::Network,
        StopReason::Truncated,
        StopReason::RateLimit,
    ] {
        let advice = try_again_advice(reason, false);
        assert!(
            !offers_a_continuation(advice),
            "{reason:?} offered a continuation: {advice}"
        );
        assert!(advice.contains("starts over"), "{reason:?}: {advice}");
    }
}

#[test]
fn a_truncated_walk_says_which_of_the_two_it_was() {
    let ended = try_again_advice(StopReason::Truncated, false);
    assert!(!offers_a_continuation(ended), "{ended}");
    assert!(ended.contains("starts over"), "{ended}");

    let stopped_short = try_again_advice(StopReason::Truncated, true);
    assert!(stopped_short.contains("continues from where it stopped"));
}

#[test]
fn the_advice_an_ig_error_carried_still_reaches_the_reader() {
    for (error, advice) in [
        (IgError::SessionExpired, "run \"snob login\" again"),
        (IgError::SignedOutHere, "run \"snob login\""),
        (
            IgError::NoCsrfToken,
            "run \"snob login --browser\", or, with SNOB_NO_BROWSER, pass the token with \
                 \"snob login --paste --csrftoken\"",
        ),
    ] {
        assert_eq!(
            what_instagram_said(&error),
            format!("{error}; {advice}"),
            "the two halves have to rejoin where they were joined before"
        );

        let said = error.to_string();
        let error: anyhow::Error = anyhow::Error::new(error);
        let out = rendered(&error);
        assert!(out.contains(&said), "{out}");
        assert!(out.contains("hint:"), "{out}");
        assert!(out.contains(advice), "{out}");

        let json = error_json_for(&error, None);
        assert_eq!(json["error"]["hint"], advice);
        assert_eq!(json["error"]["message"], said);
    }

    assert_eq!(advice_for(&IgError::TooManyRedirects), None);
    assert_eq!(
        what_instagram_said(&IgError::TooManyRedirects),
        IgError::TooManyRedirects.to_string()
    );
}

#[test]
fn a_cooldown_from_the_client_says_when_it_lifts() {
    let until_ms = EpochMs::new(1_700_000_000_000);
    let error = anyhow::Error::new(IgError::InCooldown { until_ms });

    let out = rendered(&error);
    assert!(out.contains("hint:"), "{out}");
    assert!(out.contains("it lifts "), "{out}");

    let json = error_json_for(&error, None);
    assert_eq!(
        json["error"]["cooldown_until"],
        serde_json::json!(until_ms.to_epoch())
    );
}

#[test]
fn a_failure_carries_one_piece_of_advice() {
    let from_the_client: anyhow::Error = anyhow::Error::new(IgError::SessionExpired);
    assert_eq!(rendered(&from_the_client).matches("hint:").count(), 1);

    let from_the_command: anyhow::Error =
        ExitError::new(Outcome::NoSession, "no session is stored")
            .with_hint("run \"snob login\"")
            .into();
    let out = rendered(&from_the_command);
    assert_eq!(out.matches("hint:").count(), 1, "{out}");
    assert!(out.contains("run \"snob login\"\n"), "{out}");
}

#[test]
fn every_warning_the_walk_raises_says_something() {
    assert!(
        pager_warning(Warning::EmptyAndNoCounter).contains("came back empty"),
        "{}",
        pager_warning(Warning::EmptyAndNoCounter)
    );
    for warning in [
        Warning::SameCursorTwice,
        Warning::TwoEmptyPages,
        Warning::GoingInCircles,
        Warning::EmptyAndNoCounter,
    ] {
        assert!(!pager_warning(warning).is_empty(), "{warning:?}");
    }

    let short = pager_warning(Warning::StoppedShort {
        walked: 39,
        declared: 21_631,
    });
    assert!(short.contains("39") && short.contains("21631"), "{short}");

    let deleted = pager_warning(Warning::ShortOfDeclared {
        walked: 80,
        declared: 100,
    });
    assert!(
        deleted.contains("80") && deleted.contains("100"),
        "{deleted}"
    );

    let repeated = pager_warning(Warning::Repeated {
        repeated: 9,
        received: 150,
    });
    assert!(
        repeated.contains("9 of the 150") && repeated.contains("cannot be compared"),
        "{repeated}"
    );
}

#[test]
fn every_incomplete_ending_has_something_to_say() {
    assert_eq!(why_incomplete(StopReason::Completed), None);
    for reason in StopReason::ALL {
        if reason != StopReason::Completed {
            assert!(why_incomplete(reason).is_some(), "{reason:?}");
        }
    }
}

#[test]
fn a_populated_error_object_serializes_to_the_contract_shape() {
    let viewer = Viewer {
        pk: snob_core::Pk::new(42),
        username: Some("me".into()),
    };
    let exit_err = ExitError::new(
        Outcome::RateLimited,
        "the walk stopped because the account is in cooldown",
    )
    .with_hint("try again after the cooldown lifts")
    .with_reason("walked_elsewhere")
    .with_cooldown_until(snob_core::EpochMs::new(1_773_583_200_000))
    .with_retry_at(snob_core::EpochMs::new(1_773_583_200_000));
    let wrapped = anyhow::Error::new(exit_err).context("could not read followers");
    let object = error_json_for(&wrapped, Some(&viewer));
    let pinned =
        snob_core::doc::error::sample().printed(serde_json::json!({ "pk": 42, "username": "me" }));
    assert_eq!(object, pinned);
    assert_eq!(
        serde_json::to_string(&object).unwrap(),
        serde_json::to_string(&pinned).unwrap()
    );
}

#[test]
fn a_line_asks_for_json_by_the_flag_or_the_format() {
    let asks = |line: &[&str]| asks_for_json(line.iter().map(std::ffi::OsString::from));
    assert!(asks(&["snob", "status", "--json"]));
    assert!(asks(&["snob", "followers", "--format", "json"]));
    assert!(asks(&["snob", "followers", "--format=ndjson"]));
    assert!(!asks(&["snob", "followers", "--format", "csv"]));
    assert!(!asks(&["snob", "followers", "json"]));
    assert!(!asks(&["snob", "fetch", "--", "--json"]));
}

#[test]
fn a_usage_error_is_the_error_object_exiting_2() {
    let printed = usage_json(
        "error: unexpected argument '--bogus' found\n\nUsage: snob followers [OPTIONS]\n\n\
         For more information, try '--help'.\n",
    );
    let error = &printed["error"];
    assert_eq!(error["message"], "unexpected argument '--bogus' found");
    assert_eq!(error["code"], "error");
    assert_eq!(error["reason"], "usage");
    assert_eq!(error["exit"], 2);
    assert_eq!(
        error["hint"],
        "Usage: snob followers [OPTIONS]\nFor more information, try '--help'."
    );
    assert_eq!(printed["viewer"], serde_json::Value::Null);
}
