//! The authorization server asked over HTTP, in process, as its clients
//! ask it: what each sends is taken from its own documentation and requests
//! (the fixtures below), and the person's side is the store's own
//! `Oauth::answer`, which is what `snob mcp grants approve` runs.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicUsize, Ordering};

use snob_engine::agents::mcp_server::{Writes, key};
use snob_engine::api::CancelToken;
use tokio::net::TcpListener;

use super::super::{Front, Gate, Seen, config, connection};
use super::*;
use crate::args::ConfirmInChat;
use crate::{Server, Settings, child};

const PUBLIC: &str = "https://snob.example.com";
const RESOURCE: &str = "https://snob.example.com/mcp";
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
/// RFC 7636, appendix B.
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const GROK_CALLBACK: &str = "https://grok.com/connectors-oauth-exchange-code/";

/// grok.com's registration, as it sends it.
const GROK_REGISTRATION: &str = r#"{"client_name":"Grok","redirect_uris":["https://grok.com/connectors-oauth-exchange-code/"],"grant_types":["authorization_code","refresh_token"],"response_types":["code"],"token_endpoint_auth_method":"none"}"#;

/// Grok Bot's registration: its app's own scheme beside the web callbacks.
const GROK_BOT_REGISTRATION: &str = r#"{"client_name":"Grok Bot","redirect_uris":["cursor://anysphere.cursor-mcp/oauth/callback","https://www.cursor.com/agents/mcp/oauth/callback","https://www.cursor.com/bot/mcp/oauth/callback"],"grant_types":["authorization_code","refresh_token"],"response_types":["code"],"token_endpoint_auth_method":"none"}"#;

/// The documents the clients publish at their `client_id`.
const DOCUMENTS: [(&str, &str); 4] = [
    (
        "https://claude.ai/oauth/mcp-oauth-client-metadata",
        r#"{"client_id":"https://claude.ai/oauth/mcp-oauth-client-metadata","client_name":"Claude","client_uri":"https://claude.ai","redirect_uris":["https://claude.ai/api/mcp/auth_callback","https://claude.com/api/mcp/auth_callback"],"grant_types":["authorization_code","refresh_token"],"response_types":["code"],"token_endpoint_auth_method":"none"}"#,
    ),
    (
        "https://claude.ai/oauth/claude-code-client-metadata",
        r#"{"client_id":"https://claude.ai/oauth/claude-code-client-metadata","client_name":"Claude Code","redirect_uris":["http://localhost/callback","http://127.0.0.1/callback"],"grant_types":["authorization_code","refresh_token"],"response_types":["code"],"token_endpoint_auth_method":"none"}"#,
    ),
    (
        "https://chatgpt.com/oauth/client.json",
        r#"{"client_id":"https://chatgpt.com/oauth/client.json","client_name":"ChatGPT","client_uri":"https://chatgpt.com/","redirect_uris":["https://chatgpt.com/connector_platform_oauth_redirect"],"token_endpoint_auth_method":"private_key_jwt","token_endpoint_auth_methods_supported":["none","private_key_jwt"],"grant_types":["authorization_code","refresh_token"],"response_types":["code"],"jwks_uri":"https://chatgpt.com/oauth/jwks.json"}"#,
    ),
    (
        "https://chatgpt.com/oauth/codex/client.json",
        r#"{"client_id":"https://chatgpt.com/oauth/codex/client.json","client_name":"Codex","redirect_uris":["http://localhost:1455/auth/callback","http://127.0.0.1:1455/auth/callback"],"token_endpoint_auth_method":"none","grant_types":["authorization_code","refresh_token"],"response_types":["code"]}"#,
    ),
];

/// A server with `--oauth`, its key, and what a test asks it with.
struct Served {
    base: String,
    key: key::Key,
    store: Oauth,
    fetched: Arc<AtomicUsize>,
    http: reqwest::Client,
    _dir: tempfile::TempDir,
    _closing: CancelToken,
}

async fn served() -> Served {
    let dir = tempfile::tempdir().unwrap();
    let key = key::Key::generate().unwrap();
    let settings = Settings {
        writes: Writes::default(),
        downloads: None,
        any_account: false,
        naming: false,
        pinned: None,
        in_chat: None,
        writes_a_day: None,
        max_wait: None,
        card: false,
    };
    // No tool is called, so the binary is never started.
    let launch = child::Launch::new(std::path::PathBuf::from("snob"), Vec::new());
    let closing = CancelToken::default();
    let server = Server::new(
        crate::front::sandboxed(&dir.path().join("never-opened"), "snob".into()),
        launch,
        &settings,
        ConfirmInChat::Lists,
        closing.clone(),
    )
    .unwrap();
    let public = Url::parse(PUBLIC).unwrap();
    let fetched = Arc::new(AtomicUsize::new(0));
    let fetch: Fetch = {
        let fetched = Arc::clone(&fetched);
        Arc::new(move |address: Url| {
            fetched.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                DOCUMENTS
                    .iter()
                    .find(|(at, _)| *at == address.as_str())
                    .map(|(_, body)| (*body).to_string())
                    .ok_or("the client's metadata document could not be fetched")
            })
        })
    };
    let authorization = Authorization::new(dir.path(), &public, fetch);
    let front = Arc::new(
        Front::new(
            server,
            Gate::new(&key).unwrap(),
            config(IpAddr::V4(Ipv4Addr::LOCALHOST), Some(&public)),
        )
        .with_oauth(Some(authorization)),
    );
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    {
        let closing = closing.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(connection(
                    Box::new(stream),
                    Arc::clone(&front),
                    closing.clone(),
                    Arc::new(Seen::default()),
                ));
            }
        });
    }
    Served {
        base,
        key,
        store: Oauth::in_dir(dir.path()),
        fetched,
        // A client's server and a browser both, neither following a
        // redirect by itself: the tests read where each one leads.
        http: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap(),
        _dir: dir,
        _closing: closing,
    }
}

/// A response's body as JSON, or null where it is not.
async fn read_json(response: reqwest::Response) -> serde_json::Value {
    serde_json::from_str(&response.text().await.unwrap()).unwrap_or_default()
}

/// What a browser was answered: the status, where it is sent, the cookie it
/// was given, and the page.
struct Answer {
    status: u16,
    location: Option<String>,
    cookie: Option<String>,
    body: String,
}

impl Answer {
    async fn of(response: reqwest::Response) -> Self {
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string)
        };
        let status = response.status().as_u16();
        let location = header("location");
        let cookie = header("set-cookie")
            .map(|cookie| cookie.split(';').next().unwrap_or_default().to_string());
        Self {
            status,
            location,
            cookie,
            body: response.text().await.unwrap(),
        }
    }

    /// A field of the address the browser is sent to.
    fn sent(&self, name: &str) -> Option<String> {
        let to = Url::parse(self.location.as_deref()?).ok()?;
        to.query_pairs()
            .find(|(found, _)| found == name)
            .map(|(_, value)| value.into_owned())
    }

    /// The code the page shows.
    fn code(&self) -> String {
        let from = self.body.split("class=\"code\">").nth(1).expect("a code");
        from.split('<').next().unwrap().to_string()
    }
}

/// The authorization request a client sends a browser to, with `changed`
/// in place of what it would send; a field changed to nothing is left out.
fn authorize(client_id: &str, redirect: &str, changed: &[(&str, &str)]) -> String {
    let mut fields = vec![
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", redirect),
        ("state", "st-1"),
        ("code_challenge", CHALLENGE),
        ("code_challenge_method", "S256"),
        ("resource", RESOURCE),
        ("scope", "mcp"),
    ];
    for (name, value) in changed {
        fields.retain(|(found, _)| found != name);
        if !value.is_empty() {
            fields.push((name, value));
        }
    }
    let query: String = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish();
    format!("{AUTHORIZE}?{query}")
}

impl Served {
    async fn get(&self, path: &str, cookie: Option<&str>) -> Answer {
        let mut request = self.http.get(format!("{}{path}", self.base));
        if let Some(cookie) = cookie {
            request = request.header("Cookie", cookie);
        }
        Answer::of(request.send().await.unwrap()).await
    }

    async fn json(&self, path: &str) -> (u16, serde_json::Value) {
        let response = self.http.get(format!("{}{path}", self.base)).send().await;
        let response = response.unwrap();
        let status = response.status().as_u16();
        (status, read_json(response).await)
    }

    async fn form(&self, path: &str, fields: &[(&str, &str)]) -> (u16, serde_json::Value) {
        let body: String = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        let response = self
            .http
            .post(format!("{}{path}", self.base))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        (status, read_json(response).await)
    }

    /// Registers a client as `body` says.
    async fn register(&self, body: &str) -> (u16, serde_json::Value) {
        let response = self
            .http
            .post(format!("{}{REGISTER}", self.base))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        (status, read_json(response).await)
    }

    /// Grok, registered: its id.
    async fn grok(&self) -> String {
        let (status, client) = self.register(GROK_REGISTRATION).await;
        assert_eq!(status, 201, "{client}");
        client["client_id"].as_str().unwrap().to_string()
    }

    /// A browser sent to the authorization endpoint, as far as its page:
    /// the page's path, its cookie, and the page.
    async fn asks(&self, client_id: &str, redirect: &str) -> (String, String, Answer) {
        let sent = self.get(&authorize(client_id, redirect, &[]), None).await;
        assert_eq!(sent.status, 303, "{}", sent.body);
        let page = sent.location.expect("the page's address");
        let cookie = sent.cookie.expect("the page's cookie");
        let shown = self.get(&page, Some(&cookie)).await;
        assert_eq!(shown.status, 200, "{}", shown.body);
        (page, cookie, shown)
    }

    /// The person allows the client under `code`, on their computer.
    fn allow(&self, code: &str) {
        let allowed = self.store.answer(code, true, snob_core::clock::now_ms());
        assert!(allowed.unwrap().is_some(), "a client asks under {code}");
    }

    /// A client asking, allowed, with its first tokens.
    async fn granted(&self, client_id: &str, redirect: &str) -> serde_json::Value {
        let (page, cookie, shown) = self.asks(client_id, redirect).await;
        self.allow(&shown.code());
        let back = self.get(&page, Some(&cookie)).await;
        assert_eq!(back.status, 303);
        let code = back.sent("code").expect("an authorization code");
        let (status, tokens) = self
            .form(
                TOKEN,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("code_verifier", VERIFIER),
                    ("client_id", client_id),
                    ("redirect_uri", redirect),
                    ("resource", RESOURCE),
                ],
            )
            .await;
        assert_eq!(status, 200, "{tokens}");
        tokens
    }

    /// The status of an `initialize` sent to `/mcp` with `bearer`.
    async fn reaches(&self, bearer: Option<&str>) -> u16 {
        self.hello(bearer).await.status().as_u16()
    }

    async fn hello(&self, bearer: Option<&str>) -> reqwest::Response {
        let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#;
        let mut request = self
            .http
            .post(format!("{}{PATH}", self.base))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .body(hello);
        if let Some(bearer) = bearer {
            request = request.bearer_auth(bearer);
        }
        request.send().await.unwrap()
    }

    fn listed(&self) -> snob_core::doc::mcp::McpGrants {
        self.store.told(snob_core::clock::now_ms()).unwrap()
    }
}

/// A client given the address alone is told, by the 401, where the document
/// that names the authorization server is, and both documents say what the
/// specification has a client look for.
#[tokio::test]
async fn a_client_finds_the_authorization_server_from_the_401() {
    let served = served().await;
    let refused = served.hello(None).await;
    assert_eq!(refused.status().as_u16(), 401);
    let challenge = refused.headers()["www-authenticate"].to_str().unwrap();
    assert_eq!(
        challenge,
        "Bearer realm=\"snob\", resource_metadata=\"https://snob.example.com/.well-known/\
         oauth-protected-resource/mcp\", scope=\"mcp\""
    );

    for path in [
        "/.well-known/oauth-protected-resource/mcp",
        "/.well-known/oauth-protected-resource",
    ] {
        let (status, resource) = served.json(path).await;
        assert_eq!(status, 200);
        assert_eq!(resource["resource"], RESOURCE);
        assert_eq!(resource["authorization_servers"], json!([PUBLIC]));
        assert_eq!(resource["scopes_supported"], json!(["mcp"]));
        assert_eq!(resource["bearer_methods_supported"], json!(["header"]));
    }

    let (status, server) = served.json("/.well-known/oauth-authorization-server").await;
    assert_eq!(status, 200);
    assert_eq!(server["issuer"], PUBLIC);
    let at = |path: &str| format!("{PUBLIC}{path}");
    assert_eq!(server["authorization_endpoint"], at("/oauth/authorize"));
    assert_eq!(server["token_endpoint"], at("/oauth/token"));
    assert_eq!(server["registration_endpoint"], at("/oauth/register"));
    assert_eq!(server["revocation_endpoint"], at("/oauth/revoke"));
    assert_eq!(server["response_types_supported"], json!(["code"]));
    assert_eq!(
        server["grant_types_supported"],
        json!(["authorization_code", "refresh_token"])
    );
    assert_eq!(server["code_challenge_methods_supported"], json!(["S256"]));
    assert_eq!(
        server["token_endpoint_auth_methods_supported"],
        json!(["none"])
    );
    assert_eq!(server["client_id_metadata_document_supported"], true);
    assert_eq!(
        server["authorization_response_iss_parameter_supported"],
        true
    );

    // Nothing else is served, and each endpoint by its own method alone.
    let unknown = served.get("/.well-known/openid-configuration", None).await;
    assert_eq!(unknown.status, 404);
    assert_eq!(served.get(TOKEN, None).await.status, 405);
    assert_eq!(served.form(AUTHORIZE, &[]).await.0, 405);
    assert_eq!(served.form(SERVER_METADATA, &[]).await.0, 405);
}

/// Without `--oauth` the 401 names no document.
#[test]
fn without_oauth_the_401_names_no_document() {
    let response = super::super::unauthorized(None);
    assert_eq!(
        response.headers()["www-authenticate"],
        "Bearer realm=\"snob\""
    );
}

/// The whole of it, as grok.com does it: registration, the page, the
/// person's answer on their computer, the code, the tokens, a call with the
/// access token, a refresh that replaces both, and a revocation.
#[tokio::test]
async fn a_client_registers_is_allowed_by_the_person_and_reaches_the_server() {
    let served = served().await;
    let (status, client) = served.register(GROK_REGISTRATION).await;
    assert_eq!(status, 201, "{client}");
    let client_id = client["client_id"].as_str().unwrap().to_string();
    assert!(client_id.starts_with("snob_dc_"));
    assert_eq!(client["token_endpoint_auth_method"], "none");
    assert!(client.get("client_secret").is_none());
    assert_eq!(client["redirect_uris"], json!([GROK_CALLBACK]));

    let (page, cookie, shown) = served.asks(&client_id, GROK_CALLBACK).await;
    assert!(page.starts_with("/oauth/request/"));
    assert!(cookie.starts_with("snob_ask_"));
    assert!(
        shown.body.contains("<strong>Grok</strong>"),
        "{}",
        shown.body
    );
    assert!(shown.body.contains("<strong>grok.com</strong>"));
    assert!(shown.body.contains("http-equiv=\"refresh\""));
    assert!(!shown.body.contains("<form") && !shown.body.contains("<script"));
    let code = shown.code();
    let listed = served.listed();
    assert_eq!(listed.asking.len(), 1);
    assert_eq!(listed.asking[0].agent, AgentKind::Grok);
    assert_eq!(listed.asking[0].sends_to, "grok.com");
    assert!(listed.grants.is_empty());

    served.allow(&code);
    let back = served.get(&page, Some(&cookie)).await;
    assert_eq!(back.status, 303);
    assert!(back.location.as_deref().unwrap().starts_with(GROK_CALLBACK));
    assert_eq!(back.sent("state").as_deref(), Some("st-1"));
    assert_eq!(back.sent("iss").as_deref(), Some(PUBLIC));
    let authorization_code = back.sent("code").unwrap();
    // Handed over once.
    let again = served.get(&page, Some(&cookie)).await;
    assert_eq!(again.status, 200);
    assert!(again.location.is_none() && again.body.contains("Done"));

    let exchange = [
        ("grant_type", "authorization_code"),
        ("code", authorization_code.as_str()),
        ("code_verifier", VERIFIER),
        ("client_id", client_id.as_str()),
        ("redirect_uri", GROK_CALLBACK),
        ("resource", RESOURCE),
    ];
    let (status, tokens) = served.form(TOKEN, &exchange).await;
    assert_eq!(status, 200, "{tokens}");
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 3600);
    assert_eq!(tokens["scope"], "mcp");
    let access = tokens["access_token"].as_str().unwrap().to_string();
    let refresh = tokens["refresh_token"].as_str().unwrap().to_string();

    assert_eq!(served.reaches(Some(&access)).await, 200);
    assert_eq!(served.reaches(Some(&refresh)).await, 401);
    assert_eq!(served.reaches(Some("snob_at_made-up")).await, 401);
    // The key is taken as it always was.
    assert_eq!(served.reaches(Some(served.key.expose())).await, 200);
    let listed = served.listed();
    assert_eq!(listed.grants.len(), 1);
    assert_eq!(listed.grants[0].agent, AgentKind::Grok);
    assert_eq!(listed.grants[0].resource, RESOURCE);
    assert!(listed.grants[0].last_used_at.is_some());
    assert!(listed.asking.is_empty());

    let (status, next) = served
        .form(
            TOKEN,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", &refresh),
                ("client_id", &client_id),
            ],
        )
        .await;
    assert_eq!(status, 200, "{next}");
    let next_access = next["access_token"].as_str().unwrap().to_string();
    let next_refresh = next["refresh_token"].as_str().unwrap().to_string();
    assert_ne!(next_access, access);
    assert_ne!(next_refresh, refresh);
    assert_eq!(served.reaches(Some(&access)).await, 401);
    assert_eq!(served.reaches(Some(&next_access)).await, 200);

    // The client ends its own grant, and is answered the same for a token
    // that is nobody's.
    assert_eq!(served.form(REVOKE, &[("token", "nobody's")]).await.0, 200);
    assert_eq!(served.reaches(Some(&next_access)).await, 200);
    assert_eq!(
        served.form(REVOKE, &[("token", &next_refresh)]).await.0,
        200
    );
    assert_eq!(served.reaches(Some(&next_access)).await, 401);
    let (status, refused) = served
        .form(
            TOKEN,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", &next_refresh),
            ],
        )
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (400, Some("invalid_grant"))
    );
    assert!(served.listed().grants.is_empty());
}

/// **Nothing a stranger can send allows a client.** With the page, its
/// cookie and its code in hand, and no way to run snob on the person's
/// computer, every request there is leaves the client waiting; without the
/// cookie the page shows nothing at all.
#[tokio::test]
async fn nothing_asked_over_http_allows_a_client() {
    let served = served().await;
    let client_id = served.grok().await;
    let (page, cookie, shown) = served.asks(&client_id, GROK_CALLBACK).await;
    let code = shown.code();
    let typed: String = code.chars().filter(|c| *c != '-').collect();

    // A link to the page, opened anywhere else, shows nothing.
    let elsewhere = served.get(&page, None).await;
    assert_eq!(elsewhere.status, 404);
    assert!(!elsewhere.body.contains(&code));
    let wrong = format!("{cookie}x");
    assert_eq!(served.get(&page, Some(&wrong)).await.status, 404);

    // What somebody who wants in would try.
    let tries = [
        format!("{page}?approve=1"),
        format!("{page}?code={code}&allow=true"),
        format!("{page}/approve"),
        format!("/oauth/approve?code={code}"),
        format!("/oauth/grants/approve/{typed}"),
        format!("/mcp/grants/approve?code={code}"),
        format!("{AUTHORIZE}?approve={code}"),
    ];
    for path in &tries {
        let got = served.get(path, Some(&cookie)).await;
        assert!(got.location.is_none(), "{path} sent the browser on");
        for method in [reqwest::Method::POST, reqwest::Method::PUT] {
            let sent = served
                .http
                .request(method, format!("{}{path}", served.base))
                .header("Cookie", &cookie)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(format!("code={code}&approve=1&allow=true"))
                .send()
                .await
                .unwrap();
            assert!(sent.status().is_client_error(), "{path}: {}", sent.status());
        }
    }
    // The page's code is no authorization code, and no token.
    for presented in [code.as_str(), typed.as_str(), &cookie, &page] {
        let (status, refused) = served
            .form(
                TOKEN,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", presented),
                    ("code_verifier", VERIFIER),
                    ("client_id", &client_id),
                    ("redirect_uri", GROK_CALLBACK),
                ],
            )
            .await;
        assert_eq!(
            (status, refused["error"].as_str()),
            (400, Some("invalid_grant"))
        );
        assert_eq!(served.reaches(Some(presented)).await, 401);
    }

    // Still waiting, nothing granted, nothing sent to the client.
    let still = served.get(&page, Some(&cookie)).await;
    assert_eq!(still.status, 200);
    assert!(still.location.is_none());
    assert_eq!(still.code(), code);
    let listed = served.listed();
    assert!(listed.grants.is_empty());
    assert!(listed.asking.iter().all(|asking| !asking.approved));

    // Refused by the person, the client is told so and nothing else.
    let now = snob_core::clock::now_ms();
    served.store.answer(&code, false, now).unwrap().unwrap();
    let back = served.get(&page, Some(&cookie)).await;
    assert_eq!(back.status, 303);
    assert_eq!(back.sent("error").as_deref(), Some("access_denied"));
    assert_eq!(back.sent("state").as_deref(), Some("st-1"));
    assert!(back.sent("code").is_none());
    assert_eq!(served.get(&page, Some(&cookie)).await.status, 404);
}

/// Each client is told apart from the requests it really sends: Claude and
/// ChatGPT by their metadata documents and callbacks, Grok by its
/// registrations, and whatever answers on the browser's own computer, Claude
/// Code and Codex with their companies' documents included, as an agent.
#[tokio::test]
async fn each_client_is_named_from_its_own_requests() {
    const UNKNOWN: &str = "An agent snob does not know";
    let served = served().await;
    let grok = served.grok().await;
    let (status, grok_bot) = served.register(GROK_BOT_REGISTRATION).await;
    assert_eq!(status, 201);
    // The app's own scheme is left out, and the rest registered.
    assert_eq!(
        grok_bot["redirect_uris"],
        json!([
            "https://www.cursor.com/agents/mcp/oauth/callback",
            "https://www.cursor.com/bot/mcp/oauth/callback"
        ])
    );
    let grok_bot = grok_bot["client_id"].as_str().unwrap().to_string();
    // A name is worth nothing: this one calls itself Claude.
    let (_, other) = served
        .register(r#"{"client_name":"Claude","redirect_uris":["https://agent.example/cb"]}"#)
        .await;
    let other = other["client_id"].as_str().unwrap().to_string();

    // (the client, where it is answered, who it is, as the page says it,
    // the host its code goes to)
    let cases = [
        (
            DOCUMENTS[0].0,
            "https://claude.ai/api/mcp/auth_callback",
            AgentKind::Claude,
            "<strong>Claude</strong>",
            "claude.ai",
        ),
        (
            DOCUMENTS[1].0,
            "http://localhost:61264/callback",
            AgentKind::Agent,
            UNKNOWN,
            "localhost",
        ),
        (
            DOCUMENTS[2].0,
            "https://chatgpt.com/connector_platform_oauth_redirect",
            AgentKind::Chatgpt,
            "<strong>ChatGPT</strong>",
            "chatgpt.com",
        ),
        (
            DOCUMENTS[3].0,
            "http://127.0.0.1:1455/auth/callback",
            AgentKind::Agent,
            UNKNOWN,
            "127.0.0.1",
        ),
        (
            grok.as_str(),
            GROK_CALLBACK,
            AgentKind::Grok,
            "<strong>Grok</strong>",
            "grok.com",
        ),
        (
            grok_bot.as_str(),
            "https://www.cursor.com/bot/mcp/oauth/callback",
            AgentKind::Grok,
            "<strong>Grok</strong>",
            "www.cursor.com",
        ),
        (
            other.as_str(),
            "https://agent.example/cb",
            AgentKind::Agent,
            UNKNOWN,
            "agent.example",
        ),
    ];
    for (client_id, redirect, agent, shown_as, host) in cases {
        let (page, cookie, shown) = served.asks(client_id, redirect).await;
        assert!(shown.body.contains(shown_as), "{client_id}: {}", shown.body);
        assert!(shown.body.contains(host), "{client_id}: {}", shown.body);
        assert_eq!(
            shown.body.contains("snob does not know this client"),
            agent == AgentKind::Agent
        );
        let code = shown.code();
        let now = snob_core::clock::now_ms();
        let asked = served.store.asking(&code, now).unwrap();
        let asked = asked.expect("asking under its code");
        assert_eq!(asked.agent, agent, "{client_id}");
        assert_eq!(asked.sends_to, host);
        assert_eq!(asked.loopback, redirect.starts_with("http://"));
        // Refused, so that the next has its place.
        served.store.answer(&code, false, now).unwrap();
        assert_eq!(served.get(&page, Some(&cookie)).await.status, 303);
    }
    // One fetch a document, however often its client asks.
    assert_eq!(served.fetched.load(Ordering::SeqCst), 4);
    served
        .asks(DOCUMENTS[0].0, "https://claude.com/api/mcp/auth_callback")
        .await;
    assert_eq!(served.fetched.load(Ordering::SeqCst), 4);
}

/// A client nobody can vouch for, or an address that is not the client's,
/// is told so on a page and the browser is sent nowhere.
#[tokio::test]
async fn a_request_that_cannot_be_trusted_is_never_sent_on() {
    let served = served().await;
    let client_id = served.grok().await;
    let claude = DOCUMENTS[0].0;
    let refused = [
        // Unknown clients.
        authorize("snob_dc_nobody", GROK_CALLBACK, &[]),
        authorize("https://unknown.example/client.json", GROK_CALLBACK, &[]),
        authorize(
            "http://claude.ai/oauth/mcp-oauth-client-metadata",
            GROK_CALLBACK,
            &[],
        ),
        authorize("https://127.0.0.1/client.json", GROK_CALLBACK, &[]),
        authorize("", GROK_CALLBACK, &[]),
        // An address that is not the client's.
        authorize(&client_id, "https://evil.example/cb", &[]),
        authorize(&client_id, GROK_CALLBACK.trim_end_matches('/'), &[]),
        authorize(&client_id, "", &[]),
        authorize(claude, "https://evil.example/cb", &[]),
        authorize(
            claude,
            "https://claude.ai.evil.example/api/mcp/auth_callback",
            &[],
        ),
        // A parameter twice.
        format!(
            "{}&client_id=other",
            authorize(&client_id, GROK_CALLBACK, &[])
        ),
    ];
    for path in &refused {
        let got = served.get(path, None).await;
        assert_eq!(got.status, 400, "{path}");
        assert!(got.location.is_none(), "{path}");
        assert!(got.cookie.is_none(), "{path}");
    }
    assert!(served.listed().asking.is_empty());
}

/// With the client and its address known, what else is wrong is said to the
/// client, at its address: no PKCE, a method other than `S256`, a response
/// type other than `code`, a token asked for another server. And the token
/// endpoint takes a code only with its verifier, from its client.
#[tokio::test]
async fn pkce_with_s256_and_this_server_are_required() {
    let served = served().await;
    let client_id = served.grok().await;
    let cases: [((&str, &str), &str); 7] = [
        (("code_challenge", ""), "invalid_request"),
        (("code_challenge_method", ""), "invalid_request"),
        (("code_challenge_method", "plain"), "invalid_request"),
        (("code_challenge", "tooshort"), "invalid_request"),
        (("response_type", "token"), "unsupported_response_type"),
        (
            ("resource", "https://other.example.com/mcp"),
            "invalid_target",
        ),
        (
            ("resource", "https://snob.example.com/other"),
            "invalid_target",
        ),
    ];
    for (changed, error) in cases {
        let path = authorize(&client_id, GROK_CALLBACK, &[changed]);
        let got = served.get(&path, None).await;
        assert_eq!(got.status, 303, "{changed:?}");
        assert!(got.location.as_deref().unwrap().starts_with(GROK_CALLBACK));
        assert_eq!(got.sent("error").as_deref(), Some(error), "{changed:?}");
        assert_eq!(got.sent("state").as_deref(), Some("st-1"));
        assert_eq!(got.sent("iss").as_deref(), Some(PUBLIC));
        assert!(got.cookie.is_none());
    }
    assert!(served.listed().asking.is_empty());
    // A client that names the origin, or no resource, means this server.
    for resource in ["https://snob.example.com", ""] {
        let path = authorize(&client_id, GROK_CALLBACK, &[("resource", resource)]);
        assert!(served.get(&path, None).await.cookie.is_some(), "{resource}");
    }

    let exchange = async |changed: (&str, &str)| {
        let (page, cookie, shown) = served.asks(&client_id, GROK_CALLBACK).await;
        served.allow(&shown.code());
        let code = served.get(&page, Some(&cookie)).await.sent("code").unwrap();
        let mut fields = vec![
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("code_verifier", VERIFIER),
            ("client_id", client_id.as_str()),
            ("redirect_uri", GROK_CALLBACK),
        ];
        fields.retain(|(name, _)| *name != changed.0);
        if !changed.1.is_empty() {
            fields.push(changed);
        }
        let (status, answer) = served.form(TOKEN, &fields).await;
        (status, answer["error"].as_str().map(str::to_string))
    };
    let wrong = "x".repeat(43);
    for (changed, error) in [
        (("code_verifier", wrong.as_str()), "invalid_grant"),
        (("code_verifier", CHALLENGE), "invalid_grant"),
        (("code_verifier", ""), "invalid_request"),
        (("client_id", "snob_dc_another"), "invalid_grant"),
        (("client_id", ""), "invalid_request"),
        (("redirect_uri", "https://grok.com/other"), "invalid_grant"),
        (
            ("resource", "https://other.example.com/mcp"),
            "invalid_target",
        ),
        (
            ("grant_type", "client_credentials"),
            "unsupported_grant_type",
        ),
        (("grant_type", "password"), "unsupported_grant_type"),
    ] {
        let (status, said) = exchange(changed).await;
        assert_eq!((status, said.as_deref()), (400, Some(error)), "{changed:?}");
    }
    assert!(served.listed().grants.is_empty());
    // OAuth 2.1: the redirect need not be repeated.
    let (status, _) = exchange(("redirect_uri", "")).await;
    assert_eq!(status, 200);
}

/// Each grant ends alone, when the person revokes it, and a refresh token
/// is good for its own client and this server only.
#[tokio::test]
async fn a_grant_is_revoked_alone() {
    let served = served().await;
    let claude = DOCUMENTS[0].0;
    let chatgpt = DOCUMENTS[2].0;
    let first = served
        .granted(claude, "https://claude.ai/api/mcp/auth_callback")
        .await;
    let second = served
        .granted(
            chatgpt,
            "https://chatgpt.com/connector_platform_oauth_redirect",
        )
        .await;
    let access = |tokens: &serde_json::Value| tokens["access_token"].as_str().unwrap().to_string();
    assert_eq!(served.reaches(Some(&access(&first))).await, 200);
    assert_eq!(served.reaches(Some(&access(&second))).await, 200);

    let listed = served.listed();
    assert_eq!(listed.grants.len(), 2);
    let claudes = listed
        .grants
        .iter()
        .find(|grant| grant.agent == AgentKind::Claude)
        .expect("Claude's grant");
    // The person revokes one, as `snob mcp grants revoke` does.
    let now = snob_core::clock::now_ms();
    let gone = served.store.revoke(Some(&claudes.id), now).unwrap();
    assert_eq!(gone.len(), 1);
    assert_eq!(served.reaches(Some(&access(&first))).await, 401);
    assert_eq!(served.reaches(Some(&access(&second))).await, 200);
    let (status, refused) = served
        .form(
            TOKEN,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", first["refresh_token"].as_str().unwrap()),
            ],
        )
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (400, Some("invalid_grant"))
    );

    let refresh = second["refresh_token"].as_str().unwrap();
    for (more, error) in [
        (("client_id", claude), "invalid_grant"),
        (
            ("resource", "https://other.example.com/mcp"),
            "invalid_target",
        ),
    ] {
        let (status, refused) = served
            .form(
                TOKEN,
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", refresh),
                    more,
                ],
            )
            .await;
        assert_eq!((status, refused["error"].as_str()), (400, Some(error)));
    }
    assert_eq!(served.reaches(Some(&access(&second))).await, 200);
}

/// `Host` and `Origin` are checked before any of it, as for `/mcp`: a page
/// on another site cannot ask these endpoints anything, and neither can a
/// request addressed to another name.
#[tokio::test]
async fn host_and_origin_are_checked_before_any_of_it() {
    let served = served().await;
    let status =
        async |request: reqwest::RequestBuilder| request.send().await.unwrap().status().as_u16();
    for path in [
        RESOURCE_METADATA,
        SERVER_METADATA,
        AUTHORIZE,
        "/oauth/request/abcdefghABCDEF-_",
    ] {
        let url = format!("{}{path}", served.base);
        let get = || served.http.get(&url);
        assert_eq!(
            status(get().header("Origin", "https://evil.example")).await,
            403
        );
        assert_eq!(status(get().header("Host", "evil.example")).await, 403);
        assert_ne!(status(get().header("Origin", PUBLIC)).await, 403, "{path}");
    }
    for path in [REGISTER, TOKEN, REVOKE] {
        let url = format!("{}{path}", served.base);
        let post = || served.http.post(&url);
        assert_eq!(
            status(post().header("Origin", "https://evil.example")).await,
            403
        );
        assert_eq!(status(post().header("Host", "evil.example")).await, 403);
    }
}

/// What a stranger can have kept is bounded: a body, the registrations in a
/// minute, and a registration with no address a code could be sent to is
/// none.
#[tokio::test]
async fn what_a_stranger_can_ask_for_is_bounded() {
    let served = served().await;
    let large = format!(
        r#"{{"redirect_uris":["https://agent.example/cb"],"client_name":"{}"}}"#,
        "x".repeat(MOST_BODY)
    );
    assert_eq!(served.register(&large).await.0, 413);
    for (body, error) in [
        ("not json", "invalid_client_metadata"),
        (r#"{"client_name":"x"}"#, "invalid_redirect_uri"),
        (r#"{"redirect_uris":[]}"#, "invalid_redirect_uri"),
        (
            r#"{"redirect_uris":["app://callback"]}"#,
            "invalid_redirect_uri",
        ),
        (
            r#"{"redirect_uris":["http://example.com/cb"]}"#,
            "invalid_redirect_uri",
        ),
        (
            r#"{"redirect_uris":["javascript:alert(1)"]}"#,
            "invalid_redirect_uri",
        ),
    ] {
        let (status, refused) = served.register(body).await;
        assert_eq!(
            (status, refused["error"].as_str()),
            (400, Some(error)),
            "{body}"
        );
    }
    let mut statuses = Vec::new();
    for _ in 0..12 {
        statuses.push(served.register(GROK_REGISTRATION).await.0);
    }
    assert!(statuses.contains(&201));
    assert_eq!(statuses.last(), Some(&429), "{statuses:?}");
}

#[test]
fn only_these_paths_are_endpoints() {
    let route = Authorization::route;
    assert_eq!(route(RESOURCE_METADATA), Some(Route::Resource));
    assert_eq!(
        route("/.well-known/oauth-protected-resource/mcp"),
        Some(Route::Resource)
    );
    assert_eq!(route(SERVER_METADATA), Some(Route::Server));
    assert_eq!(route(AUTHORIZE), Some(Route::Authorize));
    assert_eq!(
        route("/oauth/request/abcdefghABCDEF-_"),
        Some(Route::Request("abcdefghABCDEF-_".into()))
    );
    for other in [
        "/",
        "/mcp",
        "/.well-known/openid-configuration",
        "/.well-known/oauth-protected-resource/other",
        "/.well-known/oauth-protected-resource/mcp/",
        "/oauth/authorize/",
        "/oauth/request/",
        "/oauth/request/short",
        "/oauth/request/abcdefghABCDEF-_x",
        "/oauth/request/abcdefghABCDEF.%",
        "/oauth",
    ] {
        assert_eq!(route(other), None, "{other}");
    }
}

#[test]
fn a_field_given_twice_is_no_request() {
    let read = fields(b"a=1&b=two%20words&c=").unwrap();
    assert_eq!(read["a"], "1");
    assert_eq!(read["b"], "two words");
    assert_eq!(read["c"], "");
    assert!(fields(b"client_id=a&client_id=b").is_none());
    assert!(fields(b"").unwrap().is_empty());
}

#[test]
fn a_cookie_is_read_by_its_whole_name() {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        HeaderValue::from_static("other=1; snob_ask_abc=Zm9v-_; snob_ask_abcd=no"),
    );
    assert_eq!(cookie(&headers, "snob_ask_abc").as_deref(), Some("Zm9v-_"));
    assert_eq!(cookie(&headers, "snob_ask_ab"), None);
    headers.insert(
        header::COOKIE,
        HeaderValue::from_static("snob_ask_abc=a b; x=1"),
    );
    assert_eq!(cookie(&headers, "snob_ask_abc"), None);
}

/// What a client says of itself reaches a page only as text.
#[test]
fn a_page_shows_text_as_text() {
    assert_eq!(
        escaped("<script>alert('x')</script>&\""),
        "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;&amp;&quot;"
    );
}

#[test]
fn a_window_takes_so_many_and_then_none() {
    let window = Window::new(3, Duration::from_secs(60));
    assert!((0..3).all(|_| window.takes()));
    assert!(!window.takes());
    let short = Window::new(1, Duration::ZERO);
    assert!(short.takes() && short.takes());
}
