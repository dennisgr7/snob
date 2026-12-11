# The MCP server

## Two eras

An `initialize` naming a revision outside those that have the handshake (2024-11-05,
2025-03-26, 2025-06-18, 2025-11-25), 2026-07-28 or an unknown one, is offered 2025-11-25
(`rmcp`'s behavior; snob narrows no revision).

**The only resources are the card's pages** (`ui://snob/card/<action>`, "The card"); any
other address is -32602. Nothing read from Instagram, stored here or on disk is a
resource. No logging, sampling or roots.

## What `tools/list` says

A tool description says what the tool is, what decides it and what is safe; how an
argument works goes in that argument's description, and what lies between the tools in
the instructions.

## In-process calls and background jobs

- **Child processes are started only for long walks and the engine's workers.**
- **`snob mcp` gives `--spend-alone` to every child that may reach Instagram**
  (`accounts/<pk>/spend.lock`, held: `busy`); a command a person types does not set it.

## Tools

- **`snob_list` and `snob_scan` ask exactly when their walk would**: another account's
  lists or a walk past the day's accounts need a yes; what is only read from storage
  (`mode: "stored"`, a page past the first, the stored list a cooldown serves) needs none.
- **`snob watch library` is not offered either**: every result is a path on this computer.

## The yes

- **Asked in a form the client shows**; for a client with none that draws MCP Apps, on a
  card ("The card"); for any other, the call answers `status: "confirmation_required"`
  with a question and a `confirmation` token the agent hands back on a yes. **Never two
  questions**: a client that shows a form is drawn the card as a preview with no button,
  and a no, dismissal or timeout in a form or on a card is never a reason to ask another
  way. What can be refused for nothing is refused before asking, sending nothing.
- **`--confirm-in-chat none|lists|all`** (`all` on stdio, `lists` with `--listen`)
  limits **the chat route only**; signing out, changing the accounts here and starting
  an automation's run go through the chat only under `all`.
- **The yes comes from the client, not provably from the person**, so the gate on a
  write is the client's own prompt: keep the writes on "ask". Nobody can prove who said
  yes, so the person sees what was done (`mcp_acts`) and the volume stays human.
- **The question is snob's words, the validated username or reel code, and what is stored
  here said as flags, a date and numbers** (`actions::writes::facts`, read from files
  with nothing sent). Never text another person wrote, a name, a reel's author or
  caption included.

## The card

- **The model sees no picture and no ticket**: the `confirmation_required` answer holds
  neither.
- Whether only the page calls the card tools (`_meta.ui.visibility: ["app"]`) is the
  client's to keep, as a form's answer is.

## Lists, jobs and posts

- **No media address reaches an agent**: an address is a download under another name,
  which is the server's to make, into its own directory and within its bounds.
- **Stories and highlights are saved by their ids**, never by a tray position, which
  moves as stories come and go and would make a name another story's.
- **A download call is no job**: it is bounded and asked again for what it `left`, which
  nothing fetches twice, so it never needs to outlive the session, and a job, one an
  account, would hold a scan back.

## Accounts and hints

- **`--any-account`** keeps budget, cooldown, `spend.lock`, `mcp_acts` and jobs per
  account; a yes is bound to its account (its pk); the server's limits stay the server's.
- **`snob_logout_all` and `snob_purge` act as the account the server resolves**, as every
  tool does, since a yes is bound to an account's pk. With none to resolve (no list of
  accounts, or several and none active) they are refused, with nothing removed, where the
  command line's `logout --all` and `purge` act as no account (`Who::Nobody`).

## Over HTTP

- **The server does not prove itself to its clients**: whoever binds the port while snob
  is not listening is handed the key. `--listen` on a port is for a machine where nobody
  else runs code; `socket` (`--listen socket`, Unix) closes that gap.
- **`Host` and `Origin` checks guard browsers only**; against any other caller the key is
  the only control.
- **The tunnel's provider sees the key and every answer in plain text.** Startup and the
  README say so.
- **Ctrl+C stops every child and waits for their answers to be written** before exiting
  130.

### OAuth

`snob mcp --listen --oauth` (with `--public-url`) lets a client connect with no key to
copy: it is given the address, finds the authorization server from the 401, and gets a
token of its own (`crates/snob-mcp/src/http/oauth.rs`,
`agents::mcp_server::oauth`). Off unless the flag is given; the key keeps working beside
it, and with the flag a server with no key starts.

- **Only the person allows a client, and never on the page.** The consent page is served
  through the tunnel, where anybody reaches it, so it holds no button and no form: it
  shows a code, and the person types `snob mcp grants approve <code>` in a terminal on the
  computer snob runs on, where the question names who is asking and the host the
  authorization code is sent to. No list and no line on the terminal shows a code, and
  the page is held to the browser that asked by a cookie, so a link to it shows nothing.
  **What is left is being talked into it**: a code somebody else sends is for their
  client, which the page, the command and its help all say.
- **Which agent a client is, is read from what can be checked**: the host its code is
  sent to, and failing that the host its metadata document was fetched from. Never its
  name, and a client answered on the browser's own computer (Claude Code, Codex, any
  local tool) is `agent` whatever document it presents.
- **Clients are known two ways**: a metadata document at an `https` `client_id`, fetched
  from a public address only and held to it (`agents::mcp_server::client_document`), or
  registration (RFC 7591), which keeps the redirect addresses and nothing else. A code
  is sent over `https`, or to loopback; an app's own scheme is dropped from a
  registration.
- **PKCE with `S256` is required**, the client is public (`none`), a token is good for
  this server's address alone (RFC 8707), and the answer names the issuer (RFC 9207).
- **No token is kept**: snob writes each token's SHA-256 in `mcp-oauth.json`, in its data
  directory, private to the user, so the server and the command line read one file
  with no secret in it. An access token lasts an hour; a refresh token is replaced
  each time it is used, and one presented again past a minute ends its grant, as does an
  authorization code presented twice. A grant left unused sixty days ends.
- **Each grant ends alone**: `snob mcp grants revoke <id>`, or the client's own
  revocation (RFC 7009). `snob purge` removes the file.
- **`Host` and `Origin` are checked before any of these endpoints**, as for `/mcp`, so a
  script on another site's page cannot ask them anything; a client's server and a
  browser going to the page can. What a stranger can have kept, fetched or printed is
  bounded: bodies of 16 KiB, each endpoint so many times a minute, eight clients asking
  (a new one takes the place of the oldest unanswered, never of one allowed).
- **An agent is offered none of it**: `mcp_grants` and `mcp_grant_change` are the
  command line's.

## What is recorded

`crates/snob-mcp/src/telemetry.rs` maps the server's use to the vocabulary of
`snob_core::telemetry` (docs/engine.md, "Telemetry").

**The server never shows, exports or forgets what was recorded**: what was recorded of a
person's use is theirs to read and hand over, and an agent never names a file on this
computer.
