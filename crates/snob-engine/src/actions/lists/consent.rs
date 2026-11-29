//! Whether reading a list needs a yes, from files alone: the viewer's own
//! name, a consent recorded, a yes given ahead and `--offline` honored. A
//! cooldown is not part of it: the walk decides one before it asks (see
//! [`needed`]).

use crate::actions::lists::{ListQuery, target};
use crate::runtime::app::Viewer;

/// Whether walking `query` as `viewer` needs a yes, and the account as the
/// question names it (`@name`): the rule [`super::ask_consent_with`] asks
/// by, asked of nobody. Before anything is opened no consent is recorded yet.
///
/// **A cooldown is decided before the question and is the caller's to
/// check.** While the account is held, the walk serves another account's
/// stored list with its date (`cooldown::serve`) and asks nothing, even
/// where this says a yes is needed. So a front that asks ahead of a call,
/// or refuses one for want of a yes, first looks for a cooldown: the use
/// case opened under `WhenHeld::Serve` (`App::held`), or from files
/// `runtime::app::held_in` over `standing`, with
/// `cooldown::refused_if_held` saying whether it serves or refuses.
pub fn needed(viewer: &Viewer, query: &ListQuery) -> Option<String> {
    needed_given(viewer, None, query)
}

/// [`needed`] within a run that has already been told yes about the
/// account `consented` (`App::has_consent`): a crossing asks once for its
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
    use crate::runtime::app::App;
    use crate::runtime::exit::{self, ExitCode};
    use snob_core::Pk;
    use snob_core::model::ListKind;

    fn viewer() -> Viewer {
        Viewer {
            pk: Pk::new(42),
            username: Some("Me".into()),
        }
    }

    /// An app as `viewer`, with nobody to ask and a client that reaches
    /// `server`, where nothing is mounted: a request would fail the row.
    fn app(server: &wiremock::MockServer) -> App {
        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(url::Url::parse(&server.uri()).unwrap());
        App::for_test(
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
                        Some(ExitCode::Interrupted),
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
            let mut app = sandbox.open(crate::runtime::host::Front::quiet().progress);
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
        crate::runtime::budget::start_cooldown_for_test(
            &sandbox.account,
            "rate_limit",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();

        let query = ListQuery::walk(Some("ghost".into()));
        assert_eq!(needed(&viewer(), &query).as_deref(), Some("@ghost"));

        let now = snob_core::clock::now_ms();
        let (_, budget) = crate::runtime::app::standing(&sandbox.account, now).unwrap();
        assert!(crate::runtime::app::held_in(&budget, &sandbox.account, now).is_some());
        super::super::cooldown::refused_if_held(
            &sandbox.account,
            &[ListKind::Followers],
            &query,
            now,
        )
        .expect("the stored list is served");

        let mut app = sandbox.open(crate::runtime::host::Front::quiet().progress);
        assert!(!app.can_ask(), "nobody is there to say yes");
        let (users, outcome) = super::super::list(&mut app, &query, ListKind::Followers)
            .await
            .expect("served unasked");
        assert_eq!(users.len(), 1);
        assert_eq!(outcome.provenance, Provenance::Cooldown);
    }

    /// The account is named as the walk's question names it: cleaned of
    /// its at sign and of what a terminal would obey.
    #[test]
    fn the_account_is_named_as_the_question_names_it() {
        let query = ListQuery::walk(Some(format!("@gh{}ost", '\x1b')));
        assert_eq!(needed(&viewer(), &query).as_deref(), Some("@ghost"));
    }
}
