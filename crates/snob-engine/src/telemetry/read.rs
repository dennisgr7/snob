use anyhow::Result;
use snob_core::doc::telemetry::{Kept, Recorded};
use snob_core::telemetry::export::{Export, Shape, build};
use snob_core::telemetry::summary::KindCount;
use snob_core::telemetry::{Depth, EventKind, Record, renumber_runs};

use crate::store::paths::AppPaths;
use crate::store::telemetry::Telemetry;

pub(crate) fn kept(paths: &AppPaths) -> Result<Kept> {
    let Some(store) = Telemetry::open_existing(paths)? else {
        return Ok(Kept {
            events: 0,
            bytes: 0,
            oldest: None,
            newest: None,
        });
    };
    let weight = store.weigh()?;
    Ok(Kept {
        events: weight.events,
        bytes: weight.bytes,
        oldest: weight.oldest,
        newest: weight.newest,
    })
}

pub(crate) fn recorded(paths: &AppPaths, last: u32) -> Result<Recorded> {
    let Some(store) = Telemetry::open_existing(paths)? else {
        return Ok(Recorded {
            events: Vec::new(),
            counts: Vec::new(),
        });
    };
    let mut events: Vec<Record> = store
        .newest(last)?
        .into_iter()
        .map(|kept| kept.record)
        .collect();
    renumber_runs(&mut events);
    let mut counts: Vec<KindCount> = store
        .counts()?
        .into_iter()
        .filter_map(|(kind, count)| EventKind::parse(&kind).map(|kind| KindCount { kind, count }))
        .collect();
    counts.sort_by_key(|count| count.kind);
    Ok(Recorded { events, counts })
}

pub(crate) fn export(paths: &AppPaths, depth: Depth) -> Result<Export> {
    let here = crate::platform::system::machine::machine();
    let Some(store) = Telemetry::open_existing(paths)? else {
        return Ok(build(depth, super::version(), here, Vec::new(), Vec::new()));
    };
    let records = store.all()?.into_iter().map(|kept| kept.record).collect();
    let shapes = store
        .shapes()?
        .into_iter()
        .map(|kept| Shape {
            id: kept.id,
            op: kept.op,
            skeleton: kept.skeleton,
            times: kept.times,
        })
        .collect();
    Ok(build(depth, super::version(), here, records, shapes))
}
