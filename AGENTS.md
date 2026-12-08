# AGENTS.md

Docs, read the one your change touches before you start: [engine](docs/engine.md) (any action or rule, the door, use cases, the fronts' exceptions, the crates and the engine's parts, storage, secrets, the monitor, automations, updates, telemetry, development flags) · [instagram](docs/instagram.md) (anything sent to Instagram: transport, allowlist, pace, push-back, consent, the writes, stored lists, known walls, open questions) · [cli](docs/cli.md) (commands, the output contract, exit codes, the terminal views, the hidden workers) · [mcp](docs/mcp.md) (protocol revisions, tools, settings, the yes, the card, limits, jobs and tasks, HTTP) · [app](docs/app.md) (`apps/desktop`: its screens, how it is put together, its harness) · [icons](docs/icons.md) (the app icon, and what each system does with it) · [web](docs/web.md) (`web/`) · [testing](docs/testing.md) (the flows, setting up a checkout, CI, the guards, the rules every test keeps) · [release](docs/release.md) (platforms, packaging, releasing, git, comments and language).

`CLAUDE.md` points here. What a module does, and why, is in that module: **read a file's
`//!` header before changing it.** A comment that cites a section by name ("Known walls",
"Consent", "Pace", ...) means the section of that name in the doc the index above gives.

## Rules

Each is enforced by code or a test, never by convention alone; the doc named has the detail.

1. **This file stays at or under 16,000 bytes** (`crates/snob-core/tests/docs.rs`). It
   holds the index, the rules, the context and the map; everything else has one home in
   `docs/`, and a fact is written once.
2. **One engine, thin fronts.** Every action and every rule is in `snob-engine`. A front
   (`snob-cli`, `snob-mcp`, `apps/desktop`) carries no action, check or limit of its own,
   never reaches Instagram or a database another way, and depends only on `snob-engine`
   and `snob-core` (`layers.rs`, `fronts.rs`). An action is built in the engine first, as
   a use case, then offered on each front; a front leaves one out only with its reason in
   the use case's `SPEC` (`crates/snob-engine/tests/parity.rs`; engine).
3. **Three writes, ever: follow, unfollow, and a reel's like with taking it back.** A
   like goes out only on a person's act, never from an automation, the monitor, a webhook
   or a schedule. `snob_ig::graphql::Mutation` has four variants and
   `crates/snob-ig/src/client/write.rs` is the only file that writes (instagram).
4. **Nothing marks anything as seen but a reel the app's Reels viewer showed**
   (`no_seen.rs`; instagram).
5. **The user's own browser is never touched**, its cookie store included.
6. **A human pace, and a hard stop on the first push-back.** Slower is always
   acceptable; faster is argued for in the code, next to the number. Never write a retry
   loop against Instagram: `IgError::reaction` is the single authority (instagram).
7. **Every call snob may send is a value in `snob_ig::allowlist`**; call sites pass
   those values, never a path or a name (instagram).
8. **Consent before enumerating someone else's lists**, asked before the account is
   resolved (instagram).
9. **A secret is a `Secret`**: never logged, printed or written to a file of ours. **No
   media address, no `pfp_url` and no path on this computer reaches an agent** (engine,
   mcp).
10. **No test reaches Instagram or the real keyring**, and the only seam that points
    snob elsewhere is the `testing` feature (`keyring.rs`, `sandbox.rs`; testing).
11. **No test or flow opens a window on the desktop** unless told to by a flag that
    says so (`--open-browser-window`, `--window shown`; testing).
12. **A JSON shape a person, a script or an agent reads is a contract**: the documents
    of `snob_core::doc`, each pinned by a snapshot; fields are added, never removed or
    redefined, and a changed `.snap` is a contract change (cli).
13. **An account is its numeric `pk`**, never its username (`snob_core::Pk`).
14. **Never export `RUSTFLAGS`** (it replaces `.cargo/config.toml`); everything that
    resolves dependencies takes `--locked`; a published migration is never edited; never
    hand-edit `Formula/`, `bucket/` or `packaging/winget/` (testing, release).
15. **English, US spelling, few comments** (`language.rs`): every `// SAFETY:`, where a
    number came from, a why the code cannot say, and one short `//!` header per module. No
    narration, no history (release).
16. **Git**: work goes to `dev` by pull request, `main` takes only what `dev` has.
    A commit subject is an English sentence in the imperative saying what the change does
    for the person using snob, no type prefix, no final period; the body says why.
    Never commit what snob produces (release).
17. **What snob records of its own use stays on this computer and holds no name,
    address, path or free text**: nothing sends it, and every field of
    `snob_core::telemetry` is a number, a flag or a closed token (`telemetry.rs`; engine).

## What snob is

**A native Instagram client for the desktop**, installed with its tools beside it: the
command line, the MCP server for AI agents, the automations (the monitor, `snob watch`)
and webhooks. Servers and containers take the tools alone.

It signs in as the user, speaks Instagram's **web** API (`www.instagram.com`, never the
mobile API), and by default sends every request from a headless Chromium-based browser
installed on the machine, on a profile of its own. It walks followers and following and
crosses them (`unfollowers`, `fans`, `friends`, `scan`); shows profiles, stories,
highlights, posts and reels and downloads their media; reads its own stored lists
without sending anything; monitors accounts; serves agents (`snob mcp`); and updates
itself. The version is in `[workspace.package]` of `Cargo.toml`.

## Map

Rust 2024. Dependencies point one way:
`snob-cli -> snob-mcp -> snob-engine -> snob-ig -> snob-core`; `apps/desktop`, a GPUI
workspace of its own with its own `Cargo.lock`, links `snob-engine` and `snob-core`.

| Where | What | Doc |
|---|---|---|
| `crates/snob-core` | The domain, with no I/O: `Pk`, the models, the documents every front answers (`doc/`), set arithmetic, filters, the monitor's diff and schedule, `Secret` | engine |
| `crates/snob-ig` | The Instagram web client: the allowlist, the pager, the pace, the classifier of answers, the one place `reqwest` is configured. Hidden from the fronts | instagram |
| `crates/snob-engine` | **The engine.** `engine.rs` (the door: `Engine::open`), `api/` (every action as a `UseCase`), `foundations/`, `session/`, `accounts/`, `local/`, `agents/`, `actions/`, `automation/`, `jobs/`, `browser/`, `reels/`, `platform/`, and the private `store/` | engine |
| `crates/snob-mcp` | `snob mcp`: the server over stdio and HTTP, its tools, the yes, its limits | mcp |
| `crates/snob-cli` | The `snob` binary: commands, output, terminal views, and the hidden workers the engine starts | cli |
| `apps/desktop` | The app: views, state, and a backend on the engine | app |
| `testing/fake-ig` | The fake Instagram the tests talk to | testing |
| `xtask` | The test flows (`cargo xtask`) | testing |
| `tools/ci`, `tools/capture` | The Linux job in a container; the recorder of real traffic the open questions are settled with | testing, instagram |
| `packaging`, `Formula`, `bucket` | Archives, installers, package manifests (rendered, never hand-edited) | release |
| `web` | The website | web |
| `fuzz` | The fuzzers' workspace | testing |

## Working here

- **The engine's door** is `Engine::open(EngineConfig)` and `engine.run::<UseCase>(call,
  request)`, answered with a document of `snob_core::doc` or the one `api::Failure`. A
  host sets no process-wide state itself (engine).
- **Tests**: `cargo xtask test <part>` (or `--fast` while iterating) while working,
  `cargo xtask affected` before each commit (`--base HEAD` on a long branch, `--lint` for
  scoped clippy), `cargo xtask verify` before handing over what a person would see,
  `cargo xtask quick-ci` while a branch is under way, `cargo xtask ci` before a pull
  request; `cargo xtask` lists them with the "if you touch X, run Y" table (testing). The
  app builds and tests from `apps/desktop`. `bash tools/setup.sh` readies a new checkout
  or worktree (testing).
- **A guard in `crates/snob-core/tests/` that fails is telling you the rule**: change
  the code, or, when the architecture legitimately changes, the guard in the same commit,
  saying so.
- **The move to use cases is under way**: these run as use cases, as `api::entries()`
  lists them (its test `agents_md_lists_every_use_case_there_is` holds this list to it):
  <!-- api::entries() -->
  `accounts::{Accounts, Purge, SignOut, Status, Storage, UseAccount, Whoami}`,
  `automations::{AutomationLibrary, AutomationStart, AutomationsList}`,
  `content::{Likers, Post, Posts, Profile, ProfilePage}`, `flags::{FlagChange, Flags}`,
  `history::{Changes, Scans, Snapshots}`, `jobs::{JobCancel, JobList, JobShow}`,
  `lists::{DryRun, List, Scan, StoredList, StoredScan}`,
  `mcp::{ClientConfig, Key, KeyChange, Settings}`,
  `media::{DownloadHighlights, DownloadPost, DownloadStories, Fetch, Highlights, Pfp, Stories}`,
  `telemetry::{Export, Recorded, Settings}`, `writes::{Card, Follow, Like}`.
  <!-- end of api::entries() -->
  What is not listed (the login, the monitor's commands, a person's own `-d`, the views)
  still runs on its older path, a command or a view calling the engine's modules itself.
  Write a new action as a use case and add nothing to the older path (engine, "Migration
  status").
