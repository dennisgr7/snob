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
  limits **the chat route only**; signing out, changing the accounts here, starting
  an automation's run and changing what snob is set to do go through the chat only under
  `all`.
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

## Configuration

`snob_config` reads what snob is set to do; `snob_status` is how things stand.
`snob_config_change` changes one area a call through the use case that keeps it:
`mcp` (`api::mcp::Settings`), `flags` (`api::flags::FlagChange`) and `recording`
(`api::telemetry::Settings`). The yes is bound to the account the server resolves and
recorded among that account's agents' acts (`Cx::record_act`); with no account signed in,
a change that needs one is `no_session`. What a yes was given for is never a write: the
day's cap does not count it.

| Change | Yes |
| --- | --- |
| `allow_writes`, `allow_follows`, `allow_likes` turned on | asked |
| `max_writes_per_day` raised, or back to the default from below it | asked |
| `confirm_in_chat` wider (unset is what the transport gives, read as `all`) | asked |
| `any_account` on | asked |
| `card` off | asked |
| `expose` of an account hidden now | asked |
| any change of `flags`, `recording` on or off | asked |
| the writes off, fewer writes a day, a narrower chat, the card on, `any_account` off, `hide` | none |

The question names each thing that loosens (`mcp_server::loosened`).

- **Never shown**: the key, any path on this computer (where downloads go), what was
  recorded of the person's use (only whether snob records, and what turned it off), and
  the accounts signed in here where no call may name one.
- **Never changed by an agent**: where the server listens, its public address, where
  downloads go, the key, and forgetting or exporting what was recorded.
- **When it applies**: a server reads its settings when it starts, so `mcp` is kept for
  the next start (`applies: "next_start"`), but for the accounts hidden from agents, which
  every call reads from the file. Flags and recording apply now in this server, and in the
  app and any other snob when they start.
- **Left out**: the app's own settings (theme, language, the tray, starting with the
  system, how much diagnostics say) are the app's (`desktop.json` and the system's
  autostart), written by the app alone.

## Signing in

`snob_login` starts a sign-in; **the person does it**. The agent is handed nothing to sign
in with, sees no password, code, session id or cookie, and types nothing into the login
page: the tool takes an account's name, how long to wait, and the token of a yes
(`tools/tests/surface.rs` holds it to that).

- **Where the person signs in is decided from where the call came**, never by the agent:
  - over standard input and output, or over HTTP at a loopback name, snob's own login
    window opens on the computer snob runs on, as `snob login` opens it. Where no window
    can open (no display) the call is refused, saying what the person does instead;
  - over HTTP at the public name (`--public-url`), the client is asked to show the person
    a link (URL-mode elicitation, 2025-11-25; `inputRequests` on 2026-07-28) to the relay
    page of `snob login --remote`, served under `/login/` of the same listener. **The link
    goes to the client's own dialog and is in no tool's answer**, so a model never reads
    it. A client that declares no URL-mode elicitation, or a server with no public URL, is
    refused (`no_place_to_sign_in`) with what the person does instead: `snob login` on the
    computer snob runs on, or the app.
- **A sign-in outlives the call that started it.** A person takes minutes and a client
  gives a call far less (claude.ai stops one at 240 s), so the sign-in runs on the
  server, one at a time; the call waits `wait_seconds` (20 by default, 120 at most) and
  answers the `login` document or `status: "waiting"`. Calling again joins the one under
  way and opens nothing; how it ended is handed out once, to the next call within ten
  minutes. A call canceled leaves it running; the server stopping, or the person turning
  the link down, stops it.
- **Adding an account asks no yes; signing in again as one here does** (`About::Accounts`,
  so never in the chat over HTTP). A new login's browser profile is empty, so nothing is
  stored unless the person signs in, and there is no account yet to bind a yes to. An
  account's own profile may still be signed in, which stores its session with nobody
  typing and makes it the active account.
- **Which account**: a server started for one account signs in again as that one and adds
  none; one started for none adds an account, or signs in again as the one it acts as;
  with `--any-account`, as any account exposed to agents.
- **Recorded where the person reads what agents did** (`snob status --agents`): a row of
  the account that signed in, saying the person signed in or how the yes was given.

## Over HTTP

- **The server does not prove itself to its clients**: whoever binds the port while snob
  is not listening is handed the key. `--listen` on a port is for a machine where nobody
  else runs code; `socket` (`--listen socket`, Unix) closes that gap.
- **`Host` and `Origin` checks guard browsers only**; against any other caller the key is
  the only control.
- **The tunnel's provider sees the key and every answer in plain text.** Startup and the
  README say so. **It sees what the person types into a sign-in's page too** ("Signing
  in"): the page under `/login/` asks for no key, since a person's browser has none, and
  is let in by the relay's own one-time token and the key that token is traded for. It
  answers only while a sign-in is under way.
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
  computer snob runs on, or types it in the app (Settings, Agents, Allowed clients),
  where the question names who is asking and the host the authorization code is sent
  to. No list and no line on the terminal shows a code, and the page is held to the
  browser that asked by a cookie, so a link to it shows nothing. **What is left is being
  talked into it**: a code somebody else sends is for their client, which the page, the
  command, the app and its help all say.
- **The app allows a request it lists only with that request's code**
  (`GrantChange::AllowAsking`): the list names a request by an id that is not its code
  and finds no page, and the code typed must be that request's, so a request is never
  allowed by a press, picked from a list or a notification. Typing beats comparing: a
  code to compare is one to approve without reading. Refusing takes no code.
- **The app says a client asks, as a notification**, while it runs, with its window or
  next to the clock: it looks at `mcp-oauth.json`'s time every three seconds and reads
  the requests (and records that read) only when it changed. A click opens the agents'
  section, and allows nothing. With the app not running the terminal is the way, which
  the page says.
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
- **What agents did names the agent a grant checked**: an act made under a token records
  its grant's kind (`mcp_acts.agent`, `agent` in `snob status --agents`, carried to a
  job's walk by `--confirmed-agent`), said before the name the client gave itself. Over
  standard input and output or with the key no grant names one: `agent` is `null`, and
  the client's own name, unchecked, is all that is shown.
- **Each grant ends alone**: `snob mcp grants revoke <id>` or its Revoke in the app, or
  the client's own revocation (RFC 7009). `snob purge` removes the file.
- **`Host` and `Origin` are checked before any of these endpoints**, as for `/mcp`, so a
  script on another site's page cannot ask them anything; a client's server and a
  browser going to the page can. What a stranger can have kept, fetched or printed is
  bounded: bodies of 16 KiB, each endpoint so many times a minute, eight clients asking
  (a new one takes the place of the oldest unanswered, never of one allowed).
- **An agent is offered none of it**: `mcp_grants` and `mcp_grant_change` are the
  command line's and the app's.

## What is recorded

`crates/snob-mcp/src/telemetry.rs` maps the server's use to the vocabulary of
`snob_core::telemetry` (docs/engine.md, "Telemetry").

**The server never shows, exports or forgets what was recorded**: what was recorded of a
person's use is theirs to read and hand over, and an agent never names a file on this
computer. An agent sees whether snob records and turns it on or off, after a yes
("Configuration").
