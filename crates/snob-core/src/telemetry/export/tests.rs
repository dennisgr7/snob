use super::*;
use crate::outcome::Outcome;
use crate::telemetry::samples;
use crate::telemetry::{BodyKind, Via};

/// A request of run `run`, `seq`th of it, its answer of structure `shape`.
fn request(run: u64, seq: u32, shape: u64) -> Record {
    Record {
        at: EpochMs::new(1_764_590_400_000 + i64::from(seq)),
        run,
        seq,
        event: Event::Request {
            op: Op::Followers,
            via: Via::Browser,
            status: 200,
            ms: Some(120),
            bytes: 2_048,
            page: Some(1),
            error: None,
            reaction: None,
            pushed_back: false,
            body: BodyKind::Json,
            shape: Some(ShapeId::new(shape)),
        },
    }
}

fn failed(run: u64, seq: u32) -> Record {
    Record {
        event: Event::Failed {
            error: None,
            outcome: Outcome::Error,
            reason: None,
        },
        ..request(run, seq, 0)
    }
}

fn shape(id: u64) -> Shape {
    Shape {
        id: ShapeId::new(id),
        op: Some(Op::Followers),
        skeleton: Skeleton::of(r#"{"users":[{"pk":1}]}"#).unwrap(),
        times: 3,
    }
}

/// Two runs: in the first, 60 requests, a failure, then 20 more; in the
/// second, one request of a structure of its own.
fn kept() -> (Vec<Record>, Vec<Shape>) {
    let mut records = Vec::new();
    for seq in 0..60 {
        records.push(request(0xaaaa, seq, 1));
    }
    records.push(failed(0xaaaa, 60));
    for seq in 61..81 {
        records.push(request(0xaaaa, seq, 2));
    }
    records.push(request(0xbbbb, 0, 3));
    (records, vec![shape(1), shape(2), shape(3), shape(4)])
}

fn version() -> Version {
    Version::parse("1.2.3").unwrap()
}

#[test]
fn stats_hold_the_counts_and_days_alone() {
    let (records, shapes) = kept();
    let export = build(Depth::Stats, version(), samples::machine(), records, shapes);
    assert_eq!(export.schema, SCHEMA);
    assert_eq!(export.summary.events, 82);
    assert_eq!(export.summary.runs, 2);
    assert!(export.failures.is_none() && export.performance.is_none());
    assert!(export.shapes.is_none() && export.timeline.is_none());
    assert!(export.machine.whole.is_none() && export.machine.seen.is_none());
    let day = EpochMs::new(1_764_547_200_000);
    assert_eq!(export.covers.from_day, Some(day));
    assert_eq!(export.summary.first, Some(day), "a day, not a moment");
    assert_eq!(export.summary.last, Some(day));
    let json = serde_json::to_value(&export).unwrap();
    for key in ["failures", "performance", "shapes", "timeline"] {
        assert_eq!(
            json[key],
            serde_json::Value::Null,
            "{key} is null, not absent"
        );
    }
}

#[test]
fn failures_hold_what_led_to_each_and_no_other_request() {
    let (records, shapes) = kept();
    let export = build(
        Depth::Failures,
        version(),
        samples::machine(),
        records,
        shapes,
    );
    let failures = export.failures.unwrap();
    assert_eq!(failures.len(), 1);
    let failure = &failures[0];
    assert_eq!(failure.run, 1, "runs are numbered from 1");
    assert_eq!(failure.record.seq, 60);
    let seqs: Vec<u32> = failure.around.iter().map(|record| record.seq).collect();
    let expected: Vec<u32> = (10..60).chain(61..71).collect();
    assert_eq!(
        seqs, expected,
        "{BEFORE} before and {AFTER} after, in its run"
    );
    assert!(export.timeline.is_none());
    let shapes: Vec<u64> = export
        .shapes
        .unwrap()
        .iter()
        .map(|shape| shape.id.get())
        .collect();
    assert_eq!(
        shapes,
        [1, 2],
        "the structures the records handed over name"
    );
    assert_eq!(export.summary.first, Some(EpochMs::new(1_764_590_400_000)));
}

#[test]
fn full_holds_every_record_and_every_structure() {
    let (records, shapes) = kept();
    let export = build(Depth::Full, version(), samples::machine(), records, shapes);
    let timeline = export.timeline.unwrap();
    assert_eq!(timeline.len(), 82);
    assert_eq!(
        timeline
            .iter()
            .map(|record| record.run)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([1, 2])
    );
    assert_eq!(export.shapes.unwrap().len(), 4);
    assert_eq!(export.machine.whole, Some(samples::machine()));
}

#[test]
fn the_machine_is_the_newest_a_process_recorded() {
    let records = samples::records();
    let export = build(
        Depth::Full,
        version(),
        Machine {
            cores: 1,
            ..samples::machine()
        },
        records,
        Vec::new(),
    );
    let started = samples::machine();
    assert_eq!(export.machine.os, started.os);
    assert_eq!(export.machine.cores, power_of_two_at_most(started.cores));
    let seen: Vec<EventKind> = export
        .machine
        .seen
        .unwrap()
        .iter()
        .map(Event::kind)
        .collect();
    assert_eq!(
        seen,
        [
            EventKind::Display,
            EventKind::Gpu,
            EventKind::Browser,
            EventKind::Ffmpeg
        ]
    );
    let nothing = build(
        Depth::Stats,
        version(),
        samples::machine(),
        Vec::new(),
        Vec::new(),
    );
    assert_eq!(nothing.summary.events, 0);
    assert_eq!(nothing.covers.from_day, None);
    assert_eq!(nothing.machine.ram, samples::machine().ram, "this machine");
}

#[test]
fn cores_are_rounded_down_to_a_power_of_two() {
    let rounded: Vec<u16> = [0, 1, 2, 3, 6, 8, 12, 64, 65_535]
        .into_iter()
        .map(power_of_two_at_most)
        .collect();
    assert_eq!(rounded, [0, 1, 2, 2, 4, 8, 8, 64, 32_768]);
}

#[test]
fn only_the_newest_failures_are_handed_over() {
    let records: Vec<Record> = (0..(FAILURES_AT_MOST as u32 + 5))
        .map(|seq| failed(7, seq))
        .collect();
    let export = build(
        Depth::Failures,
        version(),
        samples::machine(),
        records,
        Vec::new(),
    );
    let failures = export.failures.unwrap();
    assert_eq!(failures.len(), FAILURES_AT_MOST);
    assert_eq!(failures[0].record.seq, 5);
}

#[test]
fn an_export_round_trips_through_json() {
    let export = build(
        Depth::Full,
        version(),
        samples::machine(),
        samples::records(),
        vec![shape(1)],
    );
    let back: Export = serde_json::from_str(&serde_json::to_string(&export).unwrap()).unwrap();
    assert_eq!(back, export);
}
