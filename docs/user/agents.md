# AI agents (MCP)

`snob mcp` is an [MCP](https://modelcontextprotocol.io) server. Your agent asks, snob reads Instagram as you, at its own pace, and hands back the answer.

## Connect your agent

From the app: **Settings › Agents (MCP) › Connect an app**.

From a terminal:

```bash
snob mcp config claude-code      # or claude-desktop, codex, cursor, vscode, agy
```

It prints what to add to that client's configuration. After upgrading snob, reconnect the server in your client.

Or install snob's plugin, which brings the server and the skills that teach your agent to set snob up and use it. It lives in [dennisgr7/snob-plugins](https://github.com/dennisgr7/snob-plugins), with the steps for Claude Code, Codex, Cursor and Grok Build, and for Grok Bot as a custom connector.

## What you can ask

> **"Who doesn't follow me back?"**

The agent reads your lists with `snob_list` and answers with the accounts. A list it has to walk runs as a job, so a long one never times out.

> **"Find the posts and stories of @ourclub and make me a carousel that mixes them with my own design style."**

The agent reads the club's grid and stories (`snob_posts`, `snob_stories`), looks at small pictures of them, then reads your own posts the same way to learn your style. With `--downloads-dir`, it can save the originals to work from. The design itself is the agent's work: snob reads, it does not post.

> **"Watch this reel and check online whether what it says is true: `https://www.instagram.com/reel/DAbC123xYz/`"**

`snob_post` hands the agent the reel's caption, its comments and a picture of its cover. The agent does the fact-checking with its own web search. It does not hear the reel's sound.

> **"Back up all my posts and stories."**

With `--downloads-dir`, the agent saves each post's photos and videos (`snob_post_download`), your stories up right now and every highlight (`snob_stories_download`, `snob_highlights_download`). A large account takes a while: snob keeps its pace and its daily budget, so a full backup may span more than one day.

## What an agent can and cannot do

- **Reads** freely: profiles, posts, reels, stories, highlights, your feed, your scans and what changed.
- **Asks you first** before it reads another account's follower lists, who liked a post, or anything past the day's budget.
- **Writes** (follow, unfollow, a reel's like) only when you allow writes, and each one after your yes, at most ten a day.
- **Never** signs in for you, updates snob, changes an automation, or writes a file outside `--downloads-dir`.

## Every tool, and when it asks you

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
| `snob_login` | start a sign-in that you do yourself, in snob's own window or through a link your client shows you | yes, to sign in again as an account already here |
| `snob_config`, `snob_config_change` | what snob is set to do, and changing one area of it | yes, for what lets agents do more, flags and recording |

- Posts, stories and highlights come back without their picture and video addresses; an agent that asks is handed a small picture of each, a video's cover for a video.
- A long list comes back a page at a time (up to 200 accounts), and later pages are served from what was already read.
- `snob status --agents` lists what agents were told yes to in the last 24 hours.

## Your yes, writes and settings

A write, a sign-out, another account's lists, who liked a post or an automation's run happen only after a yes for that one call. The yes comes:

- from a form in the client, where it can show one,
- from a card the client draws, where it draws MCP Apps, or
- from you in the chat; `--confirm-in-chat none|lists|all` says what that may cover (`all` by default).

| Flag | Lets the agent |
|---|---|
| `--allow-writes` | follow, unfollow and like reels |
| `--allow-follows`, `--allow-likes` | one kind of write alone |
| `--max-writes-per-day <n>` | change the daily cap of ten (up to 99) |
| `--downloads-dir <dir>` | save files there, under the names snob gives, never over one already there |
| `--account <name>`, `--any-account` | act as another account, or choose call by call |

`snob mcp settings` keeps these for every `snob mcp` started on the computer, as the app's settings do.

## Serving over HTTP, for an agent on another machine

- `snob mcp --listen 127.0.0.1:8750` serves on this machine's loopback, for a tunnel of your own (`ssh -L`, Tailscale, cloudflared) to reach. It refuses any address that is not loopback.
- **A key.** `snob mcp key new` makes the key a client sends (`Authorization: Bearer`) and keeps it in the system keyring; `show` names it, `revoke` removes it. With no keyring, `SNOB_MCP_KEY` in the server's environment takes its place.
- **OAuth instead.** `snob mcp --listen --oauth --public-url https://...` lets a client that speaks OAuth connect with the address alone. You allow it on the computer snob runs on with `snob mcp grants approve <code>`; `snob mcp grants` lists who is allowed.
- **A socket.** On Linux and macOS, `snob mcp --listen socket` serves on a socket only you can reach (`mcp.sock`, `0600`), safer than a port.
- **Remote clients.** `snob mcp config codex --remote https://your-tunnel/mcp` prints what a client needs; it sends the key from `SNOB_MCP_TOKEN`. Claude Desktop and claude.ai take the address as a custom connector.

Read [Use it with care](care.md) before you open a tunnel.
