# snob

Native Instagram client for the desktop, with a command line, an MCP server
for AI agents, automations and webhooks.

snob signs in as you and shows who does not follow you back, browses profiles,
stories, highlights, posts and reels, and downloads their photos and videos. Its
tools around that are snob's command line (`snob`, below), an MCP server that
lets AI agents use it under your rules, a monitor (`snob watch`) that reports
what changed in an account on a schedule, and webhooks that carry those reports
to your own server. It sends its requests from a Chrome, Edge, Brave or Chromium
already on your machine, at a human pace, and the desktop app's Reels section
at the pace you watch them. It only ever changes five things: `follow` and
`unfollow`, one account at a time and after asking, a reel's like, on your
own press in the desktop app or with `snob like`, and a post's like, save and
repost, on your own press in the desktop app's home feed, a repost after asking. The
desktop app keeps the stories it shows to itself while Incognito is on, as it ships;
turned off, a story of Home's tray it shows is marked as seen. The desktop app's Reels
section tells Instagram which reels it showed, as instagram.com does; the command line
and the MCP server never mark anything.

> [!NOTE]
> The desktop app is not released yet. It signs in, handles several accounts,
> signs out and has a command palette; it shows an account's profile, its
> posts and its two lists, and makes automations. Its home screen is still a
> title.
> What you can install today is the command line and the MCP server, which are
> the same `snob` program.

- [Install](#install)
- [Getting started](#getting-started)
- [Commands](#commands)
- [Scripts and automation](#scripts-and-automation)
- [Watching accounts and webhooks](#watching-accounts-and-webhooks)
- [AI agents: `snob mcp`](#ai-agents-snob-mcp)
- [Staying a light client](#staying-a-light-client)

## Install

**Windows** ([Scoop](https://scoop.sh)):

```bash
scoop bucket add snob https://github.com/dennisgr7/snob
scoop install snob
```

**macOS and Linux** ([Homebrew](https://brew.sh)):

```bash
brew tap dennisgr7/snob https://github.com/dennisgr7/snob
brew install snob
```

**Debian and Ubuntu**: the `.deb` for your architecture is on the
[releases page](https://github.com/dennisgr7/snob/releases).

```bash
sudo apt install ./snob-v<version>-x86_64-unknown-linux-musl.deb
```

**Without a package manager**:

```bash
curl -fsSL https://raw.githubusercontent.com/dennisgr7/snob/main/packaging/install.sh | sh
```

```powershell
irm https://raw.githubusercontent.com/dennisgr7/snob/main/packaging/install.ps1 | iex
```

The scripts read `SNOB_EDITION`. `cli` installs the command line and the MCP
server alone. `desktop` installs the app and `ffmpeg` beside them as well, and
stops with an error when the release does not list it, as no release does yet.
Without it the script installs the desktop edition where a release lists it,
and the command line otherwise, which is what it does today. The desktop
edition carries a minimal LGPL v2.1 build of `ffmpeg` (with its license and
source offer beside it in the archive); on Linux it also needs `libasound.so.2`
(ALSA, for the app's sound).

**From source** (Rust and a C compiler):

```bash
cargo install --locked --git https://github.com/dennisgr7/snob snob-cli
```

Builds exist for Windows 11 and Linux on x86_64 and ARM64, and macOS on Apple
Silicon. Everything that talks to Instagram needs a Chromium-based browser
installed; no window is ever shown.

### Updating

`snob update` updates snob the way it was installed: through Homebrew, Scoop,
WinGet or Cargo, by replacing itself where the install script put it, or, for
the `.deb`, with the `apt` command it runs or prints.

On its own, snob also asks GitHub once a day whether a release is out,
downloads it (checked against the release's `SHA256SUMS`), and applies it the
next time it starts with no other snob running, or after a restart.

| Command | Does |
|---|---|
| `snob update --auto off\|notify\|download\|apply` | how much of that it does |
| `snob update --status` | what it has done |
| `SNOB_NO_UPDATE_CHECK=1` | turns it off |

None of it talks to Instagram.

## Getting started

```bash
snob login      # sign in through a browser snob opens, or paste a sessionid
snob whoami
```

Over SSH, where no window can reach you, `snob login --remote` prints an `ssh`
command that opens a tunnel from your computer and a link to open there: you log
in on that page, in snob's browser seen from afar, and the session stays on the
machine snob runs on.

> [!NOTE]
> snob never sees your password when you log in in a window or paste a session,
> and it never reads your own browser's cookies. With `--remote` what you type
> on that page is passed through snob to its browser, and kept nowhere.

## Commands

```bash
snob unfollowers                 # you follow them, they do not follow you back
snob fans                        # they follow you, you do not follow them
snob friends                     # you follow each other
snob followers someone           # any list, yours or another account's
snob profile someone             # the profile page: counts, bio, mutuals, highlights
snob pfp someone                 # the profile picture at full size
snob stories someone -d all      # save every story an account has up
snob highlights someone 2 -d all # save everything in its second highlight
snob posts someone               # the posts on its grid
snob posts someone --tab reels   # its reels; or tagged, or reposts
snob post <link> -d all          # one post by its link, every photo and video in it
snob post <link> --comments 5    # the post and five pages of its comments
snob post <link> --replies 3     # and the replies under the first three that have more
snob post <link> --replies-of <comment-pk>  # the replies under one comment, by its id
snob reel <link> -d all          # the same for a reel
snob likers <link>               # who liked a post, as many as Instagram shows
snob tray                        # who you follow has stories up, unseen first; marks nothing seen
snob tray --state unseen         # only those with something new since you last looked
snob feed --pages 3              # your home feed, three pages of it, ads left out
snob feed --no-suggested         # only the posts of accounts you follow
snob fetch <cdn-address>         # one file by its address, no account needed
snob follow someone
snob unfollow someone
snob like <link>                 # like a reel by its link or code (posts are refused)
snob unlike <link>               # take back your like of a reel
snob watch                       # keep watching on a schedule, report changes and new posts
snob status                      # budget left, cooldown, stored lists, agents; sends nothing to Instagram
snob snapshots                   # the captures of your lists stored here; sends nothing to Instagram
snob changes --since 7d          # who joined, left or was renamed between two of them
snob scans                       # every account scanned here, yours first, and what moved since the scan before
snob followers --background      # walk as a job and get its id at once; any list command
snob jobs                        # walks left running, and "snob jobs cancel <id>"
```

On a terminal most commands open a full-screen view you move through with the
arrow keys. `snob --help` and `snob <command> --help` list everything.

## Scripts and automation

Every command can print instead of opening a view, in a stable form a program
can read.

### Output

- `--format json|ndjson|csv|xlsx|md|table` and `-o <file>` for anything that
  prints a list or a document; `--json` for status commands such as `whoami`
  and `status`, and for `follow`, `unfollow`, `like` and `unlike`, whose object says what
  happened in one word (`followed`, `requested`, `already_following`, `liked`, ...).
- A list's accounts say, where Instagram told snob, whether you follow them
  or asked to (`you_follow`, `you_requested`, as of the walk that read the
  list, with what you followed, unfollowed or asked to follow through snob
  since) and whether they keep Instagram's default picture (`pfp_anonymous`);
  csv and xlsx add them as three last columns. A post says `views` beside
  `plays` for a video Instagram counts by views, and `ai_label` where
  Instagram labels it as made or edited with AI; a comment says `edited`.
- A list Instagram shows only part of, as it does for some accounts'
  followers, is said to be incomplete, exit 1, and is never compared
  against.
- `--no-interactive` always prints. Down a pipe this is the default, and the
  default format is JSON.
- `-o -` is standard output: a list as with no `-o`, and a single downloaded
  file, as in `snob reel <link> -d 1 -o - | ffmpeg -i - ...`, which is the
  app's 720-wide MP4.
- `-y` answers the one confirmation a command may ask, in advance.

### Budget and waiting

- `snob status --budget` says what can still be sent today, for no request, and
  exits 5 while the account is cooling down. `--dry-run` on a list command says
  what its walks would cost against that, and sends nothing.
- `snob status --answers` says how long Instagram's answers took in the last
  24 hours. When the latest of them are slow, snob waits longer between pages
  (at least twice their median, at most a minute); it never goes faster.
- `--max-wait <duration>` stops a command, with exit 130, rather than let it
  wait longer than that for the request budget; a list stopped this way
  continues where it left off next time.

### Exit codes

Exit codes are stable. When the output was going to be JSON, a failure is also
one JSON object on the last line of standard error.

| Code | Means |
|---|---|
| 0 | worked |
| 1 | failed |
| 2 | bad command line |
| 3 | log in again |
| 4 | the account needs verifying |
| 5 | rate limited or cooling down |
| 130 | stopped |

### Videos at their best

A post's, a reel's or a story's video is saved at its best, usually 1080
wide, when [ffmpeg](https://ffmpeg.org/) is available (bundled beside the app
in the desktop edition; for the command-line edition, install it with `winget
install Gyan.FFmpeg`, `scoop install ffmpeg`, `brew install ffmpeg`, or your
package manager): snob joins its picture and its sound into one MP4 without
re-encoding. The picture
is VP9, which QuickTime does not play; `--quality compat` saves the app's
720-wide MP4, as snob does when ffmpeg is not there. `--ffmpeg <path>` or
`SNOB_FFMPEG` names another ffmpeg.

## Watching accounts and webhooks

- `snob watch --webhook <url>` posts each report as JSON, with a `summary`
  sentence and ISO dates beside the epoch seconds; `format = "slack"` (or
  `discord`, `ntfy`, `text`) under `[webhook]` in `watch.toml`, or
  `--webhook-format`, sends the summary alone, in the shape that service
  takes. `--json` writes the reports as lines instead.
- `snob watch deliver` sends what a receiver that was down is still owed, at
  once, with no request to Instagram.
- An `[[account]]` in `watch.toml` can watch its new posts beside its lists, or
  instead of them: `[account.posts]` reports each post published since the last
  run, and `save_to = '<directory>'` under it keeps their photos and videos
  there (`lists = false` leaves its followers alone, which asks no consent).
  The first run on an account's posts reports none; each run after costs its
  profile and a page of its grid, at most once an hour.
- `snob watch automations` lists every automation, `watch.toml`'s as `watch`
  and each one made in the app: when it runs, what keeps it from running, its
  next run and how its newest runs went, and whether one is still going.
  `snob watch start <id>` starts a run of one now, in the background.
- `snob watch --days 1,15 --at 09:00`, or `--days "first mon"`, runs on days
  of the month, and `--months jan,jul` only in those months (`days` and
  `months` in `watch.toml`).
- `snob watch unit` prints what to give the system's scheduler (a systemd
  timer, a crontab line, a launch agent or a Windows scheduled task, as
  PowerShell commands). Each runs `snob watch once --when-due` every 15
  minutes, which runs only what is due, `watch.toml`'s and the app's
  automations, and otherwise sends nothing; an automation never runs twice at
  once, with the app open beside it.
- `snob watch unit --install` puts that unit in place for you and starts it
  (a systemd user timer, a launch agent, a scheduled task), `--remove` takes
  out what it put there and nothing else, and `--status` says whether it is
  installed and when a scheduler last asked. For a server nobody stays signed
  in to: on Linux, `sudo loginctl enable-linger <user>` and `snob login
  --no-keyring`; on a Mac, automatic login; on Windows, `--install
  --signed-out`, where Task Scheduler asks for your Windows password.

### What a webhook receives

Each report is one POST, sent again until a 2xx comes back (for a week, and
once a run), so a receiver may see one twice: **deduplicate on `run.id`**,
which is also the `X-Snob-Delivery` header. `X-Snob-Event` says which event
it is without reading the body (`watch.changes`, `watch.heartbeat`, or
`watch.preflight` from `snob watch check`), `X-Snob-Attempt` which try this
is, and with a signing key `X-Snob-Signature: sha256=<hex>` is the
HMAC-SHA256 of the exact bytes of the body under that key. The `User-Agent`
is `snob/<version>`. With `format = "json"`, the default, the body is the
report below plus a `summary`; the other formats send the summary alone.
`snob watch --json >> events.ndjson` writes the same report as one line per
account and run, without `run.id`.

<details>
<summary>A report, in full</summary>

```json
{
  "schema": 1,
  "event": "watch.changes",
  "run": {
    "id": "f1e2d3c4b5a69788-42",
    "at": 1763196400,
    "at_iso": "2025-11-15T08:46:40Z",
    "looked": true,
    "requests": 6,
    "lists": [
      { "kind": "followers", "skipped": null },
      { "kind": "following", "skipped": null }
    ],
    "posts": { "skipped": null },
    "due_at": 1763190000,
    "due_at_iso": "2025-11-15T07:00:00Z",
    "began_at": 1763196380,
    "began_at_iso": "2025-11-15T08:46:20Z",
    "ended_at": 1763196400,
    "ended_at_iso": "2025-11-15T08:46:40Z",
    "late_by": 6380,
    "late": true,
    "tool": { "name": "snob", "version": "0.9.0" }
  },
  "viewer": { "pk": 42, "username": "me" },
  "account": { "pk": 42, "username": "me", "is_self": true },
  "lists": {
    "followers": {
      "basis": "compared",
      "since": 1763110000,
      "since_iso": "2025-11-14T08:46:40Z",
      "until": 1763196400,
      "until_iso": "2025-11-15T08:46:40Z",
      "count": 310
    },
    "following": null
  },
  "posts": {
    "basis": "compared",
    "since": 1763110000,
    "since_iso": "2025-11-14T08:46:40Z",
    "until": 1763196400,
    "until_iso": "2025-11-15T08:46:40Z",
    "pages_read": 1,
    "complete": true
  },
  "counts": {
    "followers_gained": 1,
    "followers_lost": 0,
    "following_gained": 0,
    "following_lost": 0,
    "renamed": 0,
    "posts_new": 1,
    "total": 1
  },
  "events": {
    "followers_gained": [
      { "pk": 1001, "username": "someone", "profile_url": "https://www.instagram.com/someone/" }
    ],
    "followers_lost": [],
    "following_gained": [],
    "following_lost": [],
    "renamed": [],
    "posts_new": [
      {
        "pk": "3800000000000000001",
        "code": "DSs0gAAAAAB",
        "url": "https://www.instagram.com/p/DSs0gAAAAAB/",
        "kind": "photo",
        "taken_at": 1763190000,
        "taken_at_iso": "2025-11-15T07:00:00Z",
        "pinned": false,
        "item_count": 1,
        "caption": "Open day this Friday",
        "saved": null
      }
    ]
  }
}
```

</details>

`counts.total` counts the lists' changes and the renames, not the new posts,
which `counts.posts_new` counts beside it; `event` is `watch.changes` when
either has news. A list or the posts that could not be read this run say why
in `run.lists[].skipped` and `run.posts.skipped`, so an empty report is told
from one that could not look; a list Instagram shows only part of is
`incomplete` there, with `run.lists[].limited` `true` beside it. `due_at` is `null` for a run started by hand,
and `late` says a run began more than half an hour past its moment, beyond
the jitter it was allowed. New fields may be added; `schema` changes only
when one is removed or changes meaning.

## AI agents: `snob mcp`

`snob mcp` is an MCP server for AI agents, on standard input and output. Each
call runs one snob command, under the same budget and cooldown as the terminal.

### Quick start

```bash
snob mcp config claude-code      # or claude-desktop, codex, cursor, vscode, agy
```

It prints what to add to that client's configuration. `snob mcp settings` keeps the
server's settings (writes, downloads, any account, the card, the HTTP address) for
every `snob mcp` started on this computer, as the app's settings do; a flag on the
server's own command line adds to them.

### What an agent can do

| Tool | What it does | Asks you first |
|---|---|---|
| `snob_status` | the status: budget, cooldown, stored lists | no |
| `snob_list` | followers, following, unfollowers, fans, friends, optionally filtered (verified, private, no picture) | for another account's lists |
| `snob_whoami` | whether the stored session still works, checked with Instagram unless told not to | no |
| `snob_scan` | the five counts of an account's lists and who you both follow | for another account's lists |
| `snob_job`, `snob_jobs`, `snob_job_cancel` | check on, list and stop a walk running as a job | no |
| `snob_profile` | a profile | no |
| `snob_posts` | the posts on a grid, or a profile's reels, tagged posts and reposts | no |
| `snob_post` | one post or reel, with more pages of its comments and the replies under them | no |
| `snob_post_likers` | who liked a post | yes |
| `snob_stories`, `snob_highlights` | the stories an account has up, the highlights it keeps | no |
| `snob_stories_tray`, `snob_home_feed` | who you follow has stories up, and your home feed, a page or a few at a time | no |
| `snob_pfp` | an account's profile picture, to look at, and saved with `--downloads-dir` | no |
| `snob_snapshots`, `snob_changes` | the captures earlier walks stored, and what changed between two of them | no |
| `snob_scans` | the scans stored here, yours first: each account's counts and what moved since the scan before | no |
| `snob_follow`, `snob_unfollow` | follow and unfollow, with `--allow-writes` or `--allow-follows` | yes, unless what agents may do allows it or blocks it |
| `snob_like`, `snob_unlike` | like and take back a reel's like, with `--allow-writes` or `--allow-likes` | yes, unless what agents may do allows it or blocks it |
| `snob_post_download` | save a post's photos and videos, with `--downloads-dir` | no |
| `snob_fetch` | save one file from Instagram's CDN by an address you gave, with `--downloads-dir` | no |
| `snob_stories_download`, `snob_highlights_download` | save the stories an account has up, or what one highlight holds, with `--downloads-dir` | no |
| `snob_logout` | sign one account out of snob | yes, naming the account |
| `snob_accounts` | the accounts signed in here, with `--any-account` | no |
| `snob_account_use`, `snob_logout_all`, `snob_purge` | change the active account, sign every account out, or delete what snob keeps (one account's or everything), with `--any-account` | yes |
| `snob_automations` | the automations: when each runs, what keeps it from running, its next run and its newest runs | no |
| `snob_automation_run` | start a run of one automation now | yes |

- Posts, stories and highlights come back without their picture and video
  addresses; an agent that asks is handed a small picture of each to look at, a
  video's cover for a video.
- A post can be read with more pages of its comments and the replies under them,
  the first threads with more than shown or comments named by their id, within
  one bounded answer that says what it left out.

> [!IMPORTANT]
> An agent never signs in: that stays yours. It never updates snob, never sets
> up or changes an automation, and never writes a file anywhere but in
> `--downloads-dir`.

### Writes and your yes

A follow, an unfollow or a reel's like, signing out, changing the accounts signed in here,
walking another account's lists, reading past the day's budget of accounts,
reading who liked a post and starting an automation's run happen only after a
yes for that one call:

- asked in the client, when it can show a form,
- on a card the client draws, when it draws MCP Apps and shows no form, or
- put to you by the agent in the chat. `--confirm-in-chat none|lists|all` says
  what that may cover; `all` by default.

> [!WARNING]
> snob cannot tell whether that yes was yours or the agent's, so keep the writes
> on "ask" in the client's tool permissions.

`--allow-writes` offers follow, unfollow and a reel's like;
`--allow-follows` or `--allow-likes` offers one kind alone. Agents may make at
most ten of them a day on the account (`--max-writes-per-day` to change
it, up to 99); what you type in a terminal is not counted.

### Long lists and jobs

- Calls run a few at a time, and only one that can reach Instagram: another
  comes back busy rather than waiting.
- A long list comes back a page at a time (up to 200 accounts, without their
  pictures' addresses), and the later pages are handed back from what was
  already read, sending nothing; one given a limit still says how many accounts
  the whole list has.
- A list the agent asks for that has to be walked runs as a job: answered in the
  call when it ends within `wait_seconds` (20 by default, at most 50), and
  otherwise handed back as a job the agent asks about with `snob_job`, lists
  with `snob_jobs` and stops with `snob_job_cancel`. A client that supports MCP
  Tasks gets the job as a task instead, which it polls and can cancel on its
  own.
- A job waits at most an hour for the request budget unless the server was
  given `--max-wait`. One runs at a time per account, listed by `snob jobs` and
  in `snob status`, stopped like Ctrl+C by `snob jobs cancel <id>`, and stopped
  by `snob logout` and `snob purge` before they remove anything.

### Downloads

With `--downloads-dir <dir>`, the agent can save a post's photos and videos, the
stories an account has up, and what a highlight holds into that directory: the
agent names the post, the account or the highlight, never a path, the files get
the names snob gives every download (a story's or a highlight item's after its
id, so the name keeps meaning the same story), and none already there is
written over.

### Several accounts

The server acts as the active account, or the one `--account` names.
`--any-account` lets the agent see the accounts signed in here and say, call by
call, which one it acts as; after a yes for that one call, it can also change
the active account, sign every account out, or delete what snob keeps. It can
sign one account out of snob after a yes that names it, and never signs in.

`snob_list` and `snob_scan` take `same_day`, `--same-day`'s reading past the
day's budget of accounts, and always ask you first.

### What agents did

`snob status --agents` lists what agents were told yes to in the last 24
hours.

### Upgrading

After upgrading snob, reconnect the server in the client: a server whose binary
changed under it refuses every call.

### Serving over HTTP

`snob mcp --listen 127.0.0.1:8750` serves the same over HTTP on this machine's
loopback, for a tunnel of your own (`ssh -L`, cloudflared, a VPN) to reach from
elsewhere. It refuses any address that is not loopback and any request without
the key (`Authorization: Bearer`).

**The key.** `snob mcp key new` makes the key a client presents to reach the
server over the network and keeps it in the system keyring, printing it once to
your terminal; `show` names it by a fingerprint, `revoke` removes it. On a
machine with no keyring, `SNOB_MCP_KEY` in the server's environment takes its
place (`snob mcp key new --env` makes one for it, keeping it nowhere).

**Yes over HTTP.** A yes given in the chat covers only reading lists unless
`--confirm-in-chat all`, though whoever holds the key can still confirm the
writes in a form it answers itself, since it is the client. A client on the
stateless revision of MCP has no session, so a chat yes it is handed is bound to
the call alone, and any client with the key may redeem it once.

> [!WARNING]
> Where the tunnel's provider ends TLS, as cloudflared and ngrok do, it sees the
> key and every answer, other people's names and lists included, and what you
> type when you sign in through a link. Tailscale Funnel ends TLS on your own
> computer, which is why it is the tunnel to prefer. Put an access layer in
> front where the tunnel offers one.

**Signing in from an agent.** A sign-in an agent starts through the tunnel
opens snob's own window on the computer snob runs on. Your client asks you
first, where it can, whether you would rather sign in through a link, for when
you are away from that computer; the link passes what you type through the
tunnel.

> [!CAUTION]
> The server does not prove itself to its clients: they send the key to
> whatever answers on the port, so another user of the machine who listens
> there while snob is not running is handed it. Serve it only on a machine where
> nobody else can run code, and if the port could have been taken, revoke the
> key and make a new one (for a key in `SNOB_MCP_KEY`, put a new one there
> instead: revoking touches only the keyring).

**No key to copy.** `snob mcp --listen --oauth --public-url https://...` lets
a client that speaks OAuth (Grok, Claude, ChatGPT, others) connect given the
address alone. It opens a page in your browser that shows a code; nobody can
allow the client from that page, which anybody on the internet can reach. You
allow it on the computer snob runs on, with `snob mcp grants approve <code>`,
which says who is asking and where its authorization code goes. Allow a code
only when you opened its page yourself by adding snob to your agent: a code
somebody sends you is for their client. `snob mcp grants` lists who is allowed
and `snob mcp grants revoke <id>` ends one. The key keeps working beside it.

**A socket instead of a port.** On Linux and macOS, `snob mcp --listen socket`
closes that gap: it serves on a socket in snob's private data directory
(`mcp.sock`, `0600`) that only you and root can connect to and nobody else can
take, and the tunnel reaches it there (`ssh -N -o ExitOnForwardFailure=yes -L
127.0.0.1:8750:<path>` from the far end, which stops if that port is taken
there, or cloudflared's `unix:<path>` service); startup prints the path.

**Clients of a remote server.**

```bash
snob mcp config codex --remote https://your-tunnel/mcp   # or any other client but agy
```

It prints what a client needs to reach that server: no command and no key. The
client sends the key from `SNOB_MCP_TOKEN` in its own environment; never set
`SNOB_MCP_KEY` there, since it is the server's and replaces the key of any snob
started where it is set. Claude Desktop and claude.ai take the address as a
custom connector instead (Customize > Connectors), which they reach from
Anthropic's side, so it is the tunnel's https address, with the key under the
form's Request headers where your organization has them. Antigravity (`agy`)
is given no remote snippet: it would keep the key in its own file.

## Staying a light client

There is no official API for most of this, so snob uses the same web API
instagram.com uses, signed in as you. That is outside Instagram's Terms of Use,
and the usual consequence is that Instagram asks the account to verify itself.
snob keeps to modest volumes, sends only the web app's own requests, and stops
at the first sign of push-back. Use it from the connection you normally browse
from.

To remove everything snob stored on the machine, sessions included, run
`snob purge` before uninstalling.

## What snob records

snob keeps a record of how it runs, on this computer only: which commands ran and how
they ended, how each request to Instagram went and the structure of its answer, never
a value in it. Nothing in it names an account, a person, an address or a file, and
nothing sends it anywhere; it is kept thirty days and at most 128 MiB. `snob telemetry`
shows it, `snob telemetry off` stops it and `snob telemetry forget` removes it;
`SNOB_TELEMETRY=0` or `DO_NOT_TRACK=1` stop it too, and it records nothing where `CI`
is set, unless `SNOB_TELEMETRY=1`. When something fails,
`snob telemetry export` writes it to a file you can read and, if you want, hand over
with your report; `snob telemetry export --preview` prints that file without writing it.

## License

MIT. [CREDITS.md](https://github.com/dennisgr7/snob/blob/main/CREDITS.md) thanks
the projects snob carries or follows.
