# Connecting Claude to snob

## Claude Code, from the plugin

The person types, in Claude Code:

1. `/plugin marketplace add dennisgr7/snob`
2. `/plugin install snob@snob`

It brings these skills and a server that starts `snob mcp` on this computer, so snob is
installed here first. To reach a server listening elsewhere instead, the person adds it
by hand (below) and turns the plugin's `snob` server off in `/mcp`, so the tools are not
offered twice.

## Claude Code, on the same computer as snob, by hand

No tunnel is needed: Claude Code starts the server itself, over stdio.

1. `snob mcp config claude-code` prints what to add to its configuration and where.
2. `snob_login` opens snob's login window on that computer for the person.

To reach a server already listening elsewhere, `snob mcp config claude-code --remote
<URL>/mcp` prints the configuration. With the key, Claude Code reads it from
`SNOB_MCP_TOKEN` in its own environment, which the person sets. Never set `SNOB_MCP_KEY`
for a client: that one is the server's.

## Claude Desktop

- On the same computer: `snob mcp config claude-desktop` prints what to add.
- For a remote server it takes a custom connector, as claude.ai does.

## claude.ai, Claude Desktop and the mobile apps, as a custom connector

They reach the server from Anthropic's side, so the address is the tunnel's public one.

1. The tunnel and the server are running: `snob mcp --listen 127.0.0.1:8750 --public-url
   <URL> --oauth`.
2. The person adds it themselves under **Customize**, **Connectors**, as a custom
   connector with the address `<URL>/mcp`.
3. Connecting opens a page that shows a code. The person runs `snob mcp grants approve
   <CODE>` in a terminal on the computer snob runs on. The question there names Claude and
   the host the code goes to.
4. With the key instead, it goes under the form's request headers, where the person's
   plan offers them, as `Authorization: Bearer <key>`, pasted by the person.

claude.ai stops a tool call after about four minutes. snob's calls answer well inside
that: a long walk comes back as a job, and `snob_login` as `status: "waiting"`.
