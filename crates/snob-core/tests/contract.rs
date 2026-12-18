//! A field of a document is never removed and never changes type.
//!
//! The documents of `snob_core::doc` are what a person, a script or an agent
//! reads, each pinned by a `.snap`. Pinning only says the shape is as it was
//! when someone last ran `cargo insta accept`: deleting a field and accepting
//! the new snapshot passes every test, and the diff of the `.snap` is the one
//! place the removal shows. This reads that diff.
//!
//! **What it checks**: every `.snap` under [`SNAPSHOTS`] is compared with its
//! version at the merge base (`CONTRACT_BASE`, else the merge base with
//! `origin/dev`, else `dev`; with none the test says so and passes, as a
//! packaged build does). Every key path the old snapshot had must be in the new
//! one with the same type (an array's elements count as one path, `[]`, and a
//! `null` is no type: a sample holds nothing there). A snapshot that is gone is
//! a document removed. A key added passes.
//!
//! **When this fails**, the change breaks a contract. Put the field back, or
//! keep it and add the new one beside it. If the break is deliberate, a commit
//! that touches that `.snap` carries a line `Contract-break: <why>` in its
//! message, and the reader of the pull request sees it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

mod common;
use common::repo_root;

/// Where the pinned documents are.
const SNAPSHOTS: &str = "crates/snob-core/src/doc/snapshots";

/// The type of a JSON value, `null` apart.
fn kind(value: &serde_json::Value) -> Option<&'static str> {
    use serde_json::Value;
    match value {
        Value::Null => None,
        Value::Bool(_) => Some("bool"),
        Value::Number(_) => Some("number"),
        Value::String(_) => Some("string"),
        Value::Array(_) => Some("array"),
        Value::Object(_) => Some("object"),
    }
}

/// Every key path of `value` with the types seen there; an array's elements
/// are one path, `[]`.
fn paths(
    value: &serde_json::Value,
    at: &str,
    found: &mut BTreeMap<String, BTreeSet<&'static str>>,
) {
    let types = found.entry(at.to_string()).or_default();
    types.extend(kind(value));
    match value {
        serde_json::Value::Object(map) => {
            for (key, inner) in map {
                paths(inner, &format!("{at}.{key}"), found);
            }
        }
        serde_json::Value::Array(items) => {
            for inner in items {
                paths(inner, &format!("{at}[]"), found);
            }
        }
        _ => {}
    }
}

/// The JSON of a snapshot: what follows its header.
fn body(snapshot: &str) -> &str {
    let rest = snapshot.strip_prefix("---").unwrap_or(snapshot);
    rest.split_once("\n---")
        .map_or(snapshot, |(_, body)| body)
        .trim()
}

fn shape(snapshot: &str) -> Result<BTreeMap<String, BTreeSet<&'static str>>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body(snapshot)).map_err(|why| format!("not JSON: {why}"))?;
    let mut found = BTreeMap::new();
    paths(&value, "", &mut found);
    Ok(found)
}

/// What `new` lost of `old`, one sentence each: a key path that is gone, or a
/// type it had and no longer has.
fn broken(old: &str, new: &str) -> Vec<String> {
    let (old, new) = match (shape(old), shape(new)) {
        (Ok(old), Ok(new)) => (old, new),
        (Err(_), Err(_)) => return Vec::new(),
        (Ok(_), Err(why)) | (Err(why), Ok(_)) => {
            return vec![format!(
                "the snapshot stopped or started being JSON ({why})"
            )];
        }
    };
    let mut lost = Vec::new();
    for (path, types) in &old {
        let shown = if path.is_empty() { "(the whole)" } else { path };
        match new.get(path) {
            None => lost.push(format!("`{shown}` is gone")),
            Some(now) => {
                for kind in types.iter().filter(|kind| !now.contains(*kind)) {
                    lost.push(format!(
                        "`{shown}` was a {kind} and is {}",
                        if now.is_empty() {
                            "null".to_string()
                        } else {
                            now.iter().copied().collect::<Vec<_>>().join(" or ")
                        }
                    ));
                }
            }
        }
    }
    lost
}

/// Whether `message` carries a `Contract-break: <why>` line.
fn carries_a_break(message: &str) -> bool {
    message.lines().any(|line| {
        line.strip_prefix("Contract-break:")
            .is_some_and(|why| !why.trim().is_empty())
    })
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The commit the change is measured from.
fn base(root: &Path) -> Option<String> {
    let named = std::env::var("CONTRACT_BASE")
        .ok()
        .filter(|b| !b.is_empty());
    let candidates = named
        .into_iter()
        .chain(["origin/dev".to_string(), "dev".to_string()]);
    for rev in candidates {
        if let Some(found) = git(root, &["merge-base", "HEAD", &rev]) {
            return Some(found.trim().to_string());
        }
    }
    None
}

/// A snapshot that changed against `base`: its old path, its new path (none
/// when it is gone).
fn changed(root: &Path, base: &str) -> Vec<(String, Option<String>)> {
    let Some(listing) = git(
        root,
        &["diff", "--name-status", "-M", base, "--", SNAPSHOTS],
    ) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for line in listing.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["M", path] => found.push((path.to_string(), Some(path.to_string()))),
            ["D", path] => found.push((path.to_string(), None)),
            [status, old, new] if status.starts_with('R') => {
                found.push((old.to_string(), Some(new.to_string())));
            }
            _ => {}
        }
    }
    found
}

#[test]
fn no_field_of_a_document_is_removed_or_retyped() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to compare
    };
    let Some(base) = base(&root) else {
        eprintln!("contract: no merge base with origin/dev or dev here, so nothing to compare");
        return;
    };

    let mut violations = Vec::new();
    for (old_path, new_path) in changed(&root, &base) {
        let Some(old) = git(&root, &["show", &format!("{base}:{old_path}")]) else {
            continue;
        };
        let lost = match &new_path {
            None => vec!["the document is removed".to_string()],
            Some(new_path) => {
                let Ok(new) = std::fs::read_to_string(root.join(new_path)) else {
                    continue;
                };
                broken(&old, &new)
            }
        };
        if lost.is_empty() {
            continue;
        }
        let mut touching = vec!["log", "--format=%B%x00", "-z"];
        let range = format!("{base}..HEAD");
        touching.extend([range.as_str(), "--", old_path.as_str()]);
        if let Some(new_path) = &new_path {
            touching.push(new_path.as_str());
        }
        let broke_on_purpose =
            git(&root, &touching).is_some_and(|messages| messages.split('\0').any(carries_a_break));
        if !broke_on_purpose {
            violations.push(format!("{old_path}: {}", lost.join("; ")));
        }
    }
    assert!(
        violations.is_empty(),
        "{} snapshot(s) lose what a person, a script or an agent reads. Put the field back, or \
         keep it and add the new one beside it; if the break is deliberate, a commit that touches \
         the snapshot says `Contract-break: <why>`:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

fn snapshot(json: &str) -> String {
    format!("---\nsource: crates/x.rs\nexpression: \"y\"\n---\n{json}\n")
}

#[test]
fn a_removed_field_or_a_changed_type_is_caught_and_an_addition_passes() {
    let old = snapshot(r#"{"a": 1, "b": {"c": "x", "d": [{"e": true}]}, "f": null, "g": "text"}"#);

    // Kept, with an addition.
    let kept = snapshot(
        r#"{"a": 2, "b": {"c": "y", "d": [{"e": false, "new": 1}]}, "f": "now set", "g": "text", "h": 3}"#,
    );
    assert!(broken(&old, &kept).is_empty());
    assert!(broken(&old, &old).is_empty());

    // A top-level key gone.
    let lost = snapshot(r#"{"b": {"c": "x", "d": [{"e": true}]}, "f": null, "g": "text"}"#);
    assert_eq!(broken(&old, &lost), ["`.a` is gone"]);

    // A nested key gone, and one inside an array's elements.
    let lost = snapshot(r#"{"a": 1, "b": {"d": [{}]}, "f": null, "g": "text"}"#);
    let found = broken(&old, &lost);
    assert!(found.contains(&"`.b.c` is gone".to_string()), "{found:?}");
    assert!(
        found.contains(&"`.b.d[].e` is gone".to_string()),
        "{found:?}"
    );

    // A type changed, and a value that became null.
    let retyped =
        snapshot(r#"{"a": "1", "b": {"c": "x", "d": [{"e": true}]}, "f": null, "g": null}"#);
    let found = broken(&old, &retyped);
    assert!(
        found.contains(&"`.a` was a number and is string".to_string()),
        "{found:?}"
    );
    assert!(
        found.contains(&"`.g` was a string and is null".to_string()),
        "{found:?}"
    );

    // An array that stopped holding its elements loses the keys of them.
    let emptied = snapshot(r#"{"a": 1, "b": {"c": "x", "d": []}, "f": null, "g": "text"}"#);
    assert_eq!(
        broken(&old, &emptied),
        ["`.b.d[]` is gone", "`.b.d[].e` is gone"]
    );
}

#[test]
fn a_header_is_not_part_of_the_shape() {
    let one = "---\nsource: a\nexpression: \"x\"\n---\n{\"k\": 1}\n";
    let other = "---\nsource: b\nexpression: \"y\"\n---\n{\"k\": 1}\n";
    assert!(broken(one, other).is_empty());
    assert_eq!(body(one), "{\"k\": 1}");
}

#[test]
fn a_contract_break_needs_a_line_with_a_reason() {
    assert!(carries_a_break(
        "Drop the field\n\nContract-break: nobody read it\n"
    ));
    assert!(!carries_a_break("Drop the field\n\nContract-break:\n"));
    assert!(!carries_a_break("Drop the field\n\nContract-break:   \n"));
    assert!(!carries_a_break(
        "Drop the field, a Contract-break: is not a line\n"
    ));
    assert!(!carries_a_break("Drop the field"));
}
