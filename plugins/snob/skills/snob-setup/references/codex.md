# Connecting Codex and ChatGPT to snob

## Codex, on the same computer as snob

No tunnel is needed: Codex starts the server itself, over stdio.

1. `snob mcp config codex` prints what to add to its configuration and where.
2. `snob_login` opens snob's login window on that computer for the person.

Codex cuts a tool call that runs long. The configuration `snob mcp config codex` prints
sets a timeout that fits snob's longest call: keep it.

## Codex, reaching a server elsewhere

`snob mcp config codex --remote <URL>/mcp` prints the configuration. With OAuth, Codex
opens the page that shows a code and the person runs `snob mcp grants approve <CODE>` on
the computer snob runs on. Codex answers on the person's own computer, so the question
there names it as an agent and the local address the code goes to, never by a product's
name: that is expected. With the key, Codex reads it from `SNOB_MCP_TOKEN` in its own
environment, which the person sets.

## ChatGPT, as a connector

ChatGPT reaches the server from OpenAI's side, so the address is the tunnel's public one.

1. The tunnel and the server are running: `snob mcp --listen 127.0.0.1:8750 --public-url
   <URL> --oauth`.
2. The person adds a custom connector themselves, in ChatGPT's settings for connectors
   and apps, with the address `<URL>/mcp`.
3. Connecting opens a page that shows a code. The person runs `snob mcp grants approve
   <CODE>` in a terminal on the computer snob runs on. The question there names ChatGPT
   and the host the code goes to.
