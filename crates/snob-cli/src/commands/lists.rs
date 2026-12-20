use anyhow::Result;
use snob_core::doc::lists::ListAsk;
use snob_core::filters::Filter;
use snob_core::model::ListKind;
use snob_core::outcome::Outcome;
use snob_engine::actions::lists::{self as engine, ListOutcome, Read};
use snob_engine::api::{self, Document as _};
use snob_engine::local::paths::AccountPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::app::{Acting, Viewer};

use crate::cli::ListArgs;
use crate::commands::{common, dry_run};
use crate::report;
use crate::ui;
use crate::ui::accounts::Browsed;

pub async fn run(
    args: ListArgs,
    store: SecretStore,
    paths: &AccountPaths,
    kind: ListKind,
) -> Result<Outcome> {
    listed(args, store, paths, ListAsk::from(kind), print_summary).await
}

pub(crate) struct Shown {
    pub read: Read,
    pub kept: usize,
}

impl Shown {
    fn cut(mut read: Read, limit: Option<usize>) -> Self {
        let kept = read.accounts.len();
        if let Some(cap) = limit {
            read.accounts.truncate(cap);
        }
        Self { read, kept }
    }
}

pub(crate) type Summary = fn(&Shown, Option<&Viewer>);

pub(crate) async fn listed(
    args: ListArgs,
    store: SecretStore,
    paths: &AccountPaths,
    ask: ListAsk,
    summary: Summary,
) -> Result<Outcome> {
    if args.walk.dry_run {
        return dry_run::run(
            &args.walk,
            &args.target,
            &args.output,
            api::lists::dry_run::Walks::List(ask),
        )
        .await;
    }
    let (filter, destination, browses) = common::prepare(&args.filter, &args.output, &args.browse)?;

    if browses && args.agent.confirmed_via.is_none() {
        return view(args, store, paths, ask, filter, destination, summary).await;
    }

    let who = crate::front::who();
    let progress = common::shows_progress(&args.walk);
    let yes = common::yes(&args.walk, &args.agent, paths.pk());
    let read = if args.walk.offline {
        let request = api::lists::stored_list::Request {
            ask,
            target: args.target.clone(),
            filter,
            is: None,
        };
        crate::case::try_run_with::<api::lists::StoredList>(who, progress, yes, request).await
    } else {
        let request = api::lists::list::Request {
            ask,
            walk: common::walk_of(&args.target, &args.walk),
            filter,
            is: None,
        };
        crate::case::try_run_with::<api::lists::List>(who, progress, yes, request).await
    }
    .map_err(|failure| common::in_a_walks_words(failure, args.target.as_deref()))?;

    let shown = Shown::cut(read, args.limit);
    destination.write(&shown.read.accounts)?;
    summary(&shown, None);
    Ok(shown.read.outcome())
}

async fn view(
    args: ListArgs,
    store: SecretStore,
    paths: &AccountPaths,
    ask: ListAsk,
    filter: Filter,
    destination: common::Destination,
    summary: Summary,
) -> Result<Outcome> {
    let mut app = common::open(&args.walk, &store.session_of(paths), paths)?;
    let query = engine::ListQuery::from(&args);
    let shown = read(&mut app, &query, ask, &filter, args.limit).await?;
    if shown.read.accounts.is_empty() {
        destination.write(&shown.read.accounts)?;
        summary(&shown, None);
        return Ok(shown.read.outcome());
    }
    browse(app, shown, &args, ask, &filter, &store, paths, summary).await
}

async fn read(
    app: &mut Acting,
    query: &engine::ListQuery,
    ask: ListAsk,
    filter: &Filter,
    limit: Option<usize>,
) -> Result<Shown> {
    let read = engine::read(app, ask, query, filter)
        .await
        .map_err(common::incomplete_in_words)?;
    Ok(Shown::cut(read, limit))
}

fn walked(shown: &Shown) -> Vec<(ListKind, usize)> {
    let read = &shown.read;
    read.against
        .iter()
        .chain([&read.base])
        .map(|list| (list.kind, list.len))
        .collect()
}

#[expect(
    clippy::too_many_arguments,
    reason = "what one view needs of its command, each named"
)]
async fn browse(
    app: Box<Acting>,
    shown: Shown,
    args: &ListArgs,
    ask: ListAsk,
    filter: &Filter,
    store: &SecretStore,
    paths: &AccountPaths,
    summary: Summary,
) -> Result<Outcome> {
    common::switching(
        (app, shown),
        async |(app, shown): &mut (Box<Acting>, Shown), note: String| {
            let what = format!("{} of {}", ask.as_str(), shown.read.subject);
            let shelf =
                ui::people::Shelf::flat(what.clone(), &shown.read.accounts, app.viewer().clone());
            let rewalk = ui::people::Rewalk {
                secrets: store,
                paths,
                what,
                requests: common::rewalk_cost(
                    app,
                    shown.read.base.outcome.account_pk,
                    &walked(shown),
                )?,
            };
            Ok(
                match ui::people::browse(app, &shelf, &rewalk, note).await? {
                    Browsed::Done(Outcome::Interrupted) => Browsed::Done(Outcome::Interrupted),
                    Browsed::Done(_) => Browsed::Done(shown.read.outcome()),
                    switch => switch,
                },
            )
        },
        async |(app, shown): &(Box<Acting>, Shown), to: Viewer| {
            common::rewalk(
                store,
                paths,
                app.viewer(),
                shown.read.name.as_deref(),
                &to,
                common::shows_progress(&args.walk),
                async |app: &mut Acting, name: String| {
                    read(app, &again_as(args, name), ask, filter, args.limit).await
                },
            )
            .await
        },
        |(app, shown): &(Box<Acting>, Shown), several: bool| {
            summary(shown, several.then(|| app.viewer()));
        },
    )
    .await
}

fn again_as(args: &ListArgs, name: String) -> engine::ListQuery {
    engine::ListQuery {
        target: Some(name),
        ..engine::ListQuery::from(args)
    }
}

fn one_of(kind: ListKind) -> &'static str {
    match kind {
        ListKind::Followers => "follower",
        ListKind::Following => "account you follow",
    }
}

fn print_summary(shown: &Shown, whom: Option<&Viewer>) {
    let read = &shown.read;
    let kind = read.base.kind;
    let outcome = &read.base.outcome;
    ui::info(&summary_line(
        kind,
        read.accounts.len(),
        shown.kept,
        read.total,
        outcome,
        whom,
    ));

    if !outcome.is_complete() && !outcome.is_stored() {
        ui::warn(&format!(
            "the list is incomplete, so it cannot be compared against another one. {}",
            report::advice_of(outcome)
        ));
    }
}

fn summary_line(
    kind: ListKind,
    found: usize,
    kept: usize,
    total: usize,
    outcome: &ListOutcome,
    whom: Option<&Viewer>,
) -> String {
    let mut line = report::counted(found, kept, total, one_of(kind), &kind.to_string());
    if let Some(whom) = whom {
        line.push_str(&format!(" as {}", whom.label()));
    }

    if outcome.is_stored() {
        line.push_str(&format!(
            " - list stored on {}",
            snob_engine::foundations::sentences::stored_on(outcome.taken_at)
        ));
        line.push_str(&report::spent(outcome.requests));
    } else {
        line.push_str(&format!(
            " - {}",
            report::count(outcome.requests, "request")
        ));
        if let Some(why) = report::why_short(outcome) {
            line.push_str(&format!(" - INCOMPLETE: {why}"));
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{ConsentArgs, ProgressArgs, WalkArgs};
    use crate::commands::common::Switched;
    use snob_core::Pk;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn app_as(server: &MockServer, pk: u64, name: &str) -> Box<Acting> {
        let session = snob_core::session::Session::from_sessionid(
            &format!("{pk}%3AAbCdEfGh%3A20"),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/138.0.0.0 Safari/537.36",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client = snob_engine::foundations::ig::IgClient::new(
            session,
            snob_engine::foundations::pace::Pacer::unlimited(),
        )
        .unwrap()
        .with_base_url(url::Url::parse(&server.uri()).unwrap());
        Box::new(
            Acting::for_test_in_memory(
                client,
                Viewer {
                    pk: Pk::new(pk),
                    username: Some(name.to_string()),
                },
            )
            .unwrap(),
        )
    }

    #[tokio::test]
    async fn yes_walks_the_same_list_as_the_account_picked() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/users/web_profile_info/"))
            .and(query_param("username", "me"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"data":{"user":{"id":"42","username":"me",
                    "edge_followed_by":{"count":2},"edge_follow":{"count":0}}}}"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/42/followers/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"users":[{"pk":1,"username":"anna"},{"pk":2,"username":"bob"}]}"#,
            ))
            .mount(&server)
            .await;

        let args = ListArgs {
            target: None,
            filter: Default::default(),
            output: Default::default(),
            limit: None,
            browse: Default::default(),
            walk: WalkArgs {
                progress: ProgressArgs { no_progress: true },
                consent: ConsentArgs { yes: true },
                ..WalkArgs::default()
            },
            agent: Default::default(),
            background: false,
        };
        let filter = Filter::default();
        let mut me = app_as(&server, 42, "me");
        let shown = read(
            &mut me,
            &engine::ListQuery::from(&args),
            ListAsk::Followers,
            &filter,
            None,
        )
        .await
        .unwrap();
        assert_eq!(shown.read.name.as_deref(), Some("me"));
        assert_eq!(walked(&shown), [(ListKind::Followers, 2)]);
        let profile_asks = async || {
            server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .filter(|r| r.url.path() == "/api/v1/users/web_profile_info/")
                .count()
        };
        let asked_as_me = profile_asks().await;

        let work = Viewer {
            pk: Pk::new(43),
            username: Some("work".to_string()),
        };
        let mut script =
            vec![Browsed::SwitchTo(work.clone()), Browsed::Done(Outcome::Ok)].into_iter();
        let mut drawn = Vec::new();
        let mut as_work = Some(app_as(&server, 43, "work"));
        let code = common::switching(
            (me, shown),
            async |(app, shown): &mut (Box<Acting>, Shown), _note: String| {
                drawn.push((
                    app.viewer().label(),
                    shown.read.subject.clone(),
                    shown.read.accounts.len(),
                    shown.read.base.outcome.account_pk,
                ));
                Ok(script.next().expect("drawn once too often"))
            },
            async |(_, shown): &(Box<Acting>, Shown), to: Viewer| {
                assert_eq!(to, work);
                let mut app = as_work.take().expect("switched once too often");
                let name = shown.read.name.clone().unwrap();
                let again = again_as(&args, name);
                let shown = read(&mut app, &again, ListAsk::Followers, &filter, None).await?;
                Ok(Switched::To((app, shown)))
            },
            |_: &(Box<Acting>, Shown), _| {},
        )
        .await
        .unwrap();

        assert_eq!(code, Outcome::Ok);
        assert_eq!(
            drawn,
            [
                ("@me".to_string(), "@me".to_string(), 2, Pk::new(42)),
                ("@work".to_string(), "@me".to_string(), 2, Pk::new(42)),
            ]
        );
        assert!(profile_asks().await > asked_as_me);
    }
}
