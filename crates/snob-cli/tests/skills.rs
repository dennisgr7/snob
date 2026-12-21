#![cfg(feature = "mcp-http")]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use clap::CommandFactory as _;
use serde_json::Value;
use snob_cli::cli::Cli;
use snob_mcp::tools::{Offer, specs};

const PLUGINS_CHECKOUT: &str = "SNOB_TEST_PLUGINS";
const PLUGIN: &str = "plugins/snob";

const EVERYTHING: Offer<'static> = Offer {
    writes: snob_engine::agents::mcp_server::Writes::both(true),
    downloads: Some("/srv/snob downloads"),
    accounts: true,
    naming: false,
    pinned: None,
};

fn repo_root() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.parent()?;
    root.join("AGENTS.md").is_file().then(|| root.to_path_buf())
}

fn plugin_dir() -> Option<PathBuf> {
    let Some(checkout) = std::env::var_os(PLUGINS_CHECKOUT) else {
        eprintln!(
            "skipped: set {PLUGINS_CHECKOUT} to a checkout of https://github.com/dennisgr7/snob-plugins"
        );
        return None;
    };
    let dir = PathBuf::from(checkout).join(PLUGIN);
    assert!(
        dir.join("skills").is_dir(),
        "{PLUGINS_CHECKOUT} names no checkout of snob-plugins: {} has no skills/",
        dir.display()
    );
    Some(dir)
}

fn markdown_under(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            markdown_under(&path, found);
        } else if path.extension().is_some_and(|e| e == "md") {
            found.push(path);
        }
    }
}

fn skill_files() -> Option<Vec<(PathBuf, String)>> {
    let dir = plugin_dir()?;
    let mut files = Vec::new();
    markdown_under(&dir, &mut files);
    files.sort();
    assert!(
        files
            .iter()
            .any(|path| path.starts_with(dir.join("skills"))),
        "{PLUGIN}/skills holds no skill"
    );
    Some(
        files
            .into_iter()
            .map(|path| {
                let text = std::fs::read_to_string(&path).expect("a skill reads");
                (path, text)
            })
            .collect(),
    )
}

fn tools_named(text: &str) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    let mut rest = text;
    while let Some(at) = rest.find("snob_") {
        let before = rest[..at].chars().next_back();
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| !(c.is_ascii_lowercase() || c == '_'))
            .unwrap_or(tail.len());
        let name = tail[..end].trim_end_matches('_');
        let starts_a_word = before.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        if starts_a_word && name.len() > "snob".len() {
            named.insert(name.to_string());
        }
        rest = &tail[end.max("snob_".len())..];
    }
    named
}

fn commands_named(text: &str) -> Vec<String> {
    let mut code = Vec::new();
    let mut prose = String::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            prose.push('\n');
        } else if fenced {
            code.push(line.to_string());
        } else {
            prose.push_str(line);
            prose.push('\n');
        }
    }
    for paragraph in prose.split("\n\n") {
        code.extend(paragraph.split('`').skip(1).step_by(2).map(str::to_string));
    }
    code.into_iter()
        .map(|span| span.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|span| span.starts_with("snob "))
        .collect()
}

fn subcommand<'a>(of: &'a clap::Command, word: &str) -> Option<&'a clap::Command> {
    of.get_subcommands()
        .find(|sub| sub.get_name() == word || sub.get_all_aliases().any(|alias| alias == word))
}

fn flag<'a>(of: &'a clap::Command, word: &str) -> Option<&'a clap::Arg> {
    let name = word.split('=').next().unwrap_or(word);
    of.get_arguments()
        .find(|arg| match name.strip_prefix("--") {
            Some(long) => {
                arg.get_long() == Some(long)
                    || arg
                        .get_all_aliases()
                        .is_some_and(|aliases| aliases.contains(&long))
            }
            None => {
                let mut short = name[1..].chars();
                short.next().is_some_and(|c| arg.get_short() == Some(c)) && short.next().is_none()
            }
        })
}

fn refused(root: &clap::Command, line: &str) -> Option<String> {
    let mut at = root;
    let mut words = line.split(' ').skip(1).peekable();
    while let Some(word) = words.next() {
        if word.starts_with('-') && word.len() > 1 {
            let Some(arg) = flag(at, word) else {
                return Some(format!("\"snob {}\" takes no {word}", path_of(root, at)));
            };
            if arg.is_hide_set() {
                return Some(format!("{word} is hidden: nobody types it"));
            }
            if arg.get_action().takes_values()
                && !word.contains('=')
                && words.peek().is_some_and(|next| !next.starts_with('-'))
            {
                words.next();
            }
            continue;
        }
        if let Some(sub) = subcommand(at, word) {
            if sub.is_hide_set() {
                return Some(format!("\"{word}\" is hidden: nobody types it"));
            }
            at = sub;
            continue;
        }
        if at.get_positionals().next().is_some() {
            continue;
        }
        if word.starts_with('<') {
            return None;
        }
        return Some(format!(
            "\"snob {}\" has no command and takes no value \"{word}\"",
            path_of(root, at)
        ));
    }
    None
}

fn path_of(root: &clap::Command, at: &clap::Command) -> String {
    fn find(from: &clap::Command, to: &clap::Command, path: &mut Vec<String>) -> bool {
        if std::ptr::eq(from, to) {
            return true;
        }
        for sub in from.get_subcommands() {
            path.push(sub.get_name().to_string());
            if find(sub, to, path) {
                return true;
            }
            path.pop();
        }
        false
    }
    let mut path = Vec::new();
    find(root, at, &mut path);
    path.join(" ")
}

fn built() -> clap::Command {
    let mut root = Cli::command();
    root.build();
    root
}

#[test]
fn every_tool_a_skill_names_is_in_tools_list() {
    let Some(files) = skill_files() else {
        return;
    };
    let offered: BTreeSet<&str> = specs(EVERYTHING).iter().map(|spec| spec.name).collect();
    let mut named = 0;
    for (path, text) in &files {
        for tool in tools_named(text) {
            named += 1;
            assert!(
                offered.contains(tool.as_str()),
                "{} names {tool}, which tools/list does not offer",
                path.display()
            );
        }
    }
    assert!(named > 0, "the skills name no tool: the reader found none");
}

#[test]
fn every_command_a_skill_hands_over_is_one_the_command_line_takes() {
    let Some(files) = skill_files() else {
        return;
    };
    let root = built();
    let mut read = 0;
    for (path, text) in &files {
        for line in commands_named(text) {
            read += 1;
            if let Some(why) = refused(&root, &line) {
                panic!("{} hands over `{line}`: {why}", path.display());
            }
        }
    }
    assert!(
        read > 0,
        "the skills hand over no command: the reader found none"
    );
}

const LOADED_HERE: [&str; 9] = [
    ".claude/skills",
    ".agents/skills",
    ".agents/mcp_config.json",
    ".codex/config.toml",
    ".cursor/mcp.json",
    ".mcp.json",
    "mcp.json",
    "plugin.json",
    ".claude-plugin/plugin.json",
];

const MOVED_TO_SNOB_PLUGINS: [&str; 4] = [
    "plugins",
    ".claude-plugin",
    ".cursor-plugin",
    ".agents/plugins",
];

fn tracked_under(root: &Path, paths: &[&str]) -> Option<String> {
    std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .args(paths)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[test]
fn the_repository_offers_its_own_agents_no_skill_and_no_server() {
    let Some(root) = repo_root() else {
        return;
    };
    let Some(tracked) = tracked_under(&root, &LOADED_HERE) else {
        return;
    };
    assert_eq!(tracked, "", "these load for the agents that develop snob");
}

#[test]
fn the_plugins_and_their_marketplaces_live_in_snob_plugins() {
    let Some(root) = repo_root() else {
        return;
    };
    let Some(tracked) = tracked_under(&root, &MOVED_TO_SNOB_PLUGINS) else {
        return;
    };
    assert_eq!(
        tracked, "",
        "the plugins, their skills and the marketplace files live in \
         https://github.com/dennisgr7/snob-plugins (docs/plugins.md)"
    );
}

#[test]
fn the_plugins_stdio_server_is_a_command_the_command_line_takes() {
    let Some(dir) = plugin_dir() else {
        return;
    };
    let path = dir.join("mcp.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{} is not there", path.display()));
    let read: Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{} is no JSON: {e}", path.display()));
    let server = &read["mcpServers"]["snob"];
    let command = server["command"]
        .as_str()
        .expect("the server has a command");
    let args: Vec<&str> = server["args"]
        .as_array()
        .expect("the stdio server has its arguments")
        .iter()
        .map(|arg| arg.as_str().expect("an argument is a string"))
        .collect();
    let line = format!("{command} {}", args.join(" "));
    assert_eq!(line, "snob mcp", "{} starts snob's server", path.display());
    assert_eq!(refused(&built(), &line), None, "{line}");
}

#[test]
fn the_readers_find_what_they_are_for() {
    assert_eq!(
        tools_named("call `snob_status`, then snob_job_cancel; the snob_* tools, SNOB_MCP_KEY"),
        BTreeSet::from(["snob_status".to_string(), "snob_job_cancel".to_string()])
    );
    assert_eq!(
        commands_named(
            "Run `snob mcp --listen\n   --oauth` or `curl x | sh`, with `snob-cli`.\n\n\
             ```\nsnob status --json\n```\n"
        ),
        ["snob status --json", "snob mcp --listen --oauth"]
    );
    let root = built();
    for taken in [
        "snob status --budget --json",
        "snob mcp grants approve <CODE>",
        "snob <command> --help",
        "snob followers <account> --max-pages 3 -y",
        "snob mcp --listen 127.0.0.1:8750 --public-url <URL> --oauth",
    ] {
        assert_eq!(refused(&root, taken), None, "{taken}");
    }
    for wrong in [
        "snob stauts",
        "snob status --bugdet",
        "snob mcp grants allow <CODE>",
        "snob __job start",
    ] {
        assert!(refused(&root, wrong).is_some(), "{wrong}");
    }
}
