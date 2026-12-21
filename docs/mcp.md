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
- **`snob watch library` is not offered**: every result is a path on this computer.
- **`snob_stories_tray` reads the home page and takes `state`, `name` and `limit`, as `snob
  tray` does; `snob_home_feed` takes `after`, `pages` and `suggested`**: the feed's first
  page, or the one after the `next` a call before handed back, and up to `MOST_FEED_PAGES`
  (3) in one call where `snob feed` reads ten (docs/instagram.md, "The home page"). **The
  feed is handed back as `snob_posts` hands a grid**: its posts under `items` a page of
  the answer at a time (`offset`, `brief`), the rest of its document beside, and no
  `outputSchema`. The tray stays whole: what an agent asks for keeps it small. A ring's `picture` is not handed to an agent at
  all (`StoriesTray::AGENT_DROPS`, a key under `reels`), as no `pfp_url` is.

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

## What agents may do

- **One state per action, for agents alone** (`mcp_server::Stored::permissions`,
  `AgentAction`): `ask` (a yes each time), `allow` (no yes; still in the day's cap,
  recorded in `mcp_acts` as `via: "allowed"`) or `block` (refused before it is asked about
  or sent, `blocked_for_agents`). The desktop app and the command line never read it: what
  the person does is theirs.
- **As it ships**: `ask` for follow, unfollow, withdraw, repost, undo repost and every
  like; `allow` for save and for turning the app's Incognito off. **A like takes every
  state**: an agent's like goes out only under the person's own setting (AGENTS.md).
- **The door holds it** (`Engine::permitted`, ahead of the yes): a use case that writes
  names its actions (`UseCase::agents_actions`); one that names none is refused to an
  agent, and a guard (`crates/snob-core/tests/writes.rs`) holds every writing use case to
  naming them. An unfollow is `unfollow` and `withdraw` ahead, as the account is not read
  yet; once it is, a pending request is `withdraw`, blocked then if it is.
- **Read from the file at each call**, so a change applies at once, in a running server.
  Unreadable settings block every action.
- **Tied to the writes a server offers**: while a kind is off (`allow_follows`,
  `allow_likes`) its actions read `block`; choosing `ask` or `allow` for one turns its kind
  on and leaves the rest of its kind `block`. The actions with no tool yet (posts, stories,
  saves and reposts) say `offered: false`, and what is chosen for them is kept.
- **Where it is changed**: the app's settings, under the agents' section ("What agents may
  do"), `snob mcp settings --permission ACTION=STATE`, or an agent's
  `snob_config_change` (`mcp.permissions`), which asks when it loosens.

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
`mcp` (`api::mcp::Settings`), `flags` (`api::flags::FlagChange`), `recording`
(`api::telemetry::Settings`) and `app`, the desktop app's own settings
(`api::app::Settings`). The yes is bound to the account the server resolves and
recorded among that account's agents' acts (`Cx::record_act`); with no account signed in,
a change that needs one is `no_session`. What a yes was given for is never a write: the
day's cap does not count it.

| Change | Yes |
| --- | --- |
| `allow_writes`, `allow_follows`, `allow_likes` turned on | asked |
| a `permissions` state looser (`block` < `ask` < `allow`), but `ask` for a kind it turns on | asked |
| `max_writes_per_day` raised, or back to the default from below it | asked |
| `confirm_in_chat` wider (unset is what the transport gives, read as `all`) | asked |
| `any_account` on | asked |
| `card` off | asked |
| `expose` of an account hidden now | asked |
| any change of `flags`, `recording` on or off | asked |
| `app`'s `start_with_system` on or off | asked |
| `app`'s `diagnostics` deeper (`stats`, `failures`, `full`) | asked |
| the writes off, fewer writes a day, a narrower chat, the card on, `any_account` off, `hide` | none |
| `app`'s `incognito` off, while it is on | what agents may do says (`incognito_off`, `allow` as it ships) |
| `app`'s `theme`, `language`, `keep_in_tray`, a shallower `diagnostics`, `incognito` on | none |

The question names each thing that loosens (`mcp_server::loosened`).

**Starting with the system acts on the system**, both ways: on, it writes a program into
what the system starts at each sign-in, the place anything that wants to outlive a
session goes, so an agent's word is not enough; off, the automations stop running until
the app is opened. A deeper diagnostic level puts more of the person's use into what
they hand over. How the app looks and speaks, and whether closing it leaves it in the
notification area, loosen nothing and act on nothing outside snob. **Incognito** changes
only what the desktop app sends of its person's own viewing (docs/instagram.md, "Hard
lines"): the tools never mark anything as seen, whatever it says, and its description
says so; an agent turns it on freely, and off as what agents may do says.

- **Never shown**: the key, any path on this computer (where downloads go), what was
  recorded of the person's use (only whether snob records, and what turned it off), and
  the accounts signed in here where no call may name one.
- **Never changed by an agent**: where the server listens, its public address, where
  downloads go, the key, and forgetting or exporting what was recorded.
- **When it applies**: a server reads its settings when it starts, so `mcp` is kept for
  the next start (`applies: "next_start"`), but for the accounts hidden from agents and what
  agents may do, which every call reads from the file. Flags and recording apply now in this server, and in the
  app and any other snob when they start. `app` is `next_start` too: the app reads its
  look and language when it starts, and the rest as it runs.
- **`app` only where the app is installed**: `snob_config` leaves the area out, and a
  change of it is refused (`app_not_installed`), on a computer without the app; how that
  is told on each system is in `local/app_settings.rs`. The argument stays in
  the tool's schema, which a server fixes when it starts while the app may be installed
  or taken away as it runs.

## Signing in

`snob_login` starts a sign-in; **the person does it**. The agent is handed nothing to sign
in with, sees no password, code, session id or cookie, and types nothing into the login
page: the tool takes an account's name, how long to wait, and the token of a yes
(`tools/tests/surface.rs` holds it to that).

- **snob's own login window on the computer snob runs on, whenever one can open**, as
  `snob login` opens it, **a call that came through the tunnel included**. The relay
  page passes what the person types, their password and codes, through the tunnel, and
  a provider that ends TLS at its edge (cloudflared, ngrok) can read it ("Over HTTP"); a
  person at this computer has no reason to send it there.
- **The link is the person's choice, never the agent's or the model's.** Over HTTP at
  the public name (`--public-url`), a client that shows both a form and a link
  (elicitation, `form` and `url`) is first asked in a form where the person signs in:
  in snob's window, the default, or through a link, for a person away from this
  computer, with what a link passes through the tunnel said there. A no or a dismissal
  starts nothing (`not_confirmed`). A client with no form, or that cannot be handed a
  link, or a server with no public URL, is asked nothing: the window.
- **The link**: the client is asked to show the person a link (URL-mode elicitation,
  2025-11-25; `inputRequests` on 2026-07-28) to the relay page of `snob login --remote`,
  served under `/login/` of the same listener, saying what passes through the tunnel.
  **The link goes to the client's own dialog and is in no tool's answer**, nor is the
  choice's form, so a model never reads either.
- **Where no window can open** (no display): over HTTP at the public name, the link
  with nothing asked; any other call is refused, saying what the person does instead:
  `snob login --remote` or `--paste` in a terminal there, or the app
  (`no_place_to_sign_in` for a client that cannot be handed a link).
- **Two questions at most, the place's before the yes's, once nothing is left to refuse
  the call for.** The yes is bound to the place chosen; on 2026-07-28 the place rides in
  `requestState` ahead of the yes's ticket, so the round that answers the yes carries it
  without asking again (`login::carrying`).
- **A sign-in outlives the call that started it.** A person takes minutes and a client
  gives a call far less (claude.ai stops one at 240 s), so the sign-in runs on the
  server, one at a time; the call waits `wait_seconds` (20 by default, 120 at most) and
  answers the `login` document or `status: "waiting"`. Calling again joins the one under
  way and opens nothing, nor asks where again; how it ended is handed out once, to the
  next call within ten minutes. A call canceled leaves it running; the server stopping,
  or the person turning the link down, stops it.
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
- **A tunnel whose provider ends TLS sees the key and every answer in plain text**:
  cloudflared at Cloudflare's edge, ngrok at its own unless the person runs a TLS
  endpoint with a certificate of their own. **Tailscale Funnel ends TLS on this
  computer**, in `tailscaled`, and its relay servers pass the bytes on undecrypted
  (<https://tailscale.com/kb/1223/funnel>, "How Funnel works"), so it is the tunnel the
  skills recommend first. Startup, `snob mcp --help` and `docs/user/care.md` say so. **Such a
  provider sees what the person types into a sign-in's page too** ("Signing in"): the
  page under `/login/` asks for no key, since a person's browser has none, and is let in
  by the relay's own one-time token and the key that token is traded for. It answers
  only while a sign-in is under way.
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

## Plugins and skills

The plugin that connects Claude Code, Codex, Cursor and Grok Build to this server, the
steps for Grok Bot's custom connector, and the skills that teach an agent to use the
tools live in <https://github.com/dennisgr7/snob-plugins>. They name the tools by their names
and start `snob mcp`: **a tool renamed, removed or changed in meaning is checked against
them and followed there by a pull request** (docs/plugins.md).

## What is recorded

`crates/snob-mcp/src/telemetry.rs` maps the server's use to the vocabulary of
`snob_core::telemetry` (docs/engine.md, "Telemetry").

**The server never shows, previews, exports or forgets what was recorded**: what was recorded of a
person's use is theirs to read and hand over, and an agent never names a file on this
computer. An agent sees whether snob records and turns it on or off, after a yes
("Configuration").
