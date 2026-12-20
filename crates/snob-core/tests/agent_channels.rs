mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

const BUILDER: &str = "crates/snob-mcp/src/answer/document.rs";

const BYPASSES: [(&str, &str); 9] = [
    (
        "McpError::",
        "answer::document::internal_error or invalid_params",
    ),
    (
        "ErrorData::",
        "answer::document::internal_error or invalid_params",
    ),
    ("ContentBlock::text", "answer::document::text_block"),
    ("Content::text", "answer::document::text_block"),
    ("RawContent::text", "answer::document::text_block"),
    ("ResourceContents::text", "answer::document::resource_text"),
    ("ResourceContents::blob", "answer::document::resource_text"),
    (".with_message(", "answer::document::progress_message"),
    (
        "ErrorData {",
        "answer::document::internal_error or invalid_params",
    ),
];

const EXCEPTIONS: [(&str, &str); 0] = [];

fn bypasses(file: &str, source: &str) -> Vec<String> {
    let lines = production_lines(source);
    let mut found = Vec::new();
    for (at, (number, line)) in lines.iter().enumerate() {
        for (pattern, instead) in BYPASSES {
            if line.contains(pattern)
                && !is_a_type_only(line, pattern)
                && !is_given_to_its_builder(&lines[at..], pattern)
            {
                found.push(format!("{file}:{number}: `{pattern}`: use {instead}"));
            }
        }
    }
    found
}

fn is_given_to_its_builder(from: &[(usize, &str)], pattern: &str) -> bool {
    let Some((_, line)) = from.first() else {
        return false;
    };
    pattern == ".with_message("
        && (line.contains("progress_message(")
            || (line.trim_end().ends_with(".with_message(")
                && from
                    .get(1)
                    .is_some_and(|(_, next)| next.contains("progress_message("))))
}

fn is_a_type_only(line: &str, pattern: &str) -> bool {
    if pattern != "McpError::" && pattern != "ErrorData::" {
        return false;
    }
    let trimmed = line.trim_start();
    trimmed.starts_with("use ")
        || line
            .match_indices(pattern)
            .all(|(at, _)| line[at + pattern.len()..].starts_with(|c: char| c.is_uppercase()))
}

#[test]
fn nothing_reaches_a_model_but_through_the_one_function_that_strips() {
    let Some(root) = repo_root() else {
        return;
    };
    let mut files: Vec<(String, String)> = source_files(&root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(&root, &file);
            name.starts_with("crates/snob-mcp/src/")
                .then(|| std::fs::read_to_string(&file).ok().map(|text| (name, text)))
                .flatten()
        })
        .collect();
    assert!(
        files.len() > 20,
        "the walk read {} files of snob-mcp, so it is not reading it",
        files.len()
    );
    let tests = test_modules(&files);
    files.retain(|(name, _)| !is_test_file(name, &tests));
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut found = Vec::new();
    for (name, text) in &files {
        let allowed = name == BUILDER || EXCEPTIONS.iter().any(|(path, _)| path == name);
        if !allowed {
            found.extend(bypasses(name, text));
        }
    }
    assert!(
        found.is_empty(),
        "text built for a model without the function that strips addresses and paths:\n{}\n\n\
         Build it with the function named, in `answer/document.rs`; if there is none for this \
         channel, add one there.",
        found.join("\n")
    );
}

#[test]
fn a_channel_built_without_the_builders_is_caught() {
    let planted = "\
use rmcp::ErrorData as McpError;
fn open() -> Result<(), McpError> {
    // McpError::internal_error(\"in a comment\", None)
    Err(McpError::internal_error(format!(\"could not run: {e}\"), None))
}
fn said() -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(body)])
}
fn tick() {
    ProgressNotificationParam::new(token, 1.0).with_message(text);
    param.with_message(answer::document::progress_message(text));
    param.with_message(
        answer::document::progress_message(text),
    );
}
fn page() {
    ResourceContents::text(page, uri)
}
fn fine() {
    Err(answer::document::internal_error(e, None));
    answer::document::text_block(body);
    let kind = McpError::Internal;
}
#[cfg(test)]
mod tests {
    fn t() { McpError::internal_error(\"x\", None); }
}
";
    let caught = bypasses("crates/snob-mcp/src/x.rs", planted);
    assert_eq!(
        caught,
        [
            "crates/snob-mcp/src/x.rs:4: `McpError::`: use answer::document::internal_error or invalid_params",
            "crates/snob-mcp/src/x.rs:7: `ContentBlock::text`: use answer::document::text_block",
            "crates/snob-mcp/src/x.rs:10: `.with_message(`: use answer::document::progress_message",
            "crates/snob-mcp/src/x.rs:17: `ResourceContents::text`: use answer::document::resource_text",
        ]
    );
}
