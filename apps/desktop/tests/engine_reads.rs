//! What a screen reads past what a start shows, on the real engine against
//! the fake Instagram: a tab read on a page at a time from the cursor the
//! engine handed out, a list served from what was stored and how its rows
//! stood when it was walked, the names the account already knows, and a
//! list's row pictures from the CDN, and a story viewer's one request a
//! reel, its files of a visit and what is left of them when it closes, and
//! a post of the feed downloaded as `snob post -d` downloads it.
//!
//! **Every request leaves from a tab with no browser behind it**
//! (`snob_fake_ig::tab`), as a profile's posts are only read from a page:
//! a process of its own, since the page every client sends from is the
//! process's. A browser has to be installed all the same, since a pasted
//! session is sent as one. A page made to fail answers 500 once, from the
//! fake's own server (`fail_once`).

#![cfg(feature = "testing")]

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use snob_core::Pk;
use snob_core::secret::Secret;
use snob_core::session::Session;
use snob_desktop::backend::engine::EngineBackend as Engine;
use snob_desktop::backend::{
    AuthBackend, Crossable, Fate, Going, Listed, Mutuals, Narrow, Person, ProfileBackend,
    ReelsBackend, Scan, ScanEnd, ScanSet, ScansBackend, SignIn, StorageBackend, StoriesBackend,
    Tiles, Unread, Walked,
};
use snob_desktop::runtime::Runtime;
use snob_desktop::state::flow::Named;
use snob_desktop::state::profile::{Side, Tab};
use snob_engine::api::CancelToken;
use snob_engine::browser;
use snob_engine::foundations::ig::Page;
use snob_engine::platform::log;
use snob_engine::sandbox::Sandbox;
use snob_fake_ig::tab::TestTab;
use snob_fake_ig::world::{self, World};
use tempfile::TempDir;
use tokio::sync::{mpsc, oneshot, watch};

/// The fake Instagram of this process, and what its server is asked.
struct Fake {
    world: World,
    asking: mpsc::UnboundedSender<Ask>,
}

/// What the fake's server is asked from a test.
enum Ask {
    /// How many requests it received so far.
    Count(oneshot::Sender<usize>),
    /// The next query of this name answers 500, once.
    FailOnce(&'static str, oneshot::Sender<()>),
}

/// The one fake Instagram of this process, served from a thread of its
/// own, which every client is pointed at and sends to from a tab of its
/// own, once.
fn fake() -> &'static Fake {
    static FAKE: OnceLock<Fake> = OnceLock::new();
    FAKE.get_or_init(|| {
        let (said, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime for the fake Instagram");
            runtime.block_on(async {
                let world = World::new();
                let server = world.serve_web().await;
                let (asking, mut asked) = mpsc::unbounded_channel::<Ask>();
                said.send((world, server.uri(), asking))
                    .expect("somebody waiting");
                while let Some(ask) = asked.recv().await {
                    match ask {
                        Ask::Count(answer) => {
                            let received = server.received_requests().await.unwrap_or_default();
                            let _ = answer.send(received.len());
                        }
                        Ask::FailOnce(query, done) => {
                            use wiremock::matchers::{body_string_contains, method, path_regex};
                            wiremock::Mock::given(method("POST"))
                                .and(path_regex(r"^/(api/graphql|graphql/query)$"))
                                .and(body_string_contains(query))
                                .respond_with(wiremock::ResponseTemplate::new(500))
                                .with_priority(1)
                                .up_to_n_times(1)
                                .mount(&server)
                                .await;
                            let _ = done.send(());
                        }
                    }
                }
            });
        });
        let (world, address, asking) = heard.recv().expect("the fake Instagram started");
        snob_engine::foundations::ig::point_every_client_at(address.parse().expect("an address"))
            .expect("pointed once");
        snob_engine::foundations::ig::use_the_page_off_instagram();
        let tabs_of = world.clone();
        let factory: snob_engine::foundations::ig::PageFactory =
            Arc::new(move |session: &Session| {
                Arc::new(TestTab::new(&tabs_of, session)) as Arc<dyn Page>
            });
        assert!(
            snob_engine::foundations::ig::send_every_request_from(factory).is_ok(),
            "the first page set"
        );
        Fake { world, asking }
    })
}

/// How many requests the fake Instagram received so far.
fn requests() -> usize {
    let (answer, answered) = oneshot::channel();
    fake()
        .asking
        .send(Ask::Count(answer))
        .expect("the fake is serving");
    answered.blocking_recv().expect("the fake counted")
}

/// The next query named `query` the fake receives answers 500, once.
fn fail_once(query: &'static str) {
    let (done, mounted) = oneshot::channel();
    fake()
        .asking
        .send(Ask::FailOnce(query, done))
        .expect("the fake is serving");
    mounted.blocking_recv().expect("the failure mounted");
}

/// The log of this process: one for every test, since a subscriber is the
/// process's.
fn logged() -> &'static (TempDir, log::Detail, Arc<log::Files>) {
    static LOG: OnceLock<(TempDir, log::Detail, Arc<log::Files>)> = OnceLock::new();
    LOG.get_or_init(|| {
        use tracing_subscriber::layer::SubscriberExt as _;
        use tracing_subscriber::util::SubscriberInitExt as _;

        let root = tempfile::tempdir().unwrap();
        let paths = snob_engine::local::paths::AppPaths::rooted_at(root.path());
        let started = log::start(&paths, None).unwrap();
        let files = started.layer.files();
        tracing_subscriber::registry().with(started.layer).init();
        (root, started.detail, files)
    })
}

/// An app's backend in a sandbox of its own, signed in as `me` with a
/// session told apart by `tag`, or none, said, where no browser is
/// installed. **One test at a time holds it**, so the requests the fake
/// received while it is held are that test's alone.
fn signed_in_as_me(tag: &str) -> Option<(MutexGuard<'static, ()>, TempDir, Sandbox, Engine)> {
    static ALONE: Mutex<()> = Mutex::new(());
    let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    fake();
    if browser::detect().is_none() {
        let required = snob_engine::platform::system::env::flag("SNOB_TEST_REQUIRE_BROWSER");
        assert!(!required, "no browser is installed, and one is required");
        eprintln!("no browser is installed; skipping");
        return None;
    }
    let root = tempfile::tempdir().unwrap();
    let sandbox = Sandbox::under(root.path(), None, false).unwrap();
    sandbox.paths.ensure_dirs().unwrap();
    let (_, detail, files) = logged();
    let runtime = Arc::new(Runtime::start().unwrap());
    let opened = snob_desktop::backend::engine::open(
        &runtime,
        sandbox.paths.clone(),
        sandbox.secrets(),
        None,
    )
    .expect("the engine opens");
    let engine = Engine::new(
        opened,
        runtime,
        (detail.clone(), Arc::clone(files)),
        "snob desktop, in a test".to_string(),
    );
    sign_in(&engine, &session_id(tag));
    Some((alone, root, sandbox, engine))
}

/// A `sessionid` of `me`, told apart from every other test's by `tag`.
fn session_id(tag: &str) -> String {
    format!("{}%3A{tag}AbCdEfGh%3A20", world::ME)
}

fn sign_in(engine: &Engine, session_id: &str) {
    let outcome = engine
        .sign_in_with(Secret::new(session_id.to_string()), None)
        .blocking_recv()
        .expect("the engine answers");
    assert!(matches!(outcome, SignIn::Done(_)), "{outcome:?}");
}

fn named(pk: u64, username: &str) -> Named {
    Named {
        pk: Pk::new(pk),
        username: Some(username.to_string()),
    }
}

fn read_on(engine: &Engine, who: &Named, tiles: &Tiles) -> Result<Tiles, Unread> {
    read_on_in(engine, who, Tab::Posts, tiles)
}

fn read_on_in(engine: &Engine, who: &Named, tab: Tab, tiles: &Tiles) -> Result<Tiles, Unread> {
    let (resting, _) = watch::channel(None);
    engine
        .more_tiles(
            who.clone(),
            tab,
            tiles.next.expect("a cursor handed out"),
            Pk::new(world::ME),
            resting,
            CancelToken::default(),
        )
        .blocking_recv()
        .expect("the engine answers")
}

fn walked(engine: &Engine, owner: &Named, side: Side) -> Listed {
    let (walked, _) = watch::channel(Walked::default());
    engine
        .list(
            owner.clone(),
            side,
            Pk::new(world::ME),
            walked,
            CancelToken::default(),
        )
        .blocking_recv()
        .expect("the engine answers")
        .expect("the list is read")
}

#[test]
fn a_tabs_next_page_comes_from_the_cursor_the_page_before_handed_out() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("pages") else {
        return;
    };
    let who = named(4_001, "many_posts");
    fake().world.person(4_001, |person| {
        person.username = "many_posts".into();
        person.posts = 30;
    });

    let first = engine
        .tiles(who.clone(), Tab::Posts, Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("the first page is read");
    assert_eq!(first.tiles.len(), 12);
    assert!(first.more && first.next.is_some());
    // The fake labels its third post as edited with AI, as the grid's label
    // names it, and no other.
    let labeled: Vec<Option<&str>> = first.tiles.iter().map(|t| t.ai_label.as_deref()).collect();
    assert_eq!(labeled[2], Some("AI_EDITED"));
    assert_eq!(labeled.iter().filter(|label| label.is_some()).count(), 1);

    let second = read_on(&engine, &who, &first).expect("the second page");
    assert_eq!(second.tiles.len(), 12);
    let codes = |tiles: &Tiles| -> Vec<String> {
        tiles.tiles.iter().map(|tile| tile.code.clone()).collect()
    };
    assert!(
        codes(&second)
            .iter()
            .all(|code| !codes(&first).contains(code)),
        "the posts after the first page's"
    );

    let third = read_on(&engine, &who, &second).expect("the third page");
    assert_eq!(third.tiles.len(), 6);
    assert_eq!(third.next, None, "the grid has ended");
    assert!(
        read_on(&engine, &who, &first).is_err(),
        "a cursor is spent by the page it led to"
    );
}

#[test]
fn a_page_that_failed_is_asked_again_from_the_same_cursor_without_opening_the_tab_again() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("failed") else {
        return;
    };
    let who = named(4_002, "tagged_again");
    fake().world.person(4_002, |person| {
        person.username = "tagged_again".into();
        person.tab_posts = 20;
    });
    let first = engine
        .tiles(who.clone(), Tab::Tagged, Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("the first page is read");
    let opened_before = fake().world.navigations().len();

    // The app is navigated to the tab, and the page after it fails.
    fail_once("PolarisProfileTaggedTabContentQuery_connection");
    assert!(read_on_in(&engine, &who, Tab::Tagged, &first).is_err());
    let second = read_on_in(&engine, &who, Tab::Tagged, &first)
        .expect("read from where the first page ended");
    assert!(!second.tiles.is_empty());

    let opened: Vec<String> = fake().world.navigations()[opened_before..]
        .iter()
        .filter(|route| route.ends_with("/tagged/"))
        .cloned()
        .collect();
    assert_eq!(opened.len(), 1, "the tab is opened once: {opened:?}");
}

#[test]
fn a_cursor_handed_out_before_signing_in_again_reads_nothing() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("again") else {
        return;
    };
    let who = named(4_003, "posts_again");
    fake().world.person(4_003, |person| {
        person.username = "posts_again".into();
        person.posts = 20;
    });
    let first = engine
        .tiles(who.clone(), Tab::Posts, Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("the first page is read");

    // The session dies between the two pages, and a new one signs in: its
    // browser was never navigated where the old one was.
    fake().world.refuse(&session_id("again"));
    assert!(read_on(&engine, &who, &first).is_err());
    sign_in(&engine, &session_id("again-renewed"));

    let before = requests();
    assert_eq!(
        read_on(&engine, &who, &first),
        Err(Unread::Failed(String::new())),
        "let go of by the sign-in"
    );
    assert_eq!(requests(), before, "nothing was sent");
    let read_again = engine
        .tiles(who.clone(), Tab::Posts, Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("the first page again");
    let second = read_on(&engine, &who, &read_again).expect("the second page");
    assert_eq!(second.tiles.len(), 8);
    assert_eq!(second.next, None);
}

#[test]
fn a_list_read_before_is_served_from_storage_with_nothing_sent() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("kept") else {
        return;
    };
    let me = named(world::ME, "me");
    let someone = named(world::SOMEONE, "someone");
    assert_eq!(
        engine
            .list_kept(me.clone(), Side::Followers, Pk::new(world::ME))
            .blocking_recv()
            .unwrap(),
        None,
        "nothing is stored before a walk"
    );
    let read = walked(&engine, &me, Side::Followers);
    let theirs = walked(&engine, &someone, Side::Following);

    let before = requests();
    let kept = engine
        .list_kept(me.clone(), Side::Followers, Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("the walk was stored");
    let kept_theirs = engine
        .list_kept(someone.clone(), Side::Following, Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("another account's walk was stored");
    assert_eq!(requests(), before, "nothing was sent");

    let pks = |listed: &Listed| -> Vec<Pk> {
        let mut pks: Vec<Pk> = listed.people.iter().map(|p| p.named.pk).collect();
        pks.sort();
        pks
    };
    assert_eq!(pks(&kept), pks(&read));
    assert_eq!(pks(&kept_theirs), pks(&theirs));
    assert!(kept.whole);
    assert_eq!(kept.taken_at, read.taken_at, "when the walk ended");
    assert!(
        kept.people
            .iter()
            .all(|person| person.picture_from.is_some()),
        "each row's address on the CDN, as its list answered it"
    );
    assert_eq!(
        engine
            .list_kept(someone, Side::Followers, Pk::new(world::ME))
            .blocking_recv()
            .unwrap(),
        None,
        "a list never walked"
    );
}

/// A name drawn on a row as one account's and taken since by another: the
/// walk answers for the other account, and none of its list is shown as
/// this one's.
#[test]
fn a_list_walked_under_a_name_another_account_took_since_is_shown_for_neither() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("moved") else {
        return;
    };
    let world = &fake().world;
    world.person(4_050, |person| person.username = "moved_away".into());
    world.person(4_051, |person| person.username = "took_the_name".into());
    world.person(4_052, |person| person.following = vec![4_051]);
    // The row was drawn when 4_051's name was 4_050's.
    let drawn = named(4_050, "took_the_name");

    let (walked, shown) = watch::channel(Walked::default());
    let read = engine
        .list(
            drawn,
            Side::Followers,
            Pk::new(world::ME),
            walked,
            CancelToken::default(),
        )
        .blocking_recv()
        .expect("the engine answers");
    assert_eq!(read, Err(Unread::Nobody));
    assert!(shown.borrow().people.is_empty(), "nothing of it was shown");
}

/// An account of its own, `faces` (4_010), followed by `user0`, `user5`,
/// `user10`, `user12` and `user29`: `me` follows the first two, has asked to
/// follow `user12`, and `user29` keeps the default avatar.
fn faces() -> Named {
    const FACES: u64 = 4_010;
    let world = &fake().world;
    world.person(FACES, |person| person.username = "faces".into());
    for n in [0, 5, 10, 12, 29] {
        world.person(world::FIRST_USER + n, |person| {
            if !person.following.contains(&FACES) {
                person.following.push(FACES);
            }
        });
    }
    world.person(world::ME, |me| {
        let user12 = world::FIRST_USER + 12;
        if !me.requested.contains(&user12) {
            me.requested.push(user12);
        }
    });
    named(FACES, "faces")
}

fn row<'a>(listed: &'a Listed, username: &str) -> &'a Person {
    listed
        .people
        .iter()
        .find(|person| person.named.username.as_deref() == Some(username))
        .unwrap_or_else(|| panic!("{username} is a row"))
}

/// A list Instagram shows only part of comes back as what it showed, not
/// whole, and saying why; nothing of it is served as a stored list after.
#[test]
fn a_list_instagram_shows_only_part_of_says_why_it_is_not_whole() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("capped") else {
        return;
    };
    const CAPPED: u64 = 4_020;
    let world = &fake().world;
    world.person(CAPPED, |person| person.username = "capped".into());
    for n in 0..60 {
        world.person(6_000 + n, |person| {
            if !person.following.contains(&CAPPED) {
                person.following.push(CAPPED);
            }
        });
    }
    world.cap_list(CAPPED, "followers");
    let capped = named(CAPPED, "capped");

    let read = walked(&engine, &capped, Side::Followers);
    assert_eq!(read.people.len(), world::CAPPED_ROWS);
    assert!(!read.whole);
    assert_eq!(
        read.limited,
        Some(snob_desktop::state::people::Limited {
            shown: world::CAPPED_ROWS,
            declared: Some(60),
        })
    );
    assert_eq!(
        engine
            .list_kept(capped, Side::Followers, Pk::new(world::ME))
            .blocking_recv()
            .unwrap(),
        None,
        "never stored as the whole list"
    );
}

#[test]
fn a_list_row_says_how_it_stands_as_the_walk_read_it() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("standing") else {
        return;
    };
    let faces = faces();
    let stands = |listed: &Listed| -> Vec<(String, Option<bool>, Option<bool>)> {
        let mut rows: Vec<_> = listed
            .people
            .iter()
            .map(|person| {
                (
                    person.named.username.clone().unwrap_or_default(),
                    person.you_follow,
                    person.you_requested,
                )
            })
            .collect();
        rows.sort();
        rows
    };
    let expected = [
        ("user0", Some(true), Some(false)),
        ("user10", Some(false), Some(false)),
        ("user12", Some(false), Some(true)),
        ("user29", Some(false), Some(false)),
        ("user5", Some(true), Some(false)),
    ]
    .map(|(name, follow, requested)| (name.to_string(), follow, requested));

    let read = walked(&engine, &faces, Side::Followers);
    assert_eq!(
        stands(&read),
        expected,
        "as show_many answered for each row"
    );

    let before = requests();
    let kept = engine
        .list_kept(faces, Side::Followers, Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("the walk was stored");
    assert_eq!(requests(), before, "nothing was sent");
    assert_eq!(stands(&kept), expected, "as it was stored with the walk");
}

#[test]
fn a_row_that_keeps_the_default_picture_asks_for_no_picture() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("faceless") else {
        return;
    };
    let faces = faces();
    let read = walked(&engine, &faces, Side::Followers);
    let kept = engine
        .list_kept(faces, Side::Followers, Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("the walk was stored");
    for listed in [&read, &kept] {
        let faceless = row(listed, "user29");
        assert_eq!(faceless.picture_from, None, "nothing to ask the CDN for");
        assert_eq!(faceless.picture, None, "its initial is drawn");
        assert!(
            row(listed, "user0").picture_from.is_some(),
            "a picture of its own is asked for"
        );
    }
}

#[test]
fn the_accounts_already_known_come_back_for_their_first_letters_with_nothing_sent() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("known") else {
        return;
    };
    walked(&engine, &named(world::ME, "me"), Side::Following);

    let before = requests();
    let known = |typed: &str, limit: usize| -> Vec<String> {
        engine
            .known_accounts(typed.to_string(), limit)
            .blocking_recv()
            .unwrap()
            .into_iter()
            .filter_map(|account| account.named.username)
            .collect()
    };
    let users = known("USER", 50);
    assert_eq!(users.len(), 10, "{users:?}");
    assert!(users.iter().all(|name| name.starts_with("user")));
    assert_eq!(known("@user", 3).len(), 3);
    assert!(known("nobody_here", 6).is_empty());
    assert!(known("", 6).is_empty());
    assert_eq!(requests(), before, "nothing was sent");
}

#[test]
fn a_rows_picture_comes_from_the_cdn_into_the_cache_once() {
    let Some((_alone, _root, sandbox, engine)) = signed_in_as_me("pictures") else {
        return;
    };
    let listed = walked(&engine, &named(world::ME, "me"), Side::Following);
    let wanted: Vec<(Pk, String)> = listed
        .people
        .iter()
        .filter(|person| person.picture.is_none())
        .filter_map(|person| Some((person.named.pk, person.picture_from.clone()?)))
        .take(4)
        .collect();
    assert_eq!(wanted.len(), 4, "rows with an address and no picture kept");

    let fetch = || {
        let (came, mut heard) = mpsc::unbounded_channel();
        engine
            .pictures(
                wanted.clone(),
                Pk::new(world::ME),
                came,
                CancelToken::default(),
            )
            .blocking_recv()
            .expect("the engine answers");
        std::iter::from_fn(|| heard.try_recv().ok()).collect::<Vec<_>>()
    };
    let first = fetch();
    assert_eq!(first.len(), 4);
    let cache = sandbox.paths.account(Pk::new(world::ME)).cache_dir();
    for (_, picture, downloaded) in &first {
        assert!(downloaded);
        assert!(picture.starts_with(&cache), "{}", picture.display());
    }

    let before = requests();
    let again = fetch();
    assert_eq!(again.len(), 4);
    assert!(again.iter().all(|(_, _, downloaded)| !downloaded));
    assert_eq!(requests(), before, "a picture kept is not downloaded again");
}

/// `pk`, named `name`, followed by `userN` for each N of `followers` and
/// following those of `following`: an account of the test's own, so what the
/// world says of every other stays as it was.
fn lists_of(pk: u64, name: &str, followers: &[u64], following: &[u64]) -> Named {
    let world = &fake().world;
    let follows: Vec<u64> = following.iter().map(|n| world::FIRST_USER + n).collect();
    world.person(pk, |person| {
        person.username = name.into();
        person.following = follows;
    });
    for n in followers {
        world.person(world::FIRST_USER + n, |person| {
            if !person.following.contains(&pk) {
                person.following.push(pk);
            }
        });
    }
    named(pk, name)
}

/// Both lists of `owner`, walked one after the other: a scan's pair.
fn scanned(engine: &Engine, owner: &Named) -> (Listed, Listed) {
    (
        walked(engine, owner, Side::Followers),
        walked(engine, owner, Side::Following),
    )
}

/// Moves the captures of `of`'s lists stored for `me`, of `kind` or of both,
/// `seconds` into the past, as if they were walked then.
fn read_earlier(sandbox: &Sandbox, of: u64, kind: Option<&str>, seconds: i64) {
    let kind = kind.map(|name| name.parse::<snob_core::model::ListKind>().unwrap());
    snob_engine::actions::history::shift_snapshot_times_for_test(
        &sandbox.paths.account(Pk::new(world::ME)),
        Some(Pk::new(of)),
        kind,
        seconds,
    )
    .unwrap();
}

fn kept_scan(engine: &Engine, owner: &Named) -> Option<Scan> {
    engine
        .scan_kept(owner.clone(), Pk::new(world::ME))
        .blocking_recv()
        .expect("the engine answers")
}

fn names(listed: &Listed) -> Vec<String> {
    listed
        .people
        .iter()
        .map(|person| person.named.username.clone().unwrap_or_default())
        .collect()
}

fn set_of(
    engine: &Engine,
    owner: &Named,
    set: ScanSet,
    narrow: Option<Narrow>,
) -> Option<Vec<String>> {
    let listed = engine
        .scan_set(owner.clone(), set, narrow, Pk::new(world::ME))
        .blocking_recv()
        .expect("the engine answers")?;
    assert!(listed.whole && listed.limited.is_none());
    Some(names(&listed))
}

#[test]
fn a_scan_s_cost_is_read_from_what_is_stored_with_nothing_sent() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("cost") else {
        return;
    };
    let owner = lists_of(4_030, "costed", &[0, 1, 2], &[2]);
    let cost = || {
        let before = requests();
        let cost = engine
            .scan_cost(owner.clone(), Pk::new(world::ME))
            .blocking_recv()
            .expect("the engine answers")
            .expect("a cost");
        assert_eq!(requests(), before, "nothing was sent");
        cost
    };
    let first = cost();
    let sides: Vec<Side> = first.lists.iter().map(|list| list.side).collect();
    assert_eq!(sides, [Side::Followers, Side::Following]);
    assert!(first.accounts_left > 0 && first.held_until.is_none());
    assert!(first.lists.iter().all(|list| !list.too_long));

    scanned(&engine, &owner);
    let again = cost();
    assert!(
        again
            .lists
            .iter()
            .all(|list| list.fate == Fate::ReadIfMoved),
        "read just now: {again:?}"
    );
}

#[test]
fn a_scan_kept_crosses_the_newest_pair_of_one_moment_with_nothing_sent() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("pair") else {
        return;
    };
    let owner = lists_of(4_031, "paired", &[0, 1, 2, 3], &[2, 3, 4]);
    assert_eq!(kept_scan(&engine, &owner), None, "never read");
    scanned(&engine, &owner);

    let before = requests();
    let scan = kept_scan(&engine, &owner).expect("a scan is stored");
    assert_eq!(requests(), before, "nothing was sent");
    assert_eq!(scan.crossable, Crossable::Yes);
    assert_eq!(scan.read, (4, 3));
    assert_eq!(scan.unfinished, None);
    assert_eq!(scan.tallies.len(), 6, "all, then each subfilter");
    let all = scan.tally(None).expect("its counts");
    assert_eq!(
        (
            all.followers,
            all.following,
            all.friends,
            all.fans,
            all.unfollowers
        ),
        (4, 3, 2, 2, 1)
    );
    assert_eq!(
        scan.followed_by,
        Mutuals::Nothing,
        "no following of mine stored"
    );
}

/// The names and sizes of the files under `dir`, at any depth.
fn files_under(dir: &std::path::Path) -> Vec<(String, u64)> {
    let mut found = Vec::new();
    let mut left = vec![dir.to_path_buf()];
    while let Some(at) = left.pop() {
        for entry in std::fs::read_dir(&at).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                left.push(path);
            } else {
                let len = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                found.push((path.display().to_string(), len));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn the_scans_on_home_are_read_with_nothing_sent_and_write_no_file() {
    let Some((_alone, _root, sandbox, engine)) = signed_in_as_me("home") else {
        return;
    };
    let owner = lists_of(4_040, "listed", &[0, 1, 2], &[2]);
    let alone = lists_of(4_041, "alone", &[0], &[]);
    scanned(&engine, &owner);
    walked(&engine, &alone, Side::Followers);
    // The scan read ten minutes before the list alone.
    read_earlier(&sandbox, 4_040, None, 600);
    let account = sandbox.paths.account(Pk::new(world::ME));
    let dir = account.db_file().parent().unwrap().to_path_buf();
    let (before, sent) = (files_under(&dir), requests());

    let scans = engine
        .scans(Pk::new(world::ME))
        .blocking_recv()
        .expect("the engine answers");
    assert_eq!(requests(), sent, "nothing was sent");
    assert_eq!(files_under(&dir), before, "no file written");
    let order: Vec<Pk> = scans.iter().map(|row| row.owner.pk).collect();
    assert_eq!(order, [Pk::new(4_041), Pk::new(4_040)], "the newest first");
    let listed = &scans[1];
    assert_eq!(listed.owner.username.as_deref(), Some("listed"));
    assert!(!listed.own && !listed.apart && listed.missing.is_none());
    assert_eq!(listed.changes, None, "one scan, none before it");
    let lone = &scans[0];
    assert_eq!(lone.counts, None, "a list alone is never crossed");
    assert_eq!(lone.missing, Some(Side::Following));
}

#[test]
fn home_and_the_profile_show_the_same_counts_of_a_scan() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("same") else {
        return;
    };
    let owner = lists_of(4_042, "counted", &[0, 1, 2, 3], &[2, 3, 4]);
    scanned(&engine, &owner);
    let scans = engine
        .scans(Pk::new(world::ME))
        .blocking_recv()
        .expect("the engine answers");
    let home = scans
        .iter()
        .find(|row| row.owner.pk == owner.pk)
        .and_then(|row| row.counts)
        .expect("its counts on Home");
    let profile = *kept_scan(&engine, &owner)
        .expect("a scan is stored")
        .tally(None)
        .expect("its counts on the profile");
    assert_eq!(
        (
            home.followers,
            home.following,
            home.friends,
            home.fans,
            home.unfollowers
        ),
        (
            profile.followers,
            profile.following,
            profile.friends,
            profile.fans,
            profile.unfollowers
        )
    );
    assert_eq!(
        (home.friends, home.fans, home.unfollowers),
        (2, 2, 1),
        "{home:?}"
    );
}

/// The account's own two lists, read one after the other from its page, are
/// its scan: crossed by the engine as another account's are, by no name.
#[test]
fn the_own_lists_read_one_after_the_other_are_a_scan_kept() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("own") else {
        return;
    };
    let me = named(world::ME, "me");
    scanned(&engine, &me);
    let scan = kept_scan(&engine, &me).expect("a scan is stored");
    assert_eq!(scan.crossable, Crossable::Yes);
    assert_eq!(scan.followed_by, Mutuals::Own);
    assert!(set_of(&engine, &me, ScanSet::Followers, None).is_some());
}

#[test]
fn a_scan_kept_of_two_lists_read_apart_shows_no_crossing() {
    let Some((_alone, _root, sandbox, engine)) = signed_in_as_me("apart") else {
        return;
    };
    let owner = lists_of(4_032, "apart", &[0, 1], &[1]);
    walked(&engine, &owner, Side::Followers);
    let missing = kept_scan(&engine, &owner).expect("the followers are stored");
    assert_eq!(missing.crossable, Crossable::Missing(Side::Following));
    assert!(missing.tallies.is_empty());

    walked(&engine, &owner, Side::Following);
    read_earlier(&sandbox, 4_032, Some("followers"), 7_200);
    let apart = kept_scan(&engine, &owner).expect("both are stored");
    assert_eq!(apart.crossable, Crossable::Apart);
    assert!(apart.tallies.is_empty(), "never crossed");
    assert_eq!(set_of(&engine, &owner, ScanSet::Fans, None), None);
    assert_eq!(set_of(&engine, &owner, ScanSet::Followers, None), None);
}

#[test]
fn a_list_read_alone_after_a_scan_leaves_its_crossings_shown_and_dated() {
    let Some((_alone, _root, sandbox, engine)) = signed_in_as_me("alone") else {
        return;
    };
    let owner = lists_of(4_033, "dated", &[0, 1, 2], &[2]);
    scanned(&engine, &owner);
    read_earlier(&sandbox, 4_033, None, 7_200);
    let before = kept_scan(&engine, &owner).expect("a scan");

    // A new follower, and the followers read alone.
    lists_of(4_033, "dated", &[0, 1, 2, 5], &[2]);
    assert_eq!(walked(&engine, &owner, Side::Followers).people.len(), 4);

    let after = kept_scan(&engine, &owner).expect("still a scan");
    assert_eq!(after.crossable, Crossable::Yes);
    assert_eq!(after.taken_at, before.taken_at, "dated as it was");
    assert_eq!(after.read, (3, 1), "the pair's, not the newer list's");
    assert_eq!(
        set_of(&engine, &owner, ScanSet::Fans, None).unwrap(),
        ["user0", "user1"]
    );
}

#[test]
fn a_set_of_a_scan_is_its_base_list_s_rows_as_they_stand() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("sets") else {
        return;
    };
    let owner = lists_of(4_034, "crossed", &[0, 1, 2, 3], &[2, 3, 4]);
    let (followers, following) = scanned(&engine, &owner);
    let before = requests();
    let (followers, following) = (names(&followers), names(&following));
    let not_in = |of: &[String], against: &[String]| -> Vec<String> {
        of.iter()
            .filter(|n| !against.contains(n))
            .cloned()
            .collect()
    };
    let fans = not_in(&followers, &following);
    let unfollowers = not_in(&following, &followers);
    let friends: Vec<String> = followers
        .iter()
        .filter(|n| following.contains(n))
        .cloned()
        .collect();
    for (set, rows) in [
        (ScanSet::Followers, &followers),
        (ScanSet::Following, &following),
        (ScanSet::Friends, &friends),
        (ScanSet::Fans, &fans),
        (ScanSet::Unfollowers, &unfollowers),
    ] {
        assert_eq!(
            set_of(&engine, &owner, set, None).as_ref(),
            Some(rows),
            "{set:?}, in its base list's order"
        );
    }
    assert_eq!(fans, ["user0", "user1"]);
    assert_eq!(unfollowers, ["user4"]);
    assert_eq!(requests(), before, "nothing was sent");
}

#[test]
fn a_subfilter_narrows_a_set_as_the_engine_s_filter_does() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("narrow") else {
        return;
    };
    // `user29` keeps the default picture.
    let owner = lists_of(4_035, "narrowed", &[0, 29], &[0]);
    scanned(&engine, &owner);
    let scan = kept_scan(&engine, &owner).expect("a scan");
    let faceless = set_of(&engine, &owner, ScanSet::Followers, Some(Narrow::NoPfp)).unwrap();
    assert_eq!(faceless, ["user29"]);
    assert_eq!(scan.tally(Some(Narrow::NoPfp)).unwrap().followers, 1);
    assert_eq!(
        set_of(&engine, &owner, ScanSet::Fans, Some(Narrow::NoPfp)).unwrap(),
        ["user29"]
    );
    let verified = set_of(&engine, &owner, ScanSet::Followers, Some(Narrow::Verified)).unwrap();
    assert!(verified.is_empty(), "the fake verifies nobody");
    assert_eq!(scan.tally(Some(Narrow::Verified)).unwrap().followers, 0);
    assert_eq!(
        set_of(
            &engine,
            &owner,
            ScanSet::Followers,
            Some(Narrow::NotVerified)
        )
        .unwrap()
        .len(),
        2
    );
}

#[test]
fn a_scan_kept_under_another_account_s_name_is_not_shown_for_this_owner() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("owner") else {
        return;
    };
    let owner = lists_of(4_036, "owned", &[0, 1], &[1]);
    scanned(&engine, &owner);
    assert!(kept_scan(&engine, &owner).is_some());
    let other = named(4_037, "owned");
    assert_eq!(kept_scan(&engine, &other), None, "by its pk, not its name");
    assert_eq!(set_of(&engine, &other, ScanSet::Fans, None), None);
}

#[test]
fn followed_by_comes_from_the_own_following_stored_and_sends_nothing() {
    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("followed_by") else {
        return;
    };
    // `me` follows `user0` to `user9`.
    let owner = lists_of(4_038, "followed", &[0, 5, 12], &[]);
    scanned(&engine, &owner);
    let unknown = kept_scan(&engine, &owner).expect("a scan");
    assert_eq!(unknown.followed_by, Mutuals::Nothing);
    assert_eq!(
        set_of(&engine, &owner, ScanSet::FollowedBy, None).unwrap(),
        Vec::<String>::new()
    );

    walked(&engine, &named(world::ME, "me"), Side::Following);
    let before = requests();
    let scan = kept_scan(&engine, &owner).expect("a scan");
    assert_eq!(scan.followed_by, Mutuals::Shown);
    assert_eq!(scan.tally(None).unwrap().followed_by, Some(2));
    assert_eq!(
        set_of(&engine, &owner, ScanSet::FollowedBy, None).unwrap(),
        ["user0", "user5"]
    );
    assert_eq!(requests(), before, "nothing was sent");
}

/// A scan of `me`'s own lists going, as a job its supervisor runs: its
/// record, `lines` in its log, and its lock held while the file lives.
fn a_scan_going(
    sandbox: &Sandbox,
    lines: &[serde_json::Value],
) -> (snob_engine::local::paths::JobId, std::fs::File) {
    a_job_going(sandbox, &["scan", "--format", "json"], lines)
}

/// A job of `me`'s running `argv`, as [`a_scan_going`] makes one.
fn a_job_going(
    sandbox: &Sandbox,
    argv: &[&str],
    lines: &[serde_json::Value],
) -> (snob_engine::local::paths::JobId, std::fs::File) {
    use snob_engine::jobs;
    let account = sandbox.paths.account(Pk::new(world::ME));
    let now = snob_core::clock::now_ms().get();
    let id = jobs::id::new(u64::try_from(now).unwrap()).unwrap();
    let dir = account.job_dir(&id);
    snob_engine::local::fs_security::create_private_dir(&dir).unwrap();
    let job = jobs::Job {
        schema: jobs::SCHEMA,
        id: id.to_string(),
        created_at: now,
        viewer_pk: account.pk(),
        tool: None,
        arguments: serde_json::Value::Null,
        argv: argv.iter().map(|arg| (*arg).to_string()).collect(),
        globals: Vec::new(),
        estimate: None,
        detached: Some(jobs::Detached::LeftJob),
        started_by: Some("a test".into()),
        max_wait_seconds: None,
    };
    jobs::write(&dir, "job.json", &job).unwrap();
    let log: String = lines
        .iter()
        .map(|line| format!("{}\n", serde_json::json!({ "progress": line })))
        .collect();
    std::fs::write(jobs::file(&dir, "err.log"), log).unwrap();
    let lock = snob_engine::local::fs_security::try_lock_file(&jobs::file(&dir, "lock"))
        .unwrap()
        .expect("the lock taken");
    (id, lock)
}

#[test]
fn a_scan_job_s_progress_and_end_are_read_from_its_files() {
    use snob_engine::jobs;
    let Some((_alone, _root, sandbox, engine)) = signed_in_as_me("job") else {
        return;
    };
    let now = snob_core::clock::now_ms().get();
    let (id, lock) = a_scan_going(
        &sandbox,
        &[serde_json::json!({
            "at": now, "event": "page", "page": 12, "accounts": 140, "of": 300,
            "list": "followers",
        })],
    );
    let before = requests();
    let Going::Scan(scanning) = engine
        .scan_going(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
    else {
        panic!("the scan is found going");
    };
    assert_eq!(scanning.id, id.to_string());
    assert_eq!(scanning.owner.pk, Pk::new(world::ME));
    assert!(!scanning.ends_with_the_app, "it left the app's job");
    let progress = engine
        .scan_progress(scanning.clone())
        .blocking_recv()
        .unwrap()
        .unwrap()
        .expect("read from its files");
    assert_eq!(progress.reading, Some(Side::Followers));
    assert_eq!((progress.read, progress.of), (140, Some(300)));
    assert_eq!(progress.ended, None);

    // It waits for the day's accounts, an hour.
    let dir = sandbox.paths.account(Pk::new(world::ME)).job_dir(&id);
    let waiting = serde_json::json!({ "progress": {
        "at": now, "event": "waiting", "kind": "day", "seconds": 3_600, "list": "following",
        "accounts": 0, "page": 0,
    }});
    let mut log = std::fs::read_to_string(jobs::file(&dir, "err.log")).unwrap();
    log.push_str(&format!("{waiting}\n"));
    std::fs::write(jobs::file(&dir, "err.log"), log).unwrap();
    let progress = engine
        .scan_progress(scanning.clone())
        .blocking_recv()
        .unwrap()
        .unwrap()
        .unwrap();
    let until = progress.day_until.expect("the day's wait");
    assert!(until.get() >= now / 1_000 + 3_590, "an hour from its line");

    // It ends whole.
    let state = jobs::State {
        status: jobs::Status::Succeeded,
        started_at: now,
        updated_at: now,
        finished_at: Some(now),
        exit_number: Some(0),
        cancel: false,
        failure: None,
        supervisor_pid: None,
        child_pid: None,
    };
    jobs::write(&dir, "state.json", &state).unwrap();
    drop(lock);
    let ended = engine
        .scan_progress(scanning)
        .blocking_recv()
        .unwrap()
        .unwrap()
        .expect("its end is read");
    assert_eq!(ended.ended, Some(ScanEnd::Whole));
    assert_eq!(
        engine
            .scan_going(Pk::new(world::ME))
            .blocking_recv()
            .unwrap(),
        Going::Nothing
    );
    assert_eq!(requests(), before, "nothing was sent");
}

#[test]
fn a_scan_of_an_account_seen_only_on_a_list_s_row_is_found_going_as_that_account() {
    let Some((_alone, _root, sandbox, engine)) = signed_in_as_me("row") else {
        return;
    };
    walked(&engine, &named(world::ME, "me"), Side::Following);
    let (_id, lock) = a_job_going(&sandbox, &["scan", "user0", "-y", "--format", "json"], &[]);
    let Going::Scan(scanning) = engine
        .scan_going(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
    else {
        panic!("the scan is found going");
    };
    assert_eq!(scanning.owner, named(world::FIRST_USER, "user0"));
    drop(lock);
}

#[test]
fn a_history_deletion_is_refused_as_busy_while_a_scan_job_runs() {
    let Some((_alone, _root, sandbox, engine)) = signed_in_as_me("busy") else {
        return;
    };
    let me = named(world::ME, "me");
    walked(&engine, &me, Side::Followers);
    let (_id, lock) = a_scan_going(&sandbox, &[]);
    let forgotten = engine
        .forget_history(Some(Pk::new(world::ME)))
        .blocking_recv()
        .unwrap();
    assert_eq!(forgotten.busy, 1, "{forgotten:?}");
    assert!(
        engine
            .list_kept(me, Side::Followers, Pk::new(world::ME))
            .blocking_recv()
            .unwrap()
            .is_some(),
        "nothing of it was forgotten"
    );
    drop(lock);
}

#[test]
fn reels_backend_enters_pages_reports_play_and_clears_scratch_on_leave() {
    use snob_desktop::backend::reels::{PlayStart, ReelsError};
    use snob_desktop::player::OpenRequest;
    use snob_engine::platform::ffmpeg::play::When;
    use snob_fake_ig::clips::{FIRST_PAGE, NEXT_PAGE, reel_pk};

    let Some((_alone, _root, sandbox, engine)) = signed_in_as_me("reels-flow") else {
        return;
    };
    let engine = engine.still_reels();
    let reels = engine.reels();
    let before_calls = fake().world.clips_calls().len();
    let before_reports = fake().world.play_reports().len();

    let first = reels
        .enter(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("enter reels");
    assert_eq!(first.items.len(), FIRST_PAGE);
    assert!(!first.ended);
    let id0 = first.items[0].id;
    assert_eq!(id0.get(), reel_pk(0));

    // Making reel 0 current triggers page 2 (with reel 0 marked as shown).
    let page2 = reels
        .make_current(0)
        .blocking_recv()
        .unwrap()
        .expect("make_current 0")
        .expect("second page loaded");
    assert_eq!(page2.items.len(), FIRST_PAGE + NEXT_PAGE);

    let new_calls = &fake().world.clips_calls()[before_calls..];
    assert!(new_calls.iter().all(|c| !c.apps));
    let paged = new_calls.iter().find(|c| !c.first_page).expect("page 2");
    assert_eq!(paged.shown, vec![reel_pk(0).to_string()]);

    // Preparing reel 0 downloads its tracks into scratch and opens a frame.
    let prepared = reels
        .prepare(0, (540, 960))
        .blocking_recv()
        .unwrap()
        .expect("prepare 0");
    assert_eq!(prepared.id, id0);
    let scratch_dir = sandbox
        .paths
        .stories_root()
        .join(format!("reels-{}", std::process::id()));
    assert!(
        std::fs::read_dir(&scratch_dir)
            .map(|mut d| d.next().is_some())
            .unwrap_or(false),
        "scratch holds the fetched reel files"
    );
    let opened = reels
        .opener()
        .open_pair(OpenRequest {
            reel: id0.get(),
            from: 0,
            decode: (540, 960),
            when: When::Now,
            sound: Some(48_000),
        })
        .expect("opener opens prepared reel");
    assert_eq!(opened.video.reader.picture().width, 540);
    assert_eq!(opened.video.reader.picture().height, 960);

    // Reporting play start sends once; a second call for the same visit is a no-op.
    let start = PlayStart {
        muted: true,
        start_ms: 0,
        played_ms: 0,
    };
    reels.played(id0, start).blocking_recv().unwrap().unwrap();
    reels.played(id0, start).blocking_recv().unwrap().unwrap();
    let new_reports = &fake().world.play_reports()[before_reports..];
    assert_eq!(new_reports.len(), 1);
    assert_eq!(new_reports[0].vi, reel_pk(0).to_string());
    assert!(new_reports[0].muted);

    // Leaving clears every scratch file.
    reels.leave();
    assert!(!scratch_dir.exists(), "leave clears scratch directory");

    // Push-back on reports surfaces as Paused, and sign_out also clears scratch.
    let _ = reels
        .enter(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .unwrap();
    let _ = reels.make_current(0).blocking_recv().unwrap().unwrap();
    let _ = reels
        .prepare(0, (540, 960))
        .blocking_recv()
        .unwrap()
        .unwrap();
    assert!(scratch_dir.exists());

    fake().world.push_back_on_play_reports(true);
    let pushed = reels.played(id0, start).blocking_recv().unwrap();
    fake().world.push_back_on_play_reports(false);
    assert!(matches!(pushed, Err(ReelsError::Paused(_))), "{pushed:?}");

    let _ = engine
        .sign_out(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("signed out");
    assert!(!scratch_dir.exists(), "sign_out clears scratch directory");
}

#[test]
fn reels_backend_likes_reads_comments_replies_and_saves_without_overwriting() {
    use snob_desktop::backend::reels::{Liked, ReelsError, Saved};
    use snob_fake_ig::clips::{COMMENTS_ON_A_REEL, REPLIES_IN_A_THREAD, reel_pk};

    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("reels-a4") else {
        return;
    };
    let engine = engine.still_reels();
    let reels = engine.reels();

    let first = reels
        .enter(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("enter reels");
    let id0 = first.items[0].id;
    assert_eq!(id0.get(), reel_pk(0));
    let _ = reels
        .make_current(0)
        .blocking_recv()
        .unwrap()
        .expect("make_current 0");

    // Like and unlike flow through snob_engine::like on the fake Instagram.
    let before_likes = fake().world.likes().len();
    let liked = reels
        .like(id0, true)
        .blocking_recv()
        .unwrap()
        .expect("like reel");
    assert_eq!(
        liked,
        Liked {
            id: id0,
            liked: true
        }
    );
    assert!(fake().world.is_liked(id0.get()));
    let unliked = reels
        .like(id0, false)
        .blocking_recv()
        .unwrap()
        .expect("unlike reel");
    assert_eq!(
        unliked,
        Liked {
            id: id0,
            liked: false,
        }
    );
    assert!(!fake().world.is_liked(id0.get()));
    assert_eq!(fake().world.likes().len() - before_likes, 2);

    // Comments: first page (10), more pages up to 25, bidi control chars stripped, replies thread.
    let page1 = reels
        .comments(id0)
        .blocking_recv()
        .unwrap()
        .expect("comments page 1");
    assert_eq!(page1.count, Some(COMMENTS_ON_A_REEL as u64));
    assert!(!page1.disabled);
    assert_eq!(page1.comments.len(), 10);
    assert!(!page1.ended);
    assert!(
        !page1.comments[1].text.contains('\u{202e}'),
        "bidi override stripped by printable"
    );

    let page2 = reels
        .more_comments(id0, 8)
        .blocking_recv()
        .unwrap()
        .expect("more comments 2")
        .expect("page 2 arrived");
    assert_eq!(page2.comments.len(), 20);
    assert!(!page2.ended);

    let page3 = reels
        .more_comments(id0, 18)
        .blocking_recv()
        .unwrap()
        .expect("more comments 3")
        .expect("page 3 arrived");
    assert_eq!(page3.comments.len(), COMMENTS_ON_A_REEL);
    assert!(page3.ended);

    let thread = reels
        .replies(id0, page1.comments[0].id)
        .blocking_recv()
        .unwrap()
        .expect("replies");
    assert_eq!(thread.replies.len(), REPLIES_IN_A_THREAD);
    assert!(thread.more);

    // Save into a temp folder: saves once, never overwrites an existing file.
    if snob_engine::platform::ffmpeg::Ffmpeg::find(None).is_some() {
        let dir = tempfile::tempdir().expect("temp dir");
        let saved = reels
            .save(id0, dir.path().to_path_buf())
            .blocking_recv()
            .unwrap()
            .expect("first save");
        let name = match saved {
            Saved::Saved { name } => name,
            other => panic!("expected Saved::Saved, got {other:?}"),
        };
        let path = dir.path().join(&name);
        assert!(path.exists(), "saved file exists at {}", path.display());
        let before_bytes = std::fs::read(&path).unwrap();

        let again = reels
            .save(id0, dir.path().to_path_buf())
            .blocking_recv()
            .unwrap()
            .expect("second save");
        assert_eq!(again, Saved::AlreadySaved { name });
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before_bytes,
            "existing file was not overwritten"
        );
    }

    // Push-back on likes surfaces as ReelsError::Paused.
    fake().world.push_back_on_likes(true);
    let pushed = reels.like(id0, true).blocking_recv().unwrap();
    fake().world.push_back_on_likes(false);
    assert!(matches!(pushed, Err(ReelsError::Paused(_))), "{pushed:?}");
    reels.leave();
}

/// **At most one like of a reel is in flight, whoever asks**: a like asked
/// while another is in flight is not sent beside it, but once it answers,
/// and only if it still differs from what Instagram said; every call is
/// answered with what Instagram said, one asked for what Instagram already
/// says with nothing sent, and the heart is never left waiting on a like
/// that was never sent.
#[test]
fn a_reel_has_at_most_one_like_in_flight_and_every_answer_is_instagram_s() {
    use snob_desktop::backend::reels::Liked;
    use snob_fake_ig::clips::reel_pk;
    use std::time::{Duration, Instant};

    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("reels-one-heart") else {
        return;
    };
    let engine = engine.still_reels();
    let reels = engine.reels();
    let first = reels
        .enter(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("enter reels");
    let id = first.items[1].id;
    assert_eq!(id.get(), reel_pk(1));
    let _ = reels
        .make_current(1)
        .blocking_recv()
        .unwrap()
        .expect("make_current 1");
    let sent = || fake().world.likes().len();
    let before = sent();
    // Held long enough for what is asked meanwhile to be looked at.
    let held_in_flight = |count: usize| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while sent() < count && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(sent(), count, "the like went");
    };
    let liked = |liked| Ok(Liked { id, liked });

    fake().world.hold_likes(Some(Duration::from_millis(1_500)));
    let liking = reels.like(id, true);
    held_in_flight(before + 1);
    let unliking = reels.like(id, false);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(sent(), before + 1, "nothing beside the like in flight");
    fake().world.hold_likes(None);
    assert_eq!(liking.blocking_recv().unwrap(), liked(false));
    assert_eq!(unliking.blocking_recv().unwrap(), liked(false));
    let likes = fake().world.likes();
    assert_eq!(
        likes.len() - before,
        2,
        "the undo went once the like answered"
    );
    assert!(likes[before].like && !likes[before + 1].like);
    assert!(!fake().world.is_liked(id.get()));

    // Pressed away and back while one is in flight: nothing more is sent.
    fake().world.hold_likes(Some(Duration::from_millis(1_500)));
    let liking = reels.like(id, true);
    held_in_flight(before + 3);
    let unliking = reels.like(id, false);
    let liking_again = reels.like(id, true);
    std::thread::sleep(Duration::from_millis(300));
    fake().world.hold_likes(None);
    for answer in [liking, unliking, liking_again] {
        assert_eq!(answer.blocking_recv().unwrap(), liked(true));
    }
    assert_eq!(sent(), before + 3, "as Instagram said: nothing more");
    assert!(fake().world.is_liked(id.get()));

    assert_eq!(reels.like(id, true).blocking_recv().unwrap(), liked(true));
    assert_eq!(sent(), before + 3, "already liked: nothing sent");
    assert_eq!(reels.like(id, false).blocking_recv().unwrap(), liked(false));
    assert_eq!(sent(), before + 4, "the heart was never stuck");
    assert!(!fake().world.is_liked(id.get()));
    reels.leave();
}

/// Another program moves the account pointer to a second account signed
/// in here (`snob account use`, an agent's `snob_account_use`) while the
/// window still acts as the first. **Nothing is read, sent or shown as the
/// second under the first's name**: every call the view makes as the first
/// is refused, a reel's like (a write) included, and nothing reaches
/// Instagram, until the view acts as the account in use again.
#[test]
fn a_call_as_an_account_the_pointer_moved_from_is_refused_with_nothing_sent() {
    use snob_desktop::backend::NotStarted;
    use snob_desktop::backend::reels::ReelsError;

    let Some((_alone, _root, sandbox, engine)) = signed_in_as_me("pointer-moved") else {
        return;
    };
    let engine = engine.still_reels();
    let (me, viewer) = (named(world::ME, "me"), Pk::new(world::ME));
    let owner = lists_of(4_071, "moved", &[0, 1, 2], &[1, 2, 3]);
    scanned(&engine, &owner);
    let read = |engine: &Engine| engine.profile(me.clone(), viewer).blocking_recv().unwrap();
    assert!(read(&engine).is_ok(), "read as the account in use");
    let reels = engine.reels();
    let first = reels.enter(viewer).blocking_recv().unwrap().expect("enter");
    let id = first.items[0].id;

    sign_in(
        &engine,
        &format!("{}%3Apointer-movedAbCdEfGh%3A20", world::SOMEONE),
    );
    snob_engine::session::account::set_active(&sandbox.paths, Pk::new(world::SOMEONE)).unwrap();
    let (before, likes) = (requests(), fake().world.likes().len());

    assert_eq!(read(&engine).map(|_| ()), Err(Unread::NoSession));
    let tiles = engine.tiles(me.clone(), Tab::Posts, viewer);
    assert_eq!(
        tiles.blocking_recv().unwrap().map(|_| ()),
        Err(Unread::NoSession)
    );
    assert_eq!(
        engine
            .profile_kept(me.clone(), viewer)
            .blocking_recv()
            .unwrap(),
        None
    );
    assert_eq!(
        engine
            .tiles_kept(me.clone(), Tab::Posts, viewer)
            .blocking_recv()
            .unwrap(),
        None
    );
    assert_eq!(
        engine
            .list_kept(owner.clone(), Side::Followers, viewer)
            .blocking_recv()
            .unwrap(),
        None
    );
    assert_eq!(kept_scan(&engine, &owner), None);
    assert_eq!(set_of(&engine, &owner, ScanSet::Fans, None), None);
    assert_eq!(engine.scans(viewer).blocking_recv().unwrap(), Vec::new());
    let (walked, shown) = watch::channel(Walked::default());
    let listed = engine
        .list(
            owner.clone(),
            Side::Followers,
            viewer,
            walked,
            CancelToken::default(),
        )
        .blocking_recv()
        .unwrap();
    assert_eq!(listed.map(|_| ()), Err(Unread::NoSession));
    assert!(shown.borrow().people.is_empty(), "nothing was read");
    let cost = engine.scan_cost(owner.clone(), viewer).blocking_recv();
    assert_eq!(cost.unwrap().map(|_| ()), Err(Unread::NoSession));
    let started = engine.start_scan(owner.clone(), viewer).blocking_recv();
    assert_eq!(started.unwrap().map(|_| ()), Err(NotStarted::NoSession));
    assert_eq!(
        reels.like(id, true).blocking_recv().unwrap(),
        Err(ReelsError::NoSession),
        "the like of the feed entered as `me`"
    );
    assert_eq!(
        reels.enter(viewer).blocking_recv().unwrap().map(|_| ()),
        Err(ReelsError::NoSession)
    );
    assert_eq!(requests(), before, "nothing was sent");
    assert_eq!(fake().world.likes().len(), likes, "no like went");

    // The account in use again: what was stored is shown again.
    snob_engine::session::account::set_active(&sandbox.paths, viewer).unwrap();
    assert!(kept_scan(&engine, &owner).is_some());
}

#[test]
fn concurrent_prepare_calls_share_one_fetcher_and_keep_active_files() {
    use snob_fake_ig::clips::reel_pk;

    let Some((_alone, root, _sandbox, engine)) = signed_in_as_me("reels-concurrent-prepare") else {
        return;
    };
    let engine = engine.still_reels();
    let reels = engine.reels();
    let scratch_dir = snob_engine::local::paths::AppPaths::rooted_at(root.path())
        .stories_root()
        .join(format!("reels-{}", std::process::id()));

    let first = reels
        .enter(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("enter reels");
    assert!(first.items.len() >= 2);
    let _ = reels
        .make_current(0)
        .blocking_recv()
        .unwrap()
        .expect("make_current 0");

    // Fire two prepare calls concurrently (as preprepare_next_reel + user step do).
    let p0 = reels.prepare(0, (540, 960));
    let p1 = reels.prepare(1, (540, 960));
    let _ = p0.blocking_recv().unwrap().expect("prepare 0");
    let _ = p1.blocking_recv().unwrap().expect("prepare 1");

    let entries: Vec<String> = std::fs::read_dir(&scratch_dir)
        .expect("scratch dir exists")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let pk0 = reel_pk(0).to_string();
    let pk1 = reel_pk(1).to_string();
    assert!(
        entries
            .iter()
            .any(|n| n.starts_with(&pk0) && n.contains("-video-")),
        "reel 0 video file must remain in scratch after concurrent prepare: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|n| n.starts_with(&pk1) && n.contains("-video-")),
        "reel 1 video file must remain in scratch after concurrent prepare: {entries:?}"
    );
    reels.leave();
}

#[test]
fn make_current_records_shown_synchronously_before_played_is_dispatched() {
    use snob_desktop::backend::reels::PlayStart;

    let Some((_alone, _root, _sandbox, engine)) = signed_in_as_me("reels-sync-shown") else {
        return;
    };
    let engine = engine.still_reels();
    let reels = engine.reels();

    let first = reels
        .enter(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("enter reels");
    let page = reels
        .make_current(0)
        .blocking_recv()
        .unwrap()
        .expect("make_current 0")
        .expect("second page loaded");
    assert!(page.items.len() >= 10, "expected >= 10 reels loaded");
    let _ = first;

    let before_reports = fake().world.play_reports().len();
    let start = PlayStart {
        muted: true,
        start_ms: 0,
        played_ms: 0,
    };
    // Dispatch make_current(i) and played(id_i) back-to-back across several
    // reels without waiting between them; every reel must send its play report
    // even when the 2-thread runtime runs played() in parallel with make_current().
    let mut pending_mc = Vec::new();
    let mut pending_pl = Vec::new();
    for (idx, item) in page.items.iter().enumerate().take(12).skip(1) {
        pending_mc.push(reels.make_current(idx));
        pending_pl.push(reels.played(item.id, start));
    }
    for pl in pending_pl {
        pl.blocking_recv().unwrap().expect("played");
    }
    for mc in pending_mc {
        let _ = mc.blocking_recv().unwrap().expect("make_current");
    }
    let sent = fake().world.play_reports().len() - before_reports;
    assert_eq!(
        sent, 11,
        "every played() dispatched right after make_current() must send a play report"
    );
    reels.leave();
}

/// The files a story viewer's visit keeps, by name.
fn viewer_scratch(sandbox: &Sandbox) -> Vec<String> {
    let scratch = sandbox
        .paths
        .stories_root()
        .join(format!("viewer-{}", std::process::id()));
    let mut names: Vec<String> = std::fs::read_dir(scratch)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_story_viewer_reads_a_reel_in_one_request_and_leaves_no_file_when_it_closes() {
    use snob_desktop::backend::stories::{Open, Shown};

    let Some((_alone, _root, sandbox, engine)) = signed_in_as_me("story-viewer") else {
        return;
    };
    let engine = engine.still_reels();
    let stories = engine.stories();
    let someone = named(world::SOMEONE, "someone");
    let me = Pk::new(world::ME);
    let page = engine
        .profile(someone.clone(), me)
        .blocking_recv()
        .expect("the engine answers")
        .expect("the profile is read");
    let tray: Vec<String> = page.highlights.iter().map(|each| each.id.clone()).collect();
    assert_eq!(tray.len(), 2, "{tray:?}");

    // The stories up: one request, and the profile is not read again.
    let before = requests();
    let opened = stories
        .open(someone.clone(), me, Open::Stories, tray.clone())
        .blocking_recv()
        .expect("the engine answers")
        .expect("the stories open");
    assert_eq!(requests(), before + 1, "a viewer opened is one request");
    let [reel] = opened.reels.as_slice() else {
        panic!("one reel of stories: {opened:?}");
    };
    assert!(reel.title.is_empty());
    assert_eq!(reel.items.len(), 2);
    assert!(reel.items.iter().all(|item| !item.video));
    assert!(
        viewer_scratch(&sandbox).is_empty(),
        "nothing is fetched ahead"
    );

    // An item shown is its one file, fetched once into the visit's own.
    let first = reel.items[0].id;
    let prepare = |id| {
        stories
            .prepare(id)
            .blocking_recv()
            .expect("the engine answers")
            .expect("the item is fetched")
    };
    let shown = prepare(first);
    let Shown::Photo(file) = &shown else {
        panic!("a photo: {shown:?}");
    };
    assert!(file.is_file(), "{}", file.display());
    assert_eq!(requests(), before + 2, "a photo is one file");
    assert!(!viewer_scratch(&sandbox).is_empty());
    assert_eq!(prepare(first), shown);
    assert_eq!(requests(), before + 2, "an item kept is not fetched again");

    // A highlight and the one beside it in the tray: one request for both,
    // and the visit before closed first.
    let before = requests();
    let opened = stories
        .open(
            someone.clone(),
            me,
            Open::Highlight(tray[0].clone()),
            tray.clone(),
        )
        .blocking_recv()
        .expect("the engine answers")
        .expect("the highlight opens");
    assert_eq!(
        requests(),
        before + 1,
        "a window of highlights is one request"
    );
    assert!(viewer_scratch(&sandbox).is_empty(), "the stories' files");
    let titles: Vec<&str> = opened
        .reels
        .iter()
        .map(|reel| reel.title.as_str())
        .collect();
    assert_eq!(titles, ["Trips", "Food"]);
    let ids: Vec<&str> = opened.reels.iter().map(|reel| reel.id.as_str()).collect();
    assert_eq!(ids, tray);
    let beside = opened.reels[1].items[0].id;
    assert!(matches!(prepare(beside), Shown::Photo(_)));
    assert_eq!(
        requests(),
        before + 2,
        "the one beside it asks for its file alone"
    );

    // As an account no longer in use: refused, nothing sent.
    let before = requests();
    let refused = stories
        .open(someone, Pk::new(world::SOMEONE), Open::Stories, tray)
        .blocking_recv()
        .expect("the engine answers");
    assert_eq!(
        refused,
        Err(snob_desktop::backend::stories::StoriesError::NoSession)
    );
    assert_eq!(requests(), before);

    stories.close();
    assert!(
        viewer_scratch(&sandbox).is_empty(),
        "closing removes every file"
    );
}

/// A post of the feed's download is `snob post -d`'s: the post read by its
/// code, the pair of reads the post viewer sends, its files fetched into the
/// folder under a download's names, and a second press finds them there,
/// reading the post again and fetching no file. As an account no longer in
/// use it is refused, nothing sent.
#[test]
fn a_feed_posts_download_keeps_its_files_once_under_a_downloads_names() {
    use snob_desktop::backend::feed::{FeedBackend, FeedUnread, PostKept, SavedAll};

    let Some((_alone, root, _sandbox, engine)) = signed_in_as_me("feed-keep") else {
        return;
    };
    let me = Pk::new(world::ME);
    let downloads = root.path().join("Downloads");
    let pk = world::post_pk(world::SOMEONE, 0);
    let code = world::code_of(pk);
    let keep = |viewer: Pk| {
        engine
            .keep_feed_post(code.clone(), downloads.clone(), viewer)
            .blocking_recv()
            .expect("the engine answers")
    };

    let reads = fake().world.post_reads().len();
    assert_eq!(
        keep(me),
        Ok(PostKept::Several(SavedAll {
            saved: 2,
            already: 0,
            failed: 0,
        }))
    );
    assert_eq!(
        fake().world.post_reads()[reads..],
        [
            format!("/api/v1/media/{pk}/comments/"),
            format!("/api/v1/media/{pk}/info/"),
        ]
    );
    let mut files: Vec<String> = std::fs::read_dir(&downloads)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(
        files,
        [
            format!("someone-{code}-1.jpg"),
            format!("someone-{code}-2.mp4")
        ]
    );

    let before = requests();
    assert_eq!(
        keep(me),
        Ok(PostKept::Several(SavedAll {
            saved: 0,
            already: 2,
            failed: 0,
        }))
    );
    assert_eq!(
        requests(),
        before + 2,
        "the post read again, no file fetched"
    );

    let before = requests();
    assert_eq!(keep(Pk::new(world::SOMEONE)), Err(FeedUnread::NoSession));
    assert_eq!(requests(), before, "nothing sent");
}
