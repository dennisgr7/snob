use super::samples;
use super::*;
use crate::EpochMs;
use crate::doc::error::Reason;
use crate::outcome::Outcome;
use proptest::prelude::*;

#[test]
fn every_event_round_trips_through_json() {
    let records = samples::records();
    let kinds: Vec<EventKind> = records.iter().map(|record| record.event.kind()).collect();
    assert_eq!(
        kinds,
        EventKind::ALL,
        "the samples hold one event of each kind, in order"
    );

    for record in records {
        let json = serde_json::to_string(&record).unwrap();
        let back: Record = serde_json::from_str(&json).unwrap();
        assert_eq!(back, record, "{json}");

        let written: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            written["event"]["kind"],
            record.event.kind().as_str(),
            "the kind a record's JSON carries is its kind's token"
        );
    }
}

#[test]
fn the_vocabulary_is_pinned() {
    // One token a line, so a renamed or removed one is a line of the diff.
    let mut pinned = String::new();
    for (name, tokens) in VOCABULARY.iter().chain([&("KEYS", KEYS)]) {
        pinned.push_str(name);
        pinned.push('\n');
        for token in *tokens {
            pinned.push_str(&format!("  {token}\n"));
        }
    }
    insta::assert_snapshot!("vocabulary", pinned);
}

#[test]
fn every_closed_set_is_listed_once_and_holds_each_token_once() {
    let mut names: Vec<&str> = VOCABULARY.iter().map(|(name, _)| *name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), VOCABULARY.len());
    for (name, tokens) in VOCABULARY {
        let mut sorted = tokens.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), tokens.len(), "{name} has a token twice");
    }
}

#[test]
fn a_token_reads_back_as_its_value() {
    for op in Op::ALL {
        assert_eq!(Op::parse(op.as_str()), Some(*op));
        assert_eq!(
            serde_json::to_string(op).unwrap(),
            format!("\"{}\"", op.as_str())
        );
    }
    assert_eq!(Op::parse("ClipsHome"), None);
    assert_eq!(McpTool::parse("snob_status"), Some(McpTool::Status));
}

#[test]
fn an_outcome_and_a_reason_are_written_as_their_tokens() {
    for outcome in Outcome::ALL {
        assert_eq!(
            serde_json::to_string(&outcome).unwrap(),
            format!("\"{}\"", outcome.as_str())
        );
    }
    for reason in Reason::ALL {
        assert_eq!(
            serde_json::to_string(reason).unwrap(),
            format!("\"{}\"", reason.as_str())
        );
    }
}

#[test]
fn an_export_is_offered_for_what_snob_got_wrong_and_nothing_else() {
    // An error with no reason, or a class that says snob misread something.
    assert!(worth_offering(Outcome::Error, None, None));
    assert!(worth_offering(
        Outcome::Error,
        None,
        Some(ErrorClass::Network)
    ));
    for class in [
        ErrorClass::Decode,
        ErrorClass::Unexpected,
        ErrorClass::QueryRefused,
        ErrorClass::Browser,
        ErrorClass::PageNotReady,
        ErrorClass::MutationNotFound,
        ErrorClass::TooLarge,
    ] {
        assert!(worth_offering(Outcome::Ok, None, Some(class)), "{class:?}");
        assert!(worth_offering(
            Outcome::Error,
            Some(Reason::Busy),
            Some(class)
        ));
    }

    // A rule working, Instagram pushing back, or the person.
    assert!(!worth_offering(Outcome::Ok, None, None));
    assert!(!worth_offering(
        Outcome::Error,
        Some(Reason::ConsentRequired),
        None
    ));
    assert!(!worth_offering(
        Outcome::Error,
        Some(Reason::Declined),
        None
    ));
    assert!(!worth_offering(Outcome::NoSession, None, None));
    assert!(!worth_offering(Outcome::RateLimited, None, None));
    assert!(!worth_offering(Outcome::Interrupted, None, None));
    for class in [
        ErrorClass::SessionExpired,
        ErrorClass::InCooldown,
        ErrorClass::RateLimited,
        ErrorClass::Challenge,
        ErrorClass::Canceled,
        ErrorClass::NoBrowser,
        ErrorClass::BrowserOnly,
        ErrorClass::Login,
    ] {
        assert!(
            !worth_offering(Outcome::Error, None, Some(class)),
            "{class:?}"
        );
    }
}

#[test]
fn a_failure_and_a_crash_weigh_more_than_the_rest() {
    let grade = |event: Event| event.grade();
    assert_eq!(
        grade(Event::Panicked {
            file: SourceId::of("src/main.rs"),
            line: 1
        }),
        Grade::Crash
    );
    assert_eq!(
        grade(Event::Failed {
            error: None,
            outcome: Outcome::Error,
            reason: None
        }),
        Grade::Failure
    );
    let use_case = |outcome, reason| Event::UseCase {
        case: Case::Scan,
        by: By::Mcp,
        outcome,
        reason,
        error: None,
        ms: 1,
    };
    assert_eq!(grade(use_case(Outcome::Error, None)), Grade::Failure);
    assert_eq!(
        grade(use_case(Outcome::Error, Some(Reason::Busy))),
        Grade::Normal
    );
    assert_eq!(grade(use_case(Outcome::Ok, None)), Grade::Normal);
    assert_eq!(
        grade(Event::Waited {
            why: WaitWhy::Pace,
            ms: 1
        }),
        Grade::Performance
    );
    assert_eq!(
        grade(Event::Screen {
            screen: Screen::Home
        }),
        Grade::Normal
    );
}

#[test]
fn a_source_file_is_known_by_its_path_inside_the_repository_alone() {
    let here = SourceId::of("crates/snob-engine/src/engine.rs");
    assert_eq!(
        SourceId::of("/home/someone/dev/snob/crates/snob-engine/src/engine.rs"),
        here
    );
    assert_eq!(
        SourceId::of("C:\\Users\\someone\\snob\\crates\\snob-engine\\src\\engine.rs"),
        here
    );
    assert_ne!(SourceId::of("crates/snob-engine/src/lib.rs"), here);
    assert_eq!(
        SourceId::of("/home/someone/.cargo/registry/src/index.crates.io-1/tokio-1.0.0/src/a.rs"),
        SourceId::of("/elsewhere/tokio-1.0.0/src/a.rs")
    );
    assert_eq!(
        SourceId::of("/rustc/abc/library/core/src/panicking.rs"),
        SourceId::of("library/core/src/panicking.rs")
    );
    assert_eq!(SourceId::of("<unknown>").get(), 0);
    // FNV-1a's own check value, so the owner's tool can compute the same.
    assert_eq!(SourceId::of("src/a").get(), fnv("src/a"));
}

fn fnv(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |h: u32, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

#[test]
fn a_version_reads_its_three_numbers_and_whether_it_is_a_pre_release() {
    let version = Version::parse("0.40.1").unwrap();
    assert_eq!(
        (version.major, version.minor, version.patch, version.pre),
        (0, 40, 1, false)
    );
    assert!(Version::parse("1.2.3-rc.1").unwrap().pre);
    assert!(!Version::parse("1.2.3+build.5").unwrap().pre);
    for refused in ["", "1.2", "1.2.3.4", "a.b.c", "1.2.x"] {
        assert_eq!(Version::parse(refused), None, "{refused}");
    }
}

#[test]
fn a_summary_counts_what_the_records_hold() {
    let records = samples::records();
    let summary = summarize(
        &records,
        &[ShapeId::new(2), ShapeId::new(1), ShapeId::new(2)],
    );
    assert_eq!(summary.events, records.len() as u64);
    assert_eq!(summary.runs, 1);
    assert_eq!(summary.first, Some(records[0].at));
    assert_eq!(summary.kinds.len(), EventKind::ALL.len());
    assert_eq!(summary.cases[0].case, Case::List);
    assert_eq!(summary.ops[0].calls, 1);
    assert_eq!(summary.ops[0].ms.count(), 1);
    assert_eq!(summary.commands[0].command, CliCommand::Unfollowers);
    assert_eq!(summary.panics, 1);
    assert_eq!(summary.crashes, 1);
    assert_eq!(summary.reels.played, 1);
    assert_eq!(summary.shapes, [ShapeId::new(1), ShapeId::new(2)]);
}

#[test]
fn latencies_fall_in_powers_of_two() {
    let mut latency = summary::Latency::default();
    for ms in [0, 1, 2, 3, 4, 1_000] {
        latency.add(ms);
    }
    assert_eq!(latency.buckets, [1, 1, 2, 1, 0, 0, 0, 0, 0, 0, 1]);
}

#[test]
fn merging_one_summary_gives_it_back() {
    let summary = summarize(&samples::records(), &[ShapeId::new(9)]);
    assert_eq!(merge(vec![summary.clone()]), summary);
    assert_eq!(merge(Vec::new()), Summary::default());
}

/// Records built from small numbers, so the strategies reach every branch.
fn any_records() -> impl Strategy<Value = Vec<Record>> {
    let events = samples::events();
    prop::collection::vec((0..events.len(), 0u64..4, 0i64..10_000, 0u32..5_000), 0..40).prop_map(
        move |picks| {
            picks
                .into_iter()
                .enumerate()
                .map(|(seq, (which, run, at, ms))| {
                    let mut event = events[which].clone();
                    match &mut event {
                        Event::UseCase { ms: took, .. }
                        | Event::Cli { ms: took, .. }
                        | Event::Tool { ms: took, .. } => *took = ms,
                        Event::Request { ms: took, .. } => *took = Some(ms),
                        _ => {}
                    }
                    Record {
                        at: EpochMs::new(at),
                        run,
                        seq: seq as u32,
                        event,
                    }
                })
                .collect()
        },
    )
}

proptest! {
    #[test]
    fn merging_is_associative(a in any_records(), b in any_records(), c in any_records()) {
        let [a, b, c] = [a, b, c].map(|records| summarize(&records, &[]));
        let left = merge(vec![merge(vec![a.clone(), b.clone()]), c.clone()]);
        let right = merge(vec![a.clone(), merge(vec![b.clone(), c.clone()])]);
        prop_assert_eq!(&left, &right);
        prop_assert_eq!(&merge(vec![a.clone(), b.clone(), c.clone()]), &left);
        prop_assert_eq!(merge(vec![a.clone()]), a);
    }
}

#[test]
fn runs_are_numbered_from_one_in_the_order_they_first_come() {
    let mut records = samples::records();
    let raw = [0xdead_beef_u64, 7, 0xdead_beef, 0xfeed, 7];
    records.truncate(raw.len());
    for (record, run) in records.iter_mut().zip(raw) {
        record.run = run;
    }
    renumber_runs(&mut records);
    let runs: Vec<u64> = records.iter().map(|record| record.run).collect();
    assert_eq!(runs, [1, 2, 1, 3, 2]);
}
