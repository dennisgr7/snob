//! The user's own browser and its cookie store are never touched
//! (AGENTS.md rule 5; docs/instagram.md, "Hard lines").
//!
//! **What this checks**:
//! - No `Cargo.toml` manifest in the repository depends on a browser-cookie
//!   extraction crate.
//! - No production `.rs` line names a user browser's profile directory or
//!   cookie store, outside the listed exceptions (`browser/installed.rs`
//!   looking up installed browser executables under `\Application\`, and
//!   `browser/headless/profile.rs` checking snob's own profile directory for
//!   `Local State` during legacy profile migration).
//! - `--user-data-dir` is set in production code only in
//!   `crates/snob-engine/src/browser/cdp/mod.rs`, where snob launches a
//!   browser on snob's own profile directory.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// Browser-cookie-extraction crates forbidden in every manifest.
const FORBIDDEN_CRATES: [&str; 12] = [
    "rookie",
    "browser-cookie",
    "browser_cookie",
    "browser-cookies",
    "browser_cookies",
    "chrome-cookies",
    "chrome_cookies",
    "sweet-cookie",
    "sweet_cookie",
    "firefox-cookies",
    "firefox_cookies",
    "decrypt-cookies",
];

/// Tokens naming a user browser's profile directory or cookie store.
const USER_BROWSER_TOKENS: [&str; 25] = [
    "User Data",
    "Local State",
    "Login Data",
    "Network/Cookies",
    r"Network\Cookies",
    "cookies.sqlite",
    "Cookies.sqlite",
    "Cookies.binarycookies",
    "Firefox/Profiles",
    r"Firefox\Profiles",
    "Mozilla/Firefox",
    r"Mozilla\Firefox",
    "Application Support/Google",
    "Application Support/Chromium",
    "Application Support/BraveSoftware",
    "Application Support/Microsoft Edge",
    ".config/google-chrome",
    ".config/chromium",
    ".config/BraveSoftware",
    ".config/microsoft-edge",
    "Google/Chrome",
    r"Google\Chrome",
    "BraveSoftware",
    "Microsoft/Edge",
    r"Microsoft\Edge",
];

/// The one production file allowed to pass `--user-data-dir`, pointing it at
/// snob's own profile directory.
const USER_DATA_DIR_OWNER: &str = "crates/snob-engine/src/browser/cdp/mod.rs";

/// Production exceptions for [`USER_BROWSER_TOKENS`]:
/// `(file, token, required context on the same line, reason)`.
const TOKEN_EXCEPTIONS: [(&str, &str, &str, &str); 4] = [
    (
        "crates/snob-engine/src/browser/headless/profile.rs",
        "Local State",
        r#"dir.join("Local State")"#,
        "detects snob's own legacy single profile directory for migration under snob's data dir",
    ),
    (
        "crates/snob-engine/src/browser/installed.rs",
        r"Google\Chrome",
        r"\Application\chrome.exe",
        "locates the installed Chrome executable, never its user-data directory",
    ),
    (
        "crates/snob-engine/src/browser/installed.rs",
        r"Microsoft\Edge",
        r"\Application\msedge.exe",
        "locates the installed Edge executable, never its user-data directory",
    ),
    (
        "crates/snob-engine/src/browser/installed.rs",
        "BraveSoftware",
        r"\Application\brave.exe",
        "locates the installed Brave executable, never its user-data directory",
    ),
];

#[test]
fn no_manifest_depends_on_a_browser_cookie_crate() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let mut manifests = 0;
    let mut violations = Vec::new();
    for file in source_files(&root, &["toml"]) {
        if file.file_name().and_then(|n| n.to_str()) != Some("Cargo.toml") {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(&file) else {
            continue;
        };
        manifests += 1;
        let name = relative(&root, &file);
        violations.extend(check_manifest(&name, &contents));
    }
    assert!(
        manifests >= 8,
        "the walk read {manifests} Cargo.toml manifests, so it is not reading the workspace"
    );
    assert!(
        violations.is_empty(),
        "a manifest depends on a browser-cookie crate (AGENTS.md rule 5):\n{}\n\n\
         Never read cookies from the user's own browser; sign in through snob's own profile, \
         a pasted sessionid, or `login --remote`.",
        violations.join("\n")
    );
}

#[test]
fn no_production_source_touches_the_users_browser_or_sets_user_data_dir_elsewhere() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = rust_files(&root);
    assert!(
        files.len() > 150,
        "the walk read {} Rust files, so it is not reading the workspace",
        files.len()
    );
    let tests = test_modules(&files);
    let mut violations = Vec::new();
    for (name, contents) in &files {
        if is_test_file(name, &tests) || is_integration_test(name) {
            continue;
        }
        violations.extend(check_source(name, contents));
    }
    assert!(
        violations.is_empty(),
        "production source touches a user browser profile or misplaces --user-data-dir \
         (AGENTS.md rule 5):\n{}\n\n\
         Snob must never read a user browser's profile or cookie store, and `--user-data-dir` \
         belongs only in `{USER_DATA_DIR_OWNER}` pointing at snob's own profile.",
        violations.join("\n")
    );
}

#[test]
fn every_user_browser_exception_exists_and_is_live() {
    let Some(root) = repo_root() else {
        return;
    };
    let cdp = std::fs::read_to_string(root.join(USER_DATA_DIR_OWNER))
        .unwrap_or_else(|e| panic!("{USER_DATA_DIR_OWNER} missing: {e}"));
    let count = production_lines(&cdp)
        .iter()
        .filter(|(_, line)| line.contains("--user-data-dir"))
        .count();
    assert_eq!(
        count, 1,
        "{USER_DATA_DIR_OWNER} must pass `--user-data-dir` exactly once, found {count}"
    );
    for (path, token, context, why) in TOKEN_EXCEPTIONS {
        assert!(!why.trim().is_empty(), "{path}: {token}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        assert!(
            production_lines(&contents)
                .iter()
                .any(|(_, line)| line.contains(token) && line.contains(context)),
            "{path} no longer contains `{token}` with `{context}`: remove its row from TOKEN_EXCEPTIONS"
        );
    }
}

fn rust_files(root: &std::path::Path) -> Vec<(String, String)> {
    source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            if !(name.starts_with("crates/") || name.starts_with("apps/desktop/src/")) {
                return None;
            }
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect()
}

fn is_integration_test(name: &str) -> bool {
    name.contains("/tests/") || name.contains("/examples/") || name.contains("/benches/")
}

fn check_manifest(name: &str, contents: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (idx, line) in contents.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let code = trimmed.split('#').next().unwrap_or(trimmed);
        for krate in FORBIDDEN_CRATES {
            if names_crate(code, krate) {
                found.push(format!(
                    "{name}:{}: forbidden browser-cookie crate `{krate}`: {trimmed}",
                    idx + 1
                ));
            }
        }
    }
    found
}

fn names_crate(line: &str, krate: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    line.match_indices(krate).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + krate.len()..].chars().next();
        !before.is_some_and(part) && !after.is_some_and(part)
    })
}

fn check_source(name: &str, contents: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (num, line) in production_lines(contents) {
        if line.contains("--user-data-dir") && name != USER_DATA_DIR_OWNER {
            found.push(format!(
                "{name}:{num}: `--user-data-dir` outside {USER_DATA_DIR_OWNER}: {}",
                line.trim()
            ));
        }
        for token in USER_BROWSER_TOKENS {
            if !line.contains(token) {
                continue;
            }
            let exempt = TOKEN_EXCEPTIONS.iter().any(|(path, allowed, context, _)| {
                *path == name && *allowed == token && line.contains(context)
            });
            if !exempt {
                found.push(format!(
                    "{name}:{num}: user browser path/store token `{token}`: {}",
                    line.trim()
                ));
            }
        }
    }
    found
}

#[test]
fn planted_user_browser_violations_are_caught_and_clean_code_passes() {
    // 1. Forbidden crate in Cargo.toml.
    let bad_manifest = "[dependencies]\nrookie = \"0.5\"\nbrowser-cookie = \"0.1\"\n";
    assert_eq!(
        check_manifest("crates/snob-engine/Cargo.toml", bad_manifest).len(),
        2
    );
    let ok_manifest = "[dependencies]\nreqwest = { version = \"0.12\", features = [\"cookies\"] }\n# rookie is never used\n";
    assert!(check_manifest("crates/snob-ig/Cargo.toml", ok_manifest).is_empty());

    // 2. User browser profile/cookie store paths in production source.
    for (file, line) in [
        (
            "crates/snob-engine/src/browser/cdp/mod.rs",
            r#"    let dir = local.join(r"Google\Chrome\User Data");"#,
        ),
        (
            "crates/snob-engine/src/browser/installed.rs",
            r#"    let cookies = local.join(r"Google\Chrome\User Data\Default\Network\Cookies");"#,
        ),
        (
            "crates/snob-engine/src/accounts/login.rs",
            r#"    let db = home.join("Library/Application Support/Google/Chrome/Default/Cookies");"#,
        ),
        (
            "crates/snob-engine/src/accounts/login.rs",
            r#"    let ff = home.join("Firefox/Profiles/default/cookies.sqlite");"#,
        ),
        (
            "crates/snob-engine/src/accounts/login.rs",
            r#"    let key = dir.join("Local State");"#,
        ),
    ] {
        assert!(
            !check_source(file, line).is_empty(),
            "user browser access missed: {file}: {line}"
        );
    }

    // 3. Legitimate exceptions pass.
    assert!(
        check_source(
            "crates/snob-engine/src/browser/installed.rs",
            r#"    under(r"Google\Chrome\Application\chrome.exe"),"#
        )
        .is_empty()
    );
    assert!(
        check_source(
            "crates/snob-engine/src/browser/headless/profile.rs",
            r#"    || dir.join("Local State").is_file()"#
        )
        .is_empty()
    );

    // 4. --user-data-dir confined to cdp/mod.rs.
    let bad_flag = r#"    cmd.arg(format!("--user-data-dir={}", dir.display()));"#;
    assert_eq!(
        check_source(
            "crates/snob-engine/src/browser/headless/launch.rs",
            bad_flag
        )
        .len(),
        1
    );
    assert!(check_source(USER_DATA_DIR_OWNER, bad_flag).is_empty());

    // 5. Comments and #[cfg(test)] blocks are ignored.
    let ignored = "\
// Never open Google/Chrome User Data or cookies.sqlite
#[cfg(test)]
mod tests {
    fn t() { let _ = \"--user-data-dir=C:\\\\tmp\"; }
}
";
    assert!(check_source("crates/snob-engine/src/accounts/login.rs", ignored).is_empty());
}
