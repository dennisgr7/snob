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

## What is recorded

`crates/snob-mcp/src/telemetry.rs` maps the server's use to the vocabulary of
`snob_core::telemetry` (docs/engine.md, "Telemetry").

**The server never shows, exports or forgets what was recorded**: what was recorded of a
person's use is theirs to read and hand over, and an agent never names a file on this
computer. An agent sees whether snob records and turns it on or off, after a yes
("Configuration").
