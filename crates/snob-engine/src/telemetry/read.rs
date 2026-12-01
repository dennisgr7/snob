//! What was recorded, read back for the person who recorded it: how much is
//! kept, the newest events, and all of it for an export (`api::telemetry`). **Nothing here writes**,
//! and the file is opened only when it is there: reading what was recorded
//! never makes it.

use anyhow::Result;
use snob_core::doc::telemetry::{Kept, Recorded};
use snob_core::telemetry::export::{Export, Shape, build};
use snob_core::telemetry::summary::KindCount;
use snob_core::telemetry::{Depth, EventKind, Record, renumber_runs};

use crate::store::paths::AppPaths;
use crate::store::telemetry::Telemetry;

/// How much is kept: nothing when there is no file.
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

/// The newest `last` events, oldest first, their runs numbered from 1, and
/// how many of each kind are kept in all.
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
    // A kind this build does not know, written by a newer snob, is left out.
    let mut counts: Vec<KindCount> = store
        .counts()?
        .into_iter()
        .filter_map(|(kind, count)| EventKind::parse(&kind).map(|kind| KindCount { kind, count }))
        .collect();
    counts.sort_by_key(|count| count.kind);
    Ok(Recorded { events, counts })
}

/// Everything kept, as the file handed over at `depth`: empty when nothing
/// is, with this machine as it is now.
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
