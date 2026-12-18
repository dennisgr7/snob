# Plugins and skills

How snob is offered to agentic products: the skills that teach an agent to set snob up and
use it, and the plugin that carries them with the MCP server, which Claude Code, Codex,
Cursor and Grok Build install from this repository added as a marketplace.

## Skills

A skill is a directory with a `SKILL.md`, in the open Agent Skills format
(<https://agentskills.io/specification>): YAML frontmatter with a `name` and a
`description`, then instructions in Markdown. A product that loads skills shows its agent
every description and loads a body only when a task fits it, so **the description says
when to use the skill, and the body is read by an agent that knows nothing else about
snob**.

- **They live in `plugins/snob/skills/<name>/`, and never in `.claude/skills/` or
  `.agents/skills/` of this repository.** Those two load for the agents that develop
  snob, which would then be told to install snob and sign in to Instagram while working
  on its code. `crates/snob-cli/tests/skills.rs` holds both paths empty.
- **No file of a skill is named as an instruction file** (`CLAUDE.md`, `AGENTS.md`,
  `GEMINI.md`, in any case): a harness working in that directory loads it as its own
  instructions, and Windows and macOS do not tell `claude.md` from `CLAUDE.md`. So the
  reference for Claude's products is `claude-apps.md`. The same test holds it.
- **Frontmatter is `name` and `description` alone**, the name that of its directory and
  the description one unquoted line: every product reads those two, and a field one
  product adds is a field another refuses.

| Skill | For |
| --- | --- |
| `snob-setup` | Installing snob and connecting an agent to it: on the person's computer over HTTP through a public tunnel, with OAuth before the key; as a last resort on the agent's cloud computer over stdio. Then signing in and the configuration, through MCP. |
| `snob` | Using the `snob_*` tools: the status before a walk, the pace and the budget, consent, the yes, jobs, several accounts. |
| `snob-cli` | Using the `snob` command line where the tools are not connected. |

**What a product needs and no other does is in `references/`**, which a skill names and
an agent loads only then: `snob-setup/references/tunnels.md` (Tailscale Funnel first,
then cloudflared and ngrok), `grok-bot.md`, `claude-apps.md`, `codex.md` and `cursor.md`. A new
product is a new file there and one line in `snob-setup`.

### The rules a skill keeps

- **Tool-agnostic wording**: "run in a terminal", never a product's tool for it. The same
  text is read by Grok Bot, Claude Code, Codex, Cursor and Gemini.
- **snob's tools by their own names** (`snob_status`): each client prefixes them its own
  way, and the name `tools/list` gives is the one part every agent sees.
- **It points and does not copy.** What a tool returns and costs is in its description,
  and a command's flags in `snob <command> --help`; a skill says what lies between them.
  A copy would be a second place to change with every tool.
- **It describes this commit.** A skill ships with the snob it was written for, and says
  nothing of what is planned.
- **The yes is the person's**: a call that answers `confirmation_required` did nothing,
  its question is put word for word, and its token comes back only on a yes given in the
  conversation (docs/mcp.md, "The yes"). A skill never suggests setting a write to run
  without asking.
- **Consent before another account's lists**, and never a request widened on the agent's
  own.
- **Signing in is the person's**: the agent starts it with `snob_login` and is handed
  nothing to sign in with (docs/mcp.md, "Signing in"). It opens snob's window on the
  computer snob runs on, through the tunnel too; a link is the person's choice in their
  client, which a skill never makes for them or steers them to.
- **Tailscale Funnel is the tunnel recommended**, because it ends TLS on the person's own
  computer (<https://tailscale.com/kb/1223/funnel>); cloudflared and ngrok end it at
  their provider, which sees every answer, the key and what a person types through a
  sign-in's link. A skill says which, in those words, before a tunnel is started.
- **The key never passes through the chat**: the person copies it in the app or with
  `snob mcp key show --reveal` in their own terminal, and pastes it into the client's own
  field. Where the client speaks OAuth the skill prefers it, and the approval is typed by
  the person (docs/mcp.md, "OAuth").
- **Where snob runs is asked first**, the person's computer before the agent's. A cloud
  computer is offered last and only after its risks are said: a datacenter address
  signing in to Instagram, a session on a computer every agent of the account shares,
  and no card for a yes.
- **`snob-cli` makes the agent the one who asks.** Run with no terminal, a write is
  refused unless it carries `-y`, and `-y` is a yes nobody was asked for; `logout`,
  `account use`, `watch start` and `mcp settings` ask nothing at all. So the skill says
  the agent always asks the person before any command that changes something (follow,
  unfollow, like, unlike, sign-out, purge and the rest of its table), unless the person
  said not to ask again for that, and that the MCP tools are preferred when connected:
  they ask on their own, cap an agent's writes and record them.

### The guard

`crates/snob-cli/tests/skills.rs` reads every Markdown file under `plugins/snob`, the
skills and the plugin's README:

- every `snob_*` name is a tool of `tools/list`, with everything turned on;
- every code span or fenced line that starts with `snob` and a space is a command the
  command line takes, its subcommands and flags included, none of them hidden. A word in
  angle brackets stands for a value;
- the frontmatter is the two fields, within the standard's bounds.

It lives in `snob-cli` because that is the one crate that sees both the tools and clap's
grammar. `cargo xtask affected` runs it for a change under `plugins/` or to a marketplace
file at the root, and a change to a
tool or a command reaches it as any test of `snob-cli`. **It cannot judge a sentence**:
that a skill says the truth about the yes or the pace is the reviewer's, against the
rules above.

## Plugins

A plugin is the unit a product installs: the skills, and how its client reaches the MCP
server. snob's is `plugins/snob/`, one directory every product reads, with the
products' documentation read 2026-12-12:

```
plugins/snob/
  plugin.json              the Agent Plugins standard's manifest: Codex, and the others that read it
  .claude-plugin/plugin.json   Claude Code's
  .cursor-plugin/plugin.json   Cursor's and Grok Build's
  mcp.json                 the server as the command `snob mcp`, in the standard's shape
  mcp-remote.json          the server at the address the person gives
  skills/                  the three skills, found there by every product
  assets/icon.png          the app's icon, 512 pixels
  README.md
```

At the root, one marketplace file per product that reads one, each listing `snob` at
`./plugins/snob`: `.claude-plugin/marketplace.json`, `.cursor-plugin/marketplace.json`
and `.agents/plugins/marketplace.json` (Codex's). Every marketplace is named `snob`, so
the plugin is `snob@snob`.

- **One directory, a manifest per product.** The skills and the servers are the same for
  all; only the manifest differs. **The Agent Plugins standard**
  (<https://agent-plugins.org/specification>, 1.0.0) is a root `plugin.json` beside
  `skills/` and `mcp.json`, read by Codex, which prefers it to `.codex-plugin/plugin.json`
  (<https://developers.openai.com/plugins/build/plugins>), and by Cursor as an "Agent
  Plugin", Copilot CLI, Goose and Antigravity. It replaces a Codex manifest here, not
  Claude Code's, which ignores a root `plugin.json`, nor Cursor's, which alone takes the
  variable the remote server needs. Its manifest is a closed set of fields and its
  `mcp.json` has a fixed name and no value a person gives.
- **The metadata is the same in every manifest** (name, description, author, homepage,
  repository, MIT) **and the version is snob's.** A release commit sets it in the three
  manifests with the workspace's; the guard fails until it does. The marketplace entries
  carry no version, so there is one place to change.
- **The icon is the app's**, `assets/icon.png`, drawn by
  `apps/desktop/assets/app/generate.py` with the app's other pictures and never by hand.
  Each product names it its own way: Claude Code's `icon` (read for Anthropic's
  directory only), Cursor's `logo`, and Codex's `composerIcon` and `logo` under
  `extensions["com.openai"].interface` in the standard's manifest, the one place the
  standard leaves for a product's own fields.

### Which server each product starts

| Product | Reads | Its server | The other, by hand |
| --- | --- | --- | --- |
| Claude Code | `.claude-plugin/plugin.json`, whose `mcpServers` names `mcp.json` | `snob mcp`, on the computer it runs on | `snob mcp config claude-code --remote`, and the plugin's server turned off in `/mcp` |
| Codex | `plugin.json` and `mcp.json` | `snob mcp`, on the computer it runs on | `snob mcp config codex`, and `enabled = false` under `[plugins."snob@snob".mcp_servers.snob]` |
| Cursor, Grok Build | `.cursor-plugin/plugin.json`, whose `mcpServers` names `mcp-remote.json` | the address in `SNOB_PUBLIC_URL`, with OAuth | `snob mcp config cursor`, and the plugin's server turned off |
| Grok Bot | no plugin of snob's: its marketplace lists only reviewed ones | a custom connector, by hand (`snob-setup/references/grok-bot.md`) | |

- **Claude Code and Codex run on the person's computer, so they start `snob mcp`**:
  snob runs where the person signs in and answers, with no tunnel and nothing to leak.
- **Cursor's manifest is the remote one** because the products that read it run agents in
  their cloud too (Cloud Agents, Grok Bot), where a command would run snob on a computer
  that is not the person's, which `snob-setup` offers last. Its address is a plugin
  variable, `${SNOB_PUBLIC_URL}/mcp`, set by a team admin; Cursor speaks OAuth (it finds
  the authorization server from the 401 and registers itself), so the file holds no
  header and no key.
- **Codex gives a plugin's server 60 seconds a call**, and nothing a plugin carries
  changes that (only `[mcp_servers]` takes `tool_timeout_sec`), so a question the person
  takes longer to answer is cut. `codex.md` says so and offers the configuration by hand,
  which sets the timeout.

### What the repository loads for its own agents

**Nothing of the plugin.** A marketplace file is read when a person adds the repository as
a marketplace, and a plugin loads only once installed; Codex lists `snob` in its picker
for a session here, `AVAILABLE` and never `INSTALLED_BY_DEFAULT`. **Never a `.mcp.json`
at the root, nor `mcp.json`, `plugin.json`, `.claude-plugin/plugin.json`,
`.cursor/mcp.json`, `.codex/config.toml` or `.agents/mcp_config.json`**: each would start
snob's server, or make the root a plugin, in the sessions of the agents that develop
snob, where nothing run may reach Instagram. Nor a `.mcp.json` in `plugins/snob/`:
Claude Code would load it beside the file its manifest names, and Cursor reads it before
`mcp.json` (<https://github.com/cursor/plugins/issues/252>).

### The plugin's guard

`crates/snob-cli/tests/skills.rs` holds the plugin too: every manifest and marketplace
file parses, names `snob`, agrees with the others and carries snob's version; every path
it names is there; the standard's manifest keeps to its fields; `mcp.json` starts exactly
`snob mcp`, a command the command line takes; `mcp-remote.json` names no address but the
variable Cursor's manifest declares; no server holds a header, an environment, a key or
an OAuth client; and the root holds none of the files above.

### Listings

**Not listed anywhere yet, and nothing is submitted from here.** Grok's, Cursor's,
Anthropic's and OpenAI's own directories take a connector from the service's owner, or
review it against that; snob is not Instagram's. It is offered where community plugins
are, first grok-bot.directory, and says wherever it is listed that it is a community
plugin, not Instagram's. Until then, a person installs it from this repository as a
marketplace, or connects snob by hand, which is what `snob-setup` teaches.
