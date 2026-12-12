---
name: snob-setup
description: Install snob, the Instagram client with an MCP server, and connect an agent to it, on the person's own computer over HTTP through a public HTTPS tunnel or, as a last resort, on the agent's cloud computer over stdio. Use when the person asks to set up, install or connect snob or Instagram, when no snob_* tool is available yet, when a snob tool answers that nobody is signed in, or when the connection, its key or its tunnel has to be repaired.
---

# Setting snob up

snob signs in to Instagram as the person and reads it at a human pace. An agent uses it
through its MCP server, whose tools are named `snob_*`. This skill gets that server running
and connected; the `snob` skill says how to use it.

If a tool named `snob_status` is already available, snob is connected: skip to
[Signing in](#5-signing-in).

## The snob plugin

Some products install snob as a plugin, which brings these skills and a server named
`snob` in the client. The person installs it, from the repository `dennisgr7/snob` added
as a marketplace; the reference for their product says how. A plugin does not install
snob itself: that is still [step 2](#2-installing-snob).

- **Claude Code and Codex**: the plugin's server starts `snob mcp` on the computer the
  client runs on. Once snob is installed there, the person reloads the client and
  `snob_status` appears: no tunnel, no key and no OAuth.
- **Cursor and Grok Build**: the plugin's server is the remote one, at the address a team
  admin gives it as `SNOB_PUBLIC_URL`, the tunnel's `<URL>`, with OAuth. The steps below
  set up that tunnel and server.
- Where the plugin's connection is not the one the person wants, the other is added by
  hand as below, and the plugin's own server turned off, as the reference says.

## Rules that hold throughout

- **Ask the person where snob should run before installing anything.** The choice is
  theirs, and the two places are not equal ([Where snob runs](#1-where-snob-runs)).
- **MCP first.** Once the server answers, do everything else through its tools: signing in
  (`snob_login`), the accounts (`snob_accounts`), the status (`snob_status`) and the
  configuration (`snob_config`, `snob_config_change`). Run commands only to install snob,
  to start the tunnel and to start the server.
- **You start a sign-in; the person does it.** Never ask for an Instagram password, a
  code or a session id, never type one, and never read one from a file or a screen.
- **The key never passes through the chat.** The person copies it themselves and pastes it
  into the field their client keeps secrets in. Never print it, never ask for it, never
  write it into a file, a command line or a message.
- **Only the person allows a client.** With OAuth the person types the approval in their
  own terminal. You cannot do it for them and must not try.
- Run nothing with elevated rights, and change nothing on the computer beyond what these
  steps name, without asking.

## 1. Where snob runs

Put the two choices to the person, in this order, and wait for the answer.

1. **On their own computer (recommended).** Instagram sees the connection the person
   normally browses from, the session stays on a computer only they use, and a write is
   confirmed on a form or a card. It needs a public HTTPS tunnel to that computer, because
   a remote connector's requests come from the product's cloud, and you need a way to run
   commands there (with the person's approval), or the person runs them.
2. **On the agent's own cloud computer (last resort).** Offer it only when the first is
   not possible, and go on only after an explicit yes to these risks, said in plain words:
   - Instagram sees a sign-in from a datacenter address the person never used. It may ask
     the account to verify itself, or restrict it.
   - The session is kept on a computer that every agent of the person's account shares.
   - Over stdio there is no card: a yes to a write is asked in the chat or in the
     client's own prompt.

## 2. Installing snob

Check first: `snob --version`. If it answers, snob is installed; `snob update` brings it
up to date.

| System | Command |
| --- | --- |
| Windows (Scoop) | `scoop bucket add snob https://github.com/dennisgr7/snob`, then `scoop install snob` |
| macOS, Linux (Homebrew) | `brew tap dennisgr7/snob https://github.com/dennisgr7/snob`, then `brew install snob` |
| No package manager, macOS or Linux | `curl -fsSL https://raw.githubusercontent.com/dennisgr7/snob/main/packaging/install.sh \| sh` |
| No package manager, Windows (PowerShell) | `irm https://raw.githubusercontent.com/dennisgr7/snob/main/packaging/install.ps1 \| iex` |

snob needs a Chromium-based browser installed (Chrome, Edge, Brave or Chromium); it never
shows a window of it. Say what each command does before running it, and prefer the
package manager the person already uses.

## 3. On the person's computer: tunnel, server, client

### The tunnel

The server listens on the computer's loopback only (`127.0.0.1:8750` here), and a tunnel
gives it a public `https` address.

1. **Prefer Tailscale Funnel**: it ends TLS on the person's own computer, so Tailscale
   cannot read what passes. Check for it first, then for a tunnel the person already has
   (cloudflared or ngrok), and propose installing Tailscale when none is there.
   [references/tunnels.md](references/tunnels.md) has the check and the start command for
   each.
2. **A tailnet-only or LAN address does not work**: a Tailscale address without Funnel, a
   `100.x` address, a `.local` name or `localhost`. The product's cloud cannot reach them.
3. Tell the person what the tunnel means here. With cloudflared or ngrok, the provider
   ends TLS and sees every answer in plain text, other people's names and lists included,
   and what the person types on snob's sign-in page if they choose to sign in through a
   link. With Funnel, Tailscale sees none of it.

Call the tunnel's address `<URL>` below, for example `https://name.example.ts.net`.

### The server

Prefer OAuth where the client supports it: the client is given the address alone and no
key exists to leak.

```
snob mcp --listen 127.0.0.1:8750 --public-url <URL> --oauth
```

If `snob mcp --help` shows no `--oauth`, this snob is older: update it, or use the key.

With the key instead (a client that takes a header and no OAuth):

1. Run `snob mcp key new`. Run by an agent it prints nothing: the key goes to the system
   keyring. Never add `--print`.
2. Start `snob mcp --listen 127.0.0.1:8750 --public-url <URL>`.
3. The person copies the key themselves: in the desktop app under Settings, Agents (MCP),
   Copy key, or with `snob mcp key show --reveal` in their own terminal. They paste it as
   `Authorization: Bearer <key>` in the client's header field. Never run that command
   yourself.

The server runs until it is stopped, so start it where it keeps running: a terminal the
person leaves open, or their own service manager. `snob mcp settings --listen
127.0.0.1:8750 --public-url <URL>` keeps both addresses, after which `snob mcp --listen
--oauth` is enough. What the server offers beyond reading (writes, downloads, several
accounts) is the person's to turn on: see [Configuration](#6-configuration).

### The client

The address a client is given is `<URL>/mcp`. Per product:

- Grok Bot: [references/grok-bot.md](references/grok-bot.md)
- Claude (claude.ai, Claude Desktop, Claude Code): [references/claude-apps.md](references/claude-apps.md)
- Codex and ChatGPT: [references/codex.md](references/codex.md)
- Cursor and Grok Build: [references/cursor.md](references/cursor.md)
- Any other client: `snob mcp config <client> --remote <URL>/mcp` prints what to add to
  its configuration; `snob mcp config --help` lists the clients.

**With OAuth**, connecting opens a page in the person's browser that shows a code. Nobody
can allow the client from that page. The person types, in a terminal on the computer snob
runs on:

```
snob mcp grants approve <CODE>
```

It says who is asking and where its authorization code goes, and asks. Tell the person to
allow a code only when their own client opened that page just now: a code somebody else
sends is for somebody else's client. `snob mcp grants` lists who is allowed and `snob mcp
grants revoke <ID>` ends one.

## 4. On the agent's cloud computer: stdio

Only after the yes of [step 1](#1-where-snob-runs).

1. Install snob there ([step 2](#2-installing-snob)) and a Chromium-based browser if none
   is installed.
2. Connect it as a local command: the command is `snob` with the one argument `mcp`.
   `snob mcp config <client>` prints the exact configuration for a client it knows.
3. No tunnel, no key and no OAuth are needed: the client starts the server itself.

## 5. Signing in

1. Call `snob_status`. If it says a session is stored, call `snob_whoami` to check that
   Instagram still takes it, and stop here when it does.
2. Call `snob_login` with no arguments. It waits `wait_seconds` and answers how it ended
   or `status: "waiting"`.
   - snob opens its own login window on the computer it runs on, through the public
     address too: tell the person to sign in there. On a cloud computer the person takes
     over its screen for this.
   - Through the public address, the person's client may first ask them, in its own
     dialog, whether to sign in in that window or through a link, for when they are away
     from that computer. The choice is theirs: never make it for them, never suggest the
     link to someone at the computer, and say that a link passes what they type through
     the tunnel. The link is never in the tool's answer; do not look for it.
   - Where no window can open there (no display), the client shows the link with nothing
     asked.
3. While it answers `waiting`, tell the person what to do and call `snob_login` again to
   keep waiting. It opens nothing new, and snob gives up after 10 minutes.
4. `no_place_to_sign_in` means there is nowhere to show the person a sign-in from here.
   Its message says what they do instead: `snob login` in a terminal on the computer snob
   runs on, or the desktop app. Relay it and wait for them. `not_confirmed` after the
   question of where means the person chose neither: nothing was started.
5. Finish with `snob_whoami`, and tell the person which account is signed in.

Signing in again as an account already here (`snob_login` with `account`) asks the
person's yes first. Adding an account asks none.

## 6. Configuration

`snob_config` reads what snob is set to do, and `snob_config_change` changes one area a
call. Everything that lets agents do more needs the person's yes: writes, more writes a
day, a wider yes in the chat, several accounts, an account hidden until now. Ask for
nothing the person did not request. A change to the server's settings applies at its next
start: the answer says `applies: "next_start"`, and the server has to be restarted.

Never changed by an agent: where the server listens, its public address, where downloads
go and the key. Those are the person's, with `snob mcp settings` or the app.

## When something fails

| What you see | What it means |
| --- | --- |
| The client cannot reach the address | The tunnel or the server is not running, or the address is not public. Open `<URL>/mcp` from outside: a `401` means the server is reached. |
| `401` with a key | The key is wrong or was replaced. The person copies it again. |
| Every call answers `upgraded` | snob was updated under the server. Restart the server and reconnect the client. |
| `no_session` | Nobody is signed in: [Signing in](#5-signing-in). |
| `account_not_exposed` | The person has not allowed agents to use that account. Tell them; never use another in its place. |
| A cooldown or `rate_limited` | Wait. Never retry: `snob_status` says until when. |
