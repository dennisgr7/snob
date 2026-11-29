//! Whether reading a list needs a yes, from files alone: the viewer's own
//! name, a consent recorded, a yes given ahead and `--offline` honored, so
//! every front asks exactly when the walk would.

use crate::actions::lists::{ListQuery, target};
use crate::runtime::app::Viewer;

/// Whether walking `query` as `viewer` needs a yes, and the account as the
/// question names it (`@name`): the rule [`super::ask_consent_with`] holds,
/// asked of nobody. Before anything is opened no consent is recorded yet,
/// so this is the question a front asks ahead of a call.
pub fn needed(viewer: &Viewer, query: &ListQuery) -> Option<String> {
    needed_given(viewer, None, query)
}

/// [`needed`] within a run that has already been told yes about the
/// account `consented` (`App::has_consent`): a crossing asks once for its
/// two lists.
pub fn needed_given(viewer: &Viewer, consented: Option<&str>, query: &ListQuery) -> Option<String> {
    // `--offline` reads what this machine already holds: nothing to agree to.
    if query.cache {
        return None;
    }
    // No name is the viewer's own account.
    let typed = query.target.as_deref()?;
    let name = target::clean(typed);
    let recorded = consented.is_some_and(|given| given.eq_ignore_ascii_case(name));
    let own = viewer
        .username
        .as_deref()
        .is_some_and(|mine| mine.eq_ignore_ascii_case(name));
    if query.yes || recorded || own {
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

    /// Every row of the rule, asked of the predicate and of the walk's own
    /// question, with nobody there to answer: they agree on whether a yes
    /// is needed, the walk naming the account the predicate names, and
    /// neither sends anything. `decide` asks only when the read is not
    /// `--offline`, which the walk's side of each row keeps.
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

    /// The account is named as the walk's question names it: cleaned of
    /// its at sign and of what a terminal would obey.
    #[test]
    fn the_account_is_named_as_the_question_names_it() {
        let query = ListQuery::walk(Some(format!("@gh{}ost", '\x1b')));
        assert_eq!(needed(&viewer(), &query).as_deref(), Some("@ghost"));
    }
}
