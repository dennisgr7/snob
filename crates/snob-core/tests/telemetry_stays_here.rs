//! What snob records of its own use stays on this computer (AGENTS.md, rule
//! 17). `tests/telemetry.rs` holds what is *in* a record; this holds where it
//! goes: nothing sends it, because nothing that could send anything reads it.
//!
//! **Only [`READERS`] read the telemetry file**: its store (`store::telemetry`),
//! the engine's reading of it (`telemetry::read`) and its folder
//! (`telemetry_dir`). Everything else records, which is a one-way call. And
//! **none of them names a way to send over the network** ([`SENDERS`]): a
//! program that can read the file and has a socket is one line from an upload,
//! so the two are never in a file together, and the code that does send (the
//! update check, the webhook, the Instagram client) cannot read it.
//!
//! A new reader of the file is a new use case or a new part of the recorder:
//! add its place to [`READERS`] with its reason, in the commit that adds it.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// What reads the telemetry file or says where it is.
const READS: [&str; 3] = ["store::telemetry", "telemetry::read", "telemetry_dir("];

/// What can send something over the network, in any of its spellings.
const SENDERS: [&str; 11] = [
    "reqwest",
    "snob_ig::http",
    "snob_ig::client",
    "hyper",
    "TcpStream",
    "UdpSocket",
    "std::net",
    "tokio::net",
    "WebhookClient",
    "IgClient",
    "CdnClient",
];

/// The places that read it, each a path prefix with its reason.
const READERS: [(&str, &str); 5] = [
    (
        "crates/snob-engine/src/api/telemetry/",
        "the use cases that show, export and forget what was recorded, for the person who recorded it",
    ),
    (
        "crates/snob-engine/src/store/telemetry",
        "the store itself and its tests",
    ),
    (
        "crates/snob-engine/src/telemetry/",
        "the recorder, the reading of it back and the offer",
    ),
    (
        "crates/snob-engine/src/store/paths.rs",
        "where the folder is: it names it and opens nothing",
    ),
    (
        "crates/snob-engine/src/local/storage.rs",
        "measures the folder's size from its metadata, never opens a file in it",
    ),
];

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

fn is_reader(file: &str) -> bool {
    READERS.iter().any(|(prefix, _)| file.starts_with(prefix))
}

/// The production lines of `source` that contain any of `names`, as
/// `file:line: name`.
fn naming(file: &str, source: &str, names: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for (number, line) in production_lines(source) {
        for name in names {
            if line.contains(name) {
                found.push(format!("{file}:{number}: `{name}`"));
            }
        }
    }
    found
}

/// The files that read and the files that send, each broken where it names the
/// other kind's thing.
fn broken(files: &[(String, String)]) -> Vec<String> {
    let mut found = Vec::new();
    for (name, source) in files {
        if is_reader(name) {
            found.extend(
                naming(name, source, &SENDERS).into_iter().map(|line| {
                    format!("{line}: a reader of the telemetry file names a way to send")
                }),
            );
        } else {
            found.extend(
                naming(name, source, &READS)
                    .into_iter()
                    .map(|line| format!("{line}: reads the telemetry file and is no reader")),
            );
        }
    }
    found
}

#[test]
fn only_its_readers_read_the_telemetry_file_and_none_of_them_can_send() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = production_sources(&root);
    assert!(
        files.len() > 100,
        "the walk read {} production files, so it is not reading the workspace",
        files.len()
    );
    let found = broken(&files);
    assert!(
        found.is_empty(),
        "{}\n\nWhat snob records of its own use stays on this computer. Record from anywhere \
         with `telemetry::record`; read it only from the places in READERS, which have no way \
         to send over the network.",
        found.join("\n")
    );
}

#[test]
fn every_reader_exists_and_says_why() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = production_sources(&root);
    for (prefix, reason) in READERS {
        assert!(!reason.trim().is_empty(), "{prefix} has no reason");
        assert!(
            files.iter().any(|(name, _)| name.starts_with(prefix)),
            "{prefix} is in READERS and holds no file: remove its row"
        );
    }
}

#[test]
fn a_reader_that_can_send_and_a_sender_that_reads_are_caught() {
    let files = [
        (
            "crates/snob-engine/src/telemetry/upload.rs".to_string(),
            "// reqwest in a comment\nuse snob_ig::http::reqwest;\nfn up() {}\n".to_string(),
        ),
        (
            "crates/snob-engine/src/api/telemetry/export.rs".to_string(),
            "use crate::telemetry::read;\nfn f() { telemetry::read::export(p) }\n".to_string(),
        ),
        (
            "crates/snob-engine/src/platform/update.rs".to_string(),
            "use crate::store::telemetry::Telemetry;\nfn f() { telemetry::record(e) }\n"
                .to_string(),
        ),
        (
            "crates/snob-engine/src/automation/monitor/webhook.rs".to_string(),
            "use crate::telemetry;\nfn f() { telemetry::record(Event::Sent) }\n#[cfg(test)]\nmod tests { fn t() { telemetry::read::kept(p); } }\n"
                .to_string(),
        ),
    ];
    assert_eq!(
        broken(&files),
        [
            "crates/snob-engine/src/telemetry/upload.rs:2: `reqwest`: a reader of the telemetry file names a way to send",
            "crates/snob-engine/src/telemetry/upload.rs:2: `snob_ig::http`: a reader of the telemetry file names a way to send",
            "crates/snob-engine/src/platform/update.rs:1: `store::telemetry`: reads the telemetry file and is no reader",
        ]
    );
}
