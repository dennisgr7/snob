//! The bottom of the stack stays pure, and one place makes HTTP clients
//! (AGENTS.md, "Map"; `layers.rs`).
//!
//! **An HTTP client is built in `snob_ig::http` and nowhere else**
//! ([`CLIENT_BUILDERS`]): `snob_ig::http` re-exports `reqwest` so no manifest
//! declares it, which leaves nothing but this guard between a caller and its own
//! client, with a redirect policy, a TLS root set and no timeout of its own. A
//! new kind of client is a function there, which is where the timeouts, the
//! redirects and the lack of any credential are decided.
//!
//! **`snob-core` does no I/O** ([`CORE_DOES_NO_IO`]): no file, socket, process
//! or environment variable, so what it holds can be tested against any moment
//! and any input and a build of `snob-ig` does not carry the engine's world.
//!
//! **Neither `snob-core` nor `snob-ig` depends on `anyhow`**: they say what
//! went wrong in a type their callers match on (`IgError`, the models'
//! errors); `anyhow` is for the engine and the fronts, which only report.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// The one file that builds a client.
const CLIENT_BUILDER_FILE: &str = "crates/snob-ig/src/http.rs";

/// What builds an HTTP client, whichever way `reqwest` was named: the
/// constructors, the builder, the blocking client and the one-shot functions
/// that make a client of their own.
const CLIENT_BUILDERS: [&str; 6] = [
    "Client::new(",
    "Client::builder(",
    "ClientBuilder",
    "reqwest::get(",
    "reqwest::blocking",
    "Client::default(",
];

/// Where a client is built outside [`CLIENT_BUILDER_FILE`], with its reason.
const CLIENT_EXCEPTIONS: [(&str, &str); 0] = [];

/// What does I/O, or reads what the machine says.
const CORE_DOES_NO_IO: [&str; 7] = [
    "std::fs",
    "std::net",
    "std::process",
    "std::env",
    "tokio::fs",
    "tokio::net",
    "tokio::process",
];

/// The crate that does no I/O and the places in it that may, each with its
/// reason.
const CORE_SRC: &str = "crates/snob-core/src/";
const CORE_IO_EXCEPTIONS: [(&str, &str); 0] = [];

/// The crates that say what went wrong in a type.
const WITHOUT_ANYHOW: [&str; 2] = ["crates/snob-core/Cargo.toml", "crates/snob-ig/Cargo.toml"];

/// Every production `.rs` file under `crates/*/src/` and `apps/*/src/`.
fn production_sources(root: &std::path::Path) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            let in_root = name.starts_with("crates/") || name.starts_with("apps/");
            if !in_root || !name.contains("/src/") {
                return None;
            }
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect();
    let tests = test_modules(&files);
    files.retain(|(name, _)| !is_test_file(name, &tests));
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// Whether `line` has `pattern` starting a path: not the tail of a longer
/// name (`IgClient::new(` is not `Client::new(`).
fn names_whole(line: &str, pattern: &str) -> bool {
    line.match_indices(pattern).any(|(at, _)| {
        !line[..at]
            .chars()
            .next_back()
            .is_some_and(|before| before.is_alphanumeric() || before == '_')
    })
}

/// The production lines of `source` that build an HTTP client.
fn clients_built(file: &str, source: &str) -> Vec<String> {
    production_lines(source)
        .into_iter()
        .flat_map(|(number, line)| {
            CLIENT_BUILDERS
                .into_iter()
                .filter(move |pattern| names_whole(line, pattern))
                .map(move |pattern| format!("{file}:{number}: `{pattern}`"))
        })
        .collect()
}

/// The production lines of `source` that do I/O, including a `use std::{..}`
/// group that brings one in.
fn io_done(file: &str, source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (number, line) in production_lines(source) {
        for pattern in CORE_DOES_NO_IO {
            if names_whole(line, pattern) {
                found.push(format!("{file}:{number}: `{pattern}`"));
            }
        }
        if let Some((_, group)) = line.split_once("use std::{") {
            for module in ["fs", "net", "process", "env"] {
                let named = group
                    .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .any(|word| word == module);
                if named {
                    found.push(format!("{file}:{number}: `std::{module}` in a use group"));
                }
            }
        }
    }
    found
}

/// The dependencies a manifest names, of any section, whose key is `anyhow`.
fn names_anyhow(manifest: &str) -> bool {
    manifest.lines().any(|line| {
        let line = line.trim();
        !line.starts_with('#')
            && line
                .strip_prefix("anyhow")
                .is_some_and(|rest| rest.starts_with(['.', '=', ' ']))
    })
}

#[test]
fn an_http_client_is_built_in_snob_ig_http_alone() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = production_sources(&root);
    assert!(
        files.len() > 100,
        "the walk read {} production files, so it is not reading the workspace",
        files.len()
    );
    let mut found = Vec::new();
    for (name, source) in &files {
        let allowed =
            name == CLIENT_BUILDER_FILE || CLIENT_EXCEPTIONS.iter().any(|(path, _)| path == name);
        if !allowed {
            found.extend(clients_built(name, source));
        }
    }
    assert!(
        found.is_empty(),
        "an HTTP client built outside `snob_ig::http`:\n{}\n\nAdd a function to \
         `crates/snob-ig/src/http.rs` for the kind of client this is, and call it; a client \
         made elsewhere has no timeout, redirect policy or trust of the ones decided there.",
        found.join("\n")
    );
}

#[test]
fn snob_core_does_no_io() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = production_sources(&root);
    let core: Vec<_> = files
        .iter()
        .filter(|(name, _)| name.starts_with(CORE_SRC))
        .collect();
    assert!(
        core.len() > 20,
        "the walk read {} files of snob-core",
        core.len()
    );
    let mut found = Vec::new();
    for (name, source) in core {
        if !CORE_IO_EXCEPTIONS.iter().any(|(path, _)| path == name) {
            found.extend(io_done(name, source));
        }
    }
    assert!(
        found.is_empty(),
        "I/O in snob-core:\n{}\n\nA file, a socket, a process or an environment variable is read \
         in `snob-engine` and handed to the domain as a value.",
        found.join("\n")
    );
}

#[test]
fn snob_core_and_snob_ig_do_not_depend_on_anyhow() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    for manifest in WITHOUT_ANYHOW {
        let text = std::fs::read_to_string(root.join(manifest))
            .unwrap_or_else(|e| panic!("{manifest} could not be read: {e}"));
        assert!(
            !names_anyhow(&text),
            "{manifest} depends on `anyhow`. Say what went wrong in a type its callers match on \
             (`thiserror`); `anyhow` is for the engine and the fronts."
        );
    }
}

#[test]
fn a_client_an_io_and_a_dependency_are_caught() {
    let planted = "\
use reqwest::Client;
fn a() { let c = reqwest::Client::new(); }
fn b() { let c = Client::builder().build(); }
fn c(b: reqwest::ClientBuilder) {}
fn d() { IgClient::new(session, pacer); WebhookClient::new(hook); }
// let c = reqwest::Client::new();
fn e() { let c = http::plain(agent, policy); }
#[cfg(test)]
mod tests {
    fn t() { reqwest::Client::new(); }
}
";
    assert_eq!(
        clients_built("x.rs", planted),
        [
            "x.rs:2: `Client::new(`",
            "x.rs:3: `Client::builder(`",
            "x.rs:4: `ClientBuilder`",
        ]
    );
    let io = "\
use std::{env, io};
use std::collections::BTreeMap;
fn a() { std::fs::read(path); let v = std::env::var(\"X\"); }
// std::net::TcpStream
fn b(clock: &Clock) {}
";
    assert_eq!(
        io_done("c.rs", io),
        [
            "c.rs:1: `std::env` in a use group",
            "c.rs:3: `std::fs`",
            "c.rs:3: `std::env`",
        ]
    );
    assert!(names_anyhow("[dependencies]\nanyhow.workspace = true\n"));
    assert!(names_anyhow("[dev-dependencies]\nanyhow = \"1\"\n"));
    assert!(!names_anyhow(
        "# anyhow = \"1\"\nthiserror.workspace = true\n"
    ));
}
