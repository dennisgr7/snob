//! A use case planned, asked, sealed, run and answered as a tool (`tools::case`).
//!
//! The server is driven as a client drives it, over JSON-RPC lines on a pipe
//! of its own, with a use case of the test's own (`snob_probe`) on the
//! generic path every tool moved onto a use case takes. The probe counts its
//! runs in this process, so the tests that call it take [`SERIAL`] first,
//! as plain `cargo test` runs them on threads of one process.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rmcp::ServiceExt as _;
use serde_json::{Map, Value, json};
use snob_core::Pk;
use snob_core::session::{Session, SessionOrigin};
use snob_engine::accounts::status::{self, Sections};
use snob_engine::api::{
    About as Asked, Ahead, AskAt, Before, Cx, Document, Failure, Fronts, Question, Run, Sends,
    Spec, UseCase, WhenHeld,
};
use snob_engine::local::paths::AppPaths;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, DuplexStream};

use crate::answer::document::{self, Addresses, Shape, Told};
use crate::args::ConfirmInChat;
use crate::child::Launch;
use crate::tools::case;
use crate::tools::cases::Found;

const ME: Pk = Pk::new(42);
const OTHER: Pk = Pk::new(43);
const CDN: &str = "https://scontent-mad1-1.cdninstagram.com/v/t51/a.jpg?oe=1";

/// How often the probe's `run` ran, in this process.
static RUNS: AtomicUsize = AtomicUsize::new(0);

/// Held by each test that calls the probe, for [`RUNS`] and [`LINK`].
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What the first of two calls leaves on the runtime it ran on, as the
/// link to the browsers' owner leaves its reader and writer there.
static LINK: Mutex<Option<tokio::sync::mpsc::UnboundedSender<tokio::sync::oneshot::Sender<()>>>> =
    Mutex::new(None);

/// The probe's request, as the call's arguments: a value serde writes, as
/// every use case's request is (this crate names no serde of its own).
type Request = Value;

fn flag(request: &Value, key: &str) -> bool {
    request.get(key).and_then(Value::as_bool).unwrap_or(false)
}

#[derive(Debug)]
struct Probed {
    viewer: Option<Pk>,
    given: bool,
    storage_path: &'static str,
    picture: &'static str,
    rows: Vec<Value>,
    reached: Option<bool>,
}

impl Document for Probed {
    const NAME: &'static str = "probe";
    const AGENT_DROPS: &'static [&'static str] = &["storage_path"];
    fn to_json(&self) -> Value {
        snob_core::doc::json(&json!({
            "viewer": self.viewer,
            "given": self.given,
            "storage_path": self.storage_path,
            "picture": self.picture,
            "rows": self.rows,
            "reached": self.reached,
        }))
    }
}

struct Probe;

impl UseCase for Probe {
    const SPEC: Spec = Spec {
        name: "probe",
        sends: Sends::Reads,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = Probed;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Probed>, Failure> {
        if flag(request, "settle") {
            return Ok(Ahead::Settled(probed(before.viewer().map(|v| v.pk), false)));
        }
        Ok(match flag(request, "ask") {
            true => Ahead::Ask {
                question: Question {
                    text: "Probe the account?".into(),
                    warning: None,
                    about: Asked::Write,
                },
                at: AskAt::Inside,
            },
            false => Ahead::Go,
        })
    }

    fn run(mut cx: Cx, request: Request) -> Run<Probed> {
        Box::pin(async move {
            RUNS.fetch_add(1, Ordering::SeqCst);
            let app = cx.account()?;
            snob_engine::foundations::host::warn(&format!("could not keep {CDN}, kept the rest"));
            let pk = app.viewer().pk;
            let mut told = probed(Some(pk), cx.given());
            let rows = request.get("rows").and_then(Value::as_u64).unwrap_or(0);
            told.rows = (0..rows)
                .map(|n| json!({"n": n, "of": pk, "pfp_url": CDN, "picture": CDN}))
                .collect();
            told.reached = match request.get("link").and_then(Value::as_str) {
                Some("make") => {
                    let (tx, mut rx) =
                        tokio::sync::mpsc::unbounded_channel::<tokio::sync::oneshot::Sender<()>>();
                    tokio::spawn(async move {
                        while let Some(reply) = rx.recv().await {
                            let _ = reply.send(());
                        }
                    });
                    *LINK.lock().unwrap() = Some(tx);
                    Some(true)
                }
                Some(_) => {
                    let link = LINK.lock().unwrap().clone();
                    let (reply, answered) = tokio::sync::oneshot::channel();
                    let sent = link.is_some_and(|link| link.send(reply).is_ok());
                    let answered = tokio::time::timeout(Duration::from_secs(5), answered).await;
                    Some(sent && matches!(answered, Ok(Ok(()))))
                }
                None => None,
            };
            Ok(told)
        })
    }
}

fn probed(viewer: Option<Pk>, given: bool) -> Probed {
    Probed {
        viewer,
        given,
        storage_path: "C:/Users/someone/AppData",
        picture: CDN,
        rows: Vec::new(),
        reached: None,
    }
}

/// `snob_probe`, as a file of `tools::cases` would hand its tool back.
fn parse(name: &str, args: &Map<String, Value>) -> Option<Found> {
    (name == "snob_probe").then(|| {
        // What a yes is bound to: the request less how it is answered.
        let mut request = args.clone();
        request.remove("offset");
        let request = Value::Object(request);
        let shape = if flag(&request, "paged") {
            Shape::Paged {
                rows: Some("rows"),
                offset: args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize,
                limit: None,
                brief: false,
            }
        } else {
            Shape::Whole
        };
        case::new::<Probe>(request, shape)
    })
}

/// A server on a sandbox of its own with two accounts signed in, `me` the
/// active one, and a client talking to it.
struct Sandbox {
    _tmp: tempfile::TempDir,
    paths: AppPaths,
    client: Client,
    server: crate::Server,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        for pk in [ME, OTHER] {
            let _ = self
                .server
                .env
                .secrets
                .session_of(&self.paths.account(pk))
                .delete();
        }
    }
}

async fn sandbox() -> Sandbox {
    sandbox_from(None).await
}

/// [`sandbox`] whose children would be started from a file named `exe` in
/// it, which the test changes as an upgrade would.
async fn sandbox_from(exe: Option<&str>) -> Sandbox {
    sandbox_with(exe, false, json!({})).await
}

/// [`sandbox_from`] on a server that offers the writes and, with `card`,
/// draws cards, to a client that declares `capabilities`.
async fn sandbox_with(exe: Option<&str>, card: bool, capabilities: Value) -> Sandbox {
    let _ = case::PROBE.set(parse);
    let tmp = tempfile::tempdir().unwrap();
    let exe = match exe {
        Some(name) => {
            let exe = tmp.path().join(name);
            std::fs::write(&exe, b"as started").unwrap();
            exe
        }
        None => std::env::current_exe().unwrap(),
    };
    let launch = Launch::new(exe, vec!["--sandbox-root".into(), tmp.path().into()]);
    let settings = crate::Settings {
        writes: snob_engine::agents::mcp_server::Writes::both(card),
        downloads: None,
        in_chat: None,
        writes_a_day: None,
        max_wait: None,
        any_account: false,
        naming: false,
        pinned: None,
        card,
    };
    let server = crate::Server::new(
        crate::front::sandboxed(tmp.path(), launch.exe.clone()),
        launch,
        &settings,
        ConfirmInChat::All,
        snob_engine::api::CancelToken::default(),
    )
    .unwrap();
    let paths = server.env.paths.clone();
    paths.ensure_dirs().unwrap();
    for pk in [ME, OTHER] {
        let me = paths.account(pk);
        let session = Session::from_sessionid(
            &format!("{pk}%3Aabc%3A1"),
            "Mozilla/5.0",
            SessionOrigin::Paste,
        )
        .unwrap();
        me.admit_session(session.created_at).unwrap();
        server.env.secrets.session_of(&me).save(&session).unwrap();
    }
    std::fs::write(
        paths.registry_file(),
        format!(
            "active = {ME}\n\n[[account]]\npk = {ME}\nusername = \"me\"\nadded_at = 1\n\n\
             [[account]]\npk = {OTHER}\nusername = \"other\"\nadded_at = 1\n"
        ),
    )
    .unwrap();
    let client = Client::start(server.clone(), capabilities).await;
    Sandbox {
        _tmp: tmp,
        paths,
        client,
        server,
    }
}

impl Sandbox {
    fn acts(&self, pk: Pk) -> Vec<String> {
        let account = self.paths.account(pk);
        let report = status::report(
            &self.server.env.secrets,
            &self.paths,
            Some(&account),
            None,
            Sections::all(),
            false,
        )
        .unwrap();
        if let Some(error) = report.doc.error {
            panic!("{}", error.message);
        }
        report
            .doc
            .found
            .agents
            .flatten()
            .unwrap()
            .acts
            .into_iter()
            .map(|act| act.action)
            .collect()
    }

    fn switch_to(&self, pk: Pk) {
        snob_engine::session::account::set_active(&self.paths, pk)
            .unwrap()
            .expect("signed in here");
    }

    /// Asks with `args`, says yes with the token it hands back, and answers
    /// what the second call answered.
    async fn yes_to(&mut self, args: Value) -> Value {
        let asked = self.client.call("snob_probe", args.clone()).await;
        assert_eq!(asked["status"], "confirmation_required", "{asked}");
        let mut again = args;
        again["confirmation"] = asked["confirmation"].clone();
        self.client.call("snob_probe", again).await
    }
}

/// A client over JSON-RPC lines, which declares no form: every yes is
/// asked in the chat.
struct Client {
    write: tokio::io::WriteHalf<DuplexStream>,
    lines: tokio::io::Lines<BufReader<tokio::io::ReadHalf<DuplexStream>>>,
    next: u64,
}

impl Client {
    async fn start(server: crate::Server, capabilities: Value) -> Self {
        let (ours, theirs) = tokio::io::duplex(1 << 22);
        tokio::spawn(async move {
            let running = server.serve(tokio::io::split(theirs)).await?;
            running.waiting().await?;
            anyhow::Ok(())
        });
        let (read, write) = tokio::io::split(ours);
        let mut client = Self {
            write,
            lines: BufReader::new(read).lines(),
            next: 0,
        };
        let hello = client
            .ask(
                "initialize",
                json!({
                    "protocolVersion": "2025-11-25",
                    "capabilities": capabilities,
                    "clientInfo": { "name": "test", "version": "0" }
                }),
            )
            .await;
        assert_eq!(hello["result"]["serverInfo"]["name"], "snob", "{hello}");
        client
            .send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        client
    }

    async fn send(&mut self, message: Value) {
        let mut line = message.to_string();
        line.push('\n');
        self.write.write_all(line.as_bytes()).await.unwrap();
        self.write.flush().await.unwrap();
    }

    async fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            let line = tokio::time::timeout(Duration::from_secs(60), self.lines.next_line())
                .await
                .expect("the server answers")
                .unwrap()
                .expect("the server is still there");
            let message: Value = serde_json::from_str(&line).unwrap();
            if message.get("method").is_none() && message["id"] == id {
                return message;
            }
        }
    }

    /// The structured answer of a call.
    async fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let told = self
            .ask("tools/call", json!({"name": tool, "arguments": arguments}))
            .await;
        let body = told["result"]["structuredContent"].clone();
        assert!(!body.is_null(), "{told}");
        assert_no_media(&body);
        body
    }
}

/// Whether `text` names one of Meta's media hosts, told by their names
/// alone, never by the strip's own test.
fn names_a_media_host(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ["cdninstagram", "fbcdn", "fbsbx"]
        .iter()
        .any(|host| text.contains(host))
}

/// An `http` or `https` address anywhere but instagram.com, as a content
/// tool's answer never held one.
fn off_instagram(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let Some(rest) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or("");
    host != "instagram.com" && !host.ends_with(".instagram.com")
}

/// Fails on any `pfp_url` key and any mention of Meta's media hosts in
/// `value`.
fn assert_no_media(value: &Value) {
    assert_none(value, "", &names_a_media_host);
}

/// Fails, saying `what`, on any `pfp_url` key and any string `bad` holds
/// to be one, but an account's own link.
fn assert_none(value: &Value, what: &str, bad: &dyn Fn(&str) -> bool) {
    match value {
        Value::String(text) => assert!(!bad(text), "{what}: {text}"),
        Value::Array(items) => items.iter().for_each(|item| assert_none(item, what, bad)),
        Value::Object(fields) => {
            for (key, value) in fields {
                assert_ne!(key, "pfp_url", "{what}");
                if key != "external_url" {
                    assert_none(value, what, bad);
                }
            }
        }
        _ => {}
    }
}

/// The whole path: what `ahead` asks is asked in the chat, the yes comes
/// back with its token and is spent, the use case runs once with it and
/// records the agent's act, and its document comes back with no path, no
/// picture's address and the engine's warning, its address left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_case_is_asked_sealed_run_and_answered() {
    let _serial = SERIAL.lock().await;
    let mut sandbox = sandbox().await;
    let ran = RUNS.load(Ordering::SeqCst);

    let asked = sandbox
        .client
        .call("snob_probe", json!({"ask": true}))
        .await;
    assert_eq!(asked["question"], "Probe the account?");
    assert_eq!(
        RUNS.load(Ordering::SeqCst),
        ran,
        "nothing ran before the yes"
    );
    let token = asked["confirmation"].clone();

    let told = sandbox
        .client
        .call("snob_probe", json!({"ask": true, "confirmation": token}))
        .await;
    assert_eq!(told["viewer"], ME.get(), "{told}");
    assert_eq!(told["given"], true);
    assert!(told.get("storage_path").is_none(), "a path is never handed");
    assert!(told["picture"].is_null());
    assert_eq!(
        told["warnings"],
        json!(["could not keep <address>, kept the rest"])
    );
    assert_eq!(sandbox.acts(ME), ["probe"], "recorded once, before it ran");
    assert_eq!(RUNS.load(Ordering::SeqCst), ran + 1);

    let spent = sandbox
        .client
        .call("snob_probe", json!({"ask": true, "confirmation": token}))
        .await;
    assert_eq!(spent["error"]["code"], "confirmation_used", "{spent}");
    assert_eq!(RUNS.load(Ordering::SeqCst), ran + 1);

    // An answer from files runs nothing and needs no yes; a call that needs
    // none is refused one.
    let settled = sandbox
        .client
        .call("snob_probe", json!({"settle": true}))
        .await;
    assert_eq!(settled["viewer"], ME.get());
    assert_eq!(settled["given"], false);
    assert_eq!(RUNS.load(Ordering::SeqCst), ran + 1);
    let refused = sandbox
        .client
        .call("snob_probe", json!({"confirmation": "anything"}))
        .await;
    assert_eq!(refused["error"]["code"], "invalid_arguments", "{refused}");

    let gone = sandbox.client.call("snob_probe", json!({})).await;
    assert_eq!(gone["given"], false, "no yes, no act");
    assert_eq!(sandbox.acts(ME), ["probe"]);
}

/// A yes given while one account was active is no yes once another is:
/// the token is asked again and nothing runs as either; and a page held of
/// one account's list is never handed back as another's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_is_bound_to_the_account_it_was_asked_for() {
    let _serial = SERIAL.lock().await;
    let mut sandbox = sandbox().await;

    let asked = sandbox
        .client
        .call("snob_probe", json!({"ask": true}))
        .await;
    sandbox.switch_to(OTHER);
    let again = sandbox
        .client
        .call(
            "snob_probe",
            json!({"ask": true, "confirmation": asked["confirmation"]}),
        )
        .await;
    assert_eq!(again["status"], "confirmation_required", "{again}");
    assert_eq!(again["previous"], "not_for_this_call");
    assert!(sandbox.acts(ME).is_empty());
    assert!(sandbox.acts(OTHER).is_empty());

    let told = sandbox.yes_to(json!({"ask": true})).await;
    assert_eq!(told["viewer"], OTHER.get(), "{told}");
    assert_eq!(sandbox.acts(OTHER), ["probe"]);
    assert!(sandbox.acts(ME).is_empty());

    // The page key: the first page as `other`, held; the next as `me` is
    // never `other`'s held and, a page past the first of a use case that
    // reads, never read either.
    let first = sandbox
        .client
        .call("snob_probe", json!({"paged": true, "rows": 300}))
        .await;
    assert_eq!(first["items"][0]["of"], OTHER.get(), "{first}");
    let next = first["next_offset"].as_u64().expect("a page after it");
    let later = json!({"paged": true, "rows": 300, "offset": next});
    sandbox.switch_to(ME);
    let ran = RUNS.load(Ordering::SeqCst);
    let unheld = sandbox.client.call("snob_probe", later.clone()).await;
    assert_eq!(unheld["error"]["code"], "page_unavailable", "{unheld}");
    assert_eq!(RUNS.load(Ordering::SeqCst), ran, "a later page never runs");
    let mine = sandbox
        .client
        .call("snob_probe", json!({"paged": true, "rows": 300}))
        .await;
    assert_eq!(mine["items"][0]["of"], ME.get(), "{mine}");
    assert_eq!(RUNS.load(Ordering::SeqCst), ran + 1);

    for pk in [OTHER, ME] {
        sandbox.switch_to(pk);
        let held = sandbox.client.call("snob_probe", later.clone()).await;
        assert_eq!(held["items"][0]["of"], pk.get(), "{held}");
        assert_eq!(held["offset"].as_u64(), Some(next), "{held}");
    }
    assert_eq!(
        RUNS.load(Ordering::SeqCst),
        ran + 1,
        "handed back from what was held"
    );
}

/// A client that draws MCP Apps and shows no form is asked on a card: the
/// model is handed the question and the card's id, never a picture or the
/// page's ticket; the page's yes, with its ticket, lets the call coming back
/// with the id run once; a no runs nothing and records no act, so it spends
/// none of the day's writes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_s_yes_runs_the_call_once_and_its_no_runs_nothing() {
    let _serial = SERIAL.lock().await;
    let ui = json!({ "extensions": { crate::card::EXTENSION: {} } });
    let mut sandbox = sandbox_with(None, true, ui).await;
    let ran = RUNS.load(Ordering::SeqCst);

    let listed = sandbox.client.ask("tools/list", json!({})).await;
    let tools = listed["result"]["tools"].as_array().unwrap();
    let tool = |name: &str| tools.iter().find(|tool| tool["name"] == name).cloned();
    for name in [crate::card::CARD_TOOL, crate::card::ANSWER_TOOL] {
        let app = tool(name).unwrap_or_else(|| panic!("{name} is listed"));
        assert_eq!(app["_meta"]["ui"]["visibility"], json!(["app"]), "{app}");
    }
    let follow = tool("snob_follow").expect("the writes are offered");
    assert_eq!(
        follow["_meta"]["ui"]["resourceUri"],
        "ui://snob/card/follow"
    );
    let pages = sandbox.client.ask("resources/list", json!({})).await;
    assert_eq!(pages["result"]["resources"].as_array().unwrap().len(), 4);
    let page = sandbox
        .client
        .ask("resources/read", json!({ "uri": "ui://snob/card/like" }))
        .await;
    let contents = &page["result"]["contents"][0];
    assert_eq!(contents["mimeType"], crate::card::MIME);
    assert!(contents["text"].as_str().unwrap().contains("<html"));
    for uri in ["ui://snob/other", "file:///etc/hosts", "snob://captures"] {
        let refused = sandbox
            .client
            .ask("resources/read", json!({ "uri": uri }))
            .await;
        assert_eq!(refused["error"]["code"], -32602, "{refused}");
    }

    let raw = sandbox
        .client
        .ask(
            "tools/call",
            json!({"name": "snob_probe", "arguments": {"ask": true}}),
        )
        .await;
    let asked = &raw["result"]["structuredContent"];
    assert_eq!(asked["status"], "confirmation_required", "{raw}");
    assert_eq!(asked["on_card"], true);
    assert_eq!(asked["question"], "Probe the account?");
    let said = raw.to_string();
    assert!(!said.contains("data:"), "no picture for the model: {said}");
    assert!(!said.contains("ticket"), "no ticket for the model: {said}");
    assert_eq!(
        RUNS.load(Ordering::SeqCst),
        ran,
        "nothing ran before the yes"
    );
    let id = asked["confirmation"].clone();

    let card = sandbox
        .client
        .call(crate::card::CARD_TOOL, json!({ "pending": id }))
        .await;
    assert_eq!(card["question"], "Probe the account?", "{card}");
    let ticket = card["ticket"]
        .as_str()
        .expect("the page's ticket")
        .to_string();
    // A chat token is no card's ticket.
    let wrong = sandbox
        .client
        .call(
            crate::card::ANSWER_TOOL,
            json!({ "pending": id, "ticket": "AAAA.1.ffff", "yes": true }),
        )
        .await;
    assert_eq!(wrong["error"]["code"], "not_confirmed", "{wrong}");
    let answered = sandbox
        .client
        .call(
            crate::card::ANSWER_TOOL,
            json!({ "pending": id, "ticket": ticket, "yes": true }),
        )
        .await;
    assert_eq!(answered["answered"], true, "{answered}");
    let twice = sandbox
        .client
        .call(
            crate::card::ANSWER_TOOL,
            json!({ "pending": id, "ticket": ticket, "yes": true }),
        )
        .await;
    assert!(twice["error"]["code"].is_string(), "{twice}");

    let told = sandbox
        .client
        .call("snob_probe", json!({"ask": true, "confirmation": id}))
        .await;
    assert_eq!(told["given"], true, "{told}");
    assert_eq!(sandbox.acts(ME), ["probe"]);
    assert_eq!(RUNS.load(Ordering::SeqCst), ran + 1);
    let spent = sandbox
        .client
        .call("snob_probe", json!({"ask": true, "confirmation": id}))
        .await;
    assert_eq!(spent["error"]["code"], "not_confirmed", "{spent}");
    assert_eq!(RUNS.load(Ordering::SeqCst), ran + 1, "a yes counts once");

    let asked = sandbox
        .client
        .call("snob_probe", json!({"ask": true}))
        .await;
    let id = asked["confirmation"].clone();
    let card = sandbox
        .client
        .call(crate::card::CARD_TOOL, json!({ "pending": id }))
        .await;
    sandbox
        .client
        .call(
            crate::card::ANSWER_TOOL,
            json!({ "pending": id, "ticket": card["ticket"], "yes": false }),
        )
        .await;
    let refused = sandbox
        .client
        .call("snob_probe", json!({"ask": true, "confirmation": id}))
        .await;
    assert_eq!(refused["error"]["code"], "not_confirmed", "{refused}");
    assert_eq!(RUNS.load(Ordering::SeqCst), ran + 1, "a no runs nothing");
    assert_eq!(sandbox.acts(ME), ["probe"], "and spends no write");
}

/// A client that declared no MCP Apps is offered no card: no page, no
/// tool of the page's, and the yes asked as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_draws_no_card_is_offered_none() {
    let _serial = SERIAL.lock().await;
    let mut sandbox = sandbox_with(None, true, json!({})).await;
    let listed = sandbox.client.ask("tools/list", json!({})).await;
    let said = listed.to_string();
    assert!(said.contains("snob_follow"), "{said}");
    assert!(!said.contains("snob_card"), "{said}");
    assert!(!said.contains("ui://"), "{said}");
    let pages = sandbox.client.ask("resources/list", json!({})).await;
    assert_eq!(pages["result"]["resources"], json!([]), "{pages}");
    let refused = sandbox
        .client
        .ask(
            "tools/call",
            json!({"name": crate::card::CARD_TOOL, "arguments": {}}),
        )
        .await;
    assert_eq!(refused["error"]["code"], -32602, "{refused}");
    let asked = sandbox
        .client
        .call("snob_probe", json!({"ask": true}))
        .await;
    assert!(asked.get("on_card").is_none(), "{asked}");
    assert!(
        asked["confirmation"].is_string(),
        "asked in the chat: {asked}"
    );
}

/// An account the person did not expose is out of an agent's reach, read
/// from the settings at each call: the one in use is refused with its own
/// code, and another account made active is served.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_not_exposed_is_refused_and_the_others_are_served() {
    let _serial = SERIAL.lock().await;
    let mut sandbox = sandbox().await;
    let served = sandbox.client.call("snob_probe", json!({})).await;
    assert!(served.get("error").is_none(), "{served}");
    let hidden = snob_engine::agents::mcp_server::Stored {
        hidden_accounts: vec![ME],
        ..Default::default()
    };
    snob_engine::agents::mcp_server::keep(&sandbox.paths, &hidden).unwrap();
    let refused = sandbox.client.call("snob_probe", json!({})).await;
    assert_eq!(refused["error"]["code"], "account_not_exposed", "{refused}");
    let why = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(
        why.contains("Accounts to expose") && why.contains("snob mcp settings --expose-account"),
        "{refused}"
    );
    sandbox.switch_to(OTHER);
    let served = sandbox.client.call("snob_probe", json!({})).await;
    assert!(served.get("error").is_none(), "{served}");
    let listed = sandbox.client.call("snob_status", json!({})).await;
    assert!(listed.get("error").is_none(), "{listed}");
}

/// A server whose binary changed refuses a call before it opens the
/// engine, which would settle a layout and let go of running browsers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upgraded_server_opens_nothing_and_runs_nothing() {
    let _serial = SERIAL.lock().await;
    let mut sandbox = sandbox_from(Some("snob-as-started")).await;
    let ran = RUNS.load(Ordering::SeqCst);
    std::fs::write(sandbox.server.launch.exe.clone(), b"an upgrade, longer").unwrap();
    let told = sandbox.client.call("snob_probe", json!({})).await;
    assert_eq!(told["error"]["code"], "upgraded", "{told}");
    assert!(!sandbox.server.env.opened(), "the engine was not opened");
    assert_eq!(RUNS.load(Ordering::SeqCst), ran);
}

/// What one call leaves on the engine's runtime, as the link to the
/// browsers' owner is left there (`b0cd9e5`), still answers the next:
/// every call runs on the server's one runtime, never on one of its own
/// dropped when it ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_calls_in_a_row_reach_the_owner() {
    let _serial = SERIAL.lock().await;
    let mut sandbox = sandbox().await;
    let made = sandbox
        .client
        .call("snob_probe", json!({"link": "make"}))
        .await;
    assert_eq!(made["reached"], true, "{made}");
    let reached = sandbox
        .client
        .call("snob_probe", json!({"link": "reach"}))
        .await;
    assert_eq!(reached["reached"], true, "{reached}");
}

/// No document and no answer an agent is handed carries a picture's
/// address: every sample through `answer::document`, under both of its
/// rules for addresses, and an answer of each builder of `answer.rs`
/// through the one exit every answer leaves by (`saying`). The inline
/// tools not yet moved onto a use case are not called here: they build
/// their answers with those builders, and their real calls run in
/// snob-cli's binary tests.
#[test]
fn no_answer_carries_a_media_address_or_a_pfp_url() {
    let planted = json!({
        "pfp_url": CDN,
        "external_url": "https://example.com/mine",
        "followed_by": {"accounts": [{"username": "a", "pfp_url": CDN}]},
        "posts": [{
            "pk": "1",
            "thumbnail": CDN,
            "cover": "https://cdn.fbsbx.com/v/t59/cover.jpg?oh=1",
            "owner": {"pfp_url": CDN},
            "caption": "seen at https://lookaside.fbsbx.com/x.jpg today",
        }],
        "items": [{
            "video": "https://video.fbcdn.net/x.mp4",
            "elsewhere": "https://media.example/a.mp4",
        }],
    });
    let mut samples = snob_core::doc::samples();
    samples.push(("planted", planted.clone()));
    let about = |addresses| Told {
        drops: &[],
        outcome: snob_core::outcome::Outcome::Ok,
        reason: None,
        carry: snob_core::doc::Carry::Beside,
        name: "sample",
        addresses,
    };
    for (name, sample) in samples {
        for shape in [
            Shape::Whole,
            Shape::Paged {
                rows: Some("posts"),
                offset: 0,
                limit: None,
                brief: false,
            },
        ] {
            let told = document::told(sample.clone(), about(Addresses::OwnLinkOnly), &shape);
            assert_none(&told.body, name, &|text| {
                off_instagram(text) || names_a_media_host(text)
            });
            let told = document::told(sample.clone(), about(Addresses::Chosen), &shape);
            assert_none(&told.body, name, &names_a_media_host);
        }
    }

    let builders = [
        crate::answer::json_object(planted.clone()),
        crate::answer::status_result(planted.clone(), snob_core::outcome::Outcome::Ok),
        crate::answer::changes_result(planted.clone()),
        crate::answer::scan_result(planted.clone(), &[]),
        crate::answer::media_document(planted.clone(), Vec::new(), false, true),
        crate::answer::paged_object_list(
            planted.clone(),
            "posts",
            0,
            None,
            false,
            true,
            Vec::new(),
            false,
        ),
        crate::answer::paged_array(std::slice::from_ref(&planted), 0, None, true),
        crate::answer::from_error(&anyhow::anyhow!("failed"), &[], Some(planted.clone())),
    ];
    for told in builders {
        let result = crate::result(told, "snob_probe");
        assert_no_media(result.structured_content.as_ref().unwrap());
        let text = serde_json::to_value(&result.content[0]).unwrap();
        assert!(
            !names_a_media_host(text["text"].as_str().unwrap()),
            "{text}"
        );
    }
}
