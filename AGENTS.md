# AGENTS.md

Docs, read the one your change touches before you start: [engine](docs/engine.md) (any action or rule, the door, use cases, the fronts' exceptions, the crates and the engine's parts, storage, secrets, the monitor, automations, updates, telemetry, development flags) · [instagram](docs/instagram.md) (anything sent to Instagram: transport, allowlist, pace, push-back, consent, the writes, stored lists, known walls, open questions) · [cli](docs/cli.md) (commands, the output contract, exit codes, the terminal views, the hidden workers) · [mcp](docs/mcp.md) (protocol revisions, tools, settings, the yes, the card, limits, jobs and tasks, HTTP) · [app](docs/app.md) (`apps/desktop`: its screens, how it is put together, its harness) · [design](docs/DESIGN.md) (how `apps/desktop` looks: tokens, components, states, motion) · [icons](docs/icons.md) (the app icon, and what each system does with it) · [plugins](docs/plugins.md) (the plugins and skills, which live in snob-plugins: what a change to a command or a tool owes them, their cross-check, what this repository loads for its own agents) · [testing](docs/testing.md) (the flows, setting up a checkout, CI, the guards, the rules every test keeps) · [release](docs/release.md) (platforms, packaging, releasing, git, comments and language).

snob is a native Instagram client for the desktop with its tools beside it: the `snob`
command line, the MCP server for AI agents and the monitor. It signs in as the user and
speaks Instagram's web API from a headless browser on a profile of its own.

The marketplace connectors (Grok Bot, Cursor, Claude, Codex) and the agent skills live in
their own repository, <https://github.com/dennisgr7/snob-plugins>. A change to a CLI command or an MCP
tool is checked against it and followed there by a pull request (docs/plugins.md).

`snob-cli -> snob-mcp -> snob-engine -> snob-ig -> snob-core`; `apps/desktop` is a
workspace of its own on `snob-engine` and `snob-core`. To know what code does, read the
code and its tests.

The rules that span files are tests: the guards in `crates/snob-core/tests/` and
`crates/snob-engine/tests/parity.rs`. A rule is verified by a deterministic test (a guard,
a snapshot, a compile check), never by an agent's judgment of prose. One that fails is
telling you the rule in its message: change the code, or, when the architecture
legitimately changes, the guard in the same commit, saying so. `cargo xtask` lists the
test flows: `cargo xtask affected` before each commit, `cargo xtask ci` before a pull
request.

What no test can undo or judge:

- Nothing you run reaches Instagram or the real keyring, touches the user's own browser,
  or opens a window on the desktop.
- A new action is a use case in `snob-engine`, offered on each front or left out with its
  reason in its `SPEC`. Add nothing to a front that calls the engine's modules itself.
- Toward Instagram, slower is always acceptable; faster is argued for in docs/instagram.md
  ("Pace"), by the constant's name. Never retry against it. A like goes out only on a
  person's act, or an agent's under the person's own setting in "What agents may do"
  (asked each time unless they chose Always allow there).
- Ask consent before enumerating someone else's lists, before the account is resolved.
- A JSON shape someone reads is a contract: add fields, never remove or redefine one.
- English, US spelling, no comments. Kept: every `// SAFETY:` (or `# Safety` doc section),
  the doc comments clap turns into `--help`, doctests, and the markers a guard reads
  (`// contract:`, `i18n-allow`, `spelling-allow`, `layout-allow`, `keyring-allow`); a
  directive such as a shebang, `shellcheck` or `@ts-check` stays too. The why of a rule
  goes in the doc of its area, never beside the code.
- Work goes to `dev` by pull request. A commit subject is an English sentence in the
  imperative saying what the change does for the person using snob; the body says why.
  Never commit what snob produces, and never hand-edit `Formula/`, `bucket/` or
  `packaging/winget/`.
- Never export `RUSTFLAGS`; everything that resolves dependencies takes `--locked`.

The use cases there are (`api::entries()`; a test holds this list to it):
  <!-- api::entries() -->
  `accounts::{Accounts, Purge, SignIn, SignOut, Status, Storage, UseAccount, Whoami}`,
  `app::{Settings}`,
  `automations::{AutomationEdit, AutomationInspect, AutomationLibrary, AutomationStart, AutomationsDue, AutomationsList, WatchDiff, WatchStatus}`,
  `content::{HomeFeed, Likers, Post, PostViewer, Posts, Profile, ProfilePage}`,
  `flags::{FlagChange, Flags}`, `history::{Changes, Scans, Snapshots}`,
  `jobs::{JobCancel, JobList, JobShow, JobStart}`,
  `lists::{DryRun, List, Scan, StoredList, StoredScan}`,
  `mcp::{ClientConfig, GrantChange, Grants, Key, KeyChange, Settings}`,
  `media::{DownloadHighlightTray, DownloadHighlights, DownloadPost, DownloadPosts, DownloadStories, Fetch, Highlights, KeepStory, Pfp, Stories, StoriesTray, StoryViewer}`,
  `telemetry::{Export, Preview, Recorded, Settings}`,
  `writes::{Card, Follow, Like, LikePost, LikeStory, Repost, SavePost}`.
  <!-- end of api::entries() -->
