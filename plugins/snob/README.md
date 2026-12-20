# snob, as a plugin for agents

snob is a native Instagram client for the desktop that signs in as you, with a command
line and an MCP server for AI agents. This plugin gives an agent its three skills and
connects it to that server. **snob is a community project: it is not Instagram's, and
nothing here is made or endorsed by Instagram or Meta.**

- `snob-setup`: installing snob and connecting the agent to it.
- `snob`: using its `snob_*` tools: the pace, the budget, consent and the yes.
- `snob-cli`: using the command line where the tools are not connected.

snob itself is installed on its own (the `snob-setup` skill walks through it), and reads
Instagram at a human pace. Nothing is written to Instagram without the person's yes, unless they chose to always allow that write.

## Installing it

| Product | How | Its server |
| --- | --- | --- |
| Claude Code | `/plugin marketplace add dennisgr7/snob`, then `/plugin install snob@snob` | `snob mcp` on this computer |
| Codex | `codex plugin marketplace add dennisgr7/snob`, then `codex plugin add snob@snob` | `snob mcp` on this computer |
| Cursor, Grok Build | a team admin imports `https://github.com/dennisgr7/snob` as a team marketplace and sets `SNOB_PUBLIC_URL` | the address of the person's tunnel, with OAuth |
| Grok Bot, claude.ai, ChatGPT | by hand, as a custom connector | the address of the person's tunnel, with OAuth |

Where the plugin's connection is not the one wanted, the other is added by hand:
`snob mcp config <client>` prints it. The `snob-setup` skill and its references say how,
per product.

MIT licensed. Source, issues and releases: <https://github.com/dennisgr7/snob>.
