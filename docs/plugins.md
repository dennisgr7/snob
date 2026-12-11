# Plugins and skills

How snob is offered to agentic products: the skills that teach an agent to set snob up and
use it, and the plugin that carries them with the MCP server's address. The skills are
written; **the plugin's manifests and the marketplace files are planned**, and "Plugins"
says so line by line.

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
then cloudflared and ngrok), `grok-bot.md`, `claude-apps.md` and `codex.md`. A new product is a
new file there and one line in `snob-setup`.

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

`crates/snob-cli/tests/skills.rs` reads every Markdown file under `plugins/snob/skills`:

- every `snob_*` name is a tool of `tools/list`, with everything turned on;
- every code span or fenced line that starts with `snob` and a space is a command the
  command line takes, its subcommands and flags included, none of them hidden. A word in
  angle brackets stands for a value;
- the frontmatter is the two fields, within the standard's bounds.

It lives in `snob-cli` because that is the one crate that sees both the tools and clap's
grammar. `cargo xtask affected` runs it for a change under `plugins/`, and a change to a
tool or a command reaches it as any test of `snob-cli`. **It cannot judge a sentence**:
that a skill says the truth about the yes or the pace is the reviewer's, against the
rules above.

## Plugins

A plugin is the unit a product installs: the skills, and where the MCP server is.
**Nothing in this section is built yet** but `plugins/snob/skills/`; each line below is
the plan the plugin step fills in, and it changes this doc when it does.

Planned layout:

```
plugins/snob/
  skills/                  written
  .cursor-plugin/          planned: the manifest Grok Bot and Cursor read
  .claude-plugin/          planned: the manifest Claude Code reads
  .codex-plugin/           planned: the manifest Codex reads
  <one MCP file, remote>   planned: the server at an address the person gives
  <one MCP file, stdio>    planned: the server as the command "snob mcp"
```

- **One directory, a manifest per product.** The skills and the server are the same for
  all; only the manifest differs, so nothing is copied per product.
- **Two MCP files, one for the remote connection and one for stdio.** A person's
  computer behind a tunnel has an address of its own, which no file in a repository can
  hold, so the remote one takes it as a value the person gives; the stdio one starts
  `snob mcp`. Which file each product reads by default, and how the other is chosen, is
  the plugin step's to settle and write here.
- **The marketplace files are at the repository's root and point to `./plugins/snob`**,
  one per product that reads one, so that adding the repository as a marketplace offers
  the one plugin.
- **Never a `.mcp.json` at the repository's root.** It would start snob's server in the
  sessions of the agents that develop snob, where nothing run may reach Instagram. The
  skills' test holds the root to it.

Planned, per product (each to be checked against that product's documentation when its
manifest is written):

| Product | Reads | A person adds it |
| --- | --- | --- |
| Grok Bot, Cursor | `.cursor-plugin/plugin.json` and the plugin's MCP file | from a marketplace that lists it, or, today, by hand as a custom connector (`snob-setup/references/grok-bot.md`) |
| Claude Code | `.claude-plugin/plugin.json`, and `.claude-plugin/marketplace.json` at the root | by adding the repository as a marketplace and installing `snob` from it |
| Codex | `.codex-plugin/plugin.json`, and a marketplace file at the root | by adding the repository as a marketplace |

**Published at grok-bot.directory first.** Grok's own directory and the other official
ones take connectors from the service's owner, and snob is not Instagram's: it is listed
where community plugins are, and says so wherever it is listed.

Until the manifests exist, a person connects snob by hand, which is what `snob-setup`
teaches: the server's address as a custom connector, or `snob mcp config <client>` for a
client on the same computer.
