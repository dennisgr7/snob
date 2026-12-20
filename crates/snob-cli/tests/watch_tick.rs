use std::sync::Arc;

use snob_core::Pk;
use snob_core::budget::{RateBudget, UnlimitedRateBudget};
use snob_core::model::ListKind;
use snob_core::session::{Session, SessionOrigin};
use snob_engine::actions::lists::{Provenance, retention};
use snob_engine::api::CancelToken;
use snob_engine::automation::monitor::check::{self, CheckReport, Problem, Verdict, What};
use snob_engine::automation::monitor::{self, Consent, Skipped, TickReport, Watched};
use snob_engine::fixtures;
use snob_engine::foundations::ig::IgClient;
use snob_engine::foundations::pace::Pacer;
use snob_engine::session::app::{Acting, Viewer};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

mod common;
use common::{
    HOUR, SID, UA, account_at, app, app_account_with, app_with_at, budget_at, db_path, requests,
    secrets, start_cooldown, user,
};

async fn mount_profile(server: &MockServer, followers: u64, following: u64) {
    Mock::given(method("GET"))
        .and(path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"data":{{"user":{{"id":"42","username":"me",
                "edge_followed_by":{{"count":{followers}}},
                "edge_follow":{{"count":{following}}}}}}}}}"#
        )))
        .mount(server)
        .await;
}

async fn mount_list(server: &MockServer, kind: &str, pks: &[u64]) {
    let users: Vec<String> = pks
        .iter()
        .map(|i| format!(r#"{{"pk":{i},"username":"u{i}"}}"#))
        .collect();
    Mock::given(method("GET"))
        .and(path(format!("/api/v1/friendships/42/{kind}/")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!(r#"{{"users":[{}]}}"#, users.join(","))),
        )
        .mount(server)
        .await;
}

fn a_day_passes(root: &std::path::Path) {
    fixtures::shift_snapshot_times_at(&db_path(root), None, None, 90_000).unwrap();
}

async fn run(app: &mut Acting, watched: &Watched) -> TickReport {
    let tick = monitor::tick(app, watched).await.unwrap();
    monitor::commit(app, &tick, None).unwrap();
    tick
}

#[tokio::test]
async fn a_run_with_nothing_to_report_costs_one_request() {
    let server = MockServer::start().await;
    mount_profile(&server, 3, 2).await;
    mount_list(&server, "followers", &[1, 2, 3]).await;
    mount_list(&server, "following", &[8, 9]).await;

    let tmp = tempfile::tempdir().unwrap();

    let mut first = app(&server, tmp.path());
    run(&mut first, &Watched::own()).await;
    drop(first);
    let after_first = requests(&server).await;

    let mut second = app(&server, tmp.path());
    let tick = run(&mut second, &Watched::own()).await;

    assert_eq!(
        requests(&server).await - after_first,
        1,
        "one profile answer carries both counters, so one request settles both lists"
    );
    assert_eq!(
        tick.requests, 1,
        "and it has to report what it really spent"
    );
    assert!(tick.report.changes().is_empty());
    assert!(
        tick.looked(),
        "a counter that was checked is a list that was seen"
    );
}

#[tokio::test]
async fn the_first_run_lays_a_baseline_and_reports_nothing() {
    let server = MockServer::start().await;
    mount_profile(&server, 3, 2).await;
    mount_list(&server, "followers", &[1, 2, 3]).await;
    mount_list(&server, "following", &[8, 9]).await;

    let tmp = tempfile::tempdir().unwrap();
    let mut app = app(&server, tmp.path());
    let tick = run(&mut app, &Watched::own()).await;

    assert!(tick.report.changes().is_empty());
    assert_eq!(tick.report.followers.as_ref().unwrap().total, 3);
}

#[tokio::test]
async fn a_capture_nobody_reported_is_not_a_baseline() {
    use check::baseline_of;

    let server = MockServer::start().await;
    mount_profile(&server, 3, 2).await;
    mount_list(&server, "followers", &[1, 2, 3]).await;
    mount_list(&server, "following", &[8, 9]).await;

    let tmp = tempfile::tempdir().unwrap();
    let mut app = app(&server, tmp.path());

    let tick = monitor::tick(&mut app, &Watched::own()).await.unwrap();

    let before = baseline_of(&app, Pk::new(42));
    assert_eq!(
        before.verdict,
        Verdict::Warned,
        "two captures nobody has reported on are not something to compare against"
    );
    assert!(
        before.problem.is_some(),
        "and the note saying the first run reports nothing is the whole point of saying so"
    );

    monitor::commit(&mut app, &tick, None).unwrap();

    let after = baseline_of(&app, Pk::new(42));
    assert_eq!(after.verdict, Verdict::Ok, "{:?}", after.problem);
    assert!(after.problem.is_none());
}

#[tokio::test]
async fn a_counter_that_moved_is_walked_and_the_arrival_is_reported() {
    let tmp = tempfile::tempdir().unwrap();

    {
        let server = MockServer::start().await;
        mount_profile(&server, 2, 2).await;
        mount_list(&server, "followers", &[1, 2]).await;
        mount_list(&server, "following", &[8, 9]).await;

        let mut app = app(&server, tmp.path());
        run(&mut app, &Watched::own()).await;
    }

    a_day_passes(tmp.path());

    let server = MockServer::start().await;
    mount_profile(&server, 3, 2).await;
    mount_list(&server, "followers", &[1, 2, 3]).await;
    mount_list(&server, "following", &[8, 9]).await;

    let mut app = app(&server, tmp.path());
    let tick = run(&mut app, &Watched::own()).await;
    let changes = tick.report.changes();

    assert_eq!(changes.followers.gained.len(), 1);
    assert_eq!(changes.followers.gained[0].username, "u3");
    assert!(
        changes.following.is_empty(),
        "the following counter did not move, so that list was not walked"
    );
}

async fn mount_verified(server: &MockServer, kind: &str, users: &[(u64, bool)]) {
    let users: Vec<String> = users
        .iter()
        .map(|(i, verified)| format!(r#"{{"pk":{i},"username":"u{i}","is_verified":{verified}}}"#))
        .collect();
    Mock::given(method("GET"))
        .and(path(format!("/api/v1/friendships/42/{kind}/")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!(r#"{{"users":[{}]}}"#, users.join(","))),
        )
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_filter_behind_the_lists_tells_only_the_arrivals_it_lets_through() {
    use snob_core::automation::{Account, Filters, Only, Planned, Read};
    let tmp = tempfile::tempdir().unwrap();
    let planned = Planned {
        node: 2,
        account: Account::own(None),
        what: Read::Lists,
        only: Filters::new([Only::Verified]),
        changes: false,
        delivered: true,
        routes: Vec::new(),
    };
    let watched = monitor::watched::watched_of_reads(&[planned], None)
        .pop()
        .unwrap();

    {
        let server = MockServer::start().await;
        mount_profile(&server, 1, 2).await;
        mount_verified(&server, "followers", &[(1, false)]).await;
        mount_list(&server, "following", &[8, 9]).await;
        let mut app = app(&server, tmp.path());
        run(&mut app, &watched).await;
    }

    a_day_passes(tmp.path());

    let server = MockServer::start().await;
    mount_profile(&server, 3, 2).await;
    mount_verified(&server, "followers", &[(1, false), (3, true), (4, false)]).await;
    mount_list(&server, "following", &[8, 9]).await;
    let mut app = app(&server, tmp.path());
    let tick = run(&mut app, &watched).await;
    let gained: Vec<String> = tick
        .report
        .changes()
        .followers
        .gained
        .iter()
        .map(|user| user.username.clone())
        .collect();
    assert_eq!(gained, ["u3"], "u4 is not verified");
    assert_eq!(
        tick.report.followers.as_ref().unwrap().total,
        3,
        "the list itself is whole"
    );
}

#[tokio::test]
async fn a_counter_that_moved_within_a_day_waits_for_a_later_walk() {
    let tmp = tempfile::tempdir().unwrap();

    {
        let server = MockServer::start().await;
        mount_profile(&server, 2, 2).await;
        mount_list(&server, "followers", &[1, 2]).await;
        mount_list(&server, "following", &[8, 9]).await;

        let mut app = app(&server, tmp.path());
        run(&mut app, &Watched::own()).await;
    }

    let server = MockServer::start().await;
    mount_profile(&server, 3, 2).await;
    mount_list(&server, "followers", &[1, 2, 3]).await;
    mount_list(&server, "following", &[8, 9]).await;

    let mut app = app(&server, tmp.path());
    let tick = run(&mut app, &Watched::own()).await;

    assert_eq!(
        requests(&server).await,
        1,
        "the counter poll and nothing else: neither list was walked"
    );
    assert!(tick.report.changes().followers.gained.is_empty());
    assert!(
        tick.lists.iter().any(|l| l.kind == ListKind::Followers
            && l.skipped == Some(Skipped::NobodyLooked(Provenance::WalkedRecently))),
        "the list is refused as not looked at, so the arrival is still news later: {:?}",
        tick.lists
    );
}

#[tokio::test]
async fn a_cooldown_stops_the_run_concluding_anything_and_leaves_the_mark() {
    let tmp = tempfile::tempdir().unwrap();
    let (paths, budget) = budget_at(tmp.path());

    let server = MockServer::start().await;
    mount_profile(&server, 2, 2).await;
    mount_list(&server, "followers", &[1, 2]).await;
    mount_list(&server, "following", &[8, 9]).await;

    let mut app = app_account_with(&server, &paths, budget.clone());
    run(&mut app, &Watched::own()).await;
    drop(app);

    start_cooldown(&budget, HOUR);
    let before = requests(&server).await;

    let mut app = app_account_with(&server, &paths, budget.clone());
    let tick = run(&mut app, &Watched::own()).await;

    assert_eq!(
        requests(&server).await,
        before,
        "a cooldown means nothing is spent, not even the counter poll"
    );
    assert!(
        !tick.looked(),
        "nothing established that these lists are current"
    );
    for list in &tick.lists {
        assert!(matches!(
            list.skipped,
            Some(Skipped::NobodyLooked(Provenance::Cooldown))
        ));
    }
    assert!(tick.report.changes().is_empty());
}

#[tokio::test]
async fn a_refused_run_does_not_move_the_monitor_on() {
    let tmp = tempfile::tempdir().unwrap();
    let (paths, budget) = budget_at(tmp.path());

    {
        let server = MockServer::start().await;
        mount_profile(&server, 2, 2).await;
        mount_list(&server, "followers", &[1, 2]).await;
        mount_list(&server, "following", &[8, 9]).await;
        let mut app = app_account_with(&server, &paths, budget.clone());
        run(&mut app, &Watched::own()).await;
    }

    {
        let server = MockServer::start().await;
        mount_profile(&server, 3, 2).await;
        mount_list(&server, "followers", &[1, 2, 3]).await;
        mount_list(&server, "following", &[8, 9]).await;

        let mut app = app_account_with(&server, &paths, budget.clone());
        run(&mut app, &Watched::own()).await;

        start_cooldown(&budget, HOUR);
        let mut app = app_account_with(&server, &paths, budget.clone());
        let refused = run(&mut app, &Watched::own()).await;
        assert!(!refused.looked());
    }

    let mark = fixtures::watch_mark_at(&paths.db_file(), Pk::new(42), ListKind::Followers)
        .unwrap()
        .expect("the run that could see left a receipt");
    assert!(mark.snapshot_id.is_some());
}

#[tokio::test]
async fn a_run_that_could_not_look_is_still_recorded_as_having_run() {
    let tmp = tempfile::tempdir().unwrap();
    let (paths, budget) = budget_at(tmp.path());

    let server = MockServer::start().await;
    mount_profile(&server, 2, 2).await;
    mount_list(&server, "followers", &[1, 2]).await;
    mount_list(&server, "following", &[8, 9]).await;

    {
        let mut app = app_account_with(&server, &paths, budget.clone());
        run(&mut app, &Watched::own()).await;
    }

    start_cooldown(&budget, HOUR);

    let mut app = app_account_with(&server, &paths, budget.clone());
    let blocked = run(&mut app, &Watched::own()).await;
    assert!(!blocked.looked());
    drop(app);

    let runs = fixtures::watch_last_runs_at(&paths.db_file()).unwrap();
    let last = runs
        .iter()
        .find(|run| run.account_pk == Pk::new(42))
        .expect("a run that concluded nothing still ran");

    assert_eq!(
        last.outcome,
        Some(snob_core::outcome::Outcome::RateLimited.into()),
        "it has to say why it could not look, not merely that it was quiet"
    );
    assert_eq!(last.changes, 0);
}

#[tokio::test]
async fn a_second_watched_account_is_walked_as_itself() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/users/web_profile_info/"))
        .and(wiremock::matchers::query_param("username", "other"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"data":{"user":{"id":"99","username":"other",
                "edge_followed_by":{"count":1},"edge_follow":{"count":1}}}}"#,
        ))
        .mount(&server)
        .await;
    mount_profile(&server, 2, 2).await;

    mount_list(&server, "followers", &[1, 2]).await;
    mount_list(&server, "following", &[8, 9]).await;
    for kind in ["followers", "following"] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/friendships/99/{kind}/")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{"users":[{"pk":7,"username":"u7"}]}"#),
            )
            .mount(&server)
            .await;
    }

    let tmp = tempfile::tempdir().unwrap();
    let mut app = app(&server, tmp.path());

    let mut seen = Vec::new();
    for watched in [
        Watched::own(),
        Watched::consented("other".into(), monitor::Consent),
    ] {
        seen.push(run(&mut app, &watched).await.report.account_pk);
    }

    assert_eq!(
        seen,
        vec![Pk::new(42), Pk::new(99)],
        "the second account was handed the first one's target"
    );

    let asked: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.to_string())
        .collect();
    assert!(
        asked.iter().any(|u| u.contains("/friendships/99/")),
        "the second account's lists were never requested: {asked:?}"
    );
}

#[tokio::test]
async fn a_tick_that_could_not_look_at_a_stranger_is_not_reported_as_the_viewer() {
    let tmp = tempfile::tempdir().unwrap();
    let (paths, budget) = budget_at(tmp.path());
    let server = MockServer::start().await;

    start_cooldown(&budget, HOUR);
    let mut app = app_account_with(&server, &paths, budget.clone());

    let outcome = monitor::tick(
        &mut app,
        &Watched::consented("stranger".into(), monitor::Consent),
    )
    .await;

    let error = match outcome {
        Ok(tick) => panic!(
            "a report was made under account {}, which is nobody this run looked at",
            tick.report.account_pk
        ),
        Err(e) => e,
    };
    assert!(
        error.to_string().contains("stranger"),
        "the refusal names the account: {error:#}"
    );
    assert_eq!(requests(&server).await, 0, "a cooldown spends nothing");
}

#[tokio::test]
async fn only_a_recorded_answer_lets_an_unattended_run_read_a_stranger() {
    assert!(Watched::own().may_run_unattended());
    assert!(!Watched::asking("someone".into()).may_run_unattended());
    assert!(Watched::consented("someone".into(), monitor::Consent).may_run_unattended());
}

#[tokio::test]
async fn a_report_too_old_to_be_news_settles_without_a_comparison() {
    let server = MockServer::start().await;
    let tmp = tempfile::tempdir().unwrap();
    let paths = account_at(tmp.path());
    let app = app_account_with(&server, &paths, Arc::new(UnlimitedRateBudget));

    let now = snob_core::clock::now();
    let long_ago = now - std::time::Duration::from_secs(fixtures::DELIVERY_MAX_AGE_SECS as u64 + 1);
    fixtures::upsert_user(&app, &user(42, "me")).unwrap();
    fixtures::upsert_account(&app, Pk::new(42), true).unwrap();
    let id = fixtures::enqueue_delivery(
        &app,
        "run-1",
        Pk::new(42),
        "{}",
        long_ago,
        "https://receiver.example",
    )
    .unwrap();

    assert!(
        fixtures::due_deliveries(&app, now, 10, "https://receiver.example")
            .unwrap()
            .is_empty(),
        "an over-age report is not due, so nothing can expire it by failing"
    );

    retention::settle_account(&paths, now);

    assert_eq!(
        fixtures::delivery_state(&app, id).unwrap(),
        Some("expired".to_string())
    );
    assert_eq!(
        fixtures::pending_deliveries(&app).unwrap(),
        0,
        "status must not go on saying a report is owed"
    );
}

#[tokio::test]
async fn a_canceled_run_does_not_walk_the_second_list() {
    struct CancelWhenAsked {
        token: CancelToken,
        body: String,
    }

    impl wiremock::Respond for CancelWhenAsked {
        fn respond(&self, _: &wiremock::Request) -> ResponseTemplate {
            self.token.cancel();
            ResponseTemplate::new(200).set_body_string(self.body.clone())
        }
    }

    let server = MockServer::start().await;
    let tmp = tempfile::tempdir().unwrap();
    let mut app = app(&server, tmp.path());
    let token = app.cancel().clone();

    mount_profile(&server, 3, 2).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/friendships/42/followers/"))
        .respond_with(CancelWhenAsked {
            token,
            body: r#"{"users":[{"pk":1,"username":"u1"}]}"#.to_string(),
        })
        .mount(&server)
        .await;
    mount_list(&server, "following", &[8, 9]).await;

    let tick = monitor::tick(&mut app, &Watched::own()).await.unwrap();

    let following = tick
        .lists
        .iter()
        .find(|l| l.kind == ListKind::Following)
        .expect("both lists are still reported on");
    assert!(
        matches!(
            following.skipped,
            Some(Skipped::Incomplete(
                snob_core::model::StopReason::Canceled,
                _
            ))
        ),
        "a list nobody looked at must be refused, not concluded from: {:?}",
        following.skipped
    );

    let asked: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_string())
        .collect();
    assert_eq!(
        asked,
        vec![
            "/api/v1/users/web_profile_info/",
            "/api/v1/friendships/42/followers/",
        ],
        "nothing may be spent after the user asked it to stop"
    );
}

#[tokio::test]
async fn a_critical_battery_stops_the_monitor_s_walks_between_pages() {
    let server = MockServer::start().await;
    mount_profile(&server, 3, 2).await;
    mount_list(&server, "followers", &[1, 2, 3]).await;
    mount_list(&server, "following", &[8, 9]).await;
    let tmp = tempfile::tempdir().unwrap();
    let mut app = app(&server, tmp.path());
    app.stops_on_a_critical_battery(|| true);

    let tick = monitor::tick(&mut app, &Watched::own()).await.unwrap();

    for list in &tick.lists {
        assert!(
            matches!(
                list.skipped,
                Some(Skipped::Incomplete(
                    snob_core::model::StopReason::Canceled,
                    _
                ))
            ),
            "{:?}: {:?}",
            list.kind,
            list.skipped
        );
    }
    let asked = server.received_requests().await.unwrap();
    assert!(
        asked.is_empty(),
        "nothing asked once the battery is critical, not even the profile: {:?}",
        asked.iter().map(|r| r.url.path()).collect::<Vec<_>>()
    );
    assert!(!app.cancel().is_canceled(), "the process goes on");
}

#[tokio::test]
async fn a_battery_that_turns_critical_between_the_lists_stops_the_second() {
    use std::sync::atomic::{AtomicBool, Ordering};

    static CRITICAL: AtomicBool = AtomicBool::new(false);

    struct ThenCritical(ResponseTemplate);
    impl wiremock::Respond for ThenCritical {
        fn respond(&self, _: &wiremock::Request) -> ResponseTemplate {
            CRITICAL.store(true, Ordering::SeqCst);
            self.0.clone()
        }
    }

    let server = MockServer::start().await;
    mount_profile(&server, 3, 2).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/friendships/42/followers/"))
        .respond_with(ThenCritical(ResponseTemplate::new(200).set_body_string(
            r#"{"users":[{"pk":1,"username":"u1"},{"pk":2,"username":"u2"},{"pk":3,"username":"u3"}]}"#,
        )))
        .mount(&server)
        .await;
    mount_list(&server, "following", &[8, 9]).await;
    let tmp = tempfile::tempdir().unwrap();
    let mut app = app(&server, tmp.path());
    app.stops_on_a_critical_battery(|| CRITICAL.load(Ordering::SeqCst));

    let tick = monitor::tick(&mut app, &Watched::own()).await.unwrap();

    let following = tick
        .lists
        .iter()
        .find(|l| l.kind == ListKind::Following)
        .expect("both lists are still reported on");
    assert!(
        matches!(
            following.skipped,
            Some(Skipped::Incomplete(
                snob_core::model::StopReason::Canceled,
                _
            ))
        ),
        "{:?}",
        following.skipped
    );
    let asked: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_string())
        .collect();
    assert_eq!(
        asked,
        vec![
            "/api/v1/users/web_profile_info/",
            "/api/v1/friendships/42/followers/",
        ],
        "nothing may be asked after the battery turned critical"
    );
    assert!(!app.cancel().is_canceled(), "the process goes on");
}

async fn mount_named(server: &MockServer, kind: &str, users: &[(u64, &str)]) {
    let users: Vec<String> = users
        .iter()
        .map(|(pk, name)| format!(r#"{{"pk":{pk},"username":"{name}"}}"#))
        .collect();
    Mock::given(method("GET"))
        .and(path(format!("/api/v1/friendships/42/{kind}/")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!(r#"{{"users":[{}]}}"#, users.join(","))),
        )
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_refused_list_holds_the_rename_cursor_where_it_is() {
    let tmp = tempfile::tempdir().unwrap();

    {
        let server = MockServer::start().await;
        mount_profile(&server, 1, 1).await;
        mount_named(&server, "followers", &[(1, "one")]).await;
        mount_named(&server, "following", &[(2, "two")]).await;

        let mut app = app(&server, tmp.path());
        run(&mut app, &Watched::own()).await;

        fixtures::upsert_user(&app, &user(2, "two_renamed")).unwrap();
    }

    {
        let server = MockServer::start().await;
        mount_profile(&server, 2, 2).await;
        mount_named(&server, "followers", &[(1, "one"), (3, "three")]).await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/42/following/"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string("not the JSON this endpoint returns"),
            )
            .mount(&server)
            .await;

        let mut app = app(&server, tmp.path());
        let tick = run(&mut app, &Watched::own()).await;

        assert!(
            tick.lists
                .iter()
                .any(|l| l.kind == ListKind::Following && l.skipped.is_some()),
            "the following list has to be the refused one: {:?}",
            tick.lists
        );
        assert!(
            tick.report.changes().renamed.is_empty(),
            "the renamed account is not in the list this run could read"
        );
    }

    {
        let server = MockServer::start().await;
        mount_profile(&server, 2, 1).await;

        let mut app = app(&server, tmp.path());
        let tick = run(&mut app, &Watched::own()).await;

        let renamed = tick.report.changes().renamed;
        assert_eq!(
            renamed.len(),
            1,
            "a rename in a list that was refused is owed, not lost: {renamed:?}"
        );
        assert_eq!(renamed[0].pk, Pk::new(2));
        assert_eq!(renamed[0].from, "two");
        assert_eq!(renamed[0].to, "two_renamed");
    }
}

#[tokio::test]
async fn a_cooldown_on_the_second_list_keeps_the_first_ones_news() {
    use snob_core::budget::RateBudgetError;

    struct CooldownAfterTheFirstList(std::sync::atomic::AtomicUsize);
    impl RateBudget for CooldownAfterTheFirstList {
        fn reserve(&self) -> Result<std::time::Duration, RateBudgetError> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(std::time::Duration::ZERO)
        }
        fn reserve_write(&self) -> Result<std::time::Duration, RateBudgetError> {
            self.reserve()
        }
        fn cooldown(&self) -> Result<Option<snob_core::EpochMs>, RateBudgetError> {
            let spent = self.0.load(std::sync::atomic::Ordering::Relaxed);
            Ok((spent >= 2)
                .then(|| snob_core::clock::now_ms() + std::time::Duration::from_millis(7_200_000)))
        }
        fn start_cooldown(
            &self,
            _: &str,
            _: std::time::Duration,
        ) -> Result<snob_core::EpochMs, RateBudgetError> {
            Ok(snob_core::EpochMs::new(0))
        }
    }

    let tmp = tempfile::tempdir().unwrap();

    {
        let server = MockServer::start().await;
        mount_profile(&server, 2, 1).await;
        mount_list(&server, "followers", &[1, 2]).await;

        let mut app = app(&server, tmp.path());
        run(&mut app, &Watched::own()).await;
        assert!(
            fixtures::latest_complete_snapshot(&app, Pk::new(42), ListKind::Following)
                .unwrap()
                .is_none(),
            "the fixture depends on following having nothing stored"
        );
    }

    a_day_passes(tmp.path());

    let server = MockServer::start().await;
    mount_profile(&server, 1, 1).await;
    mount_list(&server, "followers", &[1]).await;
    mount_list(&server, "following", &[9]).await;

    let budget = Arc::new(CooldownAfterTheFirstList(Default::default()));
    let mut app = app_with_at(&server, &db_path(tmp.path()), budget);
    let tick = monitor::tick(&mut app, &Watched::own())
        .await
        .expect("the first list's news must survive the second list's cooldown");

    assert_eq!(
        tick.report.changes().followers.lost.len(),
        1,
        "the departure the first list found is what this run is for: {:?}",
        tick.report.changes()
    );
    assert!(
        tick.lists
            .iter()
            .any(|l| l.kind == ListKind::Following && l.skipped.is_some()),
        "and the list that could not be read says so: {:?}",
        tick.lists
    );
}

#[tokio::test]
async fn a_rename_in_the_list_that_was_read_is_not_announced_again_next_run() {
    let tmp = tempfile::tempdir().unwrap();

    {
        let server = MockServer::start().await;
        mount_profile(&server, 1, 1).await;
        mount_named(&server, "followers", &[(1, "one")]).await;
        mount_named(&server, "following", &[(2, "two")]).await;

        let mut app = app(&server, tmp.path());
        run(&mut app, &Watched::own()).await;

        fixtures::upsert_user(&app, &user(1, "one_renamed")).unwrap();
    }

    a_day_passes(tmp.path());

    {
        let server = MockServer::start().await;
        mount_profile(&server, 2, 2).await;
        mount_named(&server, "followers", &[(1, "one_renamed"), (3, "three")]).await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/42/following/"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string("not the JSON this endpoint returns"),
            )
            .mount(&server)
            .await;

        let mut app = app(&server, tmp.path());
        let tick = run(&mut app, &Watched::own()).await;
        let renamed = tick.report.changes().renamed;
        assert_eq!(renamed.len(), 1, "announced once: {renamed:?}");
        assert_eq!(renamed[0].pk, Pk::new(1));
    }

    {
        let server = MockServer::start().await;
        mount_profile(&server, 2, 1).await;

        let mut app = app(&server, tmp.path());
        let tick = run(&mut app, &Watched::own()).await;

        assert!(
            tick.report.changes().renamed.is_empty(),
            "it was announced last run; a second run_id for one event is what a \
             receiver cannot deduplicate: {:?}",
            tick.report.changes().renamed
        );
    }
}

#[tokio::test]
async fn a_rename_seen_by_a_walk_that_stopped_short_is_not_stepped_over() {
    let tmp = tempfile::tempdir().unwrap();

    {
        let server = MockServer::start().await;
        mount_profile(&server, 1, 100).await;
        mount_named(&server, "followers", &[(1, "one")]).await;
        mount_named(&server, "following", &[(2, "two")]).await;

        let mut app = app(&server, tmp.path());
        let tick = run(&mut app, &Watched::own()).await;
        assert!(
            tick.lists
                .iter()
                .any(|l| l.kind == ListKind::Following && l.skipped.is_some()),
            "the following list has to be the walled one: {:?}",
            tick.lists
        );

        fixtures::upsert_user(&app, &user(2, "two_renamed")).unwrap();
    }

    {
        let server = MockServer::start().await;
        mount_profile(&server, 2, 100).await;
        mount_named(&server, "followers", &[(1, "one"), (3, "three")]).await;
        mount_named(&server, "following", &[(2, "two_renamed")]).await;

        let mut app = app(&server, tmp.path());
        let tick = run(&mut app, &Watched::own()).await;
        assert!(tick.report.changes().renamed.is_empty());
    }

    let mut announced = 0;
    for _ in 0..3 {
        let server = MockServer::start().await;
        mount_profile(&server, 2, 1).await;
        mount_named(&server, "followers", &[(1, "one"), (3, "three")]).await;
        mount_named(&server, "following", &[(2, "two_renamed")]).await;

        let mut app = app(&server, tmp.path());
        let tick = run(&mut app, &Watched::own()).await;
        announced += tick.report.changes().renamed.len();
    }

    assert_eq!(
        announced, 1,
        "a rename the tool saw is reported once: not twice, and not never"
    );
}

#[tokio::test]
async fn a_baseline_run_seeds_the_rename_cursor() {
    let tmp = tempfile::tempdir().unwrap();

    {
        let db = db_path(tmp.path());
        fixtures::ensure_user_at(&db, Pk::new(42)).unwrap();
        fixtures::upsert_account_at(&db, Pk::new(42), true).unwrap();
        for name in ["before", "after"] {
            fixtures::upsert_user_at(&db, &user(1, name)).unwrap();
        }
        assert_eq!(
            fixtures::watch_history_head_at(&db).unwrap(),
            1,
            "there is a rename on record before the monitor ever runs"
        );
    }

    let server = MockServer::start().await;
    mount_profile(&server, 1, 1).await;
    mount_named(&server, "followers", &[(1, "after")]).await;
    mount_named(&server, "following", &[(1, "after")]).await;

    let mut app = app(&server, tmp.path());
    let first = run(&mut app, &Watched::own()).await;
    assert!(
        first.report.changes().renamed.is_empty(),
        "a baseline has nothing to compare against"
    );

    let second = run(&mut app, &Watched::own()).await;
    assert!(
        second.report.changes().renamed.is_empty(),
        "run two announced history from before the monitor: {:?}",
        second.report.changes().renamed
    );
}

fn blames_the_cooldown(checked: &check::Checked) -> bool {
    matches!(
        checked.problem,
        Some(Problem::InCooldown { .. }) | Some(Problem::NoRecordedConsent { in_cooldown: true })
    )
}

#[tokio::test]
async fn watch_check_spends_nothing_during_a_cooldown() {
    use check::with_a_session;

    let tmp = tempfile::tempdir().unwrap();
    let (paths, budget) = budget_at(tmp.path());

    let server = MockServer::start().await;
    mount_profile(&server, 2, 2).await;

    start_cooldown(&budget, 2 * HOUR);

    let app = app_account_with(&server, &paths, budget.clone());
    let secrets = secrets(&paths, "check");

    let mut report = CheckReport::default();
    with_a_session(&app, &secrets, &[Watched::own()], &mut report).await;

    assert_eq!(
        requests(&server).await,
        0,
        "nothing may be spent during a cooldown, and this is a request path like any other"
    );
    assert_eq!(
        report.verdict(),
        Verdict::Warned,
        "a cooldown lifts on its own, so it is not a failure"
    );
    assert!(
        report.checked.iter().all(blames_the_cooldown),
        "and every line has to say why it was not checked: {:?}",
        report.checked
    );
}

#[tokio::test]
async fn check_stops_asking_once_an_account_earns_a_cooldown() {
    use check::with_a_session;

    let tmp = tempfile::tempdir().unwrap();
    let (paths, budget) = budget_at(tmp.path());

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/friendships/42/following/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"users":[]}"#))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(429).set_body_string(r#"{"message":"","spam":true}"#))
        .mount(&server)
        .await;

    let app = app_account_with(&server, &paths, budget.clone());
    let secrets = secrets(&paths, "throttle");

    let watched = [
        Watched::consented("one".into(), Consent),
        Watched::consented("two".into(), Consent),
        Watched::consented("three".into(), Consent),
    ];

    let mut report = CheckReport::default();
    with_a_session(&app, &secrets, &watched, &mut report).await;

    let polls = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/users/web_profile_info/")
        .count();
    assert_eq!(
        polls, 1,
        "the first account earned the cooldown; the rest must not knock again"
    );
    assert_eq!(report.verdict(), Verdict::Failed);
    assert!(
        report
            .checked
            .iter()
            .filter(|c| blames_the_cooldown(c))
            .count()
            >= 2,
        "and the ones that were not asked about say why: {:?}",
        report.checked
    );
}

#[tokio::test]
async fn a_cooldown_does_not_downgrade_a_missing_consent() {
    use check::with_a_session;

    let tmp = tempfile::tempdir().unwrap();
    let (paths, budget) = budget_at(tmp.path());
    start_cooldown(&budget, 2 * HOUR);

    let server = MockServer::start().await;
    let app = app_account_with(&server, &paths, budget.clone());
    let secrets = secrets(&paths, "consent");

    let mut report = CheckReport::default();
    with_a_session(
        &app,
        &secrets,
        &[Watched::asking("stranger".into())],
        &mut report,
    )
    .await;

    assert_eq!(requests(&server).await, 0, "still nothing is spent");
    assert_eq!(
        report.verdict(),
        Verdict::Failed,
        "a scheduled run would refuse to start, and the probe has to say so: {:?}",
        report.checked
    );
}

#[tokio::test]
async fn a_session_with_no_stored_username_is_resolved_rather_than_waved_through() {
    use check::with_a_session;

    let tmp = tempfile::tempdir().unwrap();
    let paths = account_at(tmp.path());

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/friendships/42/following/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"users":[]}"#))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/users/42/info/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"user":{"username":"me"}}"#))
        .mount(&server)
        .await;
    mount_profile(&server, 7, 3).await;

    let session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    let client = IgClient::new(session, Pacer::new(Arc::new(UnlimitedRateBudget)))
        .unwrap()
        .with_base_url(Url::parse(&server.uri()).unwrap());
    let app = Acting::for_test_account(
        client,
        &paths,
        Viewer {
            pk: Pk::new(42),
            username: None,
        },
    )
    .unwrap();
    let secrets = secrets(&paths, "noname");

    let mut report = CheckReport::default();
    with_a_session(&app, &secrets, &[Watched::own()], &mut report).await;

    let account = report
        .checked
        .iter()
        .find_map(|c| match &c.what {
            What::Account {
                pk,
                followers,
                following,
                ..
            } => Some((*pk, *followers, *following)),
            _ => None,
        })
        .expect("the account is checked");
    assert_eq!(
        account,
        (Some(Pk::new(42)), Some(7), Some(3)),
        "the account line has to carry what was really checked: {:?}",
        report.checked
    );
    assert!(
        report
            .checked
            .iter()
            .any(|c| matches!(c.what, What::Baseline { .. })),
        "and the baseline is only asked about when the account line carries a pk: {:?}",
        report.checked
    );
}

#[tokio::test]
async fn checking_twice_spends_twice() {
    use check::with_a_session;

    let tmp = tempfile::tempdir().unwrap();
    let paths = account_at(tmp.path());

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/friendships/42/following/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"users":[]}"#))
        .mount(&server)
        .await;
    mount_profile(&server, 2, 2).await;

    let app = app_account_with(&server, &paths, Arc::new(UnlimitedRateBudget));
    let secrets = secrets(&paths, "cost");
    let watched = [Watched::own()];

    let before = app.spent();
    let mut first = CheckReport::default();
    with_a_session(&app, &secrets, &watched, &mut first).await;
    let after_one = app.spent();

    let mut second = CheckReport::default();
    with_a_session(&app, &secrets, &watched, &mut second).await;
    let after_two = app.spent();

    assert_eq!(
        after_one - before,
        2,
        "one for the session and one per configured account, which is what the help says"
    );
    assert_eq!(
        after_two - after_one,
        2,
        "and a probe pays it again every time it is polled"
    );
}
