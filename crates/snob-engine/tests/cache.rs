//! The cache a view shows at once (`snob_engine::cache`), against the fake
//! Instagram: it adds no request and takes none away, it is kept by the
//! account that saw it, and a sign-out takes it.

#![cfg(feature = "testing")]

use std::sync::OnceLock;

use snob_core::Pk;
use snob_core::model::ListKind;
use snob_engine::accounts::login::{self, Agent};
use snob_engine::accounts::logout::{self, Who};
use snob_engine::accounts::viewer;
use snob_engine::actions::lists::{self, ListQuery};
use snob_engine::actions::profile::{self, MutualPolicy, Reads};
use snob_engine::api::CancelToken;
use snob_engine::foundations::host::Front;
use snob_engine::foundations::ig;
use snob_engine::jobs;
use snob_engine::sandbox::Sandbox;
use snob_engine::session::app::Acting;
use snob_engine::session::cache;
use snob_fake_ig::world::{self, World};
use tempfile::TempDir;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

/// The fake Instagram of this process and the server it answers on, served
/// from a thread of its own, since each test has its own runtime.
fn served() -> &'static (World, wiremock::MockServer) {
    static WORLD: OnceLock<(World, wiremock::MockServer)> = OnceLock::new();
    WORLD.get_or_init(|| {
        let (said, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime for the fake Instagram");
            runtime.block_on(async {
                let world = World::new();
                let server = world.serve_rest().await;
                said.send((world, server)).expect("somebody waiting");
                std::future::pending::<()>().await;
            });
        });
        let (world, server) = heard.recv().expect("the fake Instagram started");
        ig::point_every_client_at(server.uri().parse().expect("an address")).expect("pointed once");
        (world, server)
    })
}

/// Every request sent with `sessionid`, path and query, in the order they
/// came.
async fn asked_with(sessionid: &str) -> Vec<String> {
    served()
        .1
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| {
            request
                .headers
                .get("cookie")
                .and_then(|cookie| cookie.to_str().ok())
                .is_some_and(|cookie| cookie.contains(sessionid))
        })
        .map(|request| match request.url.query() {
            Some(query) => format!("{}?{query}", request.url.path()),
            None => request.url.path().to_string(),
        })
        .collect()
}

fn sandbox() -> (TempDir, Sandbox) {
    served();
    let root = tempfile::tempdir().unwrap();
    let sandbox = Sandbox::under(root.path(), None, false).unwrap();
    sandbox.paths.ensure_dirs().unwrap();
    (root, sandbox)
}

/// Signs `pk` in with a `sessionid` of its own, told apart by `tag`, and
/// opens a run as it.
async fn signed_in(sandbox: &Sandbox, pk: u64, tag: &str) -> (Acting, String) {
    let sessionid = format!("{pk}%3A{tag}%3A20");
    login::by_paste(
        &sessionid,
        Agent::pinned(UA.to_string()),
        None,
        sandbox.secrets(),
        &sandbox.paths,
        &CancelToken::default(),
        snob_engine::session::app::OpenConfig::default(),
    )
    .await
    .unwrap();
    let account = sandbox.paths.account(Pk::new(pk));
    let app = Acting::open(
        &sandbox.secrets().session_of(&account),
        &account,
        Front::quiet,
    )
    .unwrap()
    .expect("a session is stored");
    (app, sessionid)
}

/// What `read` sent.
async fn sent_by<F: std::future::Future>(sessionid: &str, read: F) -> Vec<String> {
    let before = asked_with(sessionid).await.len();
    read.await;
    asked_with(sessionid).await.split_off(before)
}

#[tokio::test]
async fn a_profile_read_sends_the_same_requests_with_the_cache_as_without() {
    let (_root, sandbox) = sandbox();
    let (app, session) = signed_in(&sandbox, world::ME, "same-requests").await;
    let me = Pk::new(world::ME);
    let someone = Pk::new(world::SOMEONE);

    let without = sent_by(&session, async {
        app.client_for_test()
            .profile_named("someone", None)
            .await
            .unwrap();
    })
    .await;
    assert_eq!(cache::shown(&sandbox.paths, me, someone), None);
    assert!(!without.is_empty());

    let filling = sent_by(&session, async {
        app.profile_named("someone", None).await.unwrap();
    })
    .await;
    let shown = cache::shown(&sandbox.paths, me, someone).expect("the answer is kept");
    assert_eq!(shown.username.as_deref(), Some("someone"));
    assert_eq!(shown.followers, Some(25));
    assert_eq!(shown.following, Some(11));
    assert!(shown.posts.is_some());

    let filled = sent_by(&session, async {
        // What a view shows first, then the read it makes anyway.
        assert!(cache::shown(&sandbox.paths, me, someone).is_some());
        app.profile_named("someone", None).await.unwrap();
    })
    .await;

    assert_eq!(filling, without, "an empty cache adds and takes no request");
    assert_eq!(filled, without, "a full cache adds and takes no request");
}

#[tokio::test]
async fn a_tray_is_kept_with_the_same_requests_as_without() {
    let (_root, sandbox) = sandbox();
    let (app, session) = signed_in(&sandbox, world::ME, "kept-lists").await;
    let me = Pk::new(world::ME);
    let someone = Pk::new(world::SOMEONE);
    let reads = Reads {
        mutual: MutualPolicy::Defer,
        stories: false,
    };

    let without = sent_by(&session, async {
        profile::fetch(&app, "someone", me, reads, Some(someone))
            .await
            .unwrap();
    })
    .await;
    assert_eq!(cache::tray(&sandbox.paths, me, someone), None);

    let with = sent_by(&session, async {
        profile::read(&app, "someone", reads, Some(someone))
            .await
            .unwrap();
    })
    .await;

    assert_eq!(with, without, "keeping adds and takes no request");
    let titles: Vec<_> = cache::tray(&sandbox.paths, me, someone)
        .expect("the tray is kept")
        .highlights
        .into_iter()
        .map(|highlight| highlight.title)
        .collect();
    assert_eq!(titles, [Some("Trips".into()), Some("Food".into())]);
    assert_eq!(
        cache::tray(&sandbox.paths, Pk::new(world::SOMEONE), someone),
        None,
        "kept by the account that saw it"
    );
}

#[tokio::test]
async fn a_private_profile_one_account_saw_is_never_shown_to_another() {
    let (_root, sandbox) = sandbox();
    let (app, _) = signed_in(&sandbox, world::ME, "private-me").await;
    let (_, _) = signed_in(&sandbox, world::SOMEONE, "private-someone").await;
    let ghost = Pk::new(world::GHOST);

    app.profile_named("ghost", None).await.unwrap();

    let seen = cache::shown(&sandbox.paths, Pk::new(world::ME), ghost).expect("kept for me");
    assert_eq!(seen.is_private, Some(true));
    assert_eq!(
        cache::shown(&sandbox.paths, Pk::new(world::SOMEONE), ghost),
        None
    );
}

#[tokio::test]
async fn the_counter_poll_keeps_the_accounts_own_counts() {
    let (_root, sandbox) = sandbox();
    let (mut app, _) = signed_in(&sandbox, world::ME, "own-counts").await;
    let me = Pk::new(world::ME);
    assert_eq!(
        cache::shown(&sandbox.paths, me, me).and_then(|own| own.followers),
        None,
        "a login's check counts nothing"
    );

    let query = ListQuery {
        target: None,
        yes: false,
        refresh: false,
        cache: false,
        max_age: std::time::Duration::from_secs(3600),
        no_resume: false,
        max_pages: None,
        over_budget: None,
        walk_at_most_every: None,
    };
    lists::list(&mut app, &query, ListKind::Followers)
        .await
        .unwrap();

    let own = cache::shown(&sandbox.paths, me, me).expect("the poll's answer is kept");
    assert_eq!((own.followers, own.following), (Some(11), Some(10)));
    assert_eq!(
        own.full_name.as_deref(),
        Some("Invented me"),
        "from the card"
    );
}

#[tokio::test]
async fn a_login_reads_the_accounts_own_profile_once_and_keeps_its_counts() {
    let (_root, sandbox) = sandbox();
    let (app, session) = signed_in(&sandbox, world::ME, "after-login").await;
    let me = Pk::new(world::ME);
    let account = sandbox.paths.account(me);

    let sent = sent_by(&session, async {
        viewer::read_after_login(&app, &account, "me").await;
    })
    .await;
    assert_eq!(sent.len(), 1, "the profile alone: {sent:?}");

    let own = cache::shown(&sandbox.paths, me, me).expect("the read is kept");
    assert_eq!((own.followers, own.following), (Some(11), Some(10)));
    assert_eq!(own.full_name.as_deref(), Some("Invented me"));
}

#[tokio::test]
async fn a_sign_out_takes_the_accounts_cache() {
    let (_root, sandbox) = sandbox();
    let (app, _) = signed_in(&sandbox, world::ME, "sign-out").await;
    app.profile_named("someone", None).await.unwrap();
    let account = sandbox.paths.account(Pk::new(world::ME));
    assert!(account.cache_dir().exists());
    drop(app);

    let who = Who::of(&sandbox.paths, Some(Pk::new(world::ME)), false);
    let (stopping, _) = jobs::stop_every_job(who.accounts(&sandbox.paths))
        .await
        .unwrap();
    logout::sign_out(&sandbox.secrets(), &sandbox.paths, &who, &stopping).await;

    assert!(!account.cache_dir().exists());
    assert_eq!(
        cache::shown(&sandbox.paths, Pk::new(world::ME), Pk::new(world::SOMEONE)),
        None
    );
}

/// The card a yes is asked with is what is stored here: the profile a read
/// kept, and the small picture a view kept, **with nothing sent**, no
/// address and no path in it.
#[tokio::test]
async fn a_card_is_made_from_what_is_kept_and_sends_nothing() {
    use snob_core::doc::confirm::{CardAction, PictureOf};
    use snob_engine::api::{self, Call};
    use snob_engine::{Engine, EngineConfig, Opened, Transport};

    let (_root, sandbox) = sandbox();
    let (app, session) = signed_in(&sandbox, world::ME, "card").await;
    let me = Pk::new(world::ME);
    let someone = Pk::new(world::SOMEONE);
    app.profile_named("someone", None).await.unwrap();
    app.seed_user_for_test(&snob_core::model::User::named(someone, "someone"))
        .unwrap();
    let account = sandbox.paths.account(me);
    let jpeg = [0xff, 0xd8, 0xff, 0xe0, 1, 2, 3];
    std::fs::create_dir_all(account.cached_picture(someone).parent().unwrap()).unwrap();
    std::fs::write(account.cached_picture(someone), jpeg).unwrap();
    drop(app);

    let Opened { engine, .. } = Engine::open(EngineConfig {
        helper: None,
        transport: Transport::PlainHttp,
        ..EngineConfig::new(sandbox.paths.clone(), sandbox.secrets())
    })
    .await
    .expect("the engine opens");
    let card = |action, target: Option<&str>| {
        let engine = engine.clone();
        let target = target.map(str::to_string);
        async move {
            engine
                .run::<api::writes::Card>(
                    Call::quiet(api::Who::Pk(me)),
                    api::writes::card::Request { action, target },
                )
                .await
                .expect("a card")
        }
    };
    let sent = sent_by(&session, async {
        let follow = card(CardAction::Follow, Some("@someone")).await;
        let stored = follow.account.as_ref().expect("the account");
        assert_eq!(stored.pk, Some(someone));
        assert_eq!(stored.username, "someone");
        let picture = follow.picture.as_ref().expect("the kept picture");
        assert_eq!(picture.of, PictureOf::Account);
        assert_eq!(picture.mime, "image/jpeg");
        assert_eq!(picture.data, jpeg);
        assert_eq!(follow.writes_left, None, "a person's call counts no writes");
        assert!(stored.name.is_some(), "the name the profile read kept");
        let told = snob_core::doc::Document::to_json(&follow).to_string();
        let data_dir = sandbox.paths.data_dir().display().to_string();
        for never in ["http", "pfp_url", "cdninstagram", &data_dir] {
            assert!(!told.contains(never), "{never} in {told}");
        }

        // A like's card reads no reel: what is kept of it, here nothing.
        let like = card(
            CardAction::Like,
            Some("https://www.instagram.com/reel/DAbCdEfGhIj/"),
        )
        .await;
        assert_eq!(
            like.reel.as_ref().map(|reel| reel.code.as_str()),
            Some("DAbCdEfGhIj")
        );
        assert!(like.picture.is_none());

        let agents = engine
            .run::<api::writes::Card>(
                Call {
                    by: api::By::Agent,
                    ..Call::quiet(api::Who::Pk(me))
                },
                api::writes::card::Request {
                    action: CardAction::Unfollow,
                    target: Some("someone".into()),
                },
            )
            .await
            .expect("an agent's card");
        assert_eq!(agents.writes_left, Some(agents.writes_a_day.unwrap()));

        let logout = card(CardAction::Logout, None).await;
        assert_eq!(logout.account.as_ref().and_then(|own| own.pk), Some(me));
    })
    .await;
    assert!(sent.is_empty(), "a card sends nothing: {sent:?}");

    // What the write would refuse, the card refuses too.
    let refused = engine
        .run::<api::writes::Card>(
            Call::quiet(api::Who::Pk(me)),
            api::writes::card::Request {
                action: CardAction::Like,
                target: Some("https://www.instagram.com/p/DAbCdEfGhIj/".into()),
            },
        )
        .await;
    assert!(refused.is_err());
    engine.close().await;
}
