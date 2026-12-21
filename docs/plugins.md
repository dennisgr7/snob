# Plugins and skills

**The plugins and skills live in their own repository,
<https://github.com/dennisgr7/snob-plugins>.** It holds the marketplace connectors through
which agentic products install snob (Claude Code and Codex from the plugin, Cursor and
Grok Build from a team marketplace, Grok Bot as a custom connector by hand) and the three
skills they carry: `snob-setup`, `snob` and `snob-cli`. Its `docs/plugins.md` has the
rules a skill keeps, which server each product starts, and its own guard. This repository
keeps no plugin, skill or marketplace file.

## What a change here owes snob-plugins

The skills name snob's MCP tools by their names (`snob_status`) and hand over commands of
the command line (`snob mcp grants approve <CODE>`), and the plugin starts `snob mcp`. So
**a change that renames, removes or hides a tool, a command or a flag, or changes what
one means, is checked against snob-plugins and followed there by a pull request** that
brings the skills and the manifests in line with it. A new tool or command a person
would use from an agent goes in the skills there too.

`crates/snob-cli/tests/skills.rs` holds them to this repository's code. Pointed at a
checkout of snob-plugins with `SNOB_TEST_PLUGINS`, it checks that:

- every `snob_*` name a skill or the plugin's README gives is a tool of `tools/list`, with
  everything turned on;
- every code span or fenced line that starts with `snob` and a space is a command the
  command line takes, its subcommands and flags included, none of them hidden. A word in
  angle brackets stands for a value;
- the plugin's `mcp.json` starts exactly `snob mcp`, a command the command line takes.

```bash
git clone https://github.com/dennisgr7/snob-plugins ../snob-plugins
SNOB_TEST_PLUGINS=../snob-plugins cargo test -p snob-cli --test skills --locked
```

Without the variable those three skip and say so. snob-plugins' CI runs them against
`dev` on every pull request there and once a week, so a change here that leaves a skill
behind turns that repository red. It lives in `snob-cli` because that is the one crate
that sees both the tools and clap's grammar. **It cannot judge a sentence**: that a skill
says the truth about the yes or the pace is the reviewer's.

## What the repository loads for its own agents

**Nothing of the plugin.** Never a `.mcp.json` at the root, nor `mcp.json`,
`plugin.json`, `.claude-plugin/plugin.json`, `.cursor/mcp.json`, `.codex/config.toml` or
`.agents/mcp_config.json`, and no skill in `.claude/skills/` or `.agents/skills/`: each
would start snob's server, make the root a plugin, or tell the agents that develop snob
to install snob and sign in to Instagram while working on its code, where nothing run may
reach Instagram. `.cursor/worktrees.json` is how Cursor sets up a worktree of this
repository, and stays. `skills.rs` holds those paths empty, and holds `plugins/`,
`.claude-plugin/`, `.cursor-plugin/` and `.agents/plugins/` empty too, so a plugin
does not come back here.
