//! Every call snob may send is a value in `snob_ig::allowlist`; call sites
//! pass those values rather than raw Instagram API paths or Relay operation
//! names (docs/instagram.md, "Allowlist").
//!
//! **What this checks**, reading production code of `snob-ig` and `snob-engine`:
//! - No string literal outside [`API_PATH_FILES`] contains an Instagram API
//!   path (`/api/v1/`, `/api/graphql`, `/graphql/query`, `/ajax/`,
//!   `/web/search/`, `/async/wbloks/`). The reads the client without a browser
//!   makes by path are held to the allowlist where they leave, in
//!   `transport::get_body` (`allowlist::refused_direct`).
//! - No string literal outside [`RELAY_OP_FILES`] names a Relay operation
//!   (`Polaris*Query*`, `Polaris*Mutation*`, `usePolaris*`, `useIGD*`).

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// Instagram API path markers forbidden in production string literals outside
/// [`API_PATH_FILES`].
const API_PATHS: [&str; 7] = [
    "/api/v1/",
    "/api/v2/",
    "/api/graphql",
    "/graphql/query",
    "/ajax/",
    "/web/search/",
    "/async/wbloks/",
];

/// Files in `snob-ig` and `snob-engine` allowed to hold Instagram API path
/// string literals, each with its reason.
const API_PATH_FILES: [(&str, &str); 8] = [
    (
        "crates/snob-ig/src/allowlist/ops.rs",
        "defines Family endpoints, Rest::path(), and APP_READS paths",
    ),
    (
        "crates/snob-ig/src/allowlist/validate.rs",
        "holds the registry's paths and the direct transport's (`refused_direct`)",
    ),
    (
        "crates/snob-ig/src/graphql.rs",
        "defines Mutation::path() (/api/graphql)",
    ),
    (
        "crates/snob-ig/src/web/mod.rs",
        "defines BULK_ROUTE_DEFINITIONS, NAVIGATION, and SHOW_MANY",
    ),
    (
        "crates/snob-ig/src/web/relay.rs",
        "inspects observed app Relay, REST, and ajax calls on the document to extract tokens",
    ),
    (
        "crates/snob-ig/src/client/transport.rs",
        "maps /api/graphql and /graphql/query to the closed telemetry label \"graphql\" in named()",
    ),
    (
        "crates/snob-ig/src/client/read.rs",
        "the reads only the client without a browser (SNOB_NO_BROWSER) makes, which `transport::get_body` refuses unless `allowlist::refused_direct` holds the path",
    ),
    (
        "crates/snob-engine/src/browser/headless/guard.rs",
        "CDP fetch-interception patterns, blocked event paths, and CLAIM_HANDED_OUT",
    ),
];

/// Files in `snob-ig` and `snob-engine` allowed to hold Relay operation name
/// string literals, each with its reason.
const RELAY_OP_FILES: [(&str, &str); 3] = [
    (
        "crates/snob-ig/src/allowlist/ops.rs",
        "defines Operation and APP_READS friendly names",
    ),
    (
        "crates/snob-ig/src/graphql.rs",
        "defines Mutation friendly names",
    ),
    (
        "crates/snob-ig/src/web/looked.rs",
        "defines the story seen's friendly name, its one opening in no_seen.rs",
    ),
];

#[test]
fn api_paths_and_relay_operations_appear_only_in_allowlist_modules() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = scoped_files(&root);
    assert!(
        files.len() > 80,
        "the walk read {} files in snob-ig and snob-engine",
        files.len()
    );
    let tests = test_modules(&files);
    let mut violations = Vec::new();
    for (name, contents) in &files {
        if is_test_file(name, &tests) {
            continue;
        }
        violations.extend(check_file(name, contents));
    }
    assert!(
        violations.is_empty(),
        "raw Instagram API path or Relay operation name outside the allowlist:\n{}\n\n\
         Pass a value of `snob_ig::allowlist` (`Operation`, `Rest`, or the `web::*` \
         constants) instead of a raw path or operation name.",
        violations.join("\n")
    );
}

#[test]
fn every_allowlist_exception_file_exists_and_is_live() {
    let Some(root) = repo_root() else {
        return;
    };
    for (path, why) in API_PATH_FILES {
        assert!(!why.trim().is_empty(), "{path}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        let hits = production_lines(&contents).iter().any(|(_, line)| {
            string_literals(line)
                .iter()
                .any(|lit| API_PATHS.iter().any(|p| lit.contains(p)))
        });
        assert!(
            hits,
            "{path} no longer holds an API path literal: remove its row from API_PATH_FILES"
        );
    }
    for (path, why) in RELAY_OP_FILES {
        assert!(!why.trim().is_empty(), "{path}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        let hits = production_lines(&contents)
            .iter()
            .any(|(_, line)| string_literals(line).iter().any(|lit| is_relay_op(lit)));
        assert!(
            hits,
            "{path} no longer holds a Relay operation literal: remove its row from RELAY_OP_FILES"
        );
    }
}

fn scoped_files(root: &std::path::Path) -> Vec<(String, String)> {
    source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            if !(name.starts_with("crates/snob-ig/src/")
                || name.starts_with("crates/snob-engine/src/"))
            {
                return None;
            }
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect()
}

fn check_file(name: &str, contents: &str) -> Vec<String> {
    let allow_path = API_PATH_FILES.iter().any(|(p, _)| *p == name);
    let allow_op = RELAY_OP_FILES.iter().any(|(p, _)| *p == name);
    if allow_path && allow_op {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (num, line) in production_lines(contents) {
        for lit in string_literals(line) {
            if !allow_path {
                for marker in API_PATHS {
                    if lit.contains(marker) {
                        found.push(format!(
                            "{name}:{num}: API path literal `{lit}` outside API_PATH_FILES"
                        ));
                        break;
                    }
                }
            }
            if !allow_op && is_relay_op(&lit) {
                found.push(format!(
                    "{name}:{num}: Relay operation literal `{lit}` outside RELAY_OP_FILES"
                ));
            }
        }
    }
    found
}

/// Extracts string literal contents from a single line of Rust code, stopping
/// at an unquoted `//` comment.
fn string_literals(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        // Line comment outside a string literal.
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            break;
        }
        // Raw string literal: r"..." or r#"..."# (not preceded by an identifier char).
        if bytes[i] == b'r'
            && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'))
        {
            let mut hashes = 0;
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'"' {
                let content_start = j + 1;
                let mut k = content_start;
                let mut closed = false;
                while k < bytes.len() {
                    if bytes[k] == b'"'
                        && k + hashes < bytes.len()
                        && bytes[k + 1..=k + hashes].iter().all(|&b| b == b'#')
                    {
                        out.push(line[content_start..k].to_string());
                        i = k + 1 + hashes;
                        closed = true;
                        break;
                    }
                    k += 1;
                }
                if !closed {
                    break;
                }
                continue;
            }
        }
        // Character literal: skip `'x'` or `'\''` so `'"'` does not open a string.
        if bytes[i] == b'\'' {
            if i + 2 < bytes.len() && bytes[i + 1] == b'\\' && i + 3 < bytes.len() {
                i += 4;
                continue;
            }
            if i + 2 < bytes.len() && bytes[i + 2] == b'\'' {
                i += 3;
                continue;
            }
        }
        // Regular string literal `"..."`.
        if bytes[i] == b'"' {
            let start = i + 1;
            let mut k = start;
            let mut escaped = false;
            let mut closed = false;
            while k < bytes.len() {
                if escaped {
                    escaped = false;
                } else if bytes[k] == b'\\' {
                    escaped = true;
                } else if bytes[k] == b'"' {
                    out.push(line[start..k].to_string());
                    i = k + 1;
                    closed = true;
                    break;
                }
                k += 1;
            }
            if !closed {
                break;
            }
            continue;
        }
        i += 1;
    }
    out
}

/// Whether `lit` contains a Relay query or mutation operation name.
fn is_relay_op(lit: &str) -> bool {
    for word in lit.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if word.starts_with("usePolaris") || word.starts_with("useIGD") {
            return true;
        }
        if word.starts_with("Polaris")
            && (word.contains("Query") || word.contains("Mutation"))
            && word.len() > "PolarisQuery".len()
        {
            return true;
        }
    }
    false
}

#[test]
fn planted_raw_paths_and_relay_ops_are_caught_and_allowlist_values_pass() {
    for (file, line) in [
        (
            "crates/snob-ig/src/client/posts.rs",
            r#"    let _ = self.get("/api/v1/direct_v2/inbox/", &[], "").await?;"#,
        ),
        (
            "crates/snob-engine/src/actions/profile.rs",
            r#"    let url = format!("{base}/api/graphql");"#,
        ),
        (
            "crates/snob-engine/src/browser/headless/live.rs",
            r#"    let path = "/ajax/bz";"#,
        ),
        (
            "crates/snob-ig/src/client/read.rs",
            r#"    const OP: &str = "PolarisDirectInboxQuery";"#,
        ),
        (
            "crates/snob-engine/src/actions/writes/like.rs",
            r#"    const OP: &str = "usePolarisCommentLikeMutation";"#,
        ),
    ] {
        assert_eq!(
            check_file(file, line).len(),
            1,
            "raw path or Relay op missed: {file}: {line}"
        );
    }

    // Passing allowlist values, route names, comments, and #[cfg(test)] passes.
    let clean = "\
// Call /api/v1/friendships/ through Rest::Followers, never a literal.
fn read() {
    let _ = Operation::ProfilePage;
    let _ = Rest::MediaInfo(pk);
    let _ = \"PolarisErrorRoute\";
}
#[cfg(test)]
mod tests {
    const _TEST: &str = \"/api/v1/direct_v2/inbox/\";
}
";
    assert!(check_file("crates/snob-ig/src/client/posts.rs", clean).is_empty());
}
