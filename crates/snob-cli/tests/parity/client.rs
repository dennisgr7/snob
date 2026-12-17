//! The harness of the parity binary: the real `snob` in a sandbox, a fake
//! Instagram, a client of `snob mcp`, and the one comparison of a command's
//! JSON with what its tool hands an agent.
//!
//! **Copied from `sandbox.rs`, not moved**: that file is never split, so the
//! exact names `.config/nextest.toml` filters on stay where they are.
//!
//! The comparison undoes the documented transforms alone (the keys an agent is
//! never handed, the media strip, `exit` and the hint) and then requires the
//! two documents to be equal, but at the keys a file's [`Row`] tables name.
//! A tool that hands a list back a page at a time is compared page by page by
//! its own file.

// Each file of the binary uses a part of the harness, and not the same part.
#![allow(dead_code)]

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use snob_core::Pk;
use wiremock::matchers::{method, path as url_path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A session cookie's worth of digits, which is all the shape anything checks.
pub const SESSIONID: &str = "42%3Asandbox%3A17";

/// Given explicitly so nothing goes looking for an installed browser.
pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                      (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

/// The account the fake Instagram answers about, and the one the session is.
pub const PK: Pk = Pk::new(42);

/// One key at which the two fronts are allowed to differ.
#[derive(Debug, Clone, Copy)]
pub struct Row {
    /// The tool whose answer it is (`snob_whoami`).
    pub tool: &'static str,
    /// The key, as a JSON pointer into the document (`/error/url`).
    pub at: &'static str,
    /// Why they differ, or what will make them agree.
    pub why: &'static str,
}

/// Every file's [`Row`]s of differences on purpose.
pub fn differs() -> impl Iterator<Item = &'static Row> {
    [
        crate::autojobs::DIFFERS,
        crate::config::DIFFERS,
        crate::failures::DIFFERS,
        crate::likers::DIFFERS,
        crate::login::DIFFERS,
        crate::lists::DIFFERS,
        crate::home::DIFFERS,
        crate::media::DIFFERS,
        crate::posts::DIFFERS,
        crate::profile::DIFFERS,
        crate::scan::DIFFERS,
        crate::sign_out::DIFFERS,
        crate::status::DIFFERS,
        crate::whoami::DIFFERS,
        crate::writes::DIFFERS,
    ]
    .into_iter()
    .flatten()
}

/// Every file's [`Row`]s of differences still to fix.
pub fn known_divergence() -> impl Iterator<Item = &'static Row> {
    [
        crate::autojobs::KNOWN_DIVERGENCE,
        crate::config::KNOWN_DIVERGENCE,
        crate::failures::KNOWN_DIVERGENCE,
        crate::home::KNOWN_DIVERGENCE,
        crate::likers::KNOWN_DIVERGENCE,
        crate::login::KNOWN_DIVERGENCE,
        crate::lists::KNOWN_DIVERGENCE,
        crate::media::KNOWN_DIVERGENCE,
        crate::posts::KNOWN_DIVERGENCE,
        crate::profile::KNOWN_DIVERGENCE,
        crate::scan::KNOWN_DIVERGENCE,
        crate::sign_out::KNOWN_DIVERGENCE,
        crate::status::KNOWN_DIVERGENCE,
        crate::whoami::KNOWN_DIVERGENCE,
        crate::writes::KNOWN_DIVERGENCE,
    ]
    .into_iter()
    .flatten()
}

/// Requires `agent`, the `structuredContent` of `tool`'s answer, to be the
/// command line's `cli` document as an agent is handed it: without the keys
/// in `drops` (the document's `AGENT_DROPS`, dotted for one under a key), without a `pfp_url` and with
/// every CDN address null, and with `exit` beside it when the command exited
/// with any other token than `ok`.
pub fn agree(tool: &str, cli: &Value, exit: &str, drops: &[&str], agent: &Value) {
    let mut expected = cli.clone();
    for path in drops {
        drop_at(&mut expected, &path.split('.').collect::<Vec<_>>());
    }
    strip_media(&mut expected);

    let mut told = agent.clone();
    if let Some(fields) = told.as_object_mut() {
        let said = fields.remove("exit");
        let wanted = (exit != "ok").then(|| Value::from(exit));
        assert_eq!(said, wanted, "{tool}: the agent's exit: {agent}");
        fields.remove("hint");
        if let Some(error) = fields.get_mut("error").and_then(Value::as_object_mut) {
            error.remove("hint");
        }
    }

    for row in differs()
        .chain(known_divergence())
        .filter(|row| row.tool == tool)
    {
        for side in [&mut expected, &mut told] {
            remove_at(side, row.at);
        }
    }
    assert_eq!(
        told, expected,
        "{tool}: what the agent was handed is not the command's document"
    );
}

/// The key `path` ends in taken out of `value`, through every array on the
/// way, as the server takes out a document's `AGENT_DROPS`.
fn drop_at(value: &mut Value, path: &[&str]) {
    match (value, path) {
        (Value::Array(items), _) => items.iter_mut().for_each(|item| drop_at(item, path)),
        (Value::Object(fields), [key]) => {
            fields.remove(*key);
        }
        (Value::Object(fields), [key, rest @ ..]) => {
            if let Some(inner) = fields.get_mut(*key) {
                drop_at(inner, rest);
            }
        }
        _ => {}
    }
}

/// The media strip every document passes on its way to an agent.
pub fn strip_media(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.remove("pfp_url");
            fields.values_mut().for_each(strip_media);
        }
        Value::Array(items) => items.iter_mut().for_each(strip_media),
        Value::String(text) if is_a_cdn_address(text) => *value = Value::Null,
        _ => {}
    }
}

fn is_a_cdn_address(text: &str) -> bool {
    url::Url::parse(text)
        .ok()
        .and_then(|address| address.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|host| {
            ["cdninstagram.com", "fbcdn.net"]
                .iter()
                .any(|cdn| host == *cdn || host.ends_with(&format!(".{cdn}")))
        })
}

fn remove_at(value: &mut Value, pointer: &str) {
    let Some((parent, key)) = pointer.rsplit_once('/') else {
        return;
    };
    match value.pointer_mut(parent) {
        Some(Value::Object(fields)) => {
            fields.remove(key);
        }
        Some(Value::Array(items)) => {
            if let Ok(at) = key.parse::<usize>()
                && at < items.len()
            {
                items.remove(at);
            }
        }
        _ => {}
    }
}

/// The real binary, aimed at one sandbox and, when given, one fake Instagram.
pub fn command(root: &Path, instagram: Option<&MockServer>) -> Command {
    command_of(Path::new(env!("CARGO_BIN_EXE_snob")), root, instagram)
}

/// The same, for a copy of the binary at `program`.
pub fn command_of(program: &Path, root: &Path, instagram: Option<&MockServer>) -> Command {
    let mut command = Command::new(program);
    command.arg("--sandbox-root").arg(root);
    if let Some(server) = instagram {
        command.arg("--ig-base-url").arg(server.uri());
    }
    command.env("NO_COLOR", "1");
    command.env("SNOB_FFMPEG", root.join("no-ffmpeg-here"));
    for inherited in [
        "SNOB_ACCOUNT",
        "SNOB_CSRFTOKEN",
        "SNOB_SIGNING_KEY",
        "SNOB_MCP_KEY",
        "SNOB_MCP_TOKEN",
        "SNOB_IGNORE_COOLDOWN",
        "SNOB_LOG",
        "SSH_CONNECTION",
        "SSH_CLIENT",
        "SSH_TTY",
        "SNOB_TEST_UPDATE_ORIGIN",
        "SNOB_FLAGS",
    ] {
        command.env_remove(inherited);
    }
    for recording in snob_engine::telemetry::setting::VARIABLES {
        command.env_remove(recording);
    }
    command
}

/// Runs the binary against one sandbox, and says what it did.
pub fn snob(root: &Path, instagram: Option<&MockServer>, args: &[&str]) -> Output {
    snob_with(root, instagram, &[], args)
}

/// The same, with these variables set.
pub fn snob_with(
    root: &Path,
    instagram: Option<&MockServer>,
    env: &[(&str, &str)],
    args: &[&str],
) -> Output {
    command(root, instagram)
        .args(args)
        .envs(env.iter().copied())
        .output()
        .expect("the binary runs")
}

/// The same, with something on standard input.
pub fn snob_typing(root: &Path, instagram: &MockServer, args: &[&str], typed: &str) -> Output {
    use std::io::Write;

    let mut child = command(root, Some(instagram))
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the binary runs");
    child
        .stdin
        .as_mut()
        .expect("stdin was piped")
        .write_all(typed.as_bytes())
        .expect("the binary reads what it is given");
    child.wait_with_output().expect("the binary finishes")
}

pub fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

/// What the run printed, read as the JSON document it has to be.
pub fn json(output: &Output) -> Value {
    serde_json::from_str(&stdout(output))
        .unwrap_or_else(|e| panic!("not JSON ({e}): {}{}", stdout(output), stderr(output)))
}

/// The token of the code the run exited with, as `--json` and MCP say it.
pub fn exit_token(output: &Output) -> &'static str {
    match output.status.code() {
        Some(0) => "ok",
        Some(1) => "error",
        Some(3) => "no_session",
        Some(4) => "challenge",
        Some(5) => "rate_limited",
        Some(130) => "interrupted",
        other => panic!("not an exit snob says as a token: {other:?}"),
    }
}

/// An Instagram that answers everything a run needs and nothing it does not.
///
/// `followers` and `following` are the counters the profile declares; the lists
/// themselves come back with that many made-up accounts.
pub async fn fake_instagram(followers: u64, following: u64) -> MockServer {
    let server = MockServer::start().await;

    // `validate()`: the session works, told apart from a walk by `count=1`.
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/friendships/{PK}/following/")))
        .and(query_param("count", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"users":[]}"#))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/users/{PK}/info/")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"user":{"pk":42,"username":"me","full_name":"Me"}}"#),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"data":{{"user":{{"id":"{PK}","username":"me",
                "edge_followed_by":{{"count":{followers}}},
                "edge_follow":{{"count":{following}}}}}}}}}"#
        )))
        .mount(&server)
        .await;

    for (kind, count) in [("followers", followers), ("following", following)] {
        let users: Vec<String> = (0..count)
            .map(|n| format!(r#"{{"pk":{},"username":"user{n}"}}"#, 1_000 + n))
            .collect();
        Mock::given(method("GET"))
            .and(path_regex(format!(r"^/api/v1/friendships/\d+/{kind}/$")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(format!(r#"{{"users":[{}]}}"#, users.join(","))),
            )
            .mount(&server)
            .await;
    }

    server
}

/// Pastes `sessionid` into `snob login --paste`, with `args` besides.
pub fn paste(root: &Path, instagram: &MockServer, sessionid: &str, args: &[&str]) -> Output {
    let mut all = vec!["login", "--paste", "--user-agent", UA];
    all.extend_from_slice(args);
    snob_typing(root, instagram, &all, &format!("{sessionid}\n"))
}

/// Logs a sandbox in, so a test starts from a machine that has a session.
pub fn log_in(root: &Path, instagram: &MockServer) {
    let out = paste(root, instagram, SESSIONID, &[]);
    assert!(
        out.status.success(),
        "the sandbox could not log in: {}{}",
        stdout(&out),
        stderr(&out)
    );
}

/// One `snob mcp` over its standard input and output, spoken to as a client
/// on the 2025-11-25 revision does.
pub struct McpClient {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
    next: u64,
    /// What the person answers when the server asks with
    /// `elicitation/create`; `None` is a client that never expects to be asked.
    /// An object with an `error` key is sent back as a JSON-RPC error.
    pub answer: Option<Value>,
    /// The `_meta` every request carries on the stateless revision.
    meta: Option<Value>,
    /// What `tools/list` says each tool answers (`outputSchema`), read at
    /// the first call.
    shapes: Option<std::collections::HashMap<String, Value>>,
}

impl McpClient {
    pub async fn start(root: &Path, instagram: &MockServer, args: &[&str]) -> Self {
        Self::start_with(root, instagram, args, serde_json::json!({})).await
    }

    /// The same, declaring `capabilities` at `initialize`.
    pub async fn start_with(
        root: &Path,
        instagram: &MockServer,
        args: &[&str],
        capabilities: Value,
    ) -> Self {
        let client = Self::spawn(root, instagram, args, &[]);
        client.initialize(capabilities).await
    }

    /// [`McpClient::start`], the server started with these variables set.
    pub async fn start_in(
        root: &Path,
        instagram: &MockServer,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Self {
        let client = Self::spawn(root, instagram, args, env);
        client.initialize(serde_json::json!({})).await
    }

    /// The handshake of a client on 2025-11-25, declaring `capabilities`.
    async fn initialize(mut self, capabilities: Value) -> Self {
        let hello = self
            .ask(
                "initialize",
                serde_json::json!({
                    "protocolVersion": "2025-11-25",
                    "capabilities": capabilities,
                    "clientInfo": { "name": "test", "version": "0" }
                }),
            )
            .await;
        assert_eq!(hello["result"]["serverInfo"]["name"], "snob", "{hello}");
        self.send(serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        self
    }

    /// A client on 2026-07-28: no `initialize`, and the revision and the
    /// capabilities in the `_meta` of every request.
    pub fn stateless(root: &Path, instagram: &MockServer, capabilities: Value) -> Self {
        let mut client = Self::spawn(root, instagram, &[], &[]);
        client.meta = Some(serde_json::json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": capabilities,
            "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "0" }
        }));
        client
    }

    fn spawn(root: &Path, instagram: &MockServer, args: &[&str], env: &[(&str, &str)]) -> Self {
        use tokio::io::AsyncBufReadExt;
        let program = Path::new(env!("CARGO_BIN_EXE_snob"));
        let mut command = tokio::process::Command::from(command_of(program, root, Some(instagram)));
        command
            .arg("mcp")
            .args(args)
            .envs(env.iter().copied())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        let mut child = command.spawn().expect("the binary runs");
        let stdin = child.stdin.take().unwrap();
        let lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
        Self {
            child,
            stdin,
            lines,
            next: 0,
            answer: None,
            meta: None,
            shapes: None,
        }
    }

    async fn send(&mut self, message: Value) {
        use tokio::io::AsyncWriteExt;
        let mut line = message.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.unwrap();
        self.stdin.flush().await.unwrap();
    }

    /// Sends a request and waits for its answer, stepping over notifications.
    pub async fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        let mut params = params;
        if let Some(meta) = &self.meta {
            params["_meta"] = meta.clone();
        }
        self.send(
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        )
        .await;
        self.read_until(id, method).await
    }

    /// Reads until the answer to request `id`, answering a question the
    /// server asks on the way with [`McpClient::answer`].
    async fn read_until(&mut self, id: u64, method: &str) -> Value {
        let answer = async {
            while let Some(line) = self.lines.next_line().await.unwrap() {
                let message: Value = serde_json::from_str(&line).unwrap();
                if message["method"] == "elicitation/create" {
                    let answer = self.answer.clone().expect("the server asked, unexpectedly");
                    let reply = match answer.get("error") {
                        Some(error) => serde_json::json!({
                            "jsonrpc": "2.0", "id": message["id"].clone(), "error": error
                        }),
                        None => serde_json::json!({
                            "jsonrpc": "2.0", "id": message["id"].clone(), "result": answer
                        }),
                    };
                    self.send(reply).await;
                    continue;
                }
                if message["id"] == id {
                    return message;
                }
            }
            panic!("the server went away before answering {method}");
        };
        tokio::time::timeout(std::time::Duration::from_secs(60), answer)
            .await
            .expect("an answer within a minute")
    }

    /// One tool called, and its `result`, **which is held to the shape the
    /// tool declares** (`outputSchema`), whatever the test asks of it.
    pub async fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let answer = self
            .ask(
                "tools/call",
                serde_json::json!({ "name": tool, "arguments": arguments }),
            )
            .await;
        let result = answer["result"].clone();
        if let Some(body) = result.get("structuredContent")
            && let Some(shape) = self.shape_of(tool).await
            && let Err(why) = snob_core::doc::schema::accepts(&shape, body)
        {
            panic!("{tool} answered outside the shape it declares: {why}\n{body}");
        }
        result
    }

    /// The `outputSchema` `tool` is listed with, if any.
    async fn shape_of(&mut self, tool: &str) -> Option<Value> {
        if self.shapes.is_none() {
            let listed = self.ask("tools/list", serde_json::json!({})).await;
            let shapes = listed["result"]["tools"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|listed| {
                    let shape = listed.get("outputSchema")?.clone();
                    Some((listed["name"].as_str()?.to_string(), shape))
                })
                .collect();
            self.shapes = Some(shapes);
        }
        self.shapes.as_ref()?.get(tool).cloned()
    }
}

/// The jobs of one sandbox, stopped and waited for when this goes.
pub struct Jobs<'a> {
    pub root: &'a Path,
    pub instagram: &'a MockServer,
}

impl Jobs<'_> {
    /// `snob jobs <verb> …`, read as its JSON.
    pub fn ask(&self, args: &[&str]) -> Value {
        let mut all = vec!["jobs"];
        all.extend_from_slice(args);
        let out = snob(self.root, Some(self.instagram), &all);
        assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
        json(&out)
    }

    /// Every job of every account of the sandbox's, by its directory.
    fn dirs(&self) -> Vec<std::path::PathBuf> {
        let app = snob_engine::local::paths::AppPaths::rooted_at(self.root);
        app.account_dirs()
            .into_iter()
            .flat_map(|pk| {
                std::fs::read_dir(app.account(pk).jobs_dir())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|entry| entry.path().is_dir())
                    .map(|entry| entry.path())
            })
            .collect()
    }
}

impl Drop for Jobs<'_> {
    fn drop(&mut self) {
        for dir in self.dirs() {
            let _ = std::fs::write(dir.join("stop"), b"");
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while self.dirs().iter().any(|dir| {
            snob_engine::local::fs_security::lock_is_held(&dir.join("lock"))
                .ok()
                .flatten()
                .unwrap_or(false)
        }) {
            if std::time::Instant::now() > deadline {
                // Not a panic inside a drop that may be unwinding already.
                eprintln!("a job did not stop within a minute");
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

#[test]
fn a_cdn_address_is_nulled_and_a_pfp_url_removed_at_any_depth() {
    let mut said = serde_json::json!({
        "pfp_url": "https://x.cdninstagram.com/a.jpg",
        "accounts": [{ "username": "a", "pfp_url": "p", "cover": "https://scontent.fbcdn.net/b" }],
        "link": "https://www.instagram.com/a/",
    });
    strip_media(&mut said);
    assert_eq!(
        said,
        serde_json::json!({
            "accounts": [{ "username": "a", "cover": null }],
            "link": "https://www.instagram.com/a/",
        })
    );
}
