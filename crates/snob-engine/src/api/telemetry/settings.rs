//! `telemetry`: whether snob records, how much it keeps and the export
//! waiting to be offered, shown, turned on or off, or forgotten. The choice
//! is kept in the configuration directory (`telemetry::setting`), so
//! forgetting what was recorded leaves it; the environment wins over it.

use serde::Serialize;
use snob_core::doc::telemetry::{Done, Keeps, OffBy, Telemetry};
use snob_core::telemetry::Event;

use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::store::paths::AppPaths;
use crate::store::telemetry::{AT_MOST, KEPT_FOR};
use crate::telemetry::{self, setting};

pub struct Settings;

/// What is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    Show,
    TurnOn,
    TurnOff,
    /// Remove everything recorded; the choice stays.
    Forget,
}

impl UseCase for Settings {
    const SPEC: Spec = Spec {
        name: "telemetry",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::No(super::NOT_IN_THE_APP_YET),
        },
    };
    type Request = Request;
    type Out = Telemetry;

    /// It reads no account's files.
    fn who(_: &Request, _: Who) -> Who {
        Who::Nobody
    }

    fn run(cx: Cx, request: Request) -> Run<Telemetry> {
        let paths = cx.engine().paths().clone();
        Box::pin(async move {
            let done = tokio::task::spawn_blocking(move || -> anyhow::Result<Telemetry> {
                let done = match request {
                    Request::Show => Done::Shown,
                    Request::TurnOn => {
                        turn(&paths, true)?;
                        Done::TurnedOn
                    }
                    Request::TurnOff => {
                        turn(&paths, false)?;
                        Done::TurnedOff
                    }
                    Request::Forget => {
                        telemetry::forget(&paths).map_err(|e| {
                            anyhow::anyhow!(
                                "could not remove {}: {e}",
                                paths.telemetry_dir().display()
                            )
                        })?;
                        Done::Forgotten
                    }
                };
                state(&paths, done)
            })
            .await
            .map_err(anyhow::Error::from)??;
            Ok(done)
        })
    }
}

/// Keeps the choice, and makes this process follow it at once. Turned off,
/// that it was is written before the choice is kept; turned on, after.
fn turn(paths: &AppPaths, on: bool) -> anyhow::Result<()> {
    // A setting that does not read is replaced: the person said what they
    // want. What fronts showed the notice is kept when it reads.
    let mut kept = setting::stored(paths).unwrap_or_default();
    if !on {
        telemetry::record(Event::Setting { on });
        telemetry::flush(telemetry::FINISH_WAIT);
    }
    kept.enabled = on;
    setting::keep(paths, &kept)?;
    telemetry::reread();
    if on {
        telemetry::record(Event::Setting { on });
    }
    Ok(())
}

/// Where things stand after `done`.
fn state(paths: &AppPaths, done: Done) -> anyhow::Result<Telemetry> {
    let off_by = setting::why_off(paths).map(|why| match why {
        setting::WhyOff::Setting => OffBy::Setting,
        setting::WhyOff::Env => OffBy::Environment,
    });
    Ok(Telemetry {
        enabled: off_by.is_none(),
        off_by,
        kept: telemetry::read::kept(paths)?,
        keeps: Keeps {
            days: u32::try_from(KEPT_FOR.as_secs() / 86_400).unwrap_or(u32::MAX),
            bytes: AT_MOST,
        },
        offer: telemetry::offer::pending(paths),
        done,
    })
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Settings>())
}

#[cfg(test)]
pub(super) mod tests {
    use snob_core::telemetry::Record;

    use super::*;
    use crate::api::{Call, Engine};
    use crate::engine::{EngineConfig, Layout, Transport};
    use crate::store::secrets::SecretStore;
    use crate::store::telemetry::Telemetry as Store;

    /// `records`, stamped as recorded over the last minute, in order: what a
    /// sweep keeps.
    pub(in crate::api::telemetry) fn lately(mut records: Vec<Record>) -> Vec<Record> {
        let now = snob_core::clock::now_ms().get();
        let count = records.len() as i64;
        for (i, record) in records.iter_mut().enumerate() {
            record.at = snob_core::EpochMs::new(now - 60_000 + i as i64 * 60_000 / count.max(1));
        }
        records
    }

    /// An engine on a directory of its own, with `records` kept there.
    pub(in crate::api::telemetry) async fn engine_keeping(
        records: &[Record],
    ) -> (tempfile::TempDir, AppPaths, Engine) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        if !records.is_empty() {
            Store::open(&paths)
                .unwrap()
                .unwrap()
                .write(records)
                .unwrap();
        }
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-telemetry-case-{}",
            std::process::id()
        ));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;
        (tmp, paths, engine)
    }

    /// Shown, turned off and on, and forgotten: the choice is kept, the
    /// environment wins over it, and forgetting empties what is kept but
    /// leaves the choice.
    #[tokio::test]
    async fn a_person_sees_turns_off_and_forgets_what_was_recorded() {
        let records = lately(snob_core::telemetry::samples::records());
        let (_tmp, paths, engine) = engine_keeping(&records).await;
        let run = |request| engine.run::<Settings>(Call::quiet(Who::Active), request);

        let shown = run(Request::Show).await.unwrap();
        assert_eq!(shown.done, Done::Shown);
        assert!(shown.kept.events >= records.len() as u64, "{shown:?}");
        assert_eq!(shown.kept.oldest, records.first().map(|record| record.at));
        assert_eq!(shown.keeps.days, 30);
        assert_eq!(shown.keeps.bytes, 128 * 1024 * 1024);
        if setting::off_by_env() {
            assert_eq!(shown.off_by, Some(OffBy::Environment));
            assert!(!shown.enabled);
            return;
        }
        assert!(shown.enabled && shown.off_by.is_none());

        let off = run(Request::TurnOff).await.unwrap();
        assert_eq!(off.done, Done::TurnedOff);
        assert_eq!(off.off_by, Some(OffBy::Setting));
        assert!(!setting::stored(&paths).unwrap().enabled);

        let on = run(Request::TurnOn).await.unwrap();
        assert!(on.enabled && on.done == Done::TurnedOn);

        let forgotten = run(Request::Forget).await.unwrap();
        assert_eq!(forgotten.done, Done::Forgotten);
        assert_eq!(forgotten.kept.events, 0);
        assert!(forgotten.enabled, "the choice stays");
        assert!(setting::stored(&paths).unwrap().enabled);
    }
}
