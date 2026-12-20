use snob_core::Pk;
use snob_engine::fixtures::{self, SnapshotSeed};
use wiremock::MockServer;

use snob_cli::cli::ListArgs;
use snob_core::outcome::Outcome;
use snob_engine::actions::lists::{self as engine, ListQuery};

mod common;
use common::args_for;

fn args(target: &str) -> ListArgs {
    let mut args = args_for(target);
    args.walk.consent.yes = false;
    args
}

async fn ask(args: &ListArgs, someone_is_there: bool) -> (anyhow::Result<()>, usize) {
    ask_as(args, someone_is_there, false).await
}

async fn ask_as_the_monitor(
    args: &ListArgs,
    someone_is_there: bool,
) -> (anyhow::Result<()>, usize) {
    ask_as(args, someone_is_there, true).await
}

async fn ask_as(
    args: &ListArgs,
    someone_is_there: bool,
    from_the_config: bool,
) -> (anyhow::Result<()>, usize) {
    let server = MockServer::start().await;
    let tmp = tempfile::tempdir().unwrap();

    let mut app = common::app(&server, tmp.path());

    if from_the_config {
        app.consent_comes_from_the_config();
    }

    let result = engine::ask_consent_with(&mut app, &ListQuery::from(args), someone_is_there).await;
    let spent = server.received_requests().await.unwrap().len();
    (result, spent)
}

#[tokio::test]
async fn with_nobody_to_ask_a_named_account_is_refused_before_anything_is_spent() {
    let (result, spent) = ask(&args("@ghost"), false).await;

    let error = result.expect_err("an unanswerable question is not a yes");
    assert_eq!(
        snob_engine::foundations::exit::from_chain(&error),
        Some(Outcome::Interrupted)
    );
    assert!(
        error.to_string().contains("-y"),
        "the refusal has to say how to run it unattended: {error}"
    );
    assert_eq!(spent, 0, "nothing may be spent on a run nobody authorized");
}

#[tokio::test]
async fn the_monitor_is_pointed_at_the_answer_it_can_actually_take() {
    let (result, spent) = ask_as_the_monitor(&args("@ghost"), false).await;

    let error = result.expect_err("an unanswerable question is not a yes");
    let message = error.to_string();
    assert_eq!(
        snob_engine::foundations::exit::from_chain(&error),
        Some(Outcome::Interrupted)
    );
    assert!(
        message.contains("snob watch setup"),
        "the monitor's answer is recorded once, in the file: {message}"
    );
    assert!(
        !message.contains("-y"),
        "`watch once` has no -y, so it must not be advertised: {message}"
    );
    assert_eq!(spent, 0, "nothing may be spent on a run nobody authorized");
}

#[tokio::test]
async fn a_question_nobody_could_answer_is_not_read_as_a_no() {
    let (result, _) = ask(&args("@ghost"), false).await;
    let message = result.unwrap_err().to_string();

    assert!(
        message.contains("no terminal"),
        "it has to say why it could not ask: {message}"
    );
    assert!(
        !message.contains("canceled") && !message.contains("was not confirmed"),
        "nobody said no here: {message}"
    );
}

#[tokio::test]
async fn output_going_somewhere_else_does_not_mean_nobody_is_there() {
    let (result, _) = ask(&args("@ghost"), true).await;

    if let Err(e) = result {
        assert!(
            !e.to_string().contains("no terminal"),
            "there is somebody there; it must not claim otherwise: {e}"
        );
    }
}

#[tokio::test]
async fn your_own_name_never_needs_confirming_even_with_nobody_there() {
    let (result, spent) = ask(&args("@me"), false).await;
    result.expect("your own lists need no consent");
    assert_eq!(spent, 0);
}

#[tokio::test]
async fn a_yes_given_in_advance_needs_no_terminal() {
    let mut args = args("@ghost");
    args.walk.consent.yes = true;

    let (result, spent) = ask(&args, false).await;
    result.expect("-y is consent");
    assert_eq!(spent, 0);
}

#[tokio::test]
async fn a_cached_answer_about_somebody_else_needs_no_terminal() {
    use snob_core::model::{ListKind, StopReason};

    let server = MockServer::start().await;
    let tmp = tempfile::tempdir().unwrap();
    let mut app = common::app(&server, tmp.path());

    fixtures::upsert_user(&app, &common::user(7, "ghost")).unwrap();
    let members = [common::user(8, "someone")];
    fixtures::seed_snapshot(
        &mut app,
        &SnapshotSeed {
            account: Pk::new(7),
            is_self: false,
            kind: ListKind::Followers,
            declared: Some(1),
            members: &members,
            cursor: None,
            reason: StopReason::Completed,
        },
    )
    .unwrap();

    let mut args = args("@ghost");
    args.walk.offline = true;
    let (users, outcome) = engine::list(&mut app, &ListQuery::from(&args), ListKind::Followers)
        .await
        .expect("a local answer needs nobody's permission and nobody's terminal");

    assert_eq!(users.len(), 1);
    assert_eq!(outcome.requests, 0, "nothing may be spent to answer this");
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        0,
        "and nothing may be asked of Instagram either"
    );
}

#[tokio::test]
async fn an_answer_about_one_account_does_not_cover_another() {
    let server = MockServer::start().await;
    let tmp = tempfile::tempdir().unwrap();

    let mut app = common::app(&server, tmp.path());

    app.record_consent("alice");

    engine::ask_consent_with(&mut app, &ListQuery::from(&args("alice")), false)
        .await
        .expect("the same account was already answered for");

    let error = engine::ask_consent_with(&mut app, &ListQuery::from(&args("bob")), false)
        .await
        .expect_err("an answer about alice says nothing about bob");
    assert_eq!(
        snob_engine::foundations::exit::from_chain(&error),
        Some(Outcome::Interrupted)
    );

    engine::ask_consent_with(&mut app, &ListQuery::from(&args("@alice")), false)
        .await
        .expect("@alice and alice are one account");

    assert_eq!(
        server.received_requests().await.unwrap().len(),
        0,
        "none of this may cost a request"
    );
}
