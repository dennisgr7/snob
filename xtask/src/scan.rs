//! Which of the command line's binary-level tests drive `snob mcp`, read from
//! their sources, so `test mcp` and `verify mcp` follow the suite as it grows.
//!
//! A test is one when it is gated on an MCP feature or its body starts the
//! server (`"mcp"` as an argument, or a client of it). The test files are
//! formatted by rustfmt, so a top-level test is a `fn` at the start of a line
//! whose body ends at the first `}` alone on a line.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// What in a test's body says it starts the server: the subcommand as an
/// argument, or one of the clients the test files speak to it with.
const STARTS_THE_SERVER: [&str; 3] = ["\"mcp\"", "McpClient", "Agent::start"];

/// The top-level tests of one source file that drive `snob mcp`.
pub fn mcp_tests_in(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut attribute_says_test = false;
    let mut attribute_says_mcp = false;
    let mut lines = source.lines();
    while let Some(line) = lines.next() {
        if line.starts_with("#[") {
            if line.starts_with("#[test]") || line.starts_with("#[tokio::test") {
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
        if !is_test {
            continue;
        }
        let mut starts_the_server = is_mcp;
        for body in lines.by_ref() {
            if body == "}" {
                break;
            }
            starts_the_server |= STARTS_THE_SERVER.iter().any(|mark| body.contains(mark));
        }
        if starts_the_server {
            found.push(name.to_string());
        }
    }
    found
}

/// Each integration test file of `dir` (by its binary's name) that holds
/// tests driving `snob mcp`, with their names.
pub fn mcp_tests(dir: &Path) -> Result<BTreeMap<String, Vec<String>>, String> {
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
        let names = mcp_tests_in(&source);
        if !names.is_empty() {
            by_binary.insert(binary.to_string(), names);
        }
    }
    Ok(by_binary)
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
}
