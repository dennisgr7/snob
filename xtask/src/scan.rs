//! Which of the command line's binary-level tests drive `snob mcp`, read from
//! their sources, so `test mcp` and `verify mcp` follow the suite as it grows.
//!
//! A test is one when it is gated on an MCP feature or its body starts the
//! server (`"mcp"` as an argument, or a client of it). The test files are
//! formatted by rustfmt, so a top-level test is a `fn` at the start of a line
//! whose body ends at the first `}` alone on a line, or on its own line.
//!
//! **Every test of a file is told one or the other, or the file is
//! refused**: a test this reading does not see (one in a module, one whose
//! shape it does not know) would otherwise leave `verify mcp` for `verify
//! cli` in silence.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// What in a test's body says it starts the server: the subcommand as an
/// argument, or one of the clients the test files speak to it with.
const STARTS_THE_SERVER: [&str; 3] = ["\"mcp\"", "McpClient", "Agent::start"];

/// One test of a file, and whether it drives `snob mcp`.
#[derive(Debug, PartialEq, Eq)]
pub struct Test {
    pub name: String,
    pub mcp: bool,
}

fn is_test_attribute(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("#[test]") || line.starts_with("#[tokio::test")
}

/// Every test of one source file, each told an MCP test or not; refused
/// when the tests told are not every test attribute of the file, once each.
pub fn tests_in(source: &str) -> Result<Vec<Test>, String> {
    let mut found = Vec::new();
    let mut attribute_says_test = false;
    let mut attribute_says_mcp = false;
    let mut lines = source.lines();
    while let Some(line) = lines.next() {
        if line.starts_with("#[") {
            if is_test_attribute(line) {
                attribute_says_test = true;
            }
            if line.starts_with("#[cfg") && line.contains("feature = \"mcp") {
                attribute_says_mcp = true;
            }
            continue;
        }
        if line.starts_with("///") {
            continue;
        }
        let name = line
            .strip_prefix("async fn ")
            .or_else(|| line.strip_prefix("fn "))
            .map(|rest| {
                rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .next()
                    .unwrap_or("")
            });
        let (is_test, is_mcp) = (attribute_says_test, attribute_says_mcp);
        attribute_says_test = false;
        attribute_says_mcp = false;
        let Some(name) = name.filter(|name| !name.is_empty()) else {
            continue;
        };
        let mut starts_the_server = is_mcp;
        // A body on the line of its `fn` ends there.
        if !line.trim_end().ends_with('}') {
            for body in lines.by_ref() {
                if body == "}" {
                    break;
                }
                starts_the_server |= STARTS_THE_SERVER.iter().any(|mark| body.contains(mark));
            }
        }
        if is_test {
            found.push(Test {
                name: name.to_string(),
                mcp: starts_the_server,
            });
        }
    }
    let attributes = source
        .lines()
        .filter(|line| is_test_attribute(line))
        .count();
    if found.len() != attributes {
        return Err(format!(
            "{attributes} test attributes and {} top-level tests read: a test inside a \
             module, or of a shape this reading does not know, would be told neither an \
             MCP test nor a command line's (xtask/src/scan.rs)",
            found.len()
        ));
    }
    let mut seen = BTreeSet::new();
    if let Some(twice) = found.iter().find(|test| !seen.insert(test.name.as_str())) {
        return Err(format!("the test `{}` is read twice", twice.name));
    }
    Ok(found)
}

/// The top-level tests of one source file that drive `snob mcp`.
#[cfg(test)]
pub fn mcp_tests_in(source: &str) -> Vec<String> {
    tests_in(source)
        .unwrap()
        .into_iter()
        .filter(|test| test.mcp)
        .map(|test| test.name)
        .collect()
}

/// Every integration test file of `dir`, by its binary's name, with its
/// tests.
pub fn tests_of(dir: &Path) -> Result<BTreeMap<String, Vec<Test>>, String> {
    let mut by_binary = BTreeMap::new();
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|e| format!("reading {}: {e}", dir.display()))?
            .path();
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let Some(binary) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let source = fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let tests = tests_in(&source).map_err(|why| format!("{}: {why}", path.display()))?;
        by_binary.insert(binary.to_string(), tests);
    }
    Ok(by_binary)
}

/// Each integration test file of `dir` (by its binary's name) that holds
/// tests driving `snob mcp`, with their names.
pub fn mcp_tests(dir: &Path) -> Result<BTreeMap<String, Vec<String>>, String> {
    Ok(tests_of(dir)?
        .into_iter()
        .filter_map(|(binary, tests)| {
            let names: Vec<String> = tests
                .into_iter()
                .filter(|test| test.mcp)
                .map(|test| test.name)
                .collect();
            (!names.is_empty()).then_some((binary, names))
        })
        .collect())
}

/// A nextest filter matching exactly these tests, binary by binary.
pub fn filter_of(by_binary: &BTreeMap<String, Vec<String>>) -> Option<String> {
    let terms: Vec<String> = by_binary
        .iter()
        .map(|(binary, names)| format!("(binary({binary}) & test(/^({})$/))", names.join("|")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" | "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
#[cfg(feature = "mcp")]
struct McpClient {}

#[test]
fn a_plain_test_is_left_out() {
    let snob = snob(&["status"]);
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_test_gated_on_the_server_is_one() {
    nothing();
}

/// Said in a doc comment between the attribute and the function.
#[test]
fn a_test_passing_the_subcommand_is_one() {
    let out = snob(&["mcp", "key", "new"]);
}

#[cfg(all(feature = "mcp-http", unix))]
#[tokio::test(flavor = "multi_thread")]
async fn a_test_gated_on_the_http_server_is_one() {}

fn helper_that_starts_it() {
    McpClient::start();
}

#[test]
fn a_test_after_a_helper_that_starts_the_server_is_left_out() {
    plain();
}

#[tokio::test]
async fn a_test_speaking_through_an_agent_is_one() {
    let agent = Agent::start(root, &instagram, &[]).await;
}
"#;

    #[test]
    fn a_test_is_found_by_its_gate_or_by_starting_the_server_in_its_own_body() {
        assert_eq!(
            mcp_tests_in(SAMPLE),
            [
                "a_test_gated_on_the_server_is_one",
                "a_test_passing_the_subcommand_is_one",
                "a_test_gated_on_the_http_server_is_one",
                "a_test_speaking_through_an_agent_is_one",
            ]
        );
        assert_eq!(tests_in(SAMPLE).unwrap().len(), 6);
    }

    #[test]
    fn a_test_whose_body_is_on_its_own_line_does_not_swallow_the_next() {
        let source = "#[test]\nfn empty() {}\n\n#[test]\nfn next() {\n\tsnob(&[\"mcp\"]);\n}\n";
        assert_eq!(
            tests_in(source).unwrap(),
            [
                Test {
                    name: "empty".to_string(),
                    mcp: false
                },
                Test {
                    name: "next".to_string(),
                    mcp: true
                },
            ]
        );
    }

    #[test]
    fn a_file_with_a_test_this_reading_cannot_tell_is_refused() {
        let nested = "mod inner {\n\t#[test]\n\tfn hidden() {}\n}\n";
        assert!(tests_in(nested).is_err());
        let twice = "#[test]\nfn same() {\n}\n#[test]\nfn same() {\n}\n";
        assert!(tests_in(twice).is_err());
    }

    #[test]
    fn the_filter_names_each_test_whole_within_its_binary() {
        let found = BTreeMap::from([
            ("headless".to_string(), vec!["a".to_string()]),
            (
                "sandbox".to_string(),
                vec!["b".to_string(), "c".to_string()],
            ),
        ]);
        assert_eq!(
            filter_of(&found).as_deref(),
            Some("(binary(headless) & test(/^(a)$/)) | (binary(sandbox) & test(/^(b|c)$/))")
        );
        assert_eq!(filter_of(&BTreeMap::new()), None);
    }

    fn the_command_lines_tests() -> BTreeMap<String, Vec<Test>> {
        tests_of(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/snob-cli/tests")).unwrap()
    }

    #[test]
    fn the_command_lines_suite_has_mcp_tests_in_the_sandbox_and_through_the_browser() {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/snob-cli/tests");
        let found = mcp_tests(&tests).unwrap();
        let sandbox = &found["sandbox"];
        assert!(sandbox.len() > 40, "{sandbox:?}");
        assert!(
            sandbox.iter().any(|name| name
                == "the_mcp_server_runs_the_commands_and_nothing_it_was_not_told_yes_to")
        );
        assert!(
            !sandbox
                .iter()
                .any(|name| name == "the_whole_tool_end_to_end")
        );
        assert!(
            found["headless"]
                .iter()
                .any(|name| name == "an_agents_likes_count_toward_max_writes_per_day")
        );
    }

    /// `verify cli` is the sandbox and web tests not named by `verify mcp`'s
    /// filter, so the two share them out exactly when every test of those
    /// files is read, once, and the filter names each MCP test of them.
    #[test]
    fn verify_cli_and_verify_mcp_together_run_every_sandbox_and_web_test_once() {
        let all = the_command_lines_tests();
        let named =
            mcp_tests(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/snob-cli/tests"))
                .unwrap();
        for binary in ["sandbox", "web"] {
            let tests = &all[binary];
            let source = fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../crates/snob-cli/tests")
                    .join(format!("{binary}.rs")),
            )
            .unwrap();
            assert_eq!(
                tests.len(),
                source
                    .lines()
                    .filter(|line| is_test_attribute(line))
                    .count(),
                "{binary}"
            );
            let mcp: BTreeSet<&str> = named
                .get(binary)
                .into_iter()
                .flatten()
                .map(String::as_str)
                .collect();
            let (to_mcp, to_cli): (Vec<&Test>, Vec<&Test>) = tests
                .iter()
                .partition(|test| mcp.contains(test.name.as_str()));
            assert_eq!(to_mcp.len() + to_cli.len(), tests.len(), "{binary}");
            assert!(to_mcp.iter().all(|test| test.mcp), "{binary}");
            assert!(to_cli.iter().all(|test| !test.mcp), "{binary}");
            assert_eq!(to_mcp.len(), mcp.len(), "{binary}");
        }
        assert!(!all["sandbox"].iter().all(|test| test.mcp));
        assert!(all["sandbox"].iter().any(|test| test.mcp));
    }
}
