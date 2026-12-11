//! `mcp_grant_change`: the person's answer to a client asking to reach
//! `snob mcp --listen --oauth`, and the end of a grant given.
//!
//! **This is the only way a client is allowed**, and no agent is offered it:
//! the consent page a client opens is reachable by anybody, so it shows a
//! code and holds no button, and the code is taken here, on this computer
//! (`agents::mcp_server::oauth`), from the command line or the app. A front
//! asks the person with what `mcp_grants` says of the client, the host its
//! authorization code is sent to above all, before it sends
//! [`Request::Approve`] with the code they typed, or, from a list of the
//! requests, [`Request::AllowAsking`] with that request's id **and the code
//! they typed**: a request is never allowed by being picked.

use serde::Serialize;
use snob_core::doc::mcp::McpGrantChanged;
use snob_core::outcome::Outcome;

use crate::agents::mcp_server::oauth::Oauth;
use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::foundations::exit::ExitError;

pub struct GrantChange;

/// What is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    /// The client asking under this page code is allowed.
    Approve { code: String },
    /// The client asking under this page code is refused.
    Deny { code: String },
    /// The request named `id` is allowed, if `code` is the one its page
    /// shows.
    AllowAsking { id: String, code: String },
    /// The request named `id` is refused: no code is needed to turn a
    /// stranger's down.
    DenyAsking { id: String },
    /// The grant with this id ends: its tokens stop working at once.
    Revoke { id: String },
    /// Every grant ends.
    RevokeAll,
}

impl UseCase for GrantChange {
    const SPEC: Spec = Spec {
        name: "mcp_grant_change",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::No(super::NOT_IN_THE_APP),
        },
    };
    type Request = Request;
    type Out = McpGrantChanged;

    fn run(cx: Cx, request: Request) -> Run<McpGrantChanged> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            let oauth = Oauth::at(engine.paths());
            let now = snob_core::clock::now_ms();
            let mut changed = McpGrantChanged {
                approved: None,
                denied: None,
                revoked: Vec::new(),
                now: Default::default(),
            };
            match request {
                Request::Approve { code } => {
                    changed.approved = Some(oauth.answer(&code, true, now)?.ok_or_else(nobody)?);
                }
                Request::Deny { code } => {
                    changed.denied = Some(oauth.answer(&code, false, now)?.ok_or_else(nobody)?);
                }
                Request::AllowAsking { id, code } => {
                    let allowed = oauth.answer_asking(&id, Some(&code), true, now)?;
                    changed.approved = Some(allowed.ok_or_else(not_its_code)?);
                }
                Request::DenyAsking { id } => {
                    let refused = oauth.answer_asking(&id, None, false, now)?;
                    changed.denied = Some(refused.ok_or_else(nobody)?);
                }
                Request::Revoke { id } => {
                    changed.revoked = oauth.revoke(Some(&id), now)?;
                    if changed.revoked.is_empty() {
                        return Err(ExitError::new(
                            Outcome::Error,
                            format!("there is no grant \"{id}\""),
                        )
                        .with_hint("\"snob mcp grants\" lists them")
                        .into());
                    }
                }
                Request::RevokeAll => changed.revoked = oauth.revoke(None, now)?,
            }
            changed.now = oauth.told(now)?;
            Ok(changed)
        })
    }
}

/// No client is asking under the code given.
fn nobody() -> ExitError {
    ExitError::new(Outcome::Error, "no client is asking under that code").with_hint(
        "a code lasts ten minutes and is answered once; \"snob mcp grants\" lists the clients \
         asking now",
    )
}

/// The code typed is not the one the request's page shows, or the request
/// ended.
fn not_its_code() -> ExitError {
    ExitError::new(
        Outcome::Error,
        "that is not the code this request's page shows, or the request ended",
    )
    .with_hint(
        "type the code the page your agent opened shows; a code lasts ten minutes and is \
         answered once",
    )
}

#[cfg(test)]
mod tests {
    use snob_core::doc::mcp::AgentKind;

    use super::*;
    use crate::agents::mcp_server::oauth::{Ask, Page, Redirect};
    use crate::api::mcp::Grants;
    use crate::api::{Call, Who};
    use crate::engine::{Engine, EngineConfig, Layout, Transport};
    use crate::local::secrets::SecretStore;
    use crate::store::paths::AppPaths;

    /// A client asking is listed, allowed under its code alone, listed as a
    /// grant once it has its tokens, and revoked by its id.
    #[tokio::test]
    async fn a_client_is_allowed_listed_and_revoked() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-mcp-grants-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;
        let change = |request| engine.run::<GrantChange>(Call::quiet(Who::Nobody), request);
        let list = |code: Option<&str>| {
            let request = crate::api::mcp::grants::Request {
                code: code.map(str::to_string),
            };
            engine.run::<Grants>(Call::quiet(Who::Nobody), request)
        };

        let oauth = Oauth::at(&paths);
        let now = snob_core::clock::now_ms();
        let to = "https://grok.com/connectors-oauth-exchange-code/";
        let asked = oauth
            .ask(
                &Ask {
                    client_id: "snob_dc_x",
                    document: None,
                    redirect: &Redirect::parse(to).unwrap(),
                    state: None,
                    challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
                },
                now,
            )
            .unwrap();
        assert!(list(Some("ZZZZ-ZZZZ")).await.unwrap().asking.is_empty());
        let listed = list(Some(&asked.code)).await.unwrap();
        assert_eq!(listed.asking.len(), 1);
        assert_eq!(listed.asking[0].agent, AgentKind::Grok);
        assert_eq!(listed.asking[0].sends_to, "grok.com");

        let wrong = change(Request::Approve {
            code: "ZZZZ-ZZZZ".into(),
        });
        assert!(wrong.await.is_err(), "a code nobody asks under");
        let approved = change(Request::Approve {
            code: asked.code.clone(),
        })
        .await
        .unwrap();
        assert!(approved.approved.is_some_and(|client| client.approved));

        let Page::Allowed { code, .. } = oauth.page(asked.request.expose(), now).unwrap() else {
            panic!("allowed");
        };
        oauth
            .exchange(
                code.expose(),
                "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
                "snob_dc_x",
                Some(to),
                "https://snob.example.com/mcp",
                now,
            )
            .ok()
            .unwrap();
        let listed = list(None).await.unwrap();
        assert!(listed.asking.is_empty());
        let id = listed.grants[0].id.clone();

        assert!(
            change(Request::Revoke {
                id: "nobody".into()
            })
            .await
            .is_err()
        );
        let revoked = change(Request::Revoke { id }).await.unwrap();
        assert_eq!(revoked.revoked.len(), 1);
        assert!(revoked.now.grants.is_empty());
        assert!(change(Request::RevokeAll).await.unwrap().revoked.is_empty());
    }

    /// From a list: a request is allowed by its id with its page's code
    /// alone, and refused by its id with none.
    #[tokio::test]
    async fn a_request_listed_is_allowed_with_its_code_and_refused_without() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-mcp-asking-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            layout: Layout::LeaveAsIs,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;
        let change = |request| engine.run::<GrantChange>(Call::quiet(Who::Nobody), request);
        let oauth = Oauth::at(&paths);
        let now = snob_core::clock::now_ms();
        let ask = |to: &str| {
            oauth
                .ask(
                    &Ask {
                        client_id: "snob_dc_x",
                        document: None,
                        redirect: &Redirect::parse(to).unwrap(),
                        state: None,
                        challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
                    },
                    now,
                )
                .unwrap()
        };
        let mine = ask("https://claude.ai/api/mcp/auth_callback");
        let theirs = ask("https://evil.example/cb");
        let listed = engine
            .run::<Grants>(Call::quiet(Who::Nobody), Default::default())
            .await
            .unwrap();
        assert_eq!(listed.asking.len(), 2);

        let wrong = change(Request::AllowAsking {
            id: mine.told.id.clone(),
            code: theirs.code.clone(),
        });
        assert!(wrong.await.is_err(), "another request's code");
        let allowed = change(Request::AllowAsking {
            id: mine.told.id.clone(),
            code: mine.code.clone(),
        })
        .await
        .unwrap();
        assert_eq!(
            allowed.approved.map(|asked| asked.agent),
            Some(AgentKind::Claude)
        );
        let refused = change(Request::DenyAsking {
            id: theirs.told.id.clone(),
        })
        .await
        .unwrap();
        assert!(refused.denied.is_some_and(|asked| !asked.approved));
        assert!(refused.now.asking.iter().all(|asked| asked.approved));
    }
}
