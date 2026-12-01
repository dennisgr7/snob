//! `snob followers` and `snob following`, and for `sets`, the three
//! crossings: a list read by the engine's use case (`api::lists::List`, or
//! `api::lists::StoredList` with `--offline`), printed here, or the list a
//! terminal browses.

use anyhow::Result;
use snob_core::doc::lists::ListAsk;
use snob_core::filters::Filter;
use snob_core::model::ListKind;
use snob_engine::actions::lists::{self as engine, ListOutcome, Read};
use snob_engine::api::{self, Call, Document as _};
use snob_engine::foundations::exit::ExitCode;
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
) -> Result<ExitCode> {
    listed(args, store, paths, ListAsk::from(kind), print_summary).await
}

/// What a list command shows of what it read: the accounts cut to
/// `--limit`, and how many the filter had left.
pub(crate) struct Shown {
    /// As the engine read it, its accounts cut to the cap.
    pub read: Read,
    /// After the filter, before the cap.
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

/// What a list command says of itself once it is done, naming the account
/// it was read as when the view showed it as more than one.
pub(crate) type Summary = fn(&Shown, Option<&Viewer>);

/// One of the five list commands: its dry run, its use case and its
/// listing, or with a person watching, the list to browse.
pub(crate) async fn listed(
    args: ListArgs,
    store: SecretStore,
    paths: &AccountPaths,
    ask: ListAsk,
    summary: Summary,
) -> Result<ExitCode> {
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

    // The browser instead of the listing: the default at a terminal, the
    // decision made above. A run an agent's yes started is never browsed.
    if browses && args.agent.confirmed_via.is_none() {
        return view(args, store, paths, ask, filter, destination, summary).await;
    }

    let call = Call {
        who: crate::front::who(),
        front: crate::front::front(common::shows_progress(&args.walk)),
        yes: common::yes(&args.walk, &args.agent, paths.pk()),
        by: crate::front::by(),
    };
    let engine = crate::front::engine();
    let read = if args.walk.offline {
        let request = api::lists::stored_list::Request {
            ask,
            target: args.target.clone(),
            filter,
            is: None,
        };
        engine.run::<api::lists::StoredList>(call, request).await
    } else {
        let request = api::lists::list::Request {
            ask,
            walk: common::walk_of(&args.target, &args.walk),
            filter,
            is: None,
        };
        engine.run::<api::lists::List>(call, request).await
    }
    .map_err(|failure| common::in_a_walks_words(failure, args.target.as_deref()))?;

    let shown = Shown::cut(read, args.limit);
    destination.write(&shown.read.accounts)?;
    summary(&shown, None);
    // Decided by what stopped the base list alone: a plain list is the one
    // place a partial answer is still worth having, since every account in
    // it really is in the list, only some are missing.
    Ok(shown.read.outcome())
}

/// The list as a view reads it: with its account kept open for what its
/// keys start, walking again as another account included.
async fn view(
    args: ListArgs,
    store: SecretStore,
    paths: &AccountPaths,
    ask: ListAsk,
    filter: Filter,
    destination: common::Destination,
    summary: Summary,
) -> Result<ExitCode> {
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

/// Reads what `query` asks for as `app`, and narrows it.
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

/// The lists `shown` read, each with how many accounts it held, in the
/// order they are walked: what walking them again costs is counted from.
fn walked(shown: &Shown) -> Vec<(ListKind, usize)> {
    let read = &shown.read;
    read.against
        .iter()
        .chain([&read.base])
        .map(|list| (list.kind, list.len))
        .collect()
}

/// The list in the browser, as the account the command runs as and then as each
/// account it is walked again as.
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
) -> Result<ExitCode> {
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
            // Leaving with Ctrl+C outranks what stopped the walk: it is the
            // freshest thing the user said.
            Ok(
                match ui::people::browse(app, &shelf, &rewalk, note).await? {
                    Browsed::Done(ExitCode::Interrupted) => Browsed::Done(ExitCode::Interrupted),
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

/// The same lists asked again by another account: of the account read,
/// named, since to the other one it is somebody else's.
fn again_as(args: &ListArgs, name: String) -> engine::ListQuery {
    engine::ListQuery {
        target: Some(name),
        ..engine::ListQuery::from(args)
    }
}

/// The singular of a list's name.
fn one_of(kind: ListKind) -> &'static str {
    match kind {
        ListKind::Followers => "follower",
        ListKind::Following => "account you follow",
    }
}

/// The closing line, naming the account it was walked as when the view
/// showed it as more than one.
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

/// The one line a list prints about itself.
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
        line.push_str(&format!(" - {}", report::requests(outcome.requests)));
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

    /// An app acting as `pk`, `name`, with a database of its own, asking the
    /// fake Instagram at `server`.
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

    /// Picking another account in the view and answering yes walks the same
    /// list, of the same account, as the account picked, and draws the view
    /// again as it.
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
            vec![Browsed::SwitchTo(work.clone()), Browsed::Done(ExitCode::Ok)].into_iter();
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

        assert_eq!(code, ExitCode::Ok);
        assert_eq!(
            drawn,
            [
                ("@me".to_string(), "@me".to_string(), 2, Pk::new(42)),
                ("@work".to_string(), "@me".to_string(), 2, Pk::new(42)),
            ]
        );
        // As @work the account is somebody else's, found by its name first.
        assert!(profile_asks().await > asked_as_me);
    }
}
