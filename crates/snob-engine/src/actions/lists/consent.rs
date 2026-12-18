//! Whether reading a list needs a yes, from files alone: the viewer's own
//! name, a consent recorded, a yes given ahead and `--offline` honored. A
//! cooldown is not part of it: the walk decides one before it asks (see
//! [`needed`]).

use anyhow::Result;
use snob_core::doc::lists::ListAsk;
use snob_core::model::ListKind;

use crate::actions::lists::{ListQuery, cooldown, target};
use crate::session::app::Viewer;
use crate::store::paths::AccountPaths;

/// What a walk needs before anything is sent ([`ahead`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ahead {
    /// Nothing: its own lists, or a cooldown that serves what is stored.
    Go,
    /// A yes to `question`: before the call when `now`, as an agent's walk
    /// past the day's accounts needs it; else at the walk's own point,
    /// where a person can be asked.
    Ask {
        question: String,
        now: bool,
        /// The lists are another account's.
        another: bool,
    },
}

/// What walking `kinds` for `query` as `viewer` needs before anything is
/// sent, from files alone, and the refusal of a walk a cooldown would
/// refuse. **A cooldown is decided first, as the walk decides it**: it
/// serves what is stored and asks nothing, or refuses
/// ([`cooldown::refused_if_held`]). Out of one, another account's lists
/// need a yes ([`needed`]), and an agent's walk past the day's accounts
/// (`--same-day`) one before the call. `asked` is the one list or crossing
/// the question names; `None` names a scan's two lists.
pub fn ahead(
    account: &AccountPaths,
    viewer: &Viewer,
    kinds: &[ListKind],
    query: &ListQuery,
    asked: Option<ListAsk>,
    agent: bool,
) -> Result<Ahead> {
    let now = snob_core::clock::now_ms();
    if !crate::store::db::rate_budget::ignoring_cooldowns() {
        let (_, budget) = crate::session::app::standing(account, now)?;
        if crate::session::app::held_in(&budget, account, now).is_some() {
            cooldown::refused_if_held(account, kinds, query, now)?;
            return Ok(Ahead::Go);
        }
    }
    let another = needed(viewer, query);
    let same_day = agent && !query.cache && query.over_budget.is_some();
    if another.is_none() && !same_day {
        return Ok(Ahead::Go);
    }
    Ok(Ahead::Ask {
        question: question(asked, another.as_deref(), same_day),
        now: same_day,
        another: another.is_some(),
    })
}

/// The question a walk is asked with ahead of its call, in snob's words
/// and the account's cleaned name alone: `whose` as [`needed`] names it,
/// `None` for the viewer's own lists.
pub fn question(asked: Option<ListAsk>, whose: Option<&str>, same_day: bool) -> String {
    let (lists, another) = match asked {
        Some(ask) => (format!("{} list", ask.as_str()), "list"),
        None => ("followers and following lists".to_string(), "lists"),
    };
    let past_the_day = if same_day {
        " It finishes today even past today's budget of accounts, rather than pausing until \
         the day makes room, which is riskier for the account."
    } else {
        ""
    };
    match whose {
        Some(whose) => format!(
            "Read {whose}'s {lists} from Instagram? Walking another account's {another} can \
             take many requests.{past_the_day}"
        ),
        None => format!("Read your {lists} from Instagram?{past_the_day}"),
    }
}

/// Whether walking `query` as `viewer` needs a yes, and the account as the
/// question names it (`@name`): the rule [`super::ask_consent_with`] asks
/// by, asked of nobody. Before anything is opened no consent is recorded yet.
///
/// **A cooldown is decided before the question and is the caller's to
/// check.** While the account is held, the walk serves another account's
/// stored list with its date (`cooldown::serve`) and asks nothing, even
/// where this says a yes is needed. So a front that asks ahead of a call,
/// or refuses one for want of a yes, first looks for a cooldown: the use
/// case opened under `WhenHeld::Serve` (`Acting::held`), or from files
/// `session::app::held_in` over `standing`, with
/// `cooldown::refused_if_held` saying whether it serves or refuses.
pub fn needed(viewer: &Viewer, query: &ListQuery) -> Option<String> {
    needed_given(viewer, None, query)
}

/// [`needed`] within a run that has already been told yes about the
/// account `consented` (`Acting::has_consent`): a crossing asks once for its
/// two lists. A cooldown is the caller's to check, as for [`needed`].
pub fn needed_given(viewer: &Viewer, consented: Option<&str>, query: &ListQuery) -> Option<String> {
    // `--offline` reads what this machine already holds: nothing to agree to.
    if query.cache {
        return None;
    }
    asked(
        viewer,
        |name| consented.is_some_and(|given| given.eq_ignore_ascii_case(name)),
        query,
    )
}

/// The rule [`super::ask_consent_with`] asks by, `--offline` being the
/// walk's to skip: `recorded` says whether the run was told yes about an
/// account, by its cleaned name.
pub(super) fn asked(
    viewer: &Viewer,
    recorded: impl Fn(&str) -> bool,
    query: &ListQuery,
) -> Option<String> {
    // No name is the viewer's own account.
    let typed = query.target.as_deref()?;
    let name = target::clean(typed);
    let own = viewer
        .username
        .as_deref()
        .is_some_and(|mine| mine.eq_ignore_ascii_case(name));
    if query.yes || recorded(name) || own {
        return None;
    }
    Some(target::label_for(viewer, Some(typed)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundations::exit;
    use crate::session::app::Acting;
    use snob_core::Pk;
    use snob_core::model::ListKind;
    use snob_core::outcome::Outcome;

    fn viewer() -> Viewer {
        Viewer {
            pk: Pk::new(42),
            username: Some("Me".into()),
        }
    }

    /// An app as `viewer`, with nobody to ask and a client that reaches
    /// `server`, where nothing is mounted: a request would fail the row.
    fn app(server: &wiremock::MockServer) -> Acting {
        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(url::Url::parse(&server.uri()).unwrap());
        Acting::for_test(
            client,
            crate::store::db::Store::in_memory().unwrap(),
            viewer(),
        )
    }

    /// Every row of the rule, out of a cooldown, asked of the predicate and
    /// of the walk's own question, with nobody there to answer: they agree
    /// on whether a yes is needed, the walk naming the account the
    /// predicate names, and neither sends anything. An `--offline` row is
    /// read by the walk itself, which refuses it for having nothing stored
    /// and not for want of a yes. A cooldown is
    /// `in_a_cooldown_the_walk_serves_another_accounts_list_unasked`.
    #[tokio::test]
    async fn consent_needed_agrees_with_ask_consent_with() {
        let query = |target: Option<&str>| ListQuery::walk(target.map(str::to_string));
        let rows: Vec<(&str, ListQuery, Option<&str>, bool)> = vec![
            ("your own account", query(None), None, false),
            ("your own name", query(Some("me")), None, false),
            (
                "your own name with an at sign",
                query(Some("@ME")),
                None,
                false,
            ),
            ("another name", query(Some("ghost")), None, true),
            (
                "another name with an at sign",
                query(Some("@ghost")),
                None,
                true,
            ),
            (
                "a consent recorded",
                query(Some("@ghost")),
                Some("Ghost"),
                false,
            ),
            (
                "a consent about another account",
                query(Some("bob")),
                Some("ghost"),
                true,
            ),
            (
                "a yes given ahead",
                query(Some("ghost")).consented(),
                None,
                false,
            ),
            (
                "offline",
                ListQuery::stored(Some("ghost".into())),
                None,
                false,
            ),
            (
                "offline with a yes",
                ListQuery::stored(Some("ghost".into())).consented(),
                None,
                false,
            ),
        ];
        let server = wiremock::MockServer::start().await;
        for (row, query, consented, needs) in rows {
            let said = needed_given(&viewer(), consented, &query);
            assert_eq!(said.is_some(), needs, "{row}: the predicate");
            if consented.is_none() {
                assert_eq!(needed(&viewer(), &query), said, "{row}: files alone");
            }

            let mut app = app(&server);
            if let Some(given) = consented {
                app.record_consent(given);
            }
            let asked = if query.cache {
                let read = super::super::list(&mut app, &query, ListKind::Followers).await;
                let refused = read.expect_err("nothing of ghost's is stored");
                let why = refused
                    .downcast_ref::<exit::ExitError>()
                    .map(|e| e.reason());
                assert_eq!(why, Some(Some("nothing_stored")), "{row}: {refused}");
                Ok(())
            } else {
                super::super::ask_consent_with(&mut app, &query, false).await
            };
            match (&said, asked) {
                (None, Ok(())) => {}
                (Some(shown), Err(refused)) => {
                    assert_eq!(
                        exit::from_chain(&refused),
                        Some(Outcome::Interrupted),
                        "{row}"
                    );
                    assert!(
                        refused.to_string().contains(shown.as_str()),
                        "{row}: the walk names {shown}: {refused}"
                    );
                }
                (said, asked) => panic!("{row}: the predicate says {said:?}, the walk {asked:?}"),
            }
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// In a cooldown the walk serves another account's stored list with its
    /// date and asks nobody, although the predicate, which knows no
    /// cooldown, says a yes would be needed; what tells the caller so,
    /// from files, is the cooldown and that its stored list is served.
    #[tokio::test]
    async fn in_a_cooldown_the_walk_serves_another_accounts_list_unasked() {
        use crate::actions::lists::{Provenance, tests::Sandboxed};
        use snob_core::model::{StopReason, User};
        let sandbox = Sandboxed::new("consent-in-a-cooldown");
        let ghost = Pk::new(7);
        let members = [User::named(Pk::new(8), "someone")];
        {
            let mut app = sandbox.open(crate::foundations::host::Front::quiet().progress);
            crate::fixtures::seed_snapshot(
                &mut app,
                &crate::fixtures::SnapshotSeed {
                    account: ghost,
                    is_self: false,
                    kind: ListKind::Followers,
                    declared: Some(1),
                    members: &members,
                    cursor: None,
                    reason: StopReason::Completed,
                },
            )
            .unwrap();
            crate::fixtures::upsert_user(&app, &User::named(ghost, "ghost")).unwrap();
        }
        crate::session::budget::start_cooldown_for_test(
            &sandbox.account,
            "rate_limit",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();

        let query = ListQuery::walk(Some("ghost".into()));
        assert_eq!(needed(&viewer(), &query).as_deref(), Some("@ghost"));

        let now = snob_core::clock::now_ms();
        let (_, budget) = crate::session::app::standing(&sandbox.account, now).unwrap();
        assert!(crate::session::app::held_in(&budget, &sandbox.account, now).is_some());
        super::super::cooldown::refused_if_held(
            &sandbox.account,
            &[ListKind::Followers],
            &query,
            now,
        )
        .expect("the stored list is served");

        let mut app = sandbox.open(crate::foundations::host::Front::quiet().progress);
        assert!(!app.can_ask(), "nobody is there to say yes");
        let (users, outcome) = super::super::list(&mut app, &query, ListKind::Followers)
            .await
            .expect("served unasked");
        assert_eq!(users.len(), 1);
        assert_eq!(outcome.provenance, Provenance::Cooldown);
    }

    /// The account is named as the walk's question names it: cleaned of
    /// its at sign and of what a terminal would obey.
    /// What a walk needs ahead of its call: nothing for the account's own
    /// lists or for what is stored, a yes at the walk's own point for
    /// another account's, and for an agent's walk past the day's accounts
    /// a yes before the call. In a cooldown nobody is asked: the walk
    /// serves what is stored, or is refused when nothing is.
    #[test]
    fn a_walk_is_asked_about_ahead_exactly_when_the_walk_would_ask() {
        use crate::actions::lists::tests::Sandboxed;
        let sandbox = Sandboxed::new("consent-ahead");
        let kinds = [ListKind::Followers];
        let decided = |query: &ListQuery, agent: bool| {
            ahead(
                &sandbox.account,
                &viewer(),
                &kinds,
                query,
                Some(ListAsk::Followers),
                agent,
            )
        };
        let own = ListQuery::walk(None);
        let theirs = ListQuery::walk(Some("@ghost".into()));
        for agent in [false, true] {
            assert_eq!(decided(&own, agent).unwrap(), Ahead::Go);
            assert_eq!(
                decided(&theirs, agent).unwrap(),
                Ahead::Ask {
                    question: "Read @ghost's followers list from Instagram? Walking another \
                               account's list can take many requests."
                        .into(),
                    now: false,
                    another: true,
                }
            );
            assert_eq!(
                decided(&theirs.clone().consented(), agent).unwrap(),
                Ahead::Go
            );
            assert_eq!(
                decided(&ListQuery::stored(Some("ghost".into())), agent).unwrap(),
                Ahead::Go
            );
        }
        // Past the day's accounts: a person said so with the flag, an agent
        // is asked before the call, for its own list too.
        let past = own.clone().same_day(true);
        assert_eq!(decided(&past, false).unwrap(), Ahead::Go);
        let Ahead::Ask {
            question,
            now,
            another,
        } = decided(&past, true).unwrap()
        else {
            panic!("an agent's walk past the day's accounts was not asked about");
        };
        assert!(
            question.starts_with("Read your followers list from Instagram?"),
            "{question}"
        );
        assert!(question.contains("past today's budget"), "{question}");
        assert!(now && !another);
        assert_eq!(
            question_of_a_scan(),
            "Read @ghost's followers and following lists from Instagram? Walking another \
             account's lists can take many requests."
        );

        crate::session::budget::start_cooldown_for_test(
            &sandbox.account,
            "rate_limit",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        for query in [&own, &theirs, &past] {
            let refused = decided(query, true).expect_err("nothing is stored to serve");
            assert_eq!(
                crate::foundations::exit::exit_code_for(&refused),
                snob_core::outcome::Outcome::RateLimited
            );
        }
    }

    fn question_of_a_scan() -> String {
        question(None, Some("@ghost"), false)
    }

    #[test]
    fn the_account_is_named_as_the_question_names_it() {
        let query = ListQuery::walk(Some(format!("@gh{}ost", '\x1b')));
        assert_eq!(needed(&viewer(), &query).as_deref(), Some("@ghost"));
    }
}
