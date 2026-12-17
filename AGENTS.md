# AGENTS.md

Docs, read the one your change touches before you start: [engine](docs/engine.md) (any action or rule, the door, use cases, the fronts' exceptions, the crates and the engine's parts, storage, secrets, the monitor, automations, updates, telemetry, development flags) · [instagram](docs/instagram.md) (anything sent to Instagram: transport, allowlist, pace, push-back, consent, the writes, stored lists, known walls, open questions) · [cli](docs/cli.md) (commands, the output contract, exit codes, the terminal views, the hidden workers) · [mcp](docs/mcp.md) (protocol revisions, tools, settings, the yes, the card, limits, jobs and tasks, HTTP) · [app](docs/app.md) (`apps/desktop`: its screens, how it is put together, its harness) · [icons](docs/icons.md) (the app icon, and what each system does with it) · [web](docs/web.md) (`web/`) · [plugins](docs/plugins.md) (`plugins/`: the Agent Skills, what a skill must say, their guard, the plugin's manifests, MCP files and marketplaces) · [testing](docs/testing.md) (the flows, setting up a checkout, CI, the guards, the rules every test keeps) · [release](docs/release.md) (platforms, packaging, releasing, git, comments and language).

snob is a native Instagram client for the desktop with its tools beside it: the `snob`
command line, the MCP server for AI agents and the monitor. It signs in as the user and
speaks Instagram's web API from a headless browser on a profile of its own.

`snob-cli -> snob-mcp -> snob-engine -> snob-ig -> snob-core`; `apps/desktop` is a
workspace of its own on `snob-engine` and `snob-core`. What a module does, and why, is in
its `//!` header: read it before changing the file.
A comment that cites a section by name ("Known walls", "Consent", "Pace", ...) means the
section of that name in the doc the index above gives.

The rules that span files are tests: the guards in `crates/snob-core/tests/` and
`crates/snob-engine/tests/parity.rs`. One that fails is telling you the rule: change the
code, or, when the architecture legitimately changes, the guard in the same commit, saying
so. `cargo xtask` lists the test flows: `cargo xtask affected` before each commit,
`cargo xtask ci` before a pull request.

What no test can undo or judge:

- Nothing you run reaches Instagram or the real keyring, touches the user's own browser,
  or opens a window on the desktop.
- A new action is a use case in `snob-engine`, offered on each front or left out with its
  reason in its `SPEC`. Add nothing to a front that calls the engine's modules itself.
- Toward Instagram, slower is always acceptable; faster is argued for in the code, next to
  the number. Never retry against it. A like goes out only on a person's act, or an
  agent's under the person's own setting in "What agents may do" (asked each time unless
  they chose Always allow there).
- Ask consent before enumerating someone else's lists, before the account is resolved.
- A JSON shape someone reads is a contract: add fields, never remove or redefine one.
- English, US spelling, few comments: a why the code cannot say, where a number came from,
  every `// SAFETY:`. No narration, no history.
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
  `lists::{DryRun, ImportDyi, List, Scan, StoredList, StoredScan}`,
  `mcp::{ClientConfig, GrantChange, Grants, Key, KeyChange, Settings}`,
  `media::{DownloadHighlightTray, DownloadHighlights, DownloadPost, DownloadPosts, DownloadStories, Fetch, Highlights, KeepStory, Pfp, Stories, StoriesTray, StoryViewer}`,
  `telemetry::{Export, Preview, Recorded, Settings}`,
  `writes::{Card, Follow, Like, LikePost, LikeStory, Repost, SavePost}`.
  <!-- end of api::entries() -->
