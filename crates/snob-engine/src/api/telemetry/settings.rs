//! `telemetry`: whether snob records, how much it keeps and the export
//! waiting to be offered, shown, turned on or off, or forgotten. The choice
//! is kept in the configuration directory (`telemetry::setting`), so
//! forgetting what was recorded leaves it; the environment wins over it.
//!
//! **An agent turns it on or off only after the person's yes**, bound to the
//! account its front resolved and recorded as its act, and never forgets
//! what was recorded: its front shows it nothing of what was recorded.

use serde::Serialize;
use snob_core::doc::telemetry::{Done, Keeps, OffSource, Telemetry};
use snob_core::telemetry::Event;

use crate::api::{
    About, Act, Ahead, AskAt, Before, By, Cx, Failure, Fronts, Question, Run, Sends, Spec, UseCase,
    WhenHeld, Who,
};
use crate::foundations::exit::ExitError;
use crate::store::paths::AppPaths;
use crate::store::telemetry::{AT_MOST, KEPT_FOR};
use crate::telemetry::{self, setting};
use snob_core::outcome::Outcome;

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
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = Telemetry;

    /// An agent's turn, as `recording_on` or `recording_off`.
    fn act(request: &Request) -> Act {
        Act {
            action: match request {
                Request::TurnOn => "recording_on",
                Request::TurnOff => "recording_off",
                Request::Show | Request::Forget => Self::SPEC.name,
            },
            target: None,
        }
    }

    /// It reads no account's files: nobody, but the account a front
    /// resolved for an agent's yes to be bound to.
    fn who(_: &Request, given: Who) -> Who {
        match given {
            Who::Pk(pk) => Who::Pk(pk),
            _ => Who::Nobody,
        }
    }

    /// An agent's turn is asked about; forgetting is never an agent's.
    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Telemetry>, Failure> {
        if before.by() != By::Agent {
            return Ok(Ahead::Go);
        }
        let text = match request {
            Request::Show => return Ok(Ahead::Go),
            Request::Forget => {
                return Err(anyhow::Error::from(ExitError::new(
                    Outcome::Error,
                    "what snob recorded of the person's use is theirs alone to forget; nothing \
                     was removed",
                ))
                .into());
            }
            Request::TurnOn => {
                "Turn on snob's record of its own use on this computer? It stays on this \
                 computer; nothing is sent."
            }
            Request::TurnOff => "Turn off snob's record of its own use on this computer?",
        };
        Ok(Ahead::Ask {
            question: Question {
                text: text.to_string(),
                warning: None,
                about: About::Settings,
            },
            at: AskAt::OfAnAgent,
        })
    }

    fn run(cx: Cx, request: Request) -> Run<Telemetry> {
        let paths = cx.engine().paths().clone();
        let recorded = match request {
            Request::TurnOn | Request::TurnOff => cx.record_act().map_err(Failure::into_error),
            Request::Show | Request::Forget => Ok(()),
        };
        Box::pin(async move {
            let done = tokio::task::spawn_blocking(move || -> anyhow::Result<Telemetry> {
                let done = match request {
                    Request::Show => Done::Shown,
                    Request::TurnOn => {
                        recorded?;
                        turn(&paths, true)?;
                        Done::TurnedOn
                    }
                    Request::TurnOff => {
                        recorded?;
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

/// What `why` is called in a document.
fn source(why: setting::WhyOff) -> OffSource {
    match why {
        setting::WhyOff::Setting => OffSource::Setting,
        setting::WhyOff::DoNotTrack => OffSource::DoNotTrack,
        setting::WhyOff::SnobTelemetry => OffSource::SnobTelemetry,
        setting::WhyOff::Ci => OffSource::Ci,
    }
}

/// Where things stand after `done`.
fn state(paths: &AppPaths, done: Done) -> anyhow::Result<Telemetry> {
    let off_source = setting::why_off(paths).map(source);
    Ok(Telemetry {
        enabled: off_source.is_none(),
        off_by: off_source.map(OffSource::off_by),
        off_source,
        kept: telemetry::read::kept(paths)?,
        keeps: Keeps {
            days: u32::try_from(KEPT_FOR.as_secs() / 86_400).unwrap_or(u32::MAX),
            bytes: AT_MOST,
        },
        offer: telemetry::offer::pending(paths),
        done,
    })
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
    /// leaves the choice. Every step runs whatever the environment says.
    #[tokio::test]
    async fn a_person_sees_turns_off_and_forgets_what_was_recorded() {
        let records = lately(snob_core::telemetry::samples::records());
        let (_tmp, paths, engine) = engine_keeping(&records).await;
        let run = |request| engine.run::<Settings>(Call::quiet(Who::Active), request);
        let env = setting::env_off().map(source);
        let agrees = |told: &Telemetry, enabled: bool| {
            assert_eq!(
                setting::stored(&paths).unwrap().enabled,
                enabled,
                "{told:?}"
            );
            let expected = env.or((!enabled).then_some(OffSource::Setting));
            assert_eq!(told.off_source, expected, "{told:?}");
            assert_eq!(told.off_by, expected.map(OffSource::off_by), "{told:?}");
            assert_eq!(told.enabled, expected.is_none(), "{told:?}");
        };

        let shown = run(Request::Show).await.unwrap();
        assert_eq!(shown.done, Done::Shown);
        assert!(shown.kept.events >= records.len() as u64, "{shown:?}");
        assert_eq!(shown.kept.oldest, records.first().map(|record| record.at));
        assert_eq!(shown.keeps.days, 30);
        assert_eq!(shown.keeps.bytes, 128 * 1024 * 1024);
        agrees(&shown, true);

        let off = run(Request::TurnOff).await.unwrap();
        assert_eq!(off.done, Done::TurnedOff);
        agrees(&off, false);

        let on = run(Request::TurnOn).await.unwrap();
        assert_eq!(on.done, Done::TurnedOn);
        agrees(&on, true);

        let forgotten = run(Request::Forget).await.unwrap();
        assert_eq!(forgotten.done, Done::Forgotten);
        assert_eq!(forgotten.kept.events, 0);
        agrees(&forgotten, true);
    }

    /// An agent never forgets what was recorded, and turns the record on or
    /// off only after a yes.
    #[tokio::test]
    async fn an_agent_is_asked_to_turn_it_and_never_forgets() {
        use crate::api::By;
        use snob_core::doc::error::Reason;

        let (_tmp, _paths, engine) = engine_keeping(&[]).await;
        let agent = || Call {
            by: By::Agent,
            ..Call::quiet(Who::Nobody)
        };
        let forgot = engine
            .run::<Settings>(agent(), Request::Forget)
            .await
            .unwrap_err();
        assert_eq!(forgot.kind(), Outcome::Error);
        let asked = engine
            .run::<Settings>(agent(), Request::TurnOff)
            .await
            .unwrap_err();
        assert_eq!(asked.reason(), Some(Reason::ConsentRequired));
        engine
            .run::<Settings>(agent(), Request::Show)
            .await
            .unwrap();
    }
}
