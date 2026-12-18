//! What a person hands over: what was recorded here, read into one file at
//! one of three depths ([`Depth`]), built by [`build`] from the records and
//! the structures kept. Pure: the engine reads the telemetry file and writes
//! what this answers.
//!
//! **Each depth holds what the one before it does and more**: `stats` the
//! counts alone, with days for times; `failures` what led to each failure,
//! the player's and the frames' records and the structures they name;
//! `full` every record and every structure. What a depth leaves out is
//! `null`, never absent. Runs are numbered from 1 ([`renumber_runs`]).

use std::collections::{BTreeSet, HashMap};

use super::anon::anonymous;
use super::event::{Depth, Event, EventKind, Grade, Record, Version, renumber_runs};
use super::machine::{Arch, Machine, Os, Ram};
use super::names::Op;
use super::skeleton::{ShapeId, Skeleton};
use super::summary::{Summary, summarize};
use crate::EpochMs;

/// What this build writes as `schema`.
pub const SCHEMA: u32 = 1;

/// How many events of a failure's run are handed over before it: what led
/// to it, some twenty seconds of a walk or a few screens of the app.
pub const BEFORE: usize = 50;

/// How many after it: what snob did about it.
pub const AFTER: usize = 10;

/// The most failures handed over, the newest: some 61 events each, about
/// 1.5 MB in all, a file that still goes by mail. A loop failing for a day
/// is the same failure many times.
pub const FAILURES_AT_MOST: usize = 100;

/// The most records of the player and of the frames each, the newest: four
/// days of heavy use of the Reels viewer, some 500 KB.
pub const PERFORMANCE_AT_MOST: usize = 2_000;

const DAY_MS: i64 = 86_400_000;

anonymous! {
    /// The file handed over.
    pub struct Export {
        pub schema: u32,
        pub depth: Depth,
        /// The snob that wrote it.
        pub snob: Version,
        pub covers: Covers,
        pub machine: Outline,
        /// At `stats` its first and last moments are days.
        pub summary: Summary,
        /// Each failure with what came before and after it in its run;
        /// `null` at `stats`.
        pub failures: Option<Vec<Failure>>,
        /// `null` at `stats`.
        pub performance: Option<Performance>,
        /// The structures of the answers the records handed over name, or
        /// at `full` every one kept; `null` at `stats`.
        pub shapes: Option<Vec<Shape>>,
        /// Every record, in the order written; `null` but at `full`.
        pub timeline: Option<Vec<Record>>,
    }
}

anonymous! {
    /// The first and last day what is handed over was recorded on, each
    /// the moment that day began in UTC; `null` with nothing recorded.
    pub struct Covers {
        pub from_day: Option<EpochMs>,
        pub to_day: Option<EpochMs>,
    }
}

anonymous! {
    /// The machine, as the newest process to record saw it: the system,
    /// its architecture, cores rounded down to a power of two and memory in
    /// buckets; at `full` the whole of it, and the displays, GPU, browser
    /// and ffmpeg last recorded.
    pub struct Outline {
        pub os: Os,
        pub os_major: u16,
        pub arch: Arch,
        pub cores: u16,
        pub ram: Ram,
        /// `null` but at `full`.
        pub whole: Option<Machine>,
        /// The newest event of each of those kinds; `null` but at `full`.
        pub seen: Option<Vec<Event>>,
    }
}

anonymous! {
    /// A failure, and the events of its run around it.
    pub struct Failure {
        pub run: u64,
        pub record: Record,
        /// Up to [`BEFORE`] events before it and [`AFTER`] after it, in
        /// order, it left out.
        pub around: Vec<Record>,
    }
}

anonymous! {
    /// The records the summary's histograms cannot say: each reel played and
    /// each stretch of frames drawn.
    pub struct Performance {
        pub played: Vec<Record>,
        pub frames: Vec<Record>,
    }
}

anonymous! {
    /// An answer's structure kept: the call it first answered, when the
    /// build knows it, and how often it was met.
    pub struct Shape {
        pub id: ShapeId,
        pub op: Option<Op>,
        pub skeleton: Skeleton,
        pub times: u64,
    }
}

/// The file at `depth`, written by `snob`, from `records` in the order they
/// were written and the `shapes` kept. `here` is the machine when no
/// process recorded its own.
pub fn build(
    depth: Depth,
    snob: Version,
    here: Machine,
    mut records: Vec<Record>,
    shapes: Vec<Shape>,
) -> Export {
    renumber_runs(&mut records);
    let named: Vec<ShapeId> = records.iter().filter_map(shape_named).collect();
    let mut summary = summarize(&records, &named);
    let covers = Covers {
        from_day: summary.first.map(day_of),
        to_day: summary.last.map(day_of),
    };
    let machine = outline(depth, here, &records);
    if depth == Depth::Stats {
        summary.first = covers.from_day;
        summary.last = covers.to_day;
        return Export {
            schema: SCHEMA,
            depth,
            snob,
            covers,
            machine,
            summary,
            failures: None,
            performance: None,
            shapes: None,
            timeline: None,
        };
    }
    let failures = failures(&records);
    let performance = Performance {
        played: newest(&records, EventKind::ReelPlayed),
        frames: newest(&records, EventKind::Frames),
    };
    let shapes = if depth == Depth::Full {
        shapes
    } else {
        let handed: BTreeSet<ShapeId> = failures
            .iter()
            .flat_map(|failure| std::iter::once(&failure.record).chain(&failure.around))
            .chain(&performance.played)
            .chain(&performance.frames)
            .filter_map(shape_named)
            .collect();
        shapes
            .into_iter()
            .filter(|shape| handed.contains(&shape.id))
            .collect()
    };
    Export {
        schema: SCHEMA,
        depth,
        snob,
        covers,
        machine,
        summary,
        failures: Some(failures),
        performance: Some(performance),
        shapes: Some(shapes),
        timeline: (depth == Depth::Full).then_some(records),
    }
}

/// The structure an event names, if any.
fn shape_named(record: &Record) -> Option<ShapeId> {
    match record.event {
        Event::Request { shape, .. } | Event::Undecoded { shape, .. } => shape,
        _ => None,
    }
}

/// The moment the UTC day of `at` began.
fn day_of(at: EpochMs) -> EpochMs {
    EpochMs::new(at.get().div_euclid(DAY_MS) * DAY_MS)
}

/// The newest [`FAILURES_AT_MOST`] failures, oldest first, each with the
/// events of its run around it.
fn failures(records: &[Record]) -> Vec<Failure> {
    let mut runs: HashMap<u64, Vec<usize>> = HashMap::new();
    for (at, record) in records.iter().enumerate() {
        runs.entry(record.run).or_default().push(at);
    }
    for run in runs.values_mut() {
        run.sort_by_key(|at| records[*at].seq);
    }
    let failed: Vec<usize> = (0..records.len())
        .filter(|at| records[*at].event.grade() >= Grade::Failure)
        .collect();
    let newest = failed.len().saturating_sub(FAILURES_AT_MOST);
    failed[newest..]
        .iter()
        .map(|at| {
            let record = &records[*at];
            let run = &runs[&record.run];
            let place = run.iter().position(|i| i == at).unwrap_or(0);
            let around = run[place.saturating_sub(BEFORE)..place]
                .iter()
                .chain(run.iter().skip(place + 1).take(AFTER))
                .map(|i| records[*i].clone())
                .collect();
            Failure {
                run: record.run,
                record: record.clone(),
                around,
            }
        })
        .collect()
}

/// The newest [`PERFORMANCE_AT_MOST`] records of `kind`, oldest first.
fn newest(records: &[Record], kind: EventKind) -> Vec<Record> {
    let of_kind: Vec<&Record> = records
        .iter()
        .filter(|record| record.event.kind() == kind)
        .collect();
    let from = of_kind.len().saturating_sub(PERFORMANCE_AT_MOST);
    of_kind[from..]
        .iter()
        .map(|record| (*record).clone())
        .collect()
}

/// The machine at `depth`: the newest a process recorded, else `here`.
fn outline(depth: Depth, here: Machine, records: &[Record]) -> Outline {
    let machine = records
        .iter()
        .rev()
        .find_map(|record| match &record.event {
            Event::Started { machine, .. } => Some(machine.clone()),
            _ => None,
        })
        .unwrap_or(here);
    let seen = (depth == Depth::Full).then(|| {
        [
            EventKind::Display,
            EventKind::Gpu,
            EventKind::Browser,
            EventKind::Ffmpeg,
        ]
        .into_iter()
        .filter_map(|kind| {
            records
                .iter()
                .rev()
                .find(|record| record.event.kind() == kind)
                .map(|record| record.event.clone())
        })
        .collect()
    });
    Outline {
        os: machine.os,
        os_major: machine.os_major,
        arch: machine.arch,
        cores: power_of_two_at_most(machine.cores),
        ram: machine.ram,
        whole: (depth == Depth::Full).then_some(machine),
        seen,
    }
}

/// The largest power of two not above `n`; 0 for 0.
fn power_of_two_at_most(n: u16) -> u16 {
    match n {
        0 => 0,
        n => 1 << (u16::BITS - 1 - n.leading_zeros()),
    }
}

#[cfg(test)]
mod tests;
