//! snob's Agent Skills (`plugins/snob/skills`, docs/plugins.md, "Skills") say
//! only what this build has: every `snob_*` tool they name is in `tools/list`,
//! and every `snob <command>` they hand over is one the command line takes,
//! its flags included. Held here, where both the server's tools and clap's
//! grammar are in reach.
//!
//! A skill is read by agents in other people's products, long after the
//! commit that wrote it: a tool renamed or a flag dropped would leave it
//! teaching a call that fails, with every build still green.
//!
//! **What is read as a command**: a code span or a line of a code fence that
//! starts with `snob` and a space. A word in angle brackets (`<URL>`) stands
//! for a value, and where a command is expected it ends the check of that
//! line.
//!
//! The plugin around them (docs/plugins.md, "Plugins") is held here too: its
//! manifests and marketplace files parse and agree, name what exists, carry
//! snob's version, and start no server but `snob mcp` or the address the
//! person gives.

#![cfg(feature = "mcp-http")]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use clap::CommandFactory as _;
use serde_json::Value;
use snob_cli::cli::Cli;
use snob_mcp::tools::{Offer, specs};

const PLUGIN: &str = "plugins/snob";
const SKILLS: &str = "plugins/snob/skills";

/// The frontmatter a skill carries (docs/plugins.md, "Skills").
const FRONTMATTER: [&str; 2] = ["name", "description"];

/// The standard's bounds (agentskills.io/specification, read 2026-12-11).
const NAME_AT_MOST: usize = 64;
const DESCRIPTION_AT_MOST: usize = 1024;

/// Every tool there is: a skill may name one that a server offers only when
/// the person turned it on.
const EVERYTHING: Offer<'static> = Offer {
    writes: snob_engine::agents::mcp_server::Writes::both(true),
    downloads: Some("/srv/snob downloads"),
    accounts: true,
    naming: false,
    pinned: None,
};

/// The repository, or `None` in a packaged build, where there is none to read.
fn repo_root() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.parent()?;
    root.join("AGENTS.md").is_file().then(|| root.to_path_buf())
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

/// Every Markdown file of the plugin, its skills and its README, with its
/// text.
fn skill_files() -> Option<Vec<(PathBuf, String)>> {
    let dir = repo_root()?.join(PLUGIN);
    let mut files = Vec::new();
    markdown_under(&dir, &mut files);
    files.sort();
    assert!(
        files
            .iter()
            .any(|path| path.starts_with(dir.join("skills"))),
        "{SKILLS} holds no skill"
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

/// The `snob_*` names in `text`: `snob_` and the lowercase letters and
/// underscores after it. `snob_*` itself, the family, names none.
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

/// The commands `text` hands over: each code span and each line of a code
/// fence that starts with `snob` and a space, its whitespace made single.
fn commands_named(text: &str) -> Vec<String> {
    let mut code = Vec::new();
    let mut prose = String::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            // A span never crosses a fence.
            prose.push('\n');
        } else if fenced {
            code.push(line.to_string());
        } else {
            prose.push_str(line);
            prose.push('\n');
        }
    }
    // A span may wrap over lines, never over a blank one.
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

/// Why `line` is not a command the command line takes, if it is not.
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
            if arg.get_action().takes_values() && !word.contains('=') {
                // Its value, unless the flag stands last or before another.
                if words.peek().is_some_and(|next| !next.starts_with('-')) {
                    words.next();
                }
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
            // A command or a value left open: nothing more can be checked.
            return None;
        }
        return Some(format!(
            "\"snob {}\" has no command and takes no value \"{word}\"",
            path_of(root, at)
        ));
    }
    None
}

/// The command `at` as it is typed after `snob`.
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

#[test]
fn a_skill_carries_its_name_and_description_and_nothing_else() {
    let Some(root) = repo_root() else {
        return;
    };
    let mut skills = 0;
    for entry in std::fs::read_dir(root.join(SKILLS)).expect("the skills are there") {
        let dir = entry.expect("an entry reads").path();
        if !dir.is_dir() {
            continue;
        }
        skills += 1;
        let directory = dir.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(dir.join("SKILL.md"))
            .unwrap_or_else(|_| panic!("{directory} has no SKILL.md"));
        let front = text
            .strip_prefix("---\n")
            .and_then(|rest| rest.split_once("\n---\n"))
            .map(|(front, _)| front)
            .unwrap_or_else(|| panic!("{directory}/SKILL.md opens with no frontmatter"));
        let fields: Vec<(&str, &str)> = front
            .lines()
            .map(|line| {
                line.split_once(": ")
                    .unwrap_or_else(|| panic!("{directory}: \"{line}\" is no field"))
            })
            .collect();
        let keys: Vec<&str> = fields.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, FRONTMATTER, "{directory}");
        let (name, description) = (fields[0].1, fields[1].1);
        assert_eq!(name, directory, "a skill is named as its directory");
        assert!(
            name.len() <= NAME_AT_MOST
                && !name.starts_with('-')
                && !name.ends_with('-')
                && !name.contains("--")
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "{name} is no skill's name"
        );
        assert!(
            !description.is_empty() && description.len() <= DESCRIPTION_AT_MOST,
            "{name}: its description is {} bytes",
            description.len()
        );
        // Unquoted, a colon and a space would start a mapping in YAML.
        assert!(
            !description.contains(": ") && !description.contains(" #"),
            "{name}: its description would not read as one YAML string"
        );
    }
    assert!(skills > 0, "{SKILLS} holds no skill");
}

/// A file named as an agent's instruction file is loaded as one by the
/// harnesses that develop snob, on a file system that ignores case too.
#[test]
fn no_file_of_the_skills_is_read_as_an_instruction_file() {
    let Some(files) = skill_files() else {
        return;
    };
    for (path, _) in &files {
        let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
        assert!(
            !matches!(name.as_str(), "claude.md" | "agents.md" | "gemini.md"),
            "{} would be loaded as instructions by an agent working here",
            path.display()
        );
    }
}

/// What an agent's harness loads from the repository it works in, read
/// 2026-12-12: Claude Code's skills and project servers, Codex's and
/// Antigravity's, Cursor's project servers, and a plugin's or its servers
/// at the root, where a marketplace's git source would find them. A
/// marketplace file loads nothing until a person installs from it.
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

/// Nothing here loads snob's skills or its server into the sessions of the
/// agents that develop it (docs/plugins.md, "Skills", "Plugins"). Nor does a
/// `.mcp.json` in the plugin: Claude Code loads one beside its manifest's
/// file and Cursor reads it before `mcp.json` (cursor/plugins#252).
#[test]
fn the_repository_offers_its_own_agents_no_skill_and_no_server() {
    let Some(root) = repo_root() else {
        return;
    };
    let tracked = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .args(LOADED_HERE)
        .arg(format!("{PLUGIN}/.mcp.json"))
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    let Some(tracked) = tracked else {
        return;
    };
    assert_eq!(
        tracked.trim(),
        "",
        "these load for the agents that develop snob"
    );
}

/// The plugin's manifests, with the MCP file each starts its server from:
/// the Agent Plugins standard's (Codex and the others that read it) by its
/// fixed name, Claude Code's and Cursor's by `mcpServers`.
const MANIFESTS: [(&str, &str); 3] = [
    ("plugin.json", STDIO),
    (".claude-plugin/plugin.json", STDIO),
    (".cursor-plugin/plugin.json", REMOTE),
];

const STDIO: &str = "mcp.json";
const REMOTE: &str = "mcp-remote.json";

/// The marketplace files at the root: Claude Code's, Cursor's and Codex's.
const MARKETPLACES: [&str; 3] = [
    ".claude-plugin/marketplace.json",
    ".cursor-plugin/marketplace.json",
    ".agents/plugins/marketplace.json",
];

/// The Agent Plugins standard, 1.0.0 (agent-plugins.org/specification, read
/// 2026-12-12): its schemas and the closed set of a manifest's fields.
const AGENT_PLUGINS_SCHEMA: &str = "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json";
const AGENT_PLUGINS_MCP_SCHEMA: &str = "https://agent-plugins.org/schemas/1.0.0/mcp.schema.json";
const AGENT_PLUGINS_FIELDS: [&str; 10] = [
    "$schema",
    "name",
    "version",
    "description",
    "author",
    "homepage",
    "repository",
    "license",
    "keywords",
    "extensions",
];

fn json_at(root: &Path, path: &str) -> Value {
    let text =
        std::fs::read_to_string(root.join(path)).unwrap_or_else(|_| panic!("{path} is not there"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path} is no JSON: {e}"))
}

fn text_of<'a>(value: &'a Value, field: &str, at: &str) -> &'a str {
    value[field]
        .as_str()
        .unwrap_or_else(|| panic!("{at} has no {field}"))
}

/// The one server an MCP file declares, which is snob's.
fn server_of(root: &Path, file: &str) -> Value {
    let path = format!("{PLUGIN}/{file}");
    let servers = json_at(root, &path)["mcpServers"]
        .as_object()
        .unwrap_or_else(|| panic!("{path} has no mcpServers"))
        .clone();
    let names: Vec<&String> = servers.keys().collect();
    assert_eq!(names, ["snob"], "{path} declares snob's server alone");
    servers["snob"].clone()
}

#[test]
fn every_manifest_names_snob_at_this_version_and_they_agree() {
    let Some(root) = repo_root() else {
        return;
    };
    let first = json_at(&root, &format!("{PLUGIN}/{}", MANIFESTS[0].0));
    for (manifest, _) in MANIFESTS {
        let at = format!("{PLUGIN}/{manifest}");
        let read = json_at(&root, &at);
        assert_eq!(text_of(&read, "name", &at), "snob", "{at}");
        assert_eq!(
            text_of(&read, "version", &at),
            env!("CARGO_PKG_VERSION"),
            "{at} carries snob's version: a release sets it there too"
        );
        assert_eq!(text_of(&read, "license", &at), "MIT", "{at}");
        assert_eq!(
            text_of(&read, "repository", &at),
            env!("CARGO_PKG_REPOSITORY"),
            "{at}"
        );
        for field in ["description", "homepage", "author", "keywords"] {
            assert_eq!(read[field], first[field], "{at}: {field} differs");
        }
        assert!(
            read["author"].get("email").is_none(),
            "{at}: no address of the author's in a manifest"
        );
    }
    let standard = json_at(&root, &format!("{PLUGIN}/plugin.json"));
    assert_eq!(standard["$schema"], AGENT_PLUGINS_SCHEMA);
    for field in standard.as_object().unwrap().keys() {
        assert!(
            AGENT_PLUGINS_FIELDS.contains(&field.as_str()),
            "plugin.json: the standard's manifest has no {field}"
        );
    }
    for marketplace in MARKETPLACES {
        let read = json_at(&root, marketplace);
        assert_eq!(text_of(&read, "name", marketplace), "snob", "{marketplace}");
        let plugins = read["plugins"]
            .as_array()
            .unwrap_or_else(|| panic!("{marketplace} lists no plugin"));
        assert_eq!(plugins.len(), 1, "{marketplace} lists snob alone");
        assert_eq!(plugins[0]["name"], "snob", "{marketplace}");
        if let Some(description) = plugins[0].get("description") {
            assert_eq!(*description, first["description"], "{marketplace}");
        }
        assert!(
            plugins[0].get("version").is_none(),
            "{marketplace}: the version is the manifest's alone"
        );
    }
}

#[test]
fn every_path_the_plugin_files_name_is_there() {
    let Some(root) = repo_root() else {
        return;
    };
    let plugin = root.join(PLUGIN);
    assert!(
        plugin.join("skills").is_dir(),
        "every product finds the skills in skills/"
    );
    for (manifest, mcp) in MANIFESTS {
        let read = json_at(&root, &format!("{PLUGIN}/{manifest}"));
        let named = match read.get("mcpServers") {
            // The standard's manifest takes no path: its file is mcp.json.
            None if manifest == "plugin.json" => STDIO.to_string(),
            Some(Value::String(path)) => path
                .strip_prefix("./")
                .unwrap_or_else(|| panic!("{manifest}: {path} does not start with ./"))
                .to_string(),
            other => panic!("{manifest}: mcpServers is {other:?}, not one file's path"),
        };
        assert_eq!(named, mcp, "{manifest} starts its server from {mcp}");
        assert!(
            !named.contains(".."),
            "{manifest}: {named} leaves the plugin"
        );
        assert!(
            plugin.join(&named).is_file(),
            "{manifest}: {named} is not there"
        );
        assert!(
            read.get("skills").is_none(),
            "{manifest}: skills/ is found by default, and a path would add it twice"
        );
    }
    // Each product names the icon its own way; all of them are the app's, which
    // apps/desktop/assets/app/generate.py draws.
    let icons = [
        (".claude-plugin/plugin.json", "/icon", "./assets/icon.png"),
        (".cursor-plugin/plugin.json", "/logo", "assets/icon.png"),
        (
            "plugin.json",
            "/extensions/com.openai/interface/logo",
            "./assets/icon.png",
        ),
        (
            "plugin.json",
            "/extensions/com.openai/interface/composerIcon",
            "./assets/icon.png",
        ),
    ];
    for (manifest, pointer, expected) in icons {
        let read = json_at(&root, &format!("{PLUGIN}/{manifest}"));
        let icon = read.pointer(pointer).and_then(Value::as_str);
        assert_eq!(
            icon,
            Some(expected),
            "{manifest}{pointer} is the app's icon"
        );
    }
    assert!(
        plugin.join("assets/icon.png").is_file(),
        "assets/icon.png is not there: run apps/desktop/assets/app/generate.py"
    );
    let sources = [
        (MARKETPLACES[0], "/source", "./plugins/snob"),
        (MARKETPLACES[1], "/source", "plugins/snob"),
        (MARKETPLACES[2], "/source/path", "./plugins/snob"),
    ];
    for (marketplace, pointer, expected) in sources {
        let read = json_at(&root, marketplace);
        let source = read["plugins"][0].pointer(pointer).and_then(Value::as_str);
        assert_eq!(source, Some(expected), "{marketplace} points to {PLUGIN}");
        assert!(root.join(expected).join(".claude-plugin").is_dir());
    }
    let codex = json_at(&root, MARKETPLACES[2]);
    assert_eq!(
        codex["plugins"][0]["policy"]["installation"], "AVAILABLE",
        "Codex installs a plugin only when a person asks for it"
    );
}

#[test]
fn the_servers_are_snob_mcp_or_the_address_the_person_gives_and_hold_no_secret() {
    let Some(root) = repo_root() else {
        return;
    };
    assert_eq!(
        json_at(&root, &format!("{PLUGIN}/{STDIO}"))["$schema"],
        AGENT_PLUGINS_MCP_SCHEMA
    );
    let stdio = server_of(&root, STDIO);
    assert_eq!(stdio["type"], "stdio");
    let args: Vec<&str> = stdio["args"]
        .as_array()
        .expect("the stdio server has its arguments")
        .iter()
        .map(|arg| arg.as_str().expect("an argument is a string"))
        .collect();
    let line = format!("{} {}", text_of(&stdio, "command", STDIO), args.join(" "));
    assert_eq!(line, "snob mcp", "{STDIO} starts snob's server");
    assert_eq!(refused(&built(), &line), None, "{line}");

    let remote = server_of(&root, REMOTE);
    let url = text_of(&remote, "url", REMOTE);
    let variable = url
        .strip_prefix("${")
        .and_then(|rest| rest.split_once('}'))
        .map(|(name, path)| {
            assert_eq!(path, "/mcp", "{REMOTE}: the server answers at /mcp");
            name
        })
        .unwrap_or_else(|| panic!("{REMOTE}: {url} is a real address, not the person's"));
    let cursor = json_at(&root, &format!("{PLUGIN}/.cursor-plugin/plugin.json"));
    assert!(
        cursor["variables"]["properties"].get(variable).is_some(),
        "{variable} is declared where Cursor asks for it"
    );

    for (file, server) in [(STDIO, &stdio), (REMOTE, &remote)] {
        for field in ["headers", "env", "auth", "oauth"] {
            assert!(
                server.get(field).is_none(),
                "{file}: no {field}; the key never sits in a file, and OAuth is found from the 401"
            );
        }
    }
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
