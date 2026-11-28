//! Every reason a refusal gives is a token the contract knows (DESIGN,
//! sections 2.5 and 4.4).
//!
//! **What it checks**, reading every `.rs` file of the repository but its
//! comments: each `with_reason(..)` is given a literal, or a constant whose
//! value is one, that [`KNOWN`] holds, or a value [`CHECKED_ELSEWHERE`] says
//! is checked where it is made. A token a script, an agent or the app reads
//! cannot be misspelled into a new one.
//!
//! [`KNOWN`] is a copy of `snob_core::doc::error::Reason`'s tokens until that
//! type is in this crate; then the check is `Reason::parse`.

mod common;
use common::{relative, repo_root, source_files};

/// The tokens of `Reason`: today's, then the ones the design adds.
const KNOWN: [&str; 24] = [
    "busy",
    "mcp_write_cap",
    "walked_elsewhere",
    "nothing_stored",
    "stored_moments",
    "different_moments",
    "budget_wait",
    "consent_required",
    "declined",
    "no_such_account",
    "no_such_snapshot",
    "not_delivered",
    "not_this_account",
    "too_many_jobs",
    "job_stopping",
    "no_such_job",
    "refused_argv",
    "list_limited",
    "not_a_reel",
    "not_for_this_call",
    "no_helper",
    "engine_open",
    "account_moved",
    "not_all_saved",
];

/// A reason given as a value rather than a token: its file, the value, the
/// constants it is chosen from (each checked as a reason given), and why it
/// is a token.
const CHECKED_ELSEWHERE: [(&str, &str, &[&str], &str); 2] = [
    (
        "crates/snob-engine/src/automation/jobs/scan.rs",
        "reason",
        &["STORED_MOMENTS", "DIFFERENT_MOMENTS", "LIMITED_REASON"],
        "known_reason hands back only a token this build knows",
    ),
    (
        "crates/snob-engine/src/runtime/sentences.rs",
        "reason",
        &["STORED_MOMENTS", "DIFFERENT_MOMENTS"],
        "two lists of different moments are refused with one of two constants",
    ),
];

const THIS_FILE: &str = "crates/snob-core/tests/reasons.rs";

#[test]
fn every_reason_given_is_known() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files: Vec<(String, String)> = source_files(&root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(&root, &file);
            (name != THIS_FILE).then_some(())?;
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect();
    assert!(files.len() > 100, "the walk read {} files", files.len());
    let constants = constants(&files);
    let mut given = 0;
    let mut wrong = Vec::new();
    for (name, contents) in &files {
        for reason in reasons_given(contents) {
            given += 1;
            if let Some(why) = refused(name, &reason, &constants) {
                wrong.push(format!("{name}: with_reason({reason}): {why}"));
            }
        }
    }
    for (file, _, takes, _) in CHECKED_ELSEWHERE {
        for constant in takes {
            if let Some(why) = refused(file, constant, &constants) {
                wrong.push(format!("{file}: {constant}: {why}"));
            }
        }
    }
    assert!(given > 20, "the walk found {given} reasons given");
    assert!(
        wrong.is_empty(),
        "{} reason(s) given are no token of Reason:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn every_known_reason_is_a_token() {
    for (at, token) in KNOWN.iter().enumerate() {
        assert!(
            !token.is_empty() && token.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "{token} is not snake case"
        );
        assert!(!KNOWN[..at].contains(token), "{token} twice");
    }
}

/// Why the reason `reason`, given in `file`, is not a known token; `None`
/// when it is.
fn refused(file: &str, reason: &str, constants: &[(String, String)]) -> Option<String> {
    if let Some(literal) = reason.strip_prefix('"') {
        let token = literal.strip_suffix('"').unwrap_or(literal);
        return (!KNOWN.contains(&token)).then(|| format!("\"{token}\" is not known"));
    }
    let last = reason.rsplit("::").next().unwrap_or(reason);
    if last
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        let values: Vec<&str> = constants
            .iter()
            .filter(|(name, _)| name == last)
            .map(|(_, value)| value.as_str())
            .collect();
        return match values[..] {
            [] => Some(format!("no `const {last}: &str` holds a literal")),
            [value] if KNOWN.contains(&value) => None,
            [value] => Some(format!("{last} is \"{value}\", which is not known")),
            _ => Some(format!("{last} is defined more than once")),
        };
    }
    let checked = CHECKED_ELSEWHERE
        .iter()
        .any(|(path, value, _, _)| *path == file && *value == reason);
    (!checked).then(|| "a value no row of CHECKED_ELSEWHERE holds to a token".to_string())
}

/// What each `with_reason(..)` of `contents` is given, but in a comment and
/// the method's own definition.
fn reasons_given(contents: &str) -> Vec<String> {
    let code: String = contents
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut given = Vec::new();
    for (at, call) in code.match_indices("with_reason(") {
        if code[..at].trim_end().ends_with("fn") {
            continue;
        }
        let rest = &code[at + call.len()..];
        let Some(end) = rest.find(')') else {
            continue;
        };
        let argument = rest[..end].trim().trim_end_matches(',').trim();
        given.push(argument.to_string());
    }
    given
}

/// Every `const NAME: &str = "value";` of `files`.
fn constants(files: &[(String, String)]) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for (_, contents) in files {
        for line in contents.lines() {
            let line = line.trim();
            let Some(at) = line.find("const ") else {
                continue;
            };
            let Some((name, value)) = line[at + "const ".len()..].split_once(": &str = \"") else {
                continue;
            };
            let Some(value) = value.strip_suffix("\";") else {
                continue;
            };
            found.push((name.trim().to_string(), value.to_string()));
        }
    }
    found
}

#[test]
fn a_reason_not_known_is_caught() {
    let planted = r#"
    // with_reason("in_a_comment") is no reason given.
    pub fn with_reason(mut self, reason: &'static str) -> Self { self }
    fn refuse() -> ExitError {
        ExitError::new(ExitCode::Error, "busy").with_reason("busy")
    }
    fn misspelled() -> ExitError {
        ExitError::new(ExitCode::Error, "held")
            .with_reason(
                "buisy",
            )
            .into()
    }
    fn by_constant(refused: ExitError) -> ExitError {
        refused.with_reason(crate::runtime::sentences::LIMITED_REASON)
    }
    fn by_value(refused: ExitError, reason: &'static str) -> ExitError {
        refused.with_reason(reason)
    }
"#;
    let given = reasons_given(planted);
    assert_eq!(
        given,
        [
            "\"busy\"",
            "\"buisy\"",
            "crate::runtime::sentences::LIMITED_REASON",
            "reason"
        ]
    );
    let constants = constants(&[(
        "crates/snob-engine/src/runtime/sentences.rs".to_string(),
        "pub const LIMITED_REASON: &str = \"list_limited\";\npub const WRONG: &str = \"lmited\";\n"
            .to_string(),
    )]);
    let file = "crates/snob-cli/src/commands/list.rs";
    assert!(refused(file, "\"busy\"", &constants).is_none());
    assert!(refused(file, "\"buisy\"", &constants).is_some());
    assert!(
        refused(
            file,
            "crate::runtime::sentences::LIMITED_REASON",
            &constants
        )
        .is_none()
    );
    assert!(refused(file, "WRONG", &constants).is_some());
    assert!(refused(file, "MISSING", &constants).is_some());
    assert!(
        refused(file, "reason", &constants).is_some(),
        "an unchecked value"
    );
    assert!(
        refused(
            "crates/snob-engine/src/automation/jobs/scan.rs",
            "reason",
            &constants
        )
        .is_none()
    );
}
