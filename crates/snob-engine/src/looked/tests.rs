//! The tests of `looked`.

use super::*;

/// An engine opened by anybody but the app gets no pass; the app's does,
/// in a test build.
#[test]
fn only_the_apps_engine_gets_a_pass() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    assert!(Pass::of(&Engine::hosted_for_test(paths.clone(), HostKind::Other)).is_none());
    assert!(Pass::of(&Engine::hosted_for_test(paths, HostKind::DesktopApp)).is_some());
}

/// Incognito is on with no file, a file with no word of it, one that does
/// not read and one that does not parse; off only when it says so.
#[test]
fn incognito_is_on_unless_the_file_says_off() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    let file = app_settings::file(&paths);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let on = || app_settings::read(&paths).incognito();
    assert!(on(), "no file");
    for (said, incognito) in [
        ("{}", true),
        (r#"{"incognito":true}"#, true),
        ("{ not json", true),
        (r#"{"incognito":"off"}"#, true),
        (r#"{"incognito":false}"#, false),
    ] {
        std::fs::write(&file, said).unwrap();
        assert_eq!(on(), incognito, "{said}");
    }
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(on(), "a file that does not read");
}

#[cfg(feature = "testing")]
mod on_the_fake {
    use snob_fake_ig::world::{ME, SOMEONE, Story, World};

    use super::*;

    const STORIES: [&str; 2] = ["3200000000000000001", "3200000000000000002"];

    /// Someone, followed, with two stories up, the second a video; the
    /// gallery read from the home tray as the app's viewer reads it.
    async fn opened() -> (
        World,
        Acting,
        wiremock::MockServer,
        Vec<ServedStory>,
        tempfile::TempDir,
    ) {
        let world = World::new();
        let taken = snob_core::clock::now().get() - 3_600;
        world.person(SOMEONE, |someone| {
            someone.stories = STORIES
                .iter()
                .enumerate()
                .map(|(n, pk)| Story {
                    pk: (*pk).into(),
                    taken_at: taken + n as i64,
                    video: n == 1,
                })
                .collect();
        });
        world.person(ME, |me| me.following.push(SOMEONE));
        let (app, _tab, server) = crate::actions::home::tests::on_the_fake(&world).await;
        let reel = app
            .client()
            .stories(snob_core::Pk::new(SOMEONE), "someone")
            .await
            .unwrap()
            .expect("the gallery serves the reel");
        let served: Vec<ServedStory> = reel
            .items
            .iter()
            .map(|item| item.served.clone().expect("served by the gallery"))
            .collect();
        (world, app, server, served, tempfile::tempdir().unwrap())
    }

    fn pass(tmp: &tempfile::TempDir, incognito: Option<bool>) -> Pass {
        let paths = AppPaths::rooted_at(tmp.path());
        app_settings::change(&paths, |stored| stored.incognito = incognito).unwrap();
        Pass { paths }
    }

    fn set(pass: &Pass, incognito: Option<bool>) {
        app_settings::change(&pass.paths, |stored| stored.incognito = incognito).unwrap();
    }

    /// With Incognito left as it ships or turned on, nothing is shown to
    /// send and nothing is sent.
    #[tokio::test]
    async fn with_incognito_on_nothing_is_sent() {
        let (world, _app, _server, served, tmp) = opened().await;
        for incognito in [None, Some(true)] {
            let pass = pass(&tmp, incognito);
            assert!(pass.story_shown(&served[0]).is_none(), "{incognito:?}");
            let start = PlayStart {
                muted: true,
                start_ms: 0,
                played_ms: 0,
            };
            assert!(pass.story_played(&served[1], start).is_none());
        }
        assert!(world.story_seens().is_empty() && world.story_reports().is_empty());
    }

    /// With it off, a story shown sends one seen as the web's (2026-12-17),
    /// from the story's own address under the story viewer's route, and a
    /// video's play its report after it; nothing else is written.
    #[tokio::test]
    async fn with_incognito_off_a_story_shown_is_seen_once() {
        let (world, app, server, served, tmp) = opened().await;
        let pass = pass(&tmp, Some(false));
        let shown = pass.story_shown(&served[1]).unwrap();
        assert!(shown.send(&app).await.unwrap());
        let start = PlayStart {
            muted: true,
            start_ms: 0,
            played_ms: 0,
        };
        let played = pass.story_played(&served[1], start).unwrap();
        assert!(played.send(&app).await.unwrap());

        let seens = world.story_seens();
        assert_eq!(seens.len(), 1);
        let address = format!("{}/stories/someone/{}/", server.uri(), STORIES[1]);
        assert_eq!(seens[0].media_id, STORIES[1]);
        assert_eq!(seens[0].referrer, address);
        assert_eq!(seens[0].route.as_deref(), Some(snob_ig::web::STORIES_ROUTE));
        let now = snob_core::clock::now().get();
        assert!((now - 60..=now).contains(&seens[0].seen_at));
        let reports = world.story_reports();
        assert_eq!(reports.len(), 1);
        assert_eq!(
            (reports[0].vi.as_str(), reports[0].referrer.as_str()),
            (STORIES[1], address.as_str())
        );
        assert!(world.story_writes().is_empty() && world.likes().is_empty());
        assert!(world.play_reports().is_empty(), "no reel's report");
        let audit = world.audit(&server, &[]).await;
        assert!(audit.is_empty(), "{audit:?}");
    }

    /// Turned on between two stories shown, the second sends nothing, though
    /// it was shown while off.
    #[tokio::test]
    async fn turned_on_between_two_stories_the_second_sends_nothing() {
        let (world, app, _server, served, tmp) = opened().await;
        let pass = pass(&tmp, Some(false));
        let first = pass.story_shown(&served[0]).unwrap();
        let second = pass.story_shown(&served[1]).unwrap();
        assert!(first.send(&app).await.unwrap());
        set(&pass, Some(true));
        assert!(!second.send(&app).await.unwrap());
        let seens: Vec<String> = world
            .story_seens()
            .into_iter()
            .map(|seen| seen.media_id)
            .collect();
        assert_eq!(seens, [STORIES[0]]);
    }

    /// A story read from its owner's profile, out of the home tray, is not
    /// one the tray's gallery served: nothing can be shown of it to send.
    #[tokio::test]
    async fn a_story_read_off_a_profile_is_not_served() {
        let world = World::new();
        world.person(SOMEONE, |someone| {
            someone.stories = vec![Story {
                pk: STORIES[0].into(),
                taken_at: snob_core::clock::now().get() - 3_600,
                video: false,
            }];
        });
        let (app, _tab, _server) = crate::actions::home::tests::on_the_fake(&world).await;
        let reel = app
            .client()
            .stories(snob_core::Pk::new(SOMEONE), "someone")
            .await
            .unwrap()
            .expect("the profile's viewer serves the reel");
        assert_eq!(reel.items.len(), 1);
        assert!(reel.items[0].served.is_none());
        assert!(world.story_seens().is_empty());
    }
}
