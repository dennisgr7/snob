<p align="center">
  <a href="https://snob.dennisgr7.dev">
    <img src="apps/desktop/assets/app/linux/share/icons/hicolor/128x128/apps/dev.dennisgr7.snob.png" width="80" height="80" alt="The snob icon" />
  </a>
</p>

<h1 align="center">snob</h1>

<p align="center">A native Instagram client for your desktop, with tools for you and for your AI agents.</p>

<p align="center">
  <a href="https://github.com/dennisgr7/snob/releases"><strong>Download</strong></a> ·
  <a href="https://snob.dennisgr7.dev">Website</a> ·
  <a href="docs/user/README.md">Docs</a> ·
  <a href="docs/user/agents.md">AI agents</a> ·
  <a href="docs/user/command-line.md">Command line</a>
</p>

<p align="center">
  <a href="https://snob.dennisgr7.dev">
    <img src=".github/readme/hero.webp" width="100%" alt="snob on the desktop: a profile with its reels, an automation that sends who followed and who left to a webhook, and the app icon" />
  </a>
</p>

snob is an Instagram client that runs on your computer and signs in as you. Beside the app it carries the tools Instagram does not give you: follower lists you can compare over time, automations, a command line, and an MCP server so your AI agent can read Instagram for you.

It works on Windows, macOS and Linux, and every part of it runs on your own machine.

## What you get

- **An Instagram client.** Home, profiles, stories, reels and posts in a native window, with light and dark themes, several accounts and a command palette.
- **Your lists, over time.** Followers, following, who does not follow you back, fans and friends. Scan an account once, then see who joined, left or was renamed since.
- **An MCP server for your agent.** Claude, ChatGPT, Cursor and others read profiles, posts, stories and lists through snob, under your rules, and ask you before anything more.
- **Automations.** Built on a canvas or in `watch.toml`: on a schedule or by hand, reporting to you, another app or a webhook.
- **A command line.** Every list, profile, post and story as a view in the terminal, or as JSON, CSV or a spreadsheet for your scripts.
- **Your computer, your pace.** Requests leave from a Chrome, Edge, Brave or Chromium already installed there, never faster than a person would go, and stop at the first sign of push-back. snob never sees your password and never reads your own browser's cookies.
- **It changes very little.** snob writes only five things: follow and unfollow, a like (of a reel, of a post of your home feed, or of a story of Home's tray), saving a post and reposting a post. Each happens on your own act; the command line and the MCP server offer three of them (follow, unfollow and a reel's like), one at a time and after asking. Only the app marks anything as seen: the reels it shows you, and the stories it shows while Incognito is off.

## Install

| System | Command |
|---|---|
| **Windows** | the `-setup.exe` for your architecture from the [releases page](https://github.com/dennisgr7/snob/releases): the app with the command line, or the command line alone, without administrator rights |
| **Windows** ([Scoop](https://scoop.sh)) | `scoop bucket add snob https://github.com/dennisgr7/snob` then `scoop install snob` |
| **macOS, Linux** ([Homebrew](https://brew.sh)) | `brew tap dennisgr7/snob https://github.com/dennisgr7/snob` then `brew install snob` |
| **Debian, Ubuntu** | the `.deb` from the [releases page](https://github.com/dennisgr7/snob/releases) |

Or with the install script, which installs the app where your machine has one:

```bash
curl -fsSL https://raw.githubusercontent.com/dennisgr7/snob/main/packaging/install.sh | sh
```

```powershell
irm https://raw.githubusercontent.com/dennisgr7/snob/main/packaging/install.ps1 | iex
```

snob needs a Chromium-based browser (Chrome, Edge, Brave or Chromium). [Install, update and remove](docs/user/install.md) covers the two editions, the requirements, building from source, updates and what snob records.

## A tour of the app

<table>
<tr>
<td width="50%"><img src="apps/desktop/tests/approved/windows/home-feed.dark.png" alt="Home: stories, the feed and the last scan"></td>
<td width="50%"><img src="apps/desktop/tests/approved/windows/people.dark.png" alt="A follower list"></td>
</tr>
<tr>
<td><b>Home</b>: the stories of who you follow, your feed, and a summary of your last scan.</td>
<td><b>Lists</b>: followers, following, who does not follow you back, fans and friends, with filters.</td>
</tr>
<tr>
<td><img src="apps/desktop/tests/approved/windows/scan-details.dark.png" alt="A scan's counts"></td>
<td><img src="apps/desktop/tests/approved/windows/stories.dark.png" alt="The story viewer"></td>
</tr>
<tr>
<td><b>Scans</b>: read an account's lists once, then see who joined, left or was renamed since.</td>
<td><b>Stories and highlights</b>: watched in Incognito by default, so nobody sees you looked.</td>
</tr>
<tr>
<td><img src="apps/desktop/tests/approved/windows/post.dark.png" alt="A post with its comments"></td>
<td><img src="apps/desktop/tests/approved/windows/settings-mcp.dark.png" alt="Connecting an AI agent from the settings"></td>
</tr>
<tr>
<td><b>Posts and reels</b>: comments, replies, who is tagged, and a download of every photo and video.</td>
<td><b>Agents</b>: connect Claude, ChatGPT, Cursor and others in a few clicks, and choose what they may do.</td>
</tr>
</table>

Also in the app: a **Reels** section at the pace you watch, **automations** built on a canvas, a **command palette** (<kbd>Ctrl</kbd>+<kbd>K</kbd>, <kbd>⌘</kbd>+<kbd>K</kbd> on a Mac), notifications, several accounts, and light and dark themes.

> [!NOTE]
> The pictures come from the app's test suite, with invented accounts.

## AI agents (MCP)

Connect your agent from the app, in **Settings › Agents (MCP) › Connect an app**, or from a terminal:

```bash
snob mcp config claude-code      # or claude-desktop, codex, cursor, vscode, agy
```

Then ask it things like:

> **"Who doesn't follow me back?"**
>
> **"Watch this reel and check online whether what it says is true."**
>
> **"Back up all my posts and stories."**

An agent reads freely, asks you before it reads another account's lists or goes past the day's budget, and writes (follow, unfollow, a reel's like) only when you allow writes, each after your yes. It never signs in for you. [AI agents](docs/user/agents.md) has every tool, the settings, and serving to an agent on another machine.

**Plugins and skills.** snob's plugin for Claude Code, Codex, Cursor and Grok Build, the steps for Grok Bot's custom connector, and the agent skills that teach an agent to set snob up and use it live in their own repository, [dennisgr7/snob-plugins](https://github.com/dennisgr7/snob-plugins), with how to install them on each:

- Claude Code: `/plugin marketplace add dennisgr7/snob-plugins`, then `/plugin install snob@snob`.
- Codex: `codex plugin marketplace add dennisgr7/snob-plugins`, then `codex plugin add snob@snob`.
- Cursor and Grok Build: a team admin imports `https://github.com/dennisgr7/snob-plugins` as a team marketplace.
- Grok Bot: add snob as a custom connector, as its [Grok Bot guide](https://github.com/dennisgr7/snob-plugins/blob/main/plugins/snob/skills/snob-setup/references/grok-bot.md) says.

## The command line

```bash
snob login                       # sign in through a window snob opens
snob unfollowers                 # you follow them, they do not follow you back
snob profile someone             # the profile page: counts, bio, mutuals, highlights
snob post <link> -d all          # one post by its link, every photo and video in it
snob watch --webhook <url>       # watch on a schedule and post each report as JSON
```

On a terminal most commands open a full-screen view; down a pipe they print JSON. [The command line](docs/user/command-line.md) lists every command, the formats and the exit codes, and [Watching accounts and webhooks](docs/user/watch.md) covers schedules and what a webhook receives.

## Why snob?

Instagram's app is built to keep you scrolling, and it does not answer simple questions such as who stopped following you. The tools that do usually want your password and run on someone else's server. I wanted one that runs on my own computer, never sees my password, goes no faster than a person, and lets my AI agent read Instagram for me without handing it the account.

snob sells nothing. There is no account to make and no server of mine in between. The source is MIT licensed: if it ever goes a way you do not like, you have everything you need to fork it.

## Use it with care

> [!WARNING]
> **snob is unofficial.** It speaks the same web API instagram.com uses, signed in as you. That is outside Instagram's Terms of Use. The usual consequence is that Instagram asks the account to verify itself; it can be worse. Use it on an account you can afford that risk on.

- **Keep snob at home.** Run it on your own computer, on the connection you normally use Instagram from; let a cloud agent reach it through a tunnel such as Tailscale rather than running snob in a data center.
- **Keep unattended agents to reads.** Leave writes on "ask" in your client, and give an agent that works on its own no `--allow-writes` and no `--any-account`.
- **Never share your `sessionid`.** It is your signed-in account. snob keeps it in the system keyring.

[Use it with care](docs/user/care.md) explains each of these, and what a tunnel can see.

## Documentation

- [Install, update and remove](docs/user/install.md)
- [AI agents (MCP)](docs/user/agents.md)
- [The command line](docs/user/command-line.md)
- [Watching accounts and webhooks](docs/user/watch.md)
- [Use it with care](docs/user/care.md)

The documents for working on snob itself are in [`docs/`](docs), indexed in [AGENTS.md](AGENTS.md). The marketplace connectors (Grok Bot, Cursor, Claude, Codex) and the agent skills are in [snob-plugins](https://github.com/dennisgr7/snob-plugins): a change to a command or an MCP tool is checked there too ([plugins](docs/plugins.md)).

## Contributing

- Read [CONTRIBUTING.md](CONTRIBUTING.md) before you open an issue or a pull request. For anything larger than a fix, open an issue first.
- Report a vulnerability privately, as [SECURITY.md](SECURITY.md) says, never in a public issue.
- Issues and pull requests can be in English or Spanish.

## License

MIT. [CREDITS.md](CREDITS.md) thanks the projects snob carries or follows.

snob is not affiliated with, endorsed by or sponsored by Meta or Instagram. Instagram is a trademark of Meta Platforms, Inc.
