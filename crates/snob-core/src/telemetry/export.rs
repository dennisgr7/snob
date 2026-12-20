use std::collections::{BTreeSet, HashMap};

use super::anon::anonymous;
use super::event::{Depth, Event, EventKind, Grade, Record, Version, renumber_runs};
use super::machine::{Arch, Machine, Os, Ram};
use super::names::Op;
use super::skeleton::{ShapeId, Skeleton};
use super::summary::{Summary, summarize};
use crate::EpochMs;

pub const SCHEMA: u32 = 1;

pub const BEFORE: usize = 50;

pub const AFTER: usize = 10;

pub const FAILURES_AT_MOST: usize = 100;

pub const PERFORMANCE_AT_MOST: usize = 2_000;

const DAY_MS: i64 = 86_400_000;

anonymous! {
    pub struct Export {
        pub schema: u32,
        pub depth: Depth,
        pub snob: Version,
        pub covers: Covers,
        pub machine: Outline,
        pub summary: Summary,
        pub failures: Option<Vec<Failure>>,
        pub performance: Option<Performance>,
        pub shapes: Option<Vec<Shape>>,
        pub timeline: Option<Vec<Record>>,
    }
}

anonymous! {
    pub struct Covers {
        pub from_day: Option<EpochMs>,
        pub to_day: Option<EpochMs>,
    }
}

anonymous! {
    pub struct Outline {
        pub os: Os,
        pub os_major: u16,
        pub arch: Arch,
        pub cores: u16,
        pub ram: Ram,
        pub whole: Option<Machine>,
        pub seen: Option<Vec<Event>>,
    }
}

anonymous! {
    pub struct Failure {
        pub run: u64,
        pub record: Record,
        pub around: Vec<Record>,
    }
}

anonymous! {
    pub struct Performance {
        pub played: Vec<Record>,
        pub frames: Vec<Record>,
    }
}

anonymous! {
    pub struct Shape {
        pub id: ShapeId,
        pub op: Option<Op>,
        pub skeleton: Skeleton,
        pub times: u64,
    }
}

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

fn shape_named(record: &Record) -> Option<ShapeId> {
    match record.event {
        Event::Request { shape, .. } | Event::Undecoded { shape, .. } => shape,
        _ => None,
    }
}

fn day_of(at: EpochMs) -> EpochMs {
    EpochMs::new(at.get().div_euclid(DAY_MS) * DAY_MS)
}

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

fn power_of_two_at_most(n: u16) -> u16 {
    match n {
        0 => 0,
        n => 1 << (u16::BITS - 1 - n.leading_zeros()),
    }
}

#[cfg(test)]
mod tests;
