//! `telemetry_recorded`: the newest events snob recorded here, oldest first,
//! each process's run numbered from 1, and how many of each kind are kept.
//! What this process has not written yet is written first.

use serde::Serialize;
use snob_core::doc::telemetry::Recorded as Told;

use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::telemetry;

pub struct Recorded;

/// What is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Request {
    /// How many of the newest events.
    pub last: u32,
}

impl UseCase for Recorded {
    const SPEC: Spec = Spec {
        name: "telemetry_recorded",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::No(super::NOT_IN_THE_APP_YET),
        },
    };
    type Request = Request;
    type Out = Told;

    /// It reads no account's files.
    fn who(_: &Request, _: Who) -> Who {
        Who::Nobody
    }

    fn run(cx: Cx, request: Request) -> Run<Told> {
        let paths = cx.engine().paths().clone();
        Box::pin(async move {
            let told = tokio::task::spawn_blocking(move || {
                telemetry::flush(telemetry::FINISH_WAIT);
                telemetry::read::recorded(&paths, request.last)
            })
            .await
            .map_err(anyhow::Error::from)??;
            Ok(told)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Recorded>())
}

#[cfg(test)]
mod tests {
    use snob_core::telemetry::EventKind;

    use super::*;
    use crate::api::Call;

    /// The newest events, oldest first, their runs numbered from 1; the
    /// counts are of everything kept.
    #[tokio::test]
    async fn the_newest_events_are_shown_with_their_runs_numbered_from_one() {
        let mut records =
            super::super::settings::tests::lately(snob_core::telemetry::samples::records());
        let half = records.len() / 2;
        for (i, record) in records.iter_mut().enumerate() {
            record.run = if i < half { 0xfeed_beef } else { 0x1234_5678 };
        }
        let (_tmp, _paths, engine) = super::super::settings::tests::engine_keeping(&records).await;

        let told = engine
            .run::<Recorded>(Call::quiet(Who::Active), Request { last: 3 })
            .await
            .unwrap();
        assert_eq!(told.events.len(), 3, "{told:?}");
        assert!(told.events.iter().all(|record| record.run <= 2));
        assert_eq!(told.events[0].run, 1, "numbered from 1");
        let counted: u64 = told.counts.iter().map(|count| count.count).sum();
        assert!(counted >= records.len() as u64, "{told:?}");
        assert!(
            told.counts
                .iter()
                .any(|count| count.kind == EventKind::ReelPlayed)
        );
    }
}
