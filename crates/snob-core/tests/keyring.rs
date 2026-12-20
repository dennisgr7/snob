mod common;
use common::{relative, repo_root, source_files};

fn admits_a_test_build(line: &str) -> bool {
    let line = line.trim();
    if !line.starts_with("#[cfg") {
        return false;
    }
    let predicate = line.replace("feature = \"testing\"", "");
    predicate.match_indices("test").any(|(at, _)| {
        let before = predicate[..at].chars().next_back();
        let after = predicate[at + 4..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
        boundary(before) && boundary(after)
    })
}

#[test]
fn no_test_builds_a_secret_store_pointing_at_the_real_service() {
    let Some(root) = repo_root() else {
        return;
    };

    let mut offenders = Vec::new();
    for file in source_files(&root, &["rs"]) {
        let relative = relative(&root, &file);

        if ALLOWLIST.contains(&relative.as_str()) {
            continue;
        }

        let Ok(contents) = std::fs::read_to_string(&file) else {
            continue;
        };
        offenders.extend(offenders_in(&relative, &contents));
    }

    assert!(
        offenders.is_empty(),
        "{} test(s) build a `SecretStore` without `.with_service(...)`, so they point at \
         the real keyring and will delete whatever is stored there:\n{}",
        offenders.len(),
        offenders.join("\n")
    );
}

fn offenders_in(relative: &str, contents: &str) -> Vec<String> {
    let mut offenders = Vec::new();

    {
        let in_a_test_file = relative.contains("/tests/") || relative.ends_with("/tests.rs");
        let mut reached_the_tests = in_a_test_file;

        let mut offset = 0usize;
        for (number, raw) in contents.split_inclusive('\n').enumerate() {
            let at = offset;
            offset += raw.len();
            let line = raw.trim_end_matches(['\n', '\r']);

            if admits_a_test_build(line) {
                reached_the_tests = true;
            }
            if !reached_the_tests || !line.contains("SecretStore::new(") {
                continue;
            }
            if line.contains("keyring-allow") {
                continue;
            }
            let statement = contents[at..].split(';').next().unwrap_or("");
            if !statement.contains(".with_service(") {
                offenders.push(format!("{relative}:{}", number + 1));
            }
        }
    }

    offenders
}

#[test]
fn the_guard_notices_a_store_built_without_a_service() {
    let fixture = "\
fn setup() {
    let ok = SecretStore::new(paths.clone(), true)
        .with_service(&service(name));
    let bad = SecretStore::new(paths.clone(), true);
}
";
    assert_eq!(
        offenders_in("crates/x/tests/y.rs", fixture),
        vec!["crates/x/tests/y.rs:4".to_string()],
        "line 2 is fine across the wrap, line 4 is not"
    );
}

#[test]
fn a_repeated_call_is_not_excused_by_an_earlier_one() {
    let fixture = "\
fn setup() {
    let store = SecretStore::new(paths.clone(), true)
        .with_service(&service(name));
    let store = SecretStore::new(paths.clone(), true)
        .using(Backend::File);
}
";
    assert_eq!(
        offenders_in("crates/x/tests/y.rs", fixture),
        vec!["crates/x/tests/y.rs:4".to_string()],
        "only the second is an offender, and it must not inherit the first's service"
    );
}

#[test]
fn production_code_is_not_asked_to_name_a_test_service() {
    let fixture = "\
fn main() {
    let store = SecretStore::new(paths, true);
}

#[cfg(test)]
mod tests {
    fn t() {
        let store = SecretStore::new(paths, true);
    }
}
";
    assert_eq!(
        offenders_in("crates/x/src/main.rs", fixture),
        vec!["crates/x/src/main.rs:8".to_string()]
    );
}

const ALLOWLIST: [&str; 1] = ["crates/snob-core/tests/keyring.rs"];

#[test]
fn a_test_gate_is_recognized_in_every_spelling_it_is_written_in() {
    for gate in [
        "#[cfg(test)]",
        "#[cfg(any(test, feature = \"testing\"))]",
        "    #[cfg(all(test, unix))]",
    ] {
        assert!(admits_a_test_build(gate), "not seen as a test gate: {gate}");
    }
    for not_a_gate in [
        "#[cfg(feature = \"testing\")]",
        "#[cfg(windows)]",
        "let testing = true;",
    ] {
        assert!(
            !admits_a_test_build(not_a_gate),
            "wrongly seen as a test gate: {not_a_gate}"
        );
    }
}
