//! Scripted telemetry: what the app recorded is kept, in order, for a test
//! to read back ([`Scripted::recorded`]); the setting, the notice and an
//! export are answered from memory, and an export writes a small file into
//! the folder chosen, as the engine's would. An offer is scripted as one
//! left by a run before ([`Script::offer_waiting`]) or raised now
//! ([`Scripted::raise_an_offer`]).

use std::path::PathBuf;

use snob_core::EpochMs;
use snob_core::doc::telemetry::{Done, Exported, Keeps, Kept, OffSource, Recorded, Telemetry};
use snob_core::telemetry::summary::KindCount;
use snob_core::telemetry::{Depth, Event, OfferAfter, Record};

use super::{Asked, Script, Scripted, State};
use crate::backend::{Answer, NotKept, TelemetryBackend};

impl Script<'_> {
    /// From now on the app has yet to say that snob records.
    pub fn notice_due(&mut self) -> &mut Self {
        self.0.notice_due = true;
        self
    }

    /// From now on `source`, a variable in the environment, turns recording
    /// off.
    pub fn telemetry_off_by_the_environment(&mut self, source: OffSource) -> &mut Self {
        self.0.telemetry_env_off = Some(source);
        self
    }

    /// From now on the setting says not to record, as `snob telemetry off`
    /// leaves it.
    pub fn telemetry_off_by_the_setting(&mut self) -> &mut Self {
        self.0.telemetry_on = false;
        self
    }

    /// From now on an export fails.
    pub fn export_fails(&mut self) -> &mut Self {
        self.0.export_fails = true;
        self
    }

    /// An export is waiting to be offered, after `after`, as one left by a
    /// run before this one.
    pub fn offer_waiting(&mut self, after: OfferAfter) -> &mut Self {
        self.0.offer = Some(after);
        self.0.offer_shown = false;
        self
    }
}

impl Scripted {
    /// This process raises an offer after `after`, as the engine's writer
    /// does on a failure worth it.
    pub fn raise_an_offer(&self, after: OfferAfter) {
        let mut state = self.state();
        state.offer = Some(after);
        state.offer_shown = false;
        state.offers.send_modify(|raised| *raised += 1);
    }
}

impl Scripted {
    /// What the app recorded so far, in order.
    pub fn recorded(&self) -> Vec<Event> {
        self.state().recorded.clone()
    }
}

/// The setting and what is kept, as the engine says them.
fn told(state: &State, done: Done) -> Telemetry {
    let events = state.recorded.len() as u64;
    let off_source = state
        .telemetry_env_off
        .or((!state.telemetry_on).then_some(OffSource::Setting));
    Telemetry {
        enabled: off_source.is_none(),
        off_by: off_source.map(OffSource::off_by),
        off_source,
        kept: Kept {
            events,
            bytes: events * 250,
            oldest: (events > 0).then(|| EpochMs::new(1_790_000_000_000)),
            newest: (events > 0).then(|| EpochMs::new(1_790_000_060_000)),
        },
        keeps: Keeps {
            days: 30,
            bytes: 128 * 1024 * 1024,
        },
        offer: None,
        done,
    }
}

impl TelemetryBackend for Scripted {
    fn record(&self, event: Event) {
        let mut state = self.state();
        if state.telemetry_on && state.telemetry_env_off.is_none() {
            state.recorded.push(event);
        }
    }

    fn telemetry(&self) -> Answer<Option<Telemetry>> {
        self.answer(Asked::Telemetry, |state| Some(told(state, Done::Shown)))
    }

    fn turn_telemetry(&self, on: bool) -> Answer<Option<Telemetry>> {
        self.answer(Asked::TurnTelemetry(on), move |state| {
            state.telemetry_on = on;
            Some(told(
                state,
                if on { Done::TurnedOn } else { Done::TurnedOff },
            ))
        })
    }

    fn forget_recorded(&self) -> Answer<Option<Telemetry>> {
        self.answer(Asked::ForgetRecorded, |state| {
            state.recorded.clear();
            Some(told(state, Done::Forgotten))
        })
    }

    fn recorded(&self, last: u32) -> Answer<Option<Recorded>> {
        self.answer(Asked::Recorded(last), move |state| {
            let from = state.recorded.len().saturating_sub(last as usize);
            let events: Vec<Record> = state.recorded[from..]
                .iter()
                .zip(0u32..)
                .map(|(event, seq)| Record {
                    at: EpochMs::new(1_790_000_000_000 + i64::from(seq) * 1_000),
                    run: 1,
                    seq,
                    event: event.clone(),
                })
                .collect();
            let mut counts: Vec<KindCount> = Vec::new();
            for event in &state.recorded {
                let kind = event.kind();
                match counts.iter_mut().find(|count| count.kind == kind) {
                    Some(count) => count.count += 1,
                    None => counts.push(KindCount { kind, count: 1 }),
                }
            }
            Some(Recorded { events, counts })
        })
    }

    fn export_recorded(&self, depth: Depth, folder: PathBuf) -> Answer<Result<Exported, NotKept>> {
        self.answer(Asked::ExportRecorded(depth, folder.clone()), move |state| {
            if state.export_fails {
                return Err(NotKept);
            }
            let file = folder.join(format!("snob-telemetry-{}.json", depth.as_str()));
            let text = format!("{{\"schema\":1,\"depth\":\"{}\"}}\n", depth.as_str());
            std::fs::write(&file, &text).map_err(|_| NotKept)?;
            state.offer = None;
            Ok(Exported {
                depth,
                events: state.recorded.len() as u64,
                bytes: text.len() as u64,
                file: file.display().to_string(),
            })
        })
    }

    fn diagnostics_level(&self) -> Answer<Depth> {
        crate::backend::answered(self.state().diagnostics)
    }

    fn remember_diagnostics_level(&self, depth: Depth) {
        let mut state = self.state();
        state.diagnostics = depth;
        state.asked.push(Asked::RememberDiagnosticsLevel(depth));
    }

    fn notice_due(&self) -> Answer<bool> {
        self.answer(Asked::NoticeDue, |state| {
            state.notice_due && state.telemetry_on && state.telemetry_env_off.is_none()
        })
    }

    fn notice_shown(&self) {
        let mut state = self.state();
        state.notice_due = false;
        state.asked.push(Asked::NoticeShown);
    }

    fn offer_due(&self) -> Answer<Option<OfferAfter>> {
        self.answer(Asked::OfferDue, |state| {
            state.offer.filter(|_| !state.offer_shown)
        })
    }

    fn offer_shown(&self) {
        let mut state = self.state();
        state.offer_shown = true;
        state.asked.push(Asked::OfferShown);
    }

    fn offer_dismissed(&self) {
        let mut state = self.state();
        state.offer = None;
        state.asked.push(Asked::OfferDismissed);
    }

    fn offers(&self) -> tokio::sync::watch::Receiver<u64> {
        self.state().offers.subscribe()
    }
}
