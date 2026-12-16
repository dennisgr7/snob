//! What the engine records of the requests a walk sends, against the fake
//! Instagram (docs/engine.md, "Telemetry"): each page by its call and its
//! number, each answer's structure kept once, and nothing of the world it
//! read, no name, no pk and no address, anywhere in the file.
//!
//! **One test function, and a file of its own**: the recorder is the
//! process's, and the walk needs the `testing` seam that points every
//! client at the fake. Where the environment turns recording off, it runs
//! again where it does not.

#![cfg(feature = "testing")]

mod common;

use snob_core::Pk;
use snob_core::model::ListKind;
use snob_core::outcome::Outcome;
use snob_core::telemetry::{Event, Front, Op, Process, Role};
use snob_engine::accounts::login::{self, Agent};
use snob_engine::actions::lists::{self, ListQuery};
use snob_engine::api::CancelToken;
use snob_engine::foundations::host::Front as Host;
use snob_engine::foundations::ig;
use snob_engine::sandbox::Sandbox;
use snob_engine::session::app::{Acting, OpenConfig};
use snob_engine::telemetry;
use snob_fake_ig::world::{self, World};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

/// The fake Instagram and its address, served from a thread of its own.
fn served() -> (World, String) {
    let (said, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime for the fake Instagram");
        runtime.block_on(async {
            let world = World::new();
            let server = world.serve_rest().await;
            said.send((world, server.uri())).expect("somebody waiting");
            std::future::pending::<()>().await;
        });
    });
    let (world, address) = heard.recv().expect("the fake Instagram started");
    ig::point_every_client_at(address.parse().expect("an address")).expect("pointed once");
    (world, address)
}

/// What the world could leak: every name, full name and bio it serves, the
/// long ids it hands out, and where it answers.
fn what_the_world_says(world: &World, address: &str) -> Vec<String> {
    let mut pks = vec![world::ME, world::SOMEONE, world::GHOST];
    pks.extend((0..).map_while(|n| world.pk_named(&format!("user{n}"))));
    let mut said = vec![address.trim_start_matches("http://").to_string()];
    for pk in pks {
        let person = world.account(pk);
        // A name of two letters ("me") is in too many words to look for.
        if person.username.len() >= 5 {
            said.push(person.username.clone());
        }
        said.push(person.full_name.clone());
        said.push(person.bio.clone());
        said.push(world::fbid(pk));
        said.push(world::post_pk(pk, 0).to_string());
    }
    said
}

#[tokio::test]
async fn a_walk_is_recorded_by_its_calls_and_their_structure_and_nothing_it_read() {
    if !common::records_or_ran_again(
        "a_walk_is_recorded_by_its_calls_and_their_structure_and_nothing_it_read",
    ) {
        return;
    }
    let (world, address) = served();
    let root = tempfile::tempdir().unwrap();
    let sandbox = Sandbox::under(root.path(), None, false).unwrap();
    sandbox.paths.ensure_dirs().unwrap();
    telemetry::begin(
        &sandbox.paths,
        Process {
            front: Front::Cli,
            role: Role::Command,
        },
    );

    let sessionid = format!("{}%3Atelemetry%3A20", world::ME);
    login::by_paste(
        &sessionid,
        Agent::pinned(UA.to_string()),
        None,
        sandbox.secrets(),
        &sandbox.paths,
        &CancelToken::default(),
        OpenConfig::default(),
    )
    .await
    .unwrap();
    let account = sandbox.paths.account(Pk::new(world::ME));
    let mut app = Acting::open(
        &sandbox.secrets().session_of(&account),
        &account,
        Host::quiet,
    )
    .unwrap()
    .expect("a session is stored");
    let query = ListQuery::walk(Some("someone".into())).consented();
    lists::list(&mut app, &query, ListKind::Followers)
        .await
        .unwrap();
    telemetry::finish(Outcome::Ok);

    let records = telemetry::recorded(&sandbox.paths, 1_000).unwrap();
    let mut pages = Vec::new();
    let mut named = Vec::new();
    for record in &records {
        if let Event::Request {
            op,
            status,
            page,
            shape,
            ..
        } = &record.event
        {
            if *op == Op::Followers {
                assert_eq!(*status, 200);
                pages.push(page.expect("a page of the walk has its number"));
            } else {
                assert_eq!(*page, None, "{op:?} is no page of the walk");
            }
            named.extend(*shape);
        }
    }
    assert!(pages.len() >= 2, "a walk of several pages: {pages:?}");
    assert_eq!(pages, (1..=pages.len() as u16).collect::<Vec<_>>());

    let shapes = telemetry::recorded_shapes(&sandbox.paths).unwrap();
    let kept: Vec<_> = shapes
        .iter()
        .map(|(_, skeleton, _)| skeleton.id())
        .collect();
    for id in &named {
        assert!(kept.contains(id), "a structure an answer named is kept");
    }
    let met: u64 = shapes.iter().map(|(_, _, times)| times).sum();
    assert_eq!(
        met,
        named.len() as u64,
        "each structure once, counted each time"
    );
    let mut ids = kept.clone();
    ids.sort_unstable_by_key(|id| id.get());
    ids.dedup();
    assert_eq!(ids.len(), kept.len(), "one row a structure");

    let said = what_the_world_says(&world, &address);
    for file in std::fs::read_dir(sandbox.paths.telemetry_dir())
        .unwrap()
        .flatten()
    {
        let bytes = std::fs::read(file.path()).unwrap();
        for word in &said {
            assert!(
                !bytes.windows(word.len()).any(|at| at == word.as_bytes()),
                "{:?} holds {word:?}, which the world served",
                file.file_name()
            );
        }
    }
}
