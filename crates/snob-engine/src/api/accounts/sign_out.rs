use serde::Serialize;
use snob_core::doc::sign_out::SignedOut;

use crate::accounts::logout::{self, Leaving, Who};
use crate::api::{
    About, Ahead, AskAt, Before, By, Cx, Failure, Fronts, Question, Run, Sends, Spec, UseCase,
    WhenHeld,
};

pub struct SignOut;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub leaving: Leaving,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
}

fn question(leaving: &Leaving) -> Question {
    let (text, about) = match leaving {
        Leaving::One(name) => (
            format!(
                "Sign the account {} out of snob on this computer? Its stored session and \
                 browser profile are deleted and its running walks stopped; it stays signed \
                 out until you sign in again.",
                name.as_deref().unwrap_or("in use")
            ),
            About::SignOut,
        ),
        Leaving::All => (
            "Sign every account out of snob on this computer? Their stored sessions and \
             browser profiles are deleted and their running walks stopped; they stay signed \
             out until you sign in again."
                .to_string(),
            About::Accounts,
        ),
    };
    Question {
        text,
        warning: None,
        about,
    }
}

fn pks(pks: &[snob_core::Pk]) -> String {
    pks.iter()
        .map(|pk| pk.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn nothing_allowed(left: Vec<snob_core::Pk>) -> SignedOut {
    SignedOut {
        accounts: Vec::new(),
        every_profile: false,
        had_session: false,
        profiles_deleted: false,
        jobs_stopped: 0,
        jobs_settled: true,
        text: SignedOut::NOTHING_ALLOWED.to_string(),
        left_alone: Vec::new(),
    }
    .leaving_alone(left)
}

fn would_leave(engine: &crate::Engine, who: &Who, left: Vec<snob_core::Pk>) -> SignedOut {
    let paths = engine.paths();
    let registry = crate::store::registry::Registry::load(paths).ok();
    let labels: Vec<String> = who
        .leaving
        .iter()
        .map(|pk| {
            let username = registry
                .as_ref()
                .and_then(|registry| registry.get(*pk))
                .map(|registered| registered.username.as_str());
            crate::foundations::sentences::label(*pk, username)
        })
        .collect();
    let had_session = who.leaving.iter().any(|pk| {
        matches!(
            engine
                .secrets()
                .session_of(&paths.account(*pk))
                .load_located(),
            Ok(Some(_))
        )
    });
    SignedOut {
        accounts: who.leaving.clone(),
        every_profile: who.sweep,
        had_session,
        profiles_deleted: false,
        jobs_stopped: 0,
        jobs_settled: true,
        text: SignedOut::would(&labels),
        left_alone: Vec::new(),
    }
    .leaving_alone(left)
}

fn who_leaves(
    paths: &crate::store::paths::AppPaths,
    viewer: Option<&crate::api::Viewer>,
    leaving: &Leaving,
    by: By,
) -> anyhow::Result<(Who, Vec<snob_core::Pk>)> {
    let mut who = leaving.who(paths, viewer)?;
    let mut left = Vec::new();
    if by == By::Agent && *leaving == Leaving::All {
        let (reached, hidden) = crate::agents::mcp_server::split_for_agent(paths);
        if !hidden.is_empty() {
            who.leaving = reached;
            who.sweep = false;
            left = hidden;
        }
    }
    Ok((who, left))
}

impl UseCase for SignOut {
    const SPEC: Spec = Spec {
        name: "logout",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = SignedOut;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<SignedOut>, Failure> {
        let (who, left) = who_leaves(
            before.engine().paths(),
            before.viewer(),
            &request.leaving,
            before.by(),
        )?;
        if !left.is_empty() && who.leaving.is_empty() {
            return Ok(Ahead::Settled(nothing_allowed(left)));
        }
        if request.dry_run {
            return Ok(Ahead::Settled(would_leave(before.engine(), &who, left)));
        }
        let mut question = question(&request.leaving);
        if !left.is_empty() {
            question.text = format!(
                "Sign the accounts agents may use ({}) out of snob on this computer? The \
                 other accounts ({}) are left alone, since the person has not allowed agents \
                 to use them. Their stored sessions and browser profiles are deleted and \
                 their running walks stopped; they stay signed out until you sign in again.",
                pks(&who.leaving),
                pks(&left)
            );
        }
        Ok(Ahead::Ask {
            question,
            at: AskAt::OfAnAgent,
        })
    }

    fn run(cx: Cx, request: Request) -> Run<SignedOut> {
        Box::pin(async move {
            let engine = cx.engine();
            let (who, left) = who_leaves(engine.paths(), cx.viewer(), &request.leaving, cx.by())?;
            if !left.is_empty() && who.leaving.is_empty() {
                return Ok(nothing_allowed(left));
            }
            let done =
                logout::leave(engine.secrets(), engine.paths(), &who, cx.by() == By::Agent).await?;
            Ok(done.leaving_alone(left))
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::doc::error::Reason;
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{By, Call, Engine, Who};
    use crate::engine::{EngineConfig, Layout, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;

    const ME: Pk = Pk::new(42);
    const OTHER: Pk = Pk::new(43);

    async fn sandbox(
        name: &str,
        registered: bool,
    ) -> (tempfile::TempDir, Engine, AppPaths, SecretStore) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-sign-out-{name}-{}",
            std::process::id()
        ));
        for (pk, id) in [(ME, "42%3Aabc%3A1"), (OTHER, "43%3Aabc%3A1")] {
            let account = paths.account(pk);
            let session = Session::from_sessionid(id, "Mozilla/5.0", SessionOrigin::Paste).unwrap();
            account.admit_session(session.created_at).unwrap();
            secrets.session_of(&account).save(&session).unwrap();
        }
        if registered {
            Registry::update(&paths, |registry| {
                registry.upsert(ME, "me", Epoch::new(1));
                registry.upsert(OTHER, "other", Epoch::new(2));
                registry.active = Some(ME);
            })
            .unwrap();
        }
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths.clone(), secrets.clone())
        })
        .await
        .unwrap()
        .engine;
        (tmp, engine, paths, secrets)
    }

    type Decided = Result<(), Option<Reason>>;

    fn decided(engine: &Engine, who: Who, name: &str) -> Decided {
        let call = Call {
            by: By::Agent,
            ..Call::quiet(who)
        };
        let request = Request {
            leaving: Leaving::One(Some(name.to_string())),
            dry_run: false,
        };
        match engine.ahead::<SignOut>(&call, &request) {
            Ok(Ahead::Ask {
                at: AskAt::OfAnAgent,
                ..
            }) => Ok(()),
            Ok(_) => panic!("{name}: a sign-out is asked, or refused"),
            Err(failure) => Err(failure.reason()),
        }
    }

    #[tokio::test]
    async fn the_sign_out_rule_table() {
        let not_this = Err(Some(Reason::NotThisAccount));
        let nobody = Err(Some(Reason::NoSuchAccount));
        let (_tmp, engine, _, _) = sandbox("table", true).await;
        let pinned = || Who::given(Some("me"));
        let any = |name: &str| Who::given(Some(name));
        let rows: [(&str, Who, &str, Decided); 18] = [
            ("pinned, own", pinned(), "me", Ok(())),
            ("pinned, by pk", pinned(), "42", Ok(())),
            ("pinned, by username", pinned(), "@me", Ok(())),
            ("pinned, other", pinned(), "other", not_this),
            ("pinned, other by pk", pinned(), "43", not_this),
            ("pinned, unknown", pinned(), "ghost", nobody),
            ("any, own", any("me"), "me", Ok(())),
            ("any, other", any("other"), "other", Ok(())),
            ("any, by pk", any("43"), "43", Ok(())),
            ("any, unknown", any("ghost"), "ghost", nobody),
            ("default, own", Who::Active, "me", Ok(())),
            ("default, by pk", Who::Active, "42", Ok(())),
            ("default, other", Who::Active, "other", not_this),
            ("default, other by pk", Who::Active, "43", not_this),
            ("default, unknown", Who::Active, "ghost", nobody),
            ("app, own", Who::Pk(ME), "42", Ok(())),
            ("app, other", Who::Pk(ME), "43", not_this),
            ("app, unknown", Who::Pk(ME), "44", nobody),
        ];
        for (row, who, name, expected) in rows {
            assert_eq!(decided(&engine, who, name), expected, "{row}");
        }

        let (_tmp, engine, paths, _) = sandbox("table-empty", false).await;
        for (row, who) in [
            ("pinned, empty registry", pinned()),
            ("any, empty registry", any("me")),
            ("default, empty registry", Who::Active),
            ("app, empty registry", Who::Pk(ME)),
        ] {
            assert_eq!(decided(&engine, who, "me"), nobody, "{row}");
        }
        for pk in [ME, OTHER] {
            assert!(paths.account(pk).anybody_signed_in(), "nothing went");
        }
    }

    #[tokio::test]
    async fn a_dry_run_says_who_would_be_signed_out_and_signs_nobody_out() {
        let (_tmp, engine, paths, _secrets) = sandbox("dry-run", true).await;
        for (leaving, accounts) in [
            (Leaving::One(None), vec![ME]),
            (Leaving::All, vec![ME, OTHER]),
        ] {
            let said = engine
                .run::<SignOut>(
                    Call::quiet(Who::Active),
                    Request {
                        leaving,
                        dry_run: true,
                    },
                )
                .await
                .unwrap();
            assert_eq!(said.accounts, accounts);
            assert!(said.had_session && !said.profiles_deleted);
            assert!(said.text.starts_with("Would sign out @me"), "{}", said.text);
            assert!(said.text.ends_with(SignedOut::DRY_RUN), "{}", said.text);
        }
        for pk in [ME, OTHER] {
            assert!(
                paths.account(pk).anybody_signed_in(),
                "a dry run signed {pk} out"
            );
        }
        let request = Request {
            leaving: Leaving::All,
            dry_run: true,
        };
        let call = Call {
            by: By::Agent,
            ..Call::quiet(Who::Active)
        };
        assert!(
            matches!(
                engine.ahead::<SignOut>(&call, &request),
                Ok(Ahead::Settled(_))
            ),
            "an agent's dry run is answered without a question"
        );
    }

    #[tokio::test]
    async fn a_person_signs_out_the_account_in_use_or_every_one() {
        let (_tmp, engine, paths, secrets) = sandbox("person", true).await;
        let signed_out = engine
            .run::<SignOut>(
                Call::quiet(Who::Active),
                Request {
                    leaving: Leaving::One(None),
                    dry_run: false,
                },
            )
            .await
            .unwrap();
        assert_eq!(signed_out.accounts, vec![ME]);
        assert!(signed_out.had_session && !signed_out.every_profile);
        assert!(
            secrets
                .session_of(&paths.account(ME))
                .load()
                .unwrap()
                .is_none()
        );
        assert!(
            secrets
                .session_of(&paths.account(OTHER))
                .load()
                .unwrap()
                .is_some()
        );
        assert!(signed_out.jobs_settled);
        assert_eq!(signed_out.text, "Session deleted.");

        let every = engine
            .run::<SignOut>(
                Call::quiet(Who::Nobody),
                Request {
                    leaving: Leaving::All,
                    dry_run: false,
                },
            )
            .await
            .unwrap();
        assert!(every.every_profile && every.had_session);
        assert!(
            secrets
                .session_of(&paths.account(OTHER))
                .load()
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_sign_out_by_pk_with_no_list_of_accounts_signs_nobody_out() {
        let (_tmp, engine, paths, secrets) = sandbox("unlisted", false).await;
        let refused = engine
            .run::<SignOut>(
                Call::quiet(Who::Pk(ME)),
                Request {
                    leaving: Leaving::One(Some(ME.to_string())),
                    dry_run: false,
                },
            )
            .await
            .expect_err("nobody named here");
        assert_eq!(refused.reason(), Some(Reason::NoSuchAccount));
        for pk in [ME, OTHER] {
            let account = paths.account(pk);
            assert!(account.anybody_signed_in(), "{pk} still signed in here");
            assert!(secrets.session_of(&account).load().unwrap().is_some());
        }
    }

    #[tokio::test]
    async fn an_agents_sign_out_needs_a_yes() {
        let (_tmp, engine, paths, _) = sandbox("agent", true).await;
        let refused = engine
            .run::<SignOut>(
                Call {
                    by: By::Agent,
                    ..Call::quiet(Who::Active)
                },
                Request {
                    leaving: Leaving::One(Some("me".into())),
                    dry_run: false,
                },
            )
            .await
            .expect_err("no yes, no sign-out");
        assert_eq!(refused.reason(), Some(Reason::ConsentRequired));
        assert!(paths.account(ME).anybody_signed_in());
    }

    #[tokio::test]
    async fn an_agents_sign_out_of_every_account_leaves_the_hidden_alone() {
        let (_tmp, engine, paths, secrets) = sandbox("agent-all", true).await;
        crate::agents::mcp_server::keep(
            &paths,
            &crate::agents::mcp_server::Stored {
                hidden_accounts: vec![OTHER],
                ..Default::default()
            },
        )
        .unwrap();
        let by_agent = || {
            Call {
                by: By::Agent,
                ..Call::quiet(Who::Active)
            }
            .with_yes(crate::api::Yes::Person)
        };
        let done = engine
            .run::<SignOut>(
                by_agent(),
                Request {
                    leaving: Leaving::All,
                    dry_run: false,
                },
            )
            .await
            .unwrap();
        assert_eq!(done.accounts, vec![ME]);
        assert_eq!(done.left_alone, vec![OTHER]);
        assert!(!done.every_profile);
        assert!(done.text.contains("Left alone (43)"), "{}", done.text);
        assert!(done.text.contains("--expose-account"), "{}", done.text);
        assert!(!paths.account(ME).anybody_signed_in());
        assert!(paths.account(OTHER).anybody_signed_in());
        assert!(
            secrets
                .session_of(&paths.account(OTHER))
                .load()
                .unwrap()
                .is_some()
        );

        crate::agents::mcp_server::keep(
            &paths,
            &crate::agents::mcp_server::Stored {
                hidden_accounts: vec![ME, OTHER],
                ..Default::default()
            },
        )
        .unwrap();
        let nothing = engine
            .run::<SignOut>(
                by_agent(),
                Request {
                    leaving: Leaving::All,
                    dry_run: false,
                },
            )
            .await
            .unwrap();
        assert!(nothing.accounts.is_empty());
        assert_eq!(nothing.left_alone, vec![ME, OTHER]);
        assert!(nothing.text.starts_with(SignedOut::NOTHING_ALLOWED));
        assert!(paths.account(OTHER).anybody_signed_in());
    }
}
