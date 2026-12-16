//! `telemetry_export_preview`: the export `telemetry_export` would write at
//! this depth, handed back instead of written, for the person to read
//! before choosing to hand it over. What this process has not written yet
//! is written first. **It is not an export**: no file is written, no
//! `exported` event is recorded and the export offered stays offered.

use serde::Serialize;
use snob_core::doc::telemetry::Export as Told;
use snob_core::telemetry::Depth;

use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::telemetry;

pub struct Preview;

/// What is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Request {
    pub depth: Depth,
}

impl UseCase for Preview {
    const SPEC: Spec = Spec {
        name: "telemetry_export_preview",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::No(super::THE_APP_WRITES_IT),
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
                telemetry::read::export(&paths, request.depth)
            })
            .await
            .map_err(anyhow::Error::from)??;
            Ok(told)
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::telemetry::OfferAfter;

    use super::*;
    use crate::api::Call;

    /// The preview writes nothing and leaves the export offered as it was;
    /// it holds what the export would.
    #[tokio::test]
    async fn a_preview_writes_nothing_and_answers_no_offer() {
        let records =
            super::super::settings::tests::lately(snob_core::telemetry::samples::records());
        let (tmp, paths, engine) = super::super::settings::tests::engine_keeping(&records).await;
        telemetry::offer::seed_for_test(&paths, OfferAfter::Failure).unwrap();
        let before = listing(tmp.path());
        let exported = exports_recorded(&paths);

        for depth in [Depth::Stats, Depth::Failures, Depth::Full] {
            let told = engine
                .run::<Preview>(Call::quiet(Who::Active), Request { depth })
                .await
                .unwrap();
            assert_eq!(told.depth, depth);
            assert!(told.summary.events >= records.len() as u64, "{told:?}");
            assert_eq!(told.timeline.is_some(), depth == Depth::Full);
        }

        assert_eq!(
            telemetry::offer::pending(&paths),
            Some(OfferAfter::Failure),
            "the offer stays"
        );
        assert_eq!(listing(tmp.path()), before, "nothing is written");
        assert_eq!(exports_recorded(&paths), exported, "no export is recorded");
    }

    /// How many exports the file holds.
    fn exports_recorded(paths: &crate::store::paths::AppPaths) -> usize {
        telemetry::read::export(paths, Depth::Full)
            .unwrap()
            .timeline
            .unwrap_or_default()
            .iter()
            .filter(|record| matches!(record.event, snob_core::telemetry::Event::Exported { .. }))
            .count()
    }

    /// Every file under `root`, by its path, without the telemetry file
    /// itself, which the flush may write to.
    fn listing(root: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut found = Vec::new();
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    found.push(path);
                }
            }
        }
        found.retain(|path| {
            !path
                .components()
                .any(|part| part.as_os_str() == "telemetry")
        });
        found.sort();
        found
    }
}
