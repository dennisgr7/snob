//! `telemetry_export`: what snob recorded here, written at one of three
//! depths into a file the person chooses (`snob_core::telemetry::export`),
//! private to them and never over a file that is there. What this process
//! has not written yet is written first; the export offered is answered.

use std::io::Write as _;
use std::path::PathBuf;

use serde::Serialize;
use snob_core::doc::Document as _;
use snob_core::doc::telemetry::Exported;
use snob_core::telemetry::{Depth, Event, OfferAnswer};

use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::platform::files;
use crate::telemetry;

pub struct Export;

/// What is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    pub depth: Depth,
    pub into: Place,
}

/// Where the file goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// This file, which must not be there yet.
    File(PathBuf),
    /// This folder, under the first name free of
    /// `snob-telemetry-<yyyy-mm-dd>-<depth>.json` and its numbered
    /// alternatives.
    Folder(PathBuf),
}

impl UseCase for Export {
    const SPEC: Spec = Spec {
        name: "telemetry_export",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::No(super::NOT_IN_THE_APP_YET),
        },
    };
    type Request = Request;
    type Out = Exported;

    /// It reads no account's files.
    fn who(_: &Request, _: Who) -> Who {
        Who::Nobody
    }

    fn run(cx: Cx, request: Request) -> Run<Exported> {
        let paths = cx.engine().paths().clone();
        Box::pin(async move {
            let told = tokio::task::spawn_blocking(move || -> anyhow::Result<Exported> {
                telemetry::flush(telemetry::FINISH_WAIT);
                let export = telemetry::read::export(&paths, request.depth)?;
                let events = export.summary.events;
                let mut text = serde_json::to_string_pretty(&export.to_json())?;
                text.push('\n');
                let (path, mut file) = match request.into {
                    Place::File(path) => {
                        let file = files::create_new(&path)?;
                        (path, file)
                    }
                    Place::Folder(dir) => {
                        files::create_numbered(&dir, &stem(request.depth), "json")?
                    }
                };
                file.write_all(text.as_bytes())
                    .and_then(|()| file.sync_all())
                    .map_err(|e| anyhow::anyhow!("could not write {}: {e}", path.display()))?;
                telemetry::record(Event::Exported {
                    depth: request.depth,
                    events: u32::try_from(events).unwrap_or(u32::MAX),
                });
                telemetry::offer::answered(&paths, OfferAnswer::Exported);
                Ok(Exported {
                    depth: request.depth,
                    events,
                    bytes: text.len() as u64,
                    file: path.display().to_string(),
                })
            })
            .await
            .map_err(anyhow::Error::from)??;
            Ok(told)
        })
    }
}

/// `snob-telemetry-<yyyy-mm-dd>-<depth>`, today in the local zone.
fn stem(depth: Depth) -> String {
    let today = jiff::tz::TimeZone::system()
        .to_datetime(jiff::Timestamp::now())
        .date();
    format!("snob-telemetry-{today}-{}", depth.as_str())
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Export>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Call;

    /// A file that is there is never written over, and one written holds
    /// the contract's document; into a folder, the name is snob's own and
    /// the second takes the next free one.
    #[tokio::test]
    async fn export_never_writes_over_a_file() {
        let records =
            super::super::settings::tests::lately(snob_core::telemetry::samples::records());
        let (tmp, _paths, engine) = super::super::settings::tests::engine_keeping(&records).await;
        let run = |request| engine.run::<Export>(Call::quiet(Who::Active), request);

        let there = tmp.path().join("there.json");
        std::fs::write(&there, "mine").unwrap();
        let refused = run(Request {
            depth: Depth::Stats,
            into: Place::File(there.clone()),
        })
        .await;
        assert!(refused.is_err());
        assert_eq!(std::fs::read_to_string(&there).unwrap(), "mine");

        let into = tmp.path().join("export.json");
        let told = run(Request {
            depth: Depth::Failures,
            into: Place::File(into.clone()),
        })
        .await
        .unwrap();
        assert_eq!(told.file, into.display().to_string());
        assert!(told.events >= records.len() as u64, "{told:?}");
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&into).unwrap()).unwrap();
        assert_eq!(written["schema"], 1);
        assert_eq!(written["depth"], "failures");
        assert_eq!(told.bytes, std::fs::metadata(&into).unwrap().len());
        assert!(written["timeline"].is_null());
        assert!(
            !written
                .to_string()
                .contains(&tmp.path().display().to_string())
        );

        let folder = tmp.path().join("out");
        std::fs::create_dir(&folder).unwrap();
        let first = run(Request {
            depth: Depth::Full,
            into: Place::Folder(folder.clone()),
        })
        .await
        .unwrap();
        let second = run(Request {
            depth: Depth::Full,
            into: Place::Folder(folder.clone()),
        })
        .await
        .unwrap();
        assert!(first.file.ends_with("-full.json"), "{first:?}");
        assert!(second.file.ends_with("-full (2).json"), "{second:?}");
        assert!(first.file.contains("snob-telemetry-"));
    }
}
