mod common;

use snob_core::outcome::Outcome;
use snob_core::telemetry::{By, Case, Event, Front, Process, Role};
use snob_engine::api::accounts::{Purge, Storage, UseAccount, purge, storage, use_account};
use snob_engine::api::{Call, Who, Yes};
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::{Engine, EngineConfig, Opened, Transport, telemetry};

#[tokio::test]
async fn an_engine_records_its_use_cases_and_what_failed() {
    if !common::records_or_ran_again("an_engine_records_its_use_cases_and_what_failed") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    paths.ensure_dirs().unwrap();
    let secrets = SecretStore::new(paths.clone(), true)
        .with_service(&format!("snob-ig-test-telemetry-{}", std::process::id()));
    let command = Process {
        front: Front::Cli,
        role: Role::Command,
    };
    let Opened { engine, .. } = Engine::open(EngineConfig {
        transport: Transport::Nothing,
        process: command.clone(),
        ..EngineConfig::new(paths.clone(), secrets)
    })
    .await
    .expect("the engine opens");
    assert!(telemetry::enabled());

    engine
        .run::<Storage>(Call::quiet(Who::Nobody), storage::Request::Measure)
        .await
        .expect("measuring needs no account");
    let refused = engine
        .run::<UseAccount>(
            Call::quiet(Who::Nobody),
            use_account::Request {
                target: "someone".into(),
            },
        )
        .await
        .expect_err("nobody by that name is signed in here");
    engine
        .look::<Storage>(Call::quiet(Who::Nobody), storage::Request::Measure)
        .await
        .expect("measuring needs no account");
    engine
        .look::<UseAccount>(
            Call::quiet(Who::Nobody),
            use_account::Request {
                target: "someone".into(),
            },
        )
        .await
        .expect_err("nobody by that name is signed in here");
    telemetry::finish(Outcome::Ok);
    telemetry::flush(std::time::Duration::from_secs(10));

    let records = telemetry::recorded(&paths, 100).unwrap();
    let events: Vec<&Event> = records.iter().map(|record| &record.event).collect();
    let [
        Event::Started { process, .. },
        Event::UseCase {
            case: measured,
            by,
            outcome: Outcome::Ok,
            reason: None,
            error: None,
            ..
        },
        Event::UseCase {
            case: Case::UseAccount,
            outcome,
            reason,
            ..
        },
        Event::UseCase {
            case: Case::UseAccount,
            ..
        },
        Event::Ended {
            outcome: Outcome::Ok,
            ..
        },
    ] = events.as_slice()
    else {
        panic!("{events:#?}");
    };
    assert_eq!(*process, command);
    assert_eq!((*measured, *by), (Case::Storage, By::Cli));
    assert_eq!((*outcome, *reason), (refused.kind(), refused.reason()));
    assert!(
        records
            .windows(2)
            .all(|pair| pair[0].run == pair[1].run && pair[0].seq < pair[1].seq),
        "one run, in its order"
    );
    for file in std::fs::read_dir(paths.telemetry_dir()).unwrap().flatten() {
        let bytes = std::fs::read(file.path()).unwrap();
        assert!(
            !bytes.windows(b"someone".len()).any(|at| at == b"someone"),
            "what a request named is never recorded: {:?}",
            file.file_name()
        );
    }

    engine
        .run::<Purge>(
            Call::quiet(Who::Nobody).with_yes(Yes::Person),
            purge::Request::default(),
        )
        .await
        .expect("everything goes");
    telemetry::finish(Outcome::Ok);
    assert!(!telemetry::enabled(), "a purge stops it for good");
    assert!(
        !paths.data_dir().exists(),
        "leaving after a purge makes nothing again"
    );
}
