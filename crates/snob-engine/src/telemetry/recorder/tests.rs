use super::*;
use crate::store::telemetry::Meta;
use snob_core::EpochMs;
use snob_core::outcome::Outcome;
use snob_core::telemetry::{Front, OfferAfter};

const COMMAND: Process = Process {
    front: Front::Cli,
    role: Role::Command,
};

fn sandbox() -> (tempfile::TempDir, AppPaths) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    paths.ensure_dirs().unwrap();
    (tmp, paths)
}

fn kinds(paths: &AppPaths) -> Vec<&'static str> {
    super::super::recorded(paths, 1_000)
        .unwrap()
        .iter()
        .map(|record| record.event.kind().as_str())
        .collect()
}

/// Whether `check` comes true within a second and a half: less than a
/// write's wait, so what it sees was written at once.
fn soon(check: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_millis(1_500);
    while Instant::now() < until {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    check()
}

fn failure() -> Event {
    Event::Failed {
        error: None,
        outcome: Outcome::Error,
        reason: None,
    }
}

#[test]
fn a_full_queue_drops_its_oldest_normal_events_and_counts_them() {
    let record = |seq: u32, event: Event| Record {
        at: EpochMs::new(0),
        run: 1,
        seq,
        event,
    };
    let mut queue = Queue::default();
    assert_eq!(queue.push(record(0, failure()), 3), (true, 1));
    assert_eq!(
        queue.push(record(1, Event::Setting { on: true }), 3),
        (false, 2)
    );
    queue.push(record(2, Event::Setting { on: true }), 3);
    queue.push(record(3, Event::Setting { on: true }), 3);
    queue.push(record(4, Event::Setting { on: true }), 3);
    let (records, dropped) = queue.take();
    assert_eq!(
        records.iter().map(|record| record.seq).collect::<Vec<_>>(),
        [0, 3, 4],
        "the failure is kept, the oldest normal ones go"
    );
    assert_eq!(dropped, 2);
    assert_eq!(queue.take(), (Vec::new(), 0));
}

#[test]
fn a_failure_is_written_at_once_and_offered() {
    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.record(failure());
    assert!(
        soon(|| kinds(&paths) == ["started", "failed"]),
        "{:?}",
        kinds(&paths)
    );
    assert_eq!(
        super::super::offer::pending(&paths),
        Some(OfferAfter::Failure)
    );
}

#[test]
fn a_failure_nobody_watched_is_offered_as_such() {
    let (_tmp, paths) = sandbox();
    let watch = Process {
        front: Front::Cli,
        role: Role::WatchOnce,
    };
    let recorder = Recorder::start(&paths, watch, false);
    recorder.record(failure());
    assert!(soon(|| super::super::offer::pending(&paths).is_some()));
    assert_eq!(
        super::super::offer::pending(&paths),
        Some(OfferAfter::Unattended)
    );
}

#[test]
fn a_normal_event_waits_for_the_write() {
    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.record(Event::Setting { on: true });
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !crate::store::telemetry::file(&paths).exists(),
        "nothing is opened before the first write"
    );
    recorder.flush(Duration::from_secs(5));
    assert_eq!(kinds(&paths), ["started", "setting"]);
    assert_eq!(super::super::offer::pending(&paths), None);
}

#[test]
fn turned_off_nothing_is_recorded_and_no_file_is_made() {
    let (_tmp, paths) = sandbox();
    setting::keep(
        &paths,
        &setting::Stored {
            enabled: false,
            ..setting::Stored::default()
        },
    )
    .unwrap();
    let recorder = Recorder::start(&paths, COMMAND, false);
    assert!(!recorder.enabled());
    recorder.record(failure());
    recorder.flush(Duration::from_secs(5));
    drop(recorder);
    assert!(!paths.telemetry_dir().exists());

    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, true);
    recorder.record(failure());
    recorder.flush(Duration::from_secs(5));
    drop(recorder);
    assert!(!paths.telemetry_dir().exists(), "off by the environment");
}

#[test]
fn the_setting_is_read_again_at_a_write() {
    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.flush(Duration::from_secs(5));
    assert_eq!(kinds(&paths), ["started"]);

    setting::keep(
        &paths,
        &setting::Stored {
            enabled: false,
            ..setting::Stored::default()
        },
    )
    .unwrap();
    recorder.record(Event::Setting { on: true });
    recorder.flush(Duration::from_secs(5));
    assert_eq!(kinds(&paths), ["started"], "turned off in another process");
    assert!(!recorder.enabled());
}

#[test]
fn a_data_directory_that_is_gone_is_not_made_again() {
    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.flush(Duration::from_secs(5));
    assert!(paths.telemetry_dir().exists());

    // Windows removes no file a process holds open, so there the directory
    // goes only once the writer has let go of the file, as forgetting does.
    if cfg!(windows) {
        recorder.forget().unwrap();
    }
    std::fs::remove_dir_all(paths.data_dir()).unwrap();
    recorder.record(failure());
    recorder.flush(Duration::from_secs(5));
    drop(recorder);
    assert!(!paths.data_dir().exists());
}

#[test]
fn stopped_it_records_nothing_more() {
    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.flush(Duration::from_secs(5));
    recorder.stop();
    assert!(!recorder.enabled());
    // As a purge removes it: a writer slower than `STOP_WAIT` still holds
    // the file when `stop` returns, which Windows refuses to remove.
    crate::store::fs_security::remove_tree_patiently(paths.data_dir()).unwrap();
    recorder.record(failure());
    recorder.flush(Duration::from_secs(1));
    drop(recorder);
    assert!(!paths.data_dir().exists());
}

/// A panic leaves its record and what led to it in a file, and the next
/// process to write moves it into the database and offers it.
#[test]
fn a_panic_is_written_by_the_next_process() {
    let (_tmp, paths) = sandbox();
    let first = Recorder::start(&paths, COMMAND, false);
    first.record(Event::Setting { on: true });
    first.panicked("/home/someone/snob/crates/snob-engine/src/engine.rs", 42);
    let left: Vec<_> = std::fs::read_dir(paths.telemetry_dir())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        left.len() == 1 && left[0].starts_with(CRASH_PREFIX),
        "{left:?}"
    );
    let text = std::fs::read_to_string(paths.telemetry_dir().join(&left[0])).unwrap();
    assert!(!text.contains("someone"), "no path is kept: {text}");
    // Killed before its write: what it queued is lost, the file is not.
    std::mem::forget(first);

    let next = Recorder::start(&paths, COMMAND, false);
    next.flush(Duration::from_secs(5));
    let kinds = kinds(&paths);
    assert!(kinds.contains(&"panicked"), "{kinds:?}");
    assert_eq!(
        kinds.iter().filter(|kind| **kind == "setting").count(),
        1,
        "what led to it came along: {kinds:?}"
    );
    assert_eq!(
        super::super::offer::pending(&paths),
        Some(OfferAfter::Crash)
    );
    assert!(
        std::fs::read_dir(paths.telemetry_dir())
            .unwrap()
            .flatten()
            .all(|entry| !entry
                .file_name()
                .to_string_lossy()
                .starts_with(CRASH_PREFIX)),
        "the file is gone once written"
    );
    let panicked = super::super::recorded(&paths, 100)
        .unwrap()
        .into_iter()
        .find_map(|record| match record.event {
            Event::Panicked { file, line } => Some((file, line)),
            _ => None,
        });
    assert_eq!(
        panicked,
        Some((SourceId::of("crates/snob-engine/src/engine.rs"), 42))
    );
}

/// What a native crash left is written by the next process as the last
/// event of the crashed run, at the moment it happened, and offered.
#[test]
fn a_native_crash_is_written_by_the_next_process_as_the_end_of_its_run() {
    let (_tmp, paths) = sandbox();
    let first = Recorder::start(&paths, COMMAND, false);
    first.record(Event::Setting { on: true });
    first.flush(Duration::from_secs(5));
    let run = first.run();
    let at = now_ms().get() - 1_000;
    let left = crash::Left {
        code: 11,
        offset: Some(0x4_2a10),
        at_ms: at,
        run,
    };
    std::fs::write(
        paths.telemetry_dir().join(crash::file_name(run)),
        left.bytes(),
    )
    .unwrap();
    std::fs::write(
        paths.telemetry_dir().join("native-0000000000000001.crash"),
        b"not one",
    )
    .unwrap();
    std::mem::forget(first);

    let next = Recorder::start(&paths, COMMAND, false);
    next.flush(Duration::from_secs(5));
    let records = super::super::recorded(&paths, 100).unwrap();
    let crashed: Vec<&Record> = records
        .iter()
        .filter(|record| matches!(record.event, Event::Crashed { .. }))
        .collect();
    assert_eq!(
        crashed,
        [&Record {
            at: EpochMs::new(at),
            run,
            seq: CRASHED_SEQ,
            event: Event::Crashed {
                code: 11,
                in_snob: true,
                offset: Some(0x4_2a10),
            },
        }],
        "{records:#?}"
    );
    assert_eq!(
        super::super::offer::pending(&paths),
        Some(OfferAfter::Crash)
    );
    let left: Vec<String> = std::fs::read_dir(paths.telemetry_dir())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| crash::is_left(name))
        .collect();
    assert!(
        left.is_empty(),
        "both files are gone, the unreadable one too: {left:?}"
    );
}

#[test]
fn an_answered_offer_is_cleared_and_a_shown_one_is_not() {
    use super::super::offer;
    use snob_core::telemetry::OfferAnswer;

    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.record(failure());
    assert!(soon(|| offer::pending(&paths).is_some()));
    offer::shown(&paths, Front::Cli);
    assert_eq!(offer::pending(&paths), Some(OfferAfter::Failure));
    offer::answered(&paths, OfferAnswer::Dismissed);
    assert_eq!(offer::pending(&paths), None);
    assert_eq!(offer::due(&paths, Front::App), None);
    drop(recorder);
}

/// The terminal's mention leaves the offer for the app; each front shows
/// it once, the same failure again changes nothing, and another kind of
/// offer is new to every front.
#[test]
fn each_front_shows_an_offer_once() {
    use super::super::offer;
    use snob_core::telemetry::OfferAnswer;

    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.record(failure());
    assert!(soon(|| offer::pending(&paths).is_some()));
    assert_eq!(offer::due(&paths, Front::Cli), Some(OfferAfter::Failure));
    offer::shown(&paths, Front::Cli);
    assert_eq!(offer::due(&paths, Front::Cli), None, "once on a front");
    assert_eq!(
        offer::due(&paths, Front::App),
        Some(OfferAfter::Failure),
        "still the app's to show"
    );

    recorder.record(failure());
    recorder.flush(Duration::from_secs(5));
    assert_eq!(
        offer::due(&paths, Front::Cli),
        None,
        "the same offer raised again is not new"
    );

    let unattended = Recorder::start(
        &paths,
        Process {
            front: Front::Cli,
            role: Role::Watch,
        },
        false,
    );
    unattended.record(failure());
    unattended.flush(Duration::from_secs(5));
    assert_eq!(offer::due(&paths, Front::Cli), Some(OfferAfter::Unattended));
    offer::shown(&paths, Front::App);
    assert_eq!(offer::due(&paths, Front::App), None);

    offer::answered(&paths, OfferAnswer::Exported);
    assert_eq!(
        offer::pending(&paths),
        None,
        "an export clears it everywhere"
    );
    assert_eq!(offer::due(&paths, Front::Cli), None);
    drop((recorder, unattended));
}

/// A person who answered is not asked again for a failure within a day;
/// after it, a failure is offered; a crash is offered whenever.
#[test]
fn a_failure_soon_after_an_answer_raises_no_offer_but_a_crash_does() {
    use super::super::offer;
    use snob_core::telemetry::OfferAnswer;

    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.record(failure());
    assert!(soon(|| offer::pending(&paths).is_some()));
    offer::answered(&paths, OfferAnswer::Dismissed);
    assert_eq!(offer::pending(&paths), None);

    let store = Telemetry::open_existing(&paths).unwrap().unwrap();
    let answered = store.moment(Meta::AnsweredMs).unwrap().unwrap();
    let hour = 3_600_000;
    assert!(!offer::raise(
        &store,
        OfferAfter::Failure,
        EpochMs::new(answered.get() + hour)
    ));
    assert!(!offer::raise(
        &store,
        OfferAfter::Unattended,
        EpochMs::new(answered.get() - hour)
    ));
    assert_eq!(offer::pending(&paths), None, "a failure within a day");

    let day = 24 * hour;
    assert!(offer::raise(
        &store,
        OfferAfter::Failure,
        EpochMs::new(answered.get() + day)
    ));
    assert_eq!(offer::pending(&paths), Some(OfferAfter::Failure));
    store.forget_the_offer().unwrap();

    assert!(offer::raise(
        &store,
        OfferAfter::Crash,
        EpochMs::new(answered.get() + hour)
    ));
    assert_eq!(offer::pending(&paths), Some(OfferAfter::Crash), "a crash");
    drop(recorder);
}

/// An offer leaves with what raised it: once the sweep has taken every
/// event as old as the failure, there is nothing to hand over for it.
#[test]
fn an_offer_leaves_the_file_with_what_raised_it() {
    use super::super::offer;
    use crate::store::telemetry::{CAPS, KEPT_FOR};

    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.record(failure());
    assert!(soon(|| offer::pending(&paths).is_some()));
    recorder.record(Event::Setting { on: true });
    recorder.flush(Duration::from_secs(5));
    let mut store = Telemetry::open_existing(&paths).unwrap().unwrap();
    store.sweep_within(now_ms(), CAPS).unwrap();
    assert_eq!(
        offer::pending(&paths),
        Some(OfferAfter::Failure),
        "kept while the failure is"
    );
    let later = now_ms() + KEPT_FOR + Duration::from_secs(1);
    store.sweep_within(later, CAPS).unwrap();
    assert_eq!(offer::pending(&paths), None);
    assert_eq!(offer::due(&paths, Front::App), None);
    drop(recorder);
}

/// An answer's structure is written once however often it was met, beside
/// the events naming it, and files fetched are written as one sum a
/// purpose.
#[test]
fn structures_are_written_once_and_fetches_as_one_sum() {
    use snob_core::telemetry::{FetchPurpose, Op, Skeleton};

    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    let skeleton = Skeleton::of(r#"{"user":{"username":"someone"}}"#).unwrap();
    for _ in 0..3 {
        recorder.record_shaped(
            Event::Undecoded {
                op: Op::HoverCard,
                shape: Some(skeleton.id()),
            },
            Some((Op::HoverCard, skeleton.clone())),
        );
    }
    recorder.fetched(FetchPurpose::Reel, 1_000, 40, true);
    recorder.fetched(FetchPurpose::Reel, 500, 10, false);
    recorder.flush(Duration::from_secs(5));

    let shapes = super::super::recorded_shapes(&paths).unwrap();
    assert_eq!(shapes, vec![(Some(Op::HoverCard), skeleton, 3)]);
    let fetches: Vec<Event> = super::super::recorded(&paths, 100)
        .unwrap()
        .into_iter()
        .map(|record| record.event)
        .filter(|event| matches!(event, Event::Fetches { .. }))
        .collect();
    assert_eq!(
        fetches,
        vec![Event::Fetches {
            purpose: FetchPurpose::Reel,
            count: 2,
            failed: 1,
            bytes: 1_500,
            ms: 50,
        }]
    );
}

#[test]
fn a_recorder_off_at_its_start_records_once_read_again_on() {
    let (_tmp, paths) = sandbox();
    let off = setting::Stored {
        enabled: false,
        ..setting::Stored::default()
    };
    setting::keep(&paths, &off).unwrap();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.record(Event::Setting { on: true });
    assert!(!recorder.reread(), "still off");

    setting::keep(&paths, &setting::Stored::default()).unwrap();
    assert!(recorder.reread(), "read again now, not at a write");
    recorder.record(Event::Setting { on: true });
    recorder.flush(Duration::from_secs(5));
    assert_eq!(kinds(&paths), ["setting"]);

    setting::keep(&paths, &off).unwrap();
    assert!(!recorder.reread());
    recorder.record(failure());
    recorder.flush(Duration::from_secs(5));
    assert_eq!(kinds(&paths), ["setting"], "turned off at once");

    let by_env = Recorder::start(&paths, COMMAND, true);
    setting::keep(&paths, &setting::Stored::default()).unwrap();
    assert!(!by_env.reread(), "the environment wins");
}

#[test]
fn forgetting_lets_go_of_the_file_and_recording_goes_on_in_a_new_one() {
    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    recorder.record(Event::Setting { on: true });
    recorder.flush(Duration::from_secs(5));
    assert_eq!(kinds(&paths), ["started", "setting"]);

    // Queued and not written yet: forgotten with the rest.
    recorder.record(Event::Setting { on: false });
    recorder.forget().unwrap();
    assert!(!paths.telemetry_dir().exists());
    assert!(recorder.enabled());

    recorder.record(failure());
    recorder.flush(Duration::from_secs(5));
    assert_eq!(kinds(&paths), ["failed"]);
    drop(recorder);

    let (_tmp, paths) = sandbox();
    let stopped = Recorder::start(&paths, COMMAND, false);
    stopped.flush(Duration::from_secs(5));
    stopped.stop();
    stopped.forget().unwrap();
    assert!(
        !paths.telemetry_dir().exists(),
        "removed with no writer to ask"
    );
}

#[test]
fn a_process_ends_once() {
    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    assert!(recorder.finishing());
    assert!(!recorder.finishing());
    assert!(recorder.records_into(&AppPaths::rooted_at(paths.data_dir().parent().unwrap())));
    let (_other, elsewhere) = sandbox();
    assert!(!recorder.records_into(&elsewhere));
}

#[test]
fn the_same_error_told_twice_in_a_row_is_one_failure() {
    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    let error = anyhow::anyhow!("a run failed");
    let address = std::ptr::from_ref::<dyn std::error::Error + Send + Sync>(&*error)
        .cast::<()>()
        .addr();
    assert!(recorder.failed_anew(address));
    let moved = error;
    let again = std::ptr::from_ref::<dyn std::error::Error + Send + Sync>(&*moved)
        .cast::<()>()
        .addr();
    assert_eq!(address, again, "an error moved up keeps where it lives");
    assert!(!recorder.failed_anew(again));
    let other = anyhow::anyhow!("another");
    let elsewhere = std::ptr::from_ref::<dyn std::error::Error + Send + Sync>(&*other)
        .cast::<()>()
        .addr();
    assert!(recorder.failed_anew(elsewhere));
}

#[test]
fn what_is_recorded_once_a_process_is_recorded_once() {
    let (_tmp, paths) = sandbox();
    let recorder = Recorder::start(&paths, COMMAND, false);
    assert!(recorder.first(EventKind::Ffmpeg));
    assert!(!recorder.first(EventKind::Ffmpeg));
    assert!(recorder.first(EventKind::Browser));
}
