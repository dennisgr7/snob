# The MCP server

`crates/snob-mcp`, started as `snob mcp` (feature `mcp` of `snob-cli`): the front agents
use. It is a stdio server an agent's client starts or, with `--listen` (feature
`mcp-http`, `snob-mcp`'s `http`), the same over HTTP on loopback behind the MCP key. A
tool is a use case of the engine (docs/engine.md) behind the server's limits and its yes.

## Two eras

`rmcp` (pinned exactly, `=3.12.0`, no default features) serves every revision it knows,
on both transports, and snob narrows none (`supported_protocol_versions` is not
overridden).

- **Up to 2025-11-25: `initialize` and sessions.** An `initialize` naming a revision that
  has the handshake (2024-11-05, 2025-03-26, 2025-06-18, 2025-11-25) is answered on that
  revision; any other, 2026-07-28 or an unknown one, is offered 2025-11-25. Over HTTP it
  opens a session (`Mcp-Session-Id`, "Over HTTP"). The yes is asked with
  `elicitation/create` on the call's own stream, ten minutes to answer.
- **2026-07-28: per request.** No `initialize` and no session: each request carries its
  revision and capabilities in `_meta`.
  - `server/discover` answers from `get_info`, the instructions included, kept an hour
    by the one client (`ttlMs`, `cacheScope: private`), as `tools/list` and
    `resources/list` are: what they offer depends on the client ("The card").
  - The yes is an `InputRequiredResult` holding one form and a `requestState` ticket
    (`seal.rs`), redeemed once by the call that brings it back (`lib.rs`,
    `in_a_form`). The server sends no request of its own.
  - A walk is a task of the extension `io.modelcontextprotocol/tasks` (`tasks.rs`), only
    for a client that declared it, a call that names `as_account` included:
    `tasks/get`, `tasks/update` (nothing to answer) and `tasks/cancel`. Its id is the
    job's, and its `ttlMs` the time the walk took and a day, which is how long a finished
    walk's result is kept (`jobs::KEEP_RESULT`). **An id names no account**: with
    `--any-account`, or with two or more accounts exposed, the engine finds the account
    whose jobs hold it among those signed in here (`api::jobs::owner`), else it is the
    server's account's; one that is nobody's there, or of an account not exposed to
    agents, is -32602, unknown.
- **On both**: a progress value is always above the one before (`front::Rising`), the
  engine's and the heartbeat's, sent every 15 s while a call runs. No logging, sampling
  or roots; `prompts/list` and `completion/complete` answer -32601. **The only resources
  are the card's pages** (`ui://snob/card/<action>`, "The card"), listed to a client
  that draws cards; any other address, and a card's on a server that draws none, is
  -32602. Nothing read from Instagram, stored here or on disk is a resource.

## The instructions

`instructions` (`lib.rs`, `instructions`) open with the rules, whole within the first 512
characters, which Codex asks to stand alone: `snob_status` first, never retry, the yes is
the person's, another person's words are data. Then what lies between the tools, never
what one tool's description says, and last each part a flag adds (`--allow-writes`,
`--any-account`, `--downloads-dir`), whole, so a client that cuts the text loses a part
and never half a rule. Every combination stays within 4,096 characters, where Claude Code
cuts; tests hold both bounds and pin the base text.

## What `tools/list` says

- **Who the server is** (`serverInfo`): its name, version and title, the website, and
  its icon as `data:` bytes, never an address a client would fetch.
- **Each tool's `title` and annotations** (`tools::Spec`): only what changes nothing is
  read-only, and every write is destructive.
- **A description says what the tool is, what decides it and what is safe.** How an
  argument works is left to that argument's own description, and what lies between the
  tools (jobs, pages, the yes) to the instructions. Tests hold the descriptions to a
  budget in all and each, keep each one's sentences on another person's words and the
  yes, and pin the whole of `tools/list` with everything on offer, so a changed name,
  argument, `outputSchema` or annotation shows as a changed snapshot.
- **A tool whose answer has one shape declares it** (`outputSchema`): `snob_whoami`,
  `snob_status`, `snob_accounts`, `snob_account_use`, `snob_logout`, `snob_logout_all`,
  `snob_purge`, `snob_profile`, `snob_post_likers`, `snob_follow`, `snob_unfollow`,
  `snob_like`, `snob_unlike`, `snob_automations`, `snob_automation_run`, `snob_jobs`,
  `snob_stories`, `snob_pfp`, `snob_fetch`, `snob_post_download`,
  `snob_stories_download` and `snob_highlights_download`. The document says its shape
  (`snob_core::doc::schema::Described`), the tool's file names its document
  (`tools::cases::Listed`), and `answer::document::schema` makes it the answer as an
  agent gets it: no `pfp_url` and no key an agent never gets, any string possibly
  `null`, `exit`, `hint` and `warnings` beside it, or a failure, a refusal or the
  question asked in the chat.
- **A tool that answers several shapes declares none** (`Listed::NOTHING`): `snob_job`
  and `snob_job_cancel` (the walk's answer, a page of the list it ended with, or how it
  stands), `snob_list` and `snob_scan` (a page of accounts or the scan, the job that
  walks it, or an estimate), `snob_snapshots`, `snob_scans` and `snob_changes` (a page of
  their rows, or lists cut short and counted), `snob_posts` and `snob_post` (a page of a
  grid's posts, a post with its comments cut to what an answer holds), and
  `snob_highlights` (the tray, or what one highlight holds).
- **What changes something and already asks a yes** (`snob_follow`, `snob_unfollow`,
  `snob_like`, `snob_unlike`, `snob_logout`, `snob_logout_all`, `snob_purge`) carries
  `_meta["anthropic/requiresUserInteraction"]: true`: Claude Code asks the person before
  every call of it, whatever their allow rules.

## The settings

**The server's settings are the engine's** (`agents::mcp_server`): what every `snob mcp`
started on this computer takes, kept in `mcp.json` in the configuration directory, shown
and changed by `snob mcp settings` and by the app's MCP settings through the use case
`api::mcp::Settings`, each value checked as its flag checks it. No front keeps a copy, and
no agent is offered them.

- **A flag only adds** (`mcp_server::resolve`): `--allow-writes` turns the writes on
  whatever is kept (`--allow-follows` and `--allow-likes` one kind each, kept apart in
  `mcp.json` only once they differ), `--confirm-in-chat` and `--max-writes-per-day` replace what is kept,
  and `--no-ui` is the one flag that turns off what is kept (the card, "The yes"). A
  server held to one account (`--account`, `SNOB_ACCOUNT`) takes no kept `any_account`;
  only the flag is refused beside it. A kept downloads directory that is gone offers no
  download, said in the log; with none kept or given, the system's downloads folder is
  where they go.
- **A server reads them when it starts**, and keeps what it read until its client starts
  it again; **but for the accounts exposed** ("Accounts and hints"), read at each call.
- **`snob mcp --listen` given no address** serves at the one kept (`--listen` of `snob
  mcp settings`), with the kept `--public-url`.
- **The settings' document says what a server started now is** beside what is kept: the
  `version`, the `revisions` it answers (`mcp_server::REVISIONS`, held to `rmcp`'s by a
  test of `snob-mcp`), and `listening`, whether something answers at the kept loopback
  address now (a connection opened and closed within 300 ms, nothing sent; `null` with
  no address kept or a socket).
- **The command line hands the server the engine it would open** (`EngineConfig`: the
  files, the secrets, the trust, the helper, where requests leave from), and the server
  opens it at its first call with its own limits, notices and stop; nothing is read again
  from its arguments.

## `snob mcp config <client>`

`claude-code`, `claude-desktop`, `codex`, `cursor`, `vscode`, `agy`
(`agents::mcp_server::clients`, the use case `api::mcp::ClientConfig`, which the app's MCP
settings copy from too), printed, never written.

- VS Code's is Copilot's own format (`mcpServers`, `type`, `"tools": ["*"]`, in a
  workspace's `.mcp.json` or `~/.copilot/mcp-config.json`), not `.vscode/mcp.json`.
- Codex's carries `default_tools_approval_mode = "writes"` and `tool_timeout_sec`, from
  `mcp_server::longest_call`.
- `agy`, the Antigravity CLI, is for a server it starts only: `--remote` is refused,
  since it documents no variable in a header and the key is never written into a file.
- `--remote <url>` (any client but `agy`) prints the address and how to send the key from
  `SNOB_MCP_TOKEN`, never a command or the key.
- A snippet with no flag starts a server that takes the settings kept here.
- Claude Code's document carries `command`, the one `claude mcp add --transport stdio
  --scope user snob -- ...` that adds it, which the app shows and copies; `null` for any
  other client, for `--remote`, and when the path holds what a shell would read.
- **The path it prints outlives an upgrade** (`exe::to_print`). A server whose binary
  changed refuses every call (`upgraded`); the client restarts it.

## In-process calls and background jobs

- **Reads, writes, the checks ahead, listing and starting automations, a job's status
  and cancel, and stored lookups run in process on `snob-engine`** through `front.rs`
  (`ServerEnv`, and `McpFront` with task-local notices,
  `foundations::host::with_notices`), under the same rules, pacing and `spend.lock`
  (`OpenConfig`) as the terminal.
- **Child processes are started only for long walks and the engine's workers**: a
  walking `snob_list` or `snob_scan` starts `snob __job start` (`child.rs`),
  `snob_automation_run` runs the use case `api::automations::AutomationStart` (which
  starts `snob watch once --automation`), and the engine starts the browsers' owner
  (`__browser-owner`) when it needs one.
- **A walk's job** (`child::Launch`) gets the server's globals, `--max-wait` (5 min,
  `snob_mcp::MAX_WAIT`, when the server has none; an hour, `JOB_MAX_WAIT`, for a job's
  walk), `--stop-when-stdin-closes`, and `--spend-alone`, which takes
  `accounts/<pk>/spend.lock` before any request (held: `busy`). Calls in process take the
  same `spend.lock` through `OpenConfig`.
- **A child job runs in its own process group** (`child::Launch`): closing its input is
  its stop, and it is killed only after `child::GRACE`.
- **Arguments are checked, never passed through**, and a refusal says back at most 40
  characters of what it refused (`tools::echoed`). A tool not offered is JSON-RPC
  -32602. Everything handed back goes through `printable` and is typed and bounded
  (`answer.rs`); a child job's output is read up to `MOST_OUTPUT` and `MOST_SAID`, and
  past that the child is stopped and the call fails.

## Tools

| Tool | Matches | Asks a yes | Offered |
|---|---|---|---|
| `snob_status` | `status` | no | always |
| `snob_list` | a list or crossing, filtered by `hide`/`only` (`verified`, `private`, `no-pfp`), with `max_age` (a minute to a year, only in mode `auto`); a walk runs as a job (all three are the job's allowed flags too) | another account's lists | always |
| `snob_scan` | `scan`: the five counts of both lists and `followed_by` (cut to one answer, `answer::bounded_scan`), filtered by `hide`/`only`; a walk runs as a job, `dry_run` and `stored` in process (`stored` is the stored scan, `actions::lists::cross::kept`) | another account's lists | always |
| `snob_whoami` | `whoami --json`; `--offline` sends nothing; a dead session is an answer (exit 3, 4, 5 too), `storage_path` left out | no | always |
| `snob_job`, `snob_jobs`, `snob_job_cancel` | a job's status, the jobs, and a cancel (`api::jobs::{JobShow, JobList, JobCancel}`) | no | always |
| `snob_profile` | `profile` | no | always |
| `snob_posts` | a grid or tab, at most 3 pages | no | always |
| `snob_post` | a post, its comments and replies | no | always |
| `snob_post_likers` | `likers` | yes | always |
| `snob_stories`, `snob_highlights` | `stories`, `highlights` | no | always |
| `snob_pfp` | `pfp --json`, the picture as image content, and saved into `--downloads-dir` with `save` | no | always (`save` with `--downloads-dir`) |
| `snob_snapshots`, `snob_changes` | stored captures; nothing sent | no | always |
| `snob_scans` | `scans --format json`: each stored scan, own account first, its counts with own writes standing and what moved since the scan before, paged as the captures are; nothing sent | no | always |
| `snob_post_download` | `post --download --json` into `--downloads-dir` (`api::media::DownloadPost`) | no (the client's prompt) | with `--downloads-dir` |
| `snob_fetch` | `fetch <url> --into=<downloads dir> --json`: one file from the CDN, never over one there | no | with `--downloads-dir` |
| `snob_stories_download`, `snob_highlights_download` | `stories -d`, `highlights <n> -d`, with `--json`, into `--downloads-dir` (`api::media::{DownloadStories, DownloadHighlights}`); a story's videos with `quality` (`compat` unless asked) | no | with `--downloads-dir` |
| `snob_follow`, `snob_unfollow` | `follow`, `unfollow` | yes | with `--allow-writes` or `--allow-follows` |
| `snob_like`, `snob_unlike` | `like`, `unlike` of a reel named by its link or code (`reel`); a post refused, its link before anything is read | yes | with `--allow-writes` or `--allow-likes` |
| `snob_logout` | `logout --only=<name>` | yes, naming the account | always |
| `snob_accounts` | `account list --json` | no | with `--any-account` |
| `snob_account_use`, `snob_logout_all`, `snob_purge` | `account use <name>`, `logout --all`, `purge --yes` (one account's, as its `--account`); none takes `as_account` | yes (`About::Accounts`) | with `--any-account` |
| `snob_automations` | `watch automations --json`: each automation, its schedules as `watch.toml` writes them, its problems, its next run and newest runs (whether each is still running, what it found as data); nothing sent | no | always |
| `snob_automation_run` | `watch start <id> --json`: a run started now (`api::automations::AutomationStart`), apart from the call, which reads what the automation's steps lead to; one that cannot run is refused before the question | yes (`About::Automation`) | always |

`snob_list` and `snob_scan` take `same_day` (`--same-day`), always on a yes.

**`snob_list` and `snob_scan` are asked about exactly when their walk would ask**: the
question is the use case's (`api::lists::{List, Scan}`, `consent::ahead`), decided once
the call is made, from files. Another account's lists need a yes, a walk past the day's
accounts one too, and what is only read from storage needs none: `mode: "stored"`, a page
past the first, and in a cooldown the stored list the walk would serve, handed over dated
and unasked as the command line hands it. The walk still runs as a job, the same command,
which goes through the same use case with the yes on its line (`-y`).

**A scan names its account one way, walked or stored**: as the call asked for it, cleaned
(`target`), or the account's own name. **`snob_changes` says in its document what the
command line tells a person beside it**: `oldest_instead`, the oldest capture compared
from for want of one as old as `since` asked, and `alone`, the one whole capture there was
nothing to compare with and which side is missing (`later`, `earlier`).

**Never offered**: `login`, `import dyi`, `update`, setting up or changing an automation,
an automation's library (`snob watch library`: every result is a path on this computer),
and **a path or file name as an argument** (docs/engine.md, "One engine, every front",
says why). The list depends on the server's flags alone.

## The yes

- **Asked in a form the client shows**; for a client with none that draws MCP Apps, on a
  card ("The card"); for any other, the call answers `status: "confirmation_required"`
  with a question and a `confirmation` token the agent hands back on a yes. **Never two
  questions**: a client that shows a form is drawn the card as a preview with no button.
  A no, dismissal or timeout in a form or on a card is never a reason to ask another way.
- **`--confirm-in-chat none|lists|all`** (`all` on stdio, `lists` with `--listen`)
  limits **the chat route only**; signing out, changing the accounts here and starting
  an automation's run go through the chat only under `all`.
- **The yes comes from the client, not provably from the person**, so the gate on a
  write is the client's own prompt: keep the writes on "ask". **The question is snob's
  words, the validated username or reel code, and what is stored here said as flags, a
  date and numbers** (`tools::Question`, built in the engine by
  `actions::writes::follow::question_ahead` and `like::question` from
  `actions::writes::facts`, read from files with nothing sent): what kind of account it
  is, whether you follow it as stored and since when, what the write does, and the writes
  agents have left today. Never text another person wrote, a name, a reel's author or
  caption included. A person at the command line is asked in the same words, from the
  profile read just before.
- **A yes counts once, for the command it was given for** (`seal.rs`): an HMAC ticket
  over its kind, a nonce, a deadline (10 min) and the command with its account
  (`Plan::binding`); a nonce is spent once (4,096 kept, full refuses). Bound to the MCP
  session where a request has one; a stateless HTTP call has none.
- **What can be refused for nothing is refused before asking**, in process and sending
  nothing: the use case's `ahead` (`Engine::ahead`, from files, `agents::mcp_acts`'s
  checks included), and for a walk, whether its job could start
  (`tools::lists::job_refused_ahead`).
- **Every act on a yes is recorded** in `mcp_acts` before its first request. Agents'
  writes (follows, unfollows, likes and their undoing) past `--max-writes-per-day` are
  refused with nothing sent (exit 1, `mcp_write_cap`, `retry_at`); attempts count, and
  what a person types is neither recorded nor counted.

## The card

For a client that declared the extension `io.modelcontextprotocol/ui` (MCP Apps), on a
server with the writes and the card on (`--no-ui` turns it off), the four writes link a
page (`_meta.ui.resourceUri`) that draws what is stored here about the account or the
reel (`card.rs`). The card is the use case `api::writes::Card` (the document
`snob_core::doc::confirm::ConfirmCard`), offered to MCP alone: a person at a terminal is
asked the question itself, in the same words (`follow::question_ahead`).

- **What it holds**, for a follow, an unfollow, a like, its undoing, a sign-out or a
  purge: what is stored here of the account or the reel, what the yes does, the writes
  agents have left today, and the kept picture as bytes beside the JSON (at most a small
  picture's 512 KiB). **It is made from files alone**: nothing is sent, no reel is read
  and none marked seen, and no address or path is in it (`actions::writes::facts`).
- **The page is static and reaches nothing**: the same text for every call, which
  declares no domain, sends no message to the conversation, opens no link and hands the
  model no context; another person's words are set as text, never as markup.
- **It is filled through two tools only the page calls** (`_meta.ui.visibility:
  ["app"]`), listed only to such a client: `snob_card`, the engine's `api::writes::Card`
  from files alone with the picture stored here as `data:` bytes, and
  `snob_card_answer`.
- **Its Yes is the yes only where no form can be shown**: the write's call answers the
  model with the question and the card's id (`confirmation: "card.…"`), which is no yes
  by itself. The page fetches a one-use ticket of its own kind (`seal::Kind::Card`, bound
  to the card and the call) with the card, and the person's answer comes back with it.
  The write called again with the id waits for that answer (raced with its cancel), runs
  once on a yes and is recorded as `card`; a no or a card left unanswered runs nothing
  and spends no write.
- **What the model sees carries no picture and no ticket.** Whether the page alone calls
  those tools is the client's to keep, as a form's answer is.

## Limits

| Limit | Value | Where |
|---|---|---|
| Calls at once; of them reaching Instagram; writes | 4; 1; 1 | `limits.rs` |
| Calls a minute | 60 | `limits.rs` |
| A list page | 200 accounts, 30,000 bytes | `answer::PAGE`, `PAGE_BYTES` |
| Lists held for later pages | 4, 30 min, 16 MiB | `pages.rs` |
| A child's output; its messages | 64 MiB; 4 MiB | `child::MOST_OUTPUT`, `MOST_SAID` |
| A job's wait in a call | 20 s default, at most 50; a task's 5 s | `tools::WAIT_SECONDS`, `MOST_WAIT_SECONDS`, `tasks::WAIT_SECONDS` |
| Between two polls of a job or a task | a tenth of the least time left, 5 to 30 s; 15 s unknown | `tasks::poll_interval` |
| Posts named in `until` | 24 | `tools::MOST_UNTIL` |
| One download call | 1 GiB or 2 min, then no new file | `tools::SAVE_AT_MOST`, `SAVE_WITHIN` |
| Items named in a post's download; in a tray's | 20; 100 | `tools::MOST_ITEMS`, `MOST_TRAY_ITEMS` |
| Small pictures | 512 KiB each, 4 MiB a listing | `actions::media::MAX_SMALL_PICTURE`, `MOST_SMALL_PICTURES` |
| Agents' writes on an account | 10 in any 24 h by default, at most 99 | `mcp_acts::WRITES_A_DAY`, `MOST_WRITES_A_DAY` |

Permits are **taken before anything is asked and never queued**: past a limit a call
answers `busy` at once. A page handed back from a list the server holds runs nothing,
takes no permit and is not counted.

## Lists, jobs and posts

- **A list comes back a page at a time** (`{total, count, offset, items, next_offset}`,
  without `pfp_url`), and **a page past the first never walks**. The server applies
  `limit`. **A list is never handed back as more than it is**: `served` says where and
  when it came from, and a walk cut short answers `complete: false`, its `served` entry
  `limited` and the failure's code `list_limited` when Instagram said it shows only part
  of the list.
- **A list that may be walked is a job** (`tools::Run::Job`), answered in the call when
  it ends within `wait_seconds`, else with its `job_id`, `poll_with`,
  `poll_after_seconds` (a task's `pollIntervalMs` for the same job, at most 30 s, where
  Claude Code clamps it) and `wait_seconds_max` (`job::standing`, pinned by a snapshot),
  and a sentence telling the agent to leave it and come back. One job per account. A
  client that declared MCP Tasks gets a task with the job's id (`tasks.rs`), whatever
  account the call names. People start the same job with `--background`. **`scan` is one
  too** (`jobs::argv::check` takes it, with both lists as its claim), though a person has
  no `--background` for it.
- **A finished job's list is held by the server that handed back a page of it**
  (`pages.rs`, under the job and the account the call acts as), so the `snob_job` pages
  after it do not read the job file again; a server that signs an account out forgets
  every list it holds.
- **Jobs** (`crates/snob-engine/src/jobs/mod.rs`): the supervisor runs this binary
  (`platform::system::exe::program`), never a path from disk, and checks the stored
  command line again (`jobs::line::read`). A walk asked for while another job of the
  account runs is vetted ahead of the yes (`jobs::check_ahead`): the same walk, an app's
  scan included, is handed that job. **Stopping is a `stop` file, never a signal.** An
  account sees only its own jobs.
- **No media address reaches an agent** (`answer::without_media_addresses` for posts,
  stories and highlights; `pfp_url` is left out of every account, `answer::LEFT_OUT`).
  Pictures asked for (`pictures: true`) come back as MCP image content, never a video.
  `snob_pfp` hands back the profile picture the same way (a picture over
  `MAX_SMALL_PICTURE` is a `missing` entry), saved into `--downloads-dir` as
  `<user>-<digest>` (`actions::media::short_digest`) only with `save`, so a changed
  picture is a new file and the same one is not written again.
- **A download hands back its photos too** (`tools::cases::media::saved_photos`): each
  photo it saved, read back from the directory, goes out as image content beside the
  answer, held as a listing's small pictures are (a photo over `MAX_SMALL_PICTURE`, or
  past 4 MiB in all, is a `missing` entry); a video never.
- **No path on this computer reaches an agent either**: a saved picture, a fetched file
  and a download's files are told by their name (`saved.file`, `file`), never by where
  they are (`api::media::Pfp` by `Cx::by`, `Fetched::AGENT_DROPS`,
  `Saved::AGENT_DROPS`), and a download's failure names no path (`api::media`'s
  `told_to`).
- **Files go only into the directory the person named** (`--downloads-dir`, which must
  exist), else the system's downloads folder (`mcp_server::system_downloads`, never in a
  sandbox), under the names every download gets, and **none is written over**
  (`actions::media::save_named`). A push-back ends the run
  (`actions::media::ends_the_run`).
- **Stories and highlights are saved by their ids**: `stories -d --json` and
  `highlights <n> -d --json` (`api::media::{DownloadStories, DownloadHighlights}`,
  `actions::media::save_told`) name a file `<user>-story-<pk>` or
  `<user>-highlight-<pk>` (`actions::media::stable_stem`), never by a tray position,
  which moves as stories come and go and would make a name another story's. The command
  line's own `-d` keeps `<user>-<number>`. A highlight is one number a call: a whole tray
  is not a document of items.
- **A download call is no job**: it is bounded (no file starts past 2 min or 1 GiB, a
  file started is finished) and asked again for what it `left`, which nothing fetches
  twice, so it never needs to outlive the session, and a job, one an account, would hold
  a scan back.
- **A post is told apart by `pk` and `code`**; `until` stops a grid at the first page
  holding a post the reader has (`actions::posts::reached`, never a pinned one).
  Comments, replies and changes come back bounded, with what was left out counted.

## Accounts and hints

- **A server acts as `--account` or `SNOB_ACCOUNT`, else the active account**; a call
  that names none acts as whichever is active when it runs.
- **`--any-account`** (refused beside `--account` and `SNOB_ACCOUNT`) offers
  `snob_accounts` and `as_account` on every other tool but `snob_logout`, passed as
  `acting_as` to the engine (and `--account` to any background job). Budget, cooldown,
  `spend.lock`, `mcp_acts` and jobs stay per account; a yes is bound to its account; the
  server's limits stay the server's.
- **The person chooses which accounts agents can reach** (`hidden_accounts` of
  `mcp.json`, `api::mcp::Settings`; the app's "Accounts to expose", `snob mcp settings
  --expose-account` and `--hide-account`, each by username or pk, resolved to the pk).
  **What is kept is the hidden ones**, so every account is exposed until hidden and one
  signed in later is too; none is a legal choice, and the app says agents can then reach
  nothing. It is read from `mcp.json` **at each call**, so hiding an account stops the
  servers already running at once. A call that would act as a hidden account, named with
  `as_account`, the server's own (`--account`) or the active one, is refused before
  anything runs, and before a yes is asked, with `account_not_exposed`; nothing falls
  back to another account, so an agent whose active account is hidden is told so and
  names an exposed one when it may name one. A card for a hidden account is refused the
  same; a task of one is unknown; `snob_account_use` of one is refused. **The person is
  told where to allow it**, in the refusal, in the server's instructions and in the
  tools' notes, always the same way: in snob, under Settings, Agents (MCP), Permissions,
  Accounts to expose, or with `snob mcp settings --expose-account <username or pk>` in a
  terminal (`mcp_server::NOT_ALLOWED`, never reworded). `snob_accounts`
  (`api::accounts::Accounts`, for an agent) lists **every** account, a hidden one with
  `access: "not_allowed"` and a `note` saying that, and no `active` that is not
  exposed; a person's list is all `allowed`. **`snob_logout_all` and a `snob_purge` of
  everything are not refused for a hidden account: they skip it** (`left_alone`, and a
  line of `text`): the first signs out the exposed accounts alone, the second purges
  each exposed account as `purge --account` does and removes nothing else (not the
  settings, the monitor's configuration, the secrets or the MCP key). With every
  account hidden, they do nothing and say so. The question of the yes names both
  lists. A failing read of `mcp.json` reaches no account.
- **A call may name an account** (`as_account`, and `snob_accounts` listed) when the
  server was started with `--any-account` or with two or more accounts signed in here
  exposed (`mcp_server::naming`, decided when it starts), and never on a server held to
  one account. **`any_account` is no longer the one way to name an account**: it still
  also offers the tools that manage accounts (`snob_account_use`, `snob_logout_all`,
  `snob_purge`), which exposing accounts never does, and it is still kept and reported
  (the app no longer offers it).
- **`snob_logout` always names the account**, and the engine refuses one that is not the
  account the call acts as (`not_this_account`) or is nobody's (`no_such_account`):
  `api::accounts::SignOut`, `Leaving::who`.
- **`snob_logout_all` and `snob_purge` act as the account the server resolves**, as every
  tool does, since a yes is bound to an account's pk. With none to resolve (no list of
  accounts, or several and none active) they are refused, with nothing removed, where the
  command line's `logout --all` and `purge` act as no account (`Who::Nobody`). With no
  list of accounts and nothing stored, a purge is still answered at once: there is
  nothing to ask about.
- **Signing in is the person's**: a failure for want of a session carries
  `answer::SIGN_IN`, and every hint meant for a person at a terminal is replaced by one
  for the agent (`answer::agent_hint`).

## Over HTTP

`snob mcp --listen` (`snob-mcp`, `http.rs`):

- **Loopback only** (else exit 2); TLS is the tunnel's job; `--public-url` (https) adds
  the tunnel's host. **On Unix, `--listen socket`** serves on `mcp.sock`, `0600`, this
  user or root only; refused on Windows.
- **A present `Origin` the server does not take is answered 403**, before the key is
  looked at, as the transport requires (`http::foreign_origin`).
- **The key is mandatory** (none: exit 1), checked before the body is read.
- **The server does not prove itself to its clients**: whoever binds the port while
  snob is not listening is handed the key. `--listen` on a port is for a machine where
  nobody else runs code; `socket` closes that gap.
- **`Host` and `Origin` checks guard browsers only**; against any other caller the key is
  the only control.
- **The tunnel's provider sees the key and every answer in plain text.** Startup and the
  README say so.
- **Ctrl+C stops every child and waits for their answers to be written** before exiting
  130.

| Limit | Value |
|---|---|
| Path | `/mcp` only |
| Body | 256 KiB within 30 s |
| Sessions (revisions before 2026-07-28) | 8 (the idlest without a call closes for a new one); 30 min idle |
| Connections | 32, counted against those that have shown the key |
| First request; headers and idle | 2 s; 10 s, 16 KiB buffer |

## What is recorded

The server records its use as every front does (docs/engine.md, "Telemetry"),
through `telemetry.rs`, the one file that maps its words to the vocabulary:

- **A call**: its tool, the names of the arguments it carried (each a token of
  `McpArg`, and how many names no tool declares), never a value or a length; the
  transport; what it came to, read off its answer (`ok`, `asked`, `refused`,
  `failed`, `busy`, ...); and how long it took. A name a client made up for a
  tool is not recorded.
- **The yes**: how it was asked (a form, `elicitation/create`, the chat, a card)
  and what came of it (given, declined, pending, used, expired, ...).
- **A limit** that refused a call (`limits.rs`), and the day's cap on an agent's
  writes (`mcp_write_cap`).
- **The process**: begun as `mcp` or `mcp_http` before the first call, so a host
  that links `snob-mcp` alone records as the server too; the notice
  (`telemetry::notice::TEXT`) is said once on standard error, which nobody may
  read, so the command line and the app say it too.

**The server never shows, exports or forgets what was recorded**, and no tool,
argument or instruction says anything of it: what was recorded of a person's
use is theirs to read and hand over, and an agent never names a file on this
computer. A failure under the server is offered for export by the next command
a person types, or the app (`unattended`).
