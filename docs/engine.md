# The engine

`crates/snob-engine` holds every action and every rule. The command line, the MCP server
and the desktop app are hosts of it; a new host (a phone app, a service) links
`snob-engine` and `snob-core`, opens the engine and calls use cases, and needs nothing else.

> First draft, 2026-11-29: the sections below `Moved from the old AGENTS.md` were moved
> here whole and not yet rewritten. Where one of them and the code differ, the code is right.

## The door

```rust
let Opened { engine, .. } = Engine::open(EngineConfig::new(paths, secrets)).await?;
let whoami = engine.run::<api::accounts::Whoami>(Call::quiet(Who::Active), request).await?;
engine.close().await;
```

- **`Engine::open(EngineConfig)` is the only code that sets process-wide state**
  (`engine.rs`): what clients trust, the helper binary, where requests leave from
  (`Transport`), the old layout, whether somebody waits, where notices go, the root stop.
  A host fills the config and sets nothing else. A second open with another config is
  refused (`engine_open`). `crates/snob-core/tests/process_state.rs` lists every static.
- **The engine starts processes only through the helper** (`EngineConfig::helper`, the
  `snob` binary: the browsers' owner, a scan's job, an automation's run, the update
  fetch). With `helper: None` every start is refused (`no_helper`) and the browsers are
  the host's own process's: the case of a host with no `snob` beside it.
- **The engine installs no signal handler**: the host hands in its root stop
  (`EngineConfig::stop`), every call's cancel is a child of it, and a host leaving in
  order calls `Engine::close` first.
- **The engine asks nobody and draws nothing**: each call carries its `Front`
  (`foundations::host`: `Progress`, `Ask`, `Notices`), the host's own.

## A use case

Every action is one type implementing `api::UseCase`, one file `api/<area>/<action>.rs`:

| Part | What it is |
|---|---|
| `SPEC` | its name, what it sends (`Nothing`, `Reads`, `Writes`), what it does in a cooldown (`WhenHeld`), and which fronts offer it (`Fronts`; **an exception carries its reason there**) |
| `Request` | the arguments, typed and serializable (an agent's yes is bound to it); never a secret |
| `Out` | a `snob_core::doc::Document`: the one shape every front prints, answers or draws |
| `who` | which account the call acts as, out of the one it was given (`Call::who`); by default that one. `account list` takes `Who::ActiveIfChosen` (several signed in with none active is nobody, not a refusal) and `account use` the account it makes active |
| `ahead` | before anything is sent, from files alone: a refusal, an answer that needs no request, or the question the call needs a yes to |
| `run` | the action: glue over the free functions of the module that owns each rule, reaching its account only through `Cx` |

`Engine::run::<U>(call, request)` takes every call of every front through **one order of
checks** (`api/run.rs`): who the call acts as (`UseCase::who` of `Call::who`, from
files), `ahead`, the yes (`Call::yes`, asked through the front where it can ask, bound to
its account for an agent), then `run`; one line is logged, never the request.
`Engine::ahead` is the first two alone, which MCP calls before it asks.

- **A failure is one type**, `api::Failure`: an `ErrorDoc` (`snob_core::doc::error`: the
  JSON error object, its exit code and its `Reason`, a closed enum) and the error it came
  from. Every front reads it once (`Failure::of`).
- **A document is serialized one way** (`snob_core::doc::json`), pinned by a snapshot
  beside it, and the parity tests (`crates/snob-cli/tests/parity/`) hold the command line
  and MCP to the same document for the same action.

## Adding an action

1. Its document in `crates/snob-core/src/doc/<area>.rs`, with its populated sample and
   snapshot.
2. Its use case in `crates/snob-engine/src/api/<area>/<action>.rs`, listed in
   `api::entries()`; the rules it needs live in the module that owns them (`actions/`,
   `session/`, `accounts/`, `local/`, `agents/`, `automation/`, `jobs/`), never in the use case and never in a front.
3. On each front it is offered by: a command (`crates/snob-cli/src/commands/`, which
   builds the request, runs `case::run` and prints the document), a tool
   (`crates/snob-mcp/src/tools/cases/`, answered through the single exit
   `answer::document`, where addresses an agent must not see are removed), a backend call
   in the app (`apps/desktop/src/backend/engine/`).
4. A parity test in `crates/snob-cli/tests/parity/`.

## Migration status

Every action has its file in `api/` and in `snob-mcp`'s `tools/cases/`, and
`api::entries()` lists them all. **A file whose `entry()` answers `None` is a placeholder**:
its action still runs on the path it had before the door existed (a command or a tool
calling `actions::`, `session::`, `accounts::`, `automation::` or `jobs::` itself), which works and is tested.

Use cases today: `accounts::Whoami`, `accounts::Status`, `accounts::Accounts`,
`accounts::UseAccount`, `accounts::SignOut` (logout, of one account or of every one),
`accounts::Purge`, `accounts::Storage` (the app's storage page alone),
`lists::List` (a list or a crossing, walked), `lists::StoredList`, `lists::DryRun` (of
a list and of a scan), `lists::Scan`, `lists::StoredScan`, `history::Snapshots`,
`history::Changes`, `history::Scans`, `content::Profile`, `content::ProfilePage` (a
profile as the app's page draws it, its pictures kept as files), `content::Posts` (a grid's
or a tab's listing), `content::Post` (a post printed with its comments),
`content::Likers`, `media::Stories`, `media::Highlights` (the tray, or what one
highlight holds), `media::Pfp`, `media::Fetch`, `media::{DownloadPost,
DownloadStories, DownloadHighlights}` (a download told as a document, `-d --json`
and an agent's, kept whatever became of the files), `writes::Follow` (follow and
unfollow), `writes::Like` (like and unlike), `writes::Card` (the card a yes is
asked with),
`automations::{AutomationsList, AutomationStart}`,
`jobs::{JobShow, JobList, JobCancel}` and `mcp::{Settings, ClientConfig, Key}` (the
MCP server's settings, a client's configuration and the key, for a person alone). **A new action is written as a use case; nothing
is added to the older path.**

Left to move, in the order they depend on each other:

1. A person's own `-d` (files named by the listing's numbers, `-o FILE`, `-o -`,
   whole highlights through `actions::highlights::save_highlights`, which keeps
   the pace between them and stops at the first refusal), a post looked into from
   a grid, and the app's tabs, largest picture and login (whose readiness,
   check and welcome are the engine's, `accounts::login`).
2. The last seal: every bound of `crates/snob-core/tests/fronts.rs` at 0 and the
   engine's insides no longer public.

**No front holds a way to send**: the engine's functions take an `Acting`, never a client,
`Acting::client`, `Acting::client_shared` and `browser::cdp` are the engine's own (a login
watched from another machine is `accounts::login::remotely`), and `foundations::ig` and
`foundations::pace` re-export values alone; the client, the pacer and the browser's protocol
reach another crate only in a test build (`fronts.rs`, `the_engine_reexports_values_and_never_a_way_to_send`).

`fronts.rs` counts what is left, per file and name; a count only goes down.

---

Moved from the old AGENTS.md:

## One engine, every front

- **One engine.** `snob-engine` holds every action and every rule. The command
  line (`snob-cli`), the MCP server (`snob-mcp`) and the desktop app
  (`apps/desktop`) are fronts on it. A front carries no action, check or limit
  of its own, and never reaches Instagram or a database another way.
- **Every action reaches every front.** A new command, action or capability is
  built in the engine first, then offered on each front: a CLI command, an MCP
  tool (`crates/snob-mcp/src/tools/`), and a control in the app. Adding or
  changing an action means reviewing all three fronts before it lands.
- **Exceptions are written here, with a reason.** A front leaves an action out
  only when this file says so. Current exceptions:
  - The app offers no follow or unfollow ("The write regime"). Its one write
    is a reel's like (and taking it back) in the Reels section
    (`actions::writes::like::Heart`, `actions::writes::like::send`), which the
    command line and MCP also offer (`snob like`, `snob_like`).
  - **The Reels section is the app's alone** (the engine's `reels/`): the
    feed, the report of each play start and the reels each page names as
    shown, a reel's comments as `/reels/` reads them, and a reel of the feed
    saved into the app's downloads folder (`reels::save`). The feed is a
    queue handed out to be watched: every page past its first, and every
    play report, tells Instagram what the viewer showed, which only a front
    with a screen can say. The command line and MCP read a reel by its link
    (`snob post`, `snob_post`, and a profile's with `snob posts --tab
    reels`), its comments through the REST reads, save it as any post (`snob
    post -d`, `snob_post_download`) and like it (`snob like`, `snob_like`).
    The desktop app's Reels screen walks the feed, plays/pauses/mutes video,
    reports play starts, names shown reels on each page, likes and unlikes
    reels, reads comments and reply threads, copies a reel's link, and saves
    a reel into Downloads or a chosen folder.
  - MCP never offers `login`: signing in is the person's, in snob's own
    browser window or with a session they paste.
  - MCP never offers `import dyi`: its argument is a path, and an agent never
    names a file.
  - MCP never offers `update`: it replaces the binary the server runs, which
    then refuses every call (`upgraded`); `snob_status` says whether one is
    waiting.
  - MCP never takes a path or file name as an argument, nor sets up or
    changes an automation (`watch setup`, the app's editor): it lists them and
    starts a run.
  - The app alone suggests names as one is typed (`ProfileBackend::known_accounts`,
    on `snob_engine::session::cache::known_named`, read from the account's
    database, nothing sent): the command line and MCP take a name as written.
  - The app alone copies a username, a profile's link or ID, a reel's link
    (`https://www.instagram.com/reel/<code>/`, built locally by
    the app's `system::reel_address` with nothing sent), or the usernames of
    the rows chosen in a list, and shows "About this account", whose rows the
    engine does not read yet; a view alone (the terminal list's `w`, the app's
    profile menu) opens a profile in the system's browser. None is an action
    of the engine and none sends anything: the command line prints the
    username and pk (the link too in its table, md and xlsx outputs), and MCP
    answers the username and pk.
  - The app's profile page has no reels tab yet, so it shows no reel's
    plays and no video's views: `snob posts --tab reels` and `snob_posts`
    with `tab` read them.
  - The app opens no post, so it shows no post's comments, and no post
    comment's `edited`, nor a post's likers (a reel's comments in the Reels
    section are read as `/reels/` reads them, with `edited` shown): `snob
    post` and `snob_post` read a post's comments, `snob likers` and
    `snob_post_likers` the likers. A post's `ai_label` it shows on the post's
    row of a profile's page ("AI info").
  - The app opens no story and no highlight, so it saves none, a story's
    video at its best included: its viewer for them is not built yet, and a
    profile's page shows only that a story is up and the highlights' covers
    ("What it never does"). `snob stories`, `snob highlights` and their MCP
    tools read and save them.
  - The app lists no capture and names nobody who came or went: Home says
    how many moved of each list since the scan before (`actions::history::scans`),
    and `snob snapshots`, `snob changes` and their MCP tools list the
    captures and name who.
  - The app's scan never reads past the day's accounts: it waits for them,
    and its question says how many days it will. `snob scan --same-day` and
    `snob_scan`'s `same_day` read past them on purpose.
  - The app alone offers no yes for a scan of a list longer than one walk
    reads (the engine's `ListEstimate::truncated`, past
    `pager::HARD_PAGE_CAP` pages): its scan is read to be crossed, and such
    a list never ends whole, so the yes would spend the day's accounts on a
    scan that shows nothing. `snob scan`, a job's `scan` and `snob_scan`
    walk it, their dry run says so, and what was read is served as cut
    short.

  - **The card a yes is asked with is offered to MCP alone** (`api::writes::Card`, the
    document `snob_core::doc::confirm::ConfirmCard`): for a follow, an unfollow, a
    like, its undoing, a sign-out or a purge, what is stored here of the account or
    the reel, what the yes does, the writes agents have left today, and the kept
    picture as bytes beside the JSON (at most a small picture's 512 KiB), **from
    files alone**: nothing is sent, no reel is read and none marked seen, and no
    address or path is in it (`actions::writes::facts`). It fills the MCP Apps card
    the client draws (mcp, "The card") and is never handed the model; a person at a
    terminal is asked the question itself, in the same words
    (`follow::question_ahead`).

  A new exception goes in this list in the same change. An unlisted gap is a bug.
- Parity is a review rule, not yet a test: nothing fails when a front falls
  behind.

## Workspace map

Rust 2024, resolver 3. Dependencies point one way:
`snob-cli -> snob-mcp -> snob-engine -> snob-ig -> snob-core` (and
`apps/desktop`, an independent GPUI workspace, links `snob-engine` and
`snob-core` in-process). **`snob-engine` is the sole public door for all three
fronts**: `snob-cli`, `snob-mcp`, and `apps/desktop` depend only on
`snob-engine` and `snob-core`, never naming `snob-store`, `snob-ig`,
`rusqlite`, or `keyring-core` (`FORBIDDEN_IN_FRONTS`) nor `reqwest` in builds
(`FORBIDDEN_IN_FRONT_BUILDS`); `snob-ig` never depends on `snob-engine`,
`snob-mcp`, `snob-cli`, `rusqlite`, or `keyring-core`; and `snob-engine`
depends on no terminal crate (`crates/snob-core/tests/layers.rs` reads the
manifests).

| Crate | Holds | Must not |
|---|---|---|
| `snob-core` | The domain: `Pk`, the models (the JSON contract), set arithmetic, filters (`filters.rs`), an automation (`automation.rs`), the monitor's diff and schedule (`watch/`), webhook signing and the one constant-time comparison (`watch::sign::same`), `Secret`, `Session`, the `RateBudget` trait and cooldown policy, `clock`, and pure `watch.toml` parsing/rendering (`watch::config` under optional feature `watch-config`, `dep:toml`, for `snob-engine` and `fuzz/`). | Do I/O: no file, database, network or directory (`clock` excepted). |
| `snob-ig` | The Instagram web client (hidden from all three fronts): `client/` (the Reels section's reads, `reels.rs`), `web/` (`mod.rs`, `ask.rs`, `comments.rs`, `play.rs`, `reels.rs`, `relay.rs`, `vars.rs`), `allowlist/` (`mod.rs`, `ops.rs`, `validate.rs`), `pager.rs`, `pace.rs`, `graphql.rs`, `error.rs` (classifying answers), `http.rs` (the only place `reqwest` is configured), `client_hints.rs`, `page_values.rs`, `shortcode.rs`, `awake.rs`, `login/`, and the readers of what Instagram answers (`model/`: a clips connection, the reel it served and the like's seed, `clips.rs`; a Comet answer, `comet.rs`; a reel's comments as the reels surface reads them, `comments.rs`). | Touch SQLite or the keyring, or drive a browser (it only defines the page's request shapes). |
| `snob-engine` | The sole public door for all three fronts (`crates/snob-engine/src/lib.rs`), organized into the blocks below plus the isolated Reels section, test sandbox, and hidden test fixtures: **`platform/`** (`system/`: `pipe.rs`, `child.rs`, `detach.rs`, `interrupt.rs`, `parent.rs`, `local_socket.rs`, `power/`, `exe.rs`, `seat.rs`, `env.rs`, `random.rs`, `sync.rs`; `files.rs`; `ffmpeg/` join and reel playback `play.rs`; `log.rs` filter and file logger; `update/`); private **`store/`** (absorbed from former `snob-store`: SQLite `db/` and migrations in `db/sql/`, `paths.rs`, `fs_security.rs`, `secrets.rs`, `registry.rs` `accounts.toml`, `config.rs` `watch.toml`, `automations.rs`, `layout.rs`, `cache.rs`, `disk.rs`, `viewer.rs`, `windows_user.rs`); **`browser/`** (`installed.rs`, `cdp/`, `headless/`, `owner/`); **`foundations/`** (`host.rs` `Front` with `Progress`, `Ask`, and task-local `Notices` via `with_notices`; `exit.rs`; `facts.rs` with `Viewer`, `Held`, `ConsentInAdvance`, `Provenance`; `sentences.rs`; the protocol's values a front may name, `ig.rs`, `pace.rs`, `pager.rs`, `shortcode.rs`, `tls.rs`); **`session/`** (`app.rs` `Acting` with injected `OpenConfig` and no mutable engine process globals; `account.rs`; `budget.rs`; `cache.rs`); **`accounts/`** (`login.rs` with `failure_of`, `relay/`, `session.rs`, `viewer.rs`, `status.rs`, `logout.rs`, `purge.rs`); **`local/`** (`paths.rs`, `secrets.rs`, `fs_security.rs`, `disk.rs`, `layout.rs`, `watch_config.rs`, `storage.rs`); **`agents/`** (`mcp_server/`, `mcp_acts.rs`); **`actions/`** (`lists/` with consent, cooldown, freshness, walks, estimates `estimate::estimate_for`, retention, crossings and scan `cross.rs` `kept`, `Scanned::tallies`, `people::followed_by`; `profile.rs`; `posts/` `grid.rs`, `comments.rs`, `likers.rs`, `save.rs`, `document.rs`; `stories.rs`; `highlights.rs`; `media/` `story.rs`, `save.rs`; `fetch.rs`; `history.rs` `scans`, `scan_of`, `unfinished_after`; `import.rs` with `dyi-zip`; `writes/` `follow.rs`, `like.rs`); **`reels/`** (the desktop app's isolated Reels feed `feed.rs`, `reel.rs`, `shown.rs`, `fetch.rs`, `played.rs`, `comments.rs`, `save.rs`); **`automation/`** (`monitor/` runner, delivery, status, tick, stored, posts, check, preflight, schedule, webhook, wire; `automations/`); **`jobs/`** (a walk that outlives its call, with clap-free `line.rs` and `scan.rs`'s `End`); **`sandbox`** (`testing` feature); and `#[doc(hidden)] pub mod fixtures`. | Depend on `clap`, `console`, `indicatif`, `ratatui`, `crossterm`, `dialoguer`, or on `snob-mcp`/`snob-cli`; ask anybody anything itself; decide how anything looks. |
| `snob-mcp` | `snob mcp`: the server over stdio and, with its `http` feature, over HTTP (`http.rs`); domain-split `tools/` (`accounts.rs`, `automations.rs`, `content.rs`, `jobs.rs`, `lists.rs`, `writes.rs`), typed `answer.rs`, `front.rs` (`ServerEnv`, `McpFront`), `key.rs`, `config.rs`, `args.rs`. Calls `snob-engine` **in-process** via `front.rs` for all inline tools and pre-flight checks, starting child processes only through the engine's helper: long background walk jobs (`snob __job start`), an automation's run (`api::automations::AutomationStart`) and the engine-managed `browser-owner`. | Build an Instagram client or open a database directly; depend on `snob-cli`, its tests included (the lines it builds are parsed in `crates/snob-cli/tests/mcp_lines.rs`). |
| `snob-cli` | The `snob` binary and its library: thin CLI/TUI/exporters (`cli.rs`, `main.rs`, `commands/` including `follow.rs` and `like.rs`, `output/`, `report.rs`, `progress.rs`, `front.rs`, `ui/`, and the clap-tied half of jobs `jobs/argv.rs`, `jobs/start.rs`, `jobs/dispatch.rs`), `snob mcp`, and internal detached workers (`__browser-owner`, `__job start|run`, `__update`, `watch once --automation`). Inline-only hidden MCP flags (`--check-ahead`) were removed. Names what it uses of the engine and of the server by their own crates (`snob_engine::`, `snob_mcp::`). | |
| `apps/desktop` | Independent GPUI workspace linking `snob-engine` in-process: `Backend` split into 6 domain sub-traits (`AuthBackend`, `ProfileBackend`, `ScansBackend`, `AutomationsBackend`, `StorageBackend`, `ReelsBackend`) with parallel `engine/` and `scripted/` modules; `Shell` decomposed into GPUI `Entity<T>` section views (`ReelsPage`, `ScanTracker`, `SettingsPage`, `AutomationsPage`, `ProfilePage`, `PeopleList`). | Depend on `snob-store`, `snob-ig`, `rusqlite`, `keyring-core`, `reqwest` in builds, terminal crates, `snob-mcp`, or `snob-cli` (`layers.rs`). |
| `snob-fake-ig` | `testing/fake-ig`: the fake Instagram the tests talk to (`world.rs`; its reels feed, documents, play report, like and comments, `clips.rs`) and a tab on it with no browser (`tab.rs`). Never published. | Depend on anything above `snob-ig`; be named outside `[dev-dependencies]` by any crate (`layers.rs`). |

Inside `snob-cli` and `snob-engine`:

- **A command reaches Instagram and the account's database through an `Acting`**
  (`Acting::open` / `Acting::open_with`, with the front `front::front` makes and
  injected `OpenConfig`), never by building a client or opening a store itself.
  The exceptions say so in their header: `status`, `--dry-run`, `fetch`,
  `update`, `whoami`, `snapshots`, `changes`, `scans`.
- **`actions::lists` returns data and where it came from, never how it looks**;
  the sentences it returns are `foundations::sentences`, plain text, and the
  commands' wording and printing live in `commands` and `report.rs`. Every list
  comes out of `actions::lists::list`, its checks in a fixed order (cooldown,
  `--offline`, consent, cooldown again, counter poll, freshness, walk); it knows
  nothing of delivery. **But a stored scan, `actions::lists::cross::kept`**: the
  newest pair of whole captures of one moment, served as `serve_stored` serves
  a list, sending nothing (`scan --offline`); its sets and their counts under
  each narrowing are `cross::set` and `Scanned::tallies`, never a front's,
  and the pairs last crossed are kept by the engine (`cross::Crossings`, in
  `Engine::kept`), held by the ids of the captures they were read from, so
  the app's page of a scan reads its lists once for every set it shows.
- **The engine is handed what it needs from the front**, never reaches for it:
  who watches a walk and who answers the consent question
  (`foundations::host::Front`), where a notice goes (`foundations::host::with_notices`
  per task, and `tell_notices_to` as fallback), what to undo before a forced
  exit (`platform::system::interrupt::before_a_forced_exit`), and the binary to
  start for its own processes (`platform::system::exe::start_as`, this binary
  unless told).
- **A job's stored command line is read by the engine alone**
  (`jobs::line::read`, clap-free, whose flags the command line's
  `argv::check` shares; a test holds the two to one answer), and **whether a
  walk may start among an account's jobs is `jobs::vet`**, for
  every front: the job running the same walk (`Walk::key`: the command, the
  account in any case and the flags that shape what is read or answered,
  never how a yes was given) is handed back, another is refused.
  `jobs::check_ahead` asks the same reading only, ahead of a start.
- **Every process the engine starts takes `platform::system::exe::globals()` first**
  (the owner, an automation's run, a scan's job): empty but in a test app, where
  they are its sandbox (`exe::start_with`); the command line passes its own
  and sets none. **What follows them is a `exe::Work`'s line** (`Work::argv`:
  the owner, a job's start, its supervisor and its walk, an automation's run,
  the updater's fetch and apply), one builder that `snob-cli`'s
  `worker_lines.rs` holds to commands `snob` takes. A test build logs each process it starts, which the
  harness's privacy suite holds to the sandbox.
- **What was `runtime` is five parts, each answering one question** (the
  `//!` of each says it):
  - `foundations`: does every other part stand on it, naming nothing above
    it but the store? What the host hands in (`host`), a failure (`exit`), a
    run's facts, the engine's sentences, and the values of Instagram's
    protocol a front may name (`ig`, `pace`, `pager`, `shortcode`, `tls`).
  - `session`: does it live as long as a call acting as one account? The
    `Acting`, which account that is, its budget and cooldown, the views' cache.
  - `accounts`: does it change or report which accounts are signed in, as a
    sequence of its own? Logins (`relay` from another machine), whose session
    is stored, an account's card, `status`, sign-outs and purges.
  - `local`: is it the safe face of what is kept on this computer, read with
    no account in use and nothing sent? Directories, secrets, private files
    and locks, the disk, the old layout, `watch.toml`, storage.
  - `agents`: is it about AI agents alone? The MCP server's settings, key and
    client configurations, and the acts agents asked for.
- **The engine's parts stand on each other one way**, held by
  `crates/snob-core/tests/layers.rs`, which reads its sources: `store`,
  `foundations::host`, `foundations::exit` and `foundations::facts` name nothing else in the
  engine; `platform::system` names only `foundations::host` and `store`;
  `platform::files` only `foundations::host`; `platform::ffmpeg` only
  `platform::system`; `platform::log` only `platform::system` and `store`;
  `platform::update` only `platform::files`, `platform::system`,
  `foundations::exit`, `foundations::host` and `store`; `foundations::sentences` only
  `foundations::exit`, `foundations::facts` and `store`; `browser` only
  `platform::system`, `foundations::host`, `foundations::sentences` and `store`;
  `actions::lists` nothing of `automation::monitor`, `automation::automations`,
  `actions::posts`, `actions::media` or `actions::profile`; `actions::media` no
  post; `automation::monitor` is named by `automation::automations` alone, and
  `automation::automations`, `reels`, `actions::writes` and
  `actions::writes::like` by no other part (`ENGINE_MAY_NAME` and
  `ENGINE_NAMED_ONLY_BY`). A part held to such parts alone reaches nothing else
  through them either. **And nothing of the feed or the play report is named
  outside `reels/` and `browser/`**: not by the command line, MCP, the monitor,
  an automation or any other part (`FEED_AND_REPORT`, read by
  `the_feed_and_the_report_are_the_apps_alone` and
  `the_feed_is_kept_out_of_the_engine_but_the_section_and_its_browser`), so
  nothing of theirs can name a reel as shown. The command line's like reaches
  the reels tab through `actions::writes::like` alone.
  A name that points up fails there: move what is shared down, as
  `platform::system::sync::lock`, `platform::system::env::flag`,
  `foundations::sentences::label`, `actions::lists::retention`,
  `actions::media::Bounds` and `foundations::facts` were. **A log line's target is
  its module**: moving one changes what a saved `SNOB_LOG` selects, so it gets
  a row in `platform::log::MOVED_IN_THE_ENGINE`.
- `commands/watch/say.rs` is prose (rewording is free);
  `automation/monitor/payload.rs` is protocol (`SENT_SCHEMA = 1`, `PRINTED_SCHEMA = 2`):
  an edit there is an integration change.

## Secrets, network and local data

### Secrets

- **Sessions**: the system keyring (Credential Manager with
  `CRED_PERSIST_LOCAL_MACHINE`, Keychain, Secret Service), or with
  `--no-keyring` a `0600` file in a `0700` directory (DPAPI-sealed on Windows).
  One per account. A stored session that does not parse, or that holds what
  no login can have stored (`held_to_shape`), is reported naming the field and
  never quoting it (`store/secrets.rs`); `session.json` is read up to 64 KiB.
- **Credentials are `Secret`**: `Debug` prints `<hidden>`, zeroized on drop, read
  only through `expose()` (keep it greppable), `==` in constant time. Never log
  or print a token. The headers that carry one (`Cookie`, `X-CSRFToken`,
  `X-FB-LSD`, a webhook's stored `Authorization`) are marked sensitive.
- **The MCP key** (`agents::mcp_server::key`; `snob mcp key` in `snob-mcp`'s
  `key.rs`): `snob_mcp_` and 43 base64url characters, nothing else accepted.
  Keyring only, whatever `--no-keyring` says; where there is none,
  `SNOB_MCP_KEY` in the server's environment, which wins wherever it is set.
  Clients read theirs from `SNOB_MCP_TOKEN`. Printed only to a terminal unless
  `--print`, otherwise named by a 12-digit fingerprint; the app copies it for
  the person (`api::mcp::Key`, the key beside its document, never in its JSON). Neither variable reaches a child (`jobs::NEVER_INHERITED`).
- The webhook's token and signing key live in the keyring, never in
  `watch.toml`, and stay `Secret` until the request is made
  (`automation::monitor::webhook::Webhook`).

### Network clients

`reqwest` is configured only in `snob_ig::http`. **No cookie jar**: the
`cookies` feature is off workspace-wide, so `.cookie_store(true)` does not
compile; the session is an explicit header on the one client meant to carry it.

| Client | Rules |
|---|---|
| Instagram API | carries the session; redirects followed by the transport, inside instagram.com |
| CDN (`client/cdn.rs`, `http::plain`) | HTTPS, CDN hosts only, never instagram.com; no credential argument exists |
| Webhook (`automation/monitor/webhook.rs`, `http::plain`) | no redirect; `User-Agent: snob/<version>`; `http://` only to private networks; `X-Snob-Signature: sha256=<hex>` over the exact bytes; retried, since it is the user's server |
| Updater (`platform/update/github.rs`, `http::plain_download`) | HTTPS to GitHub's release hosts only, every redirect held to them |

- A webhook body is `format` under `[webhook]` or `--webhook-format`
  (`automation::monitor::payload::outgoing`): snob's JSON, or the summary alone for
  Slack, Discord, ntfy or text (Discord's with its link syntax escaped: the
  words are another person's). A queued row keeps its content type, so a retry
  goes out as queued.
- **TLS**: rustls (`prefer-post-quantum`) on four targets, schannel on Windows
  ARM64, where rustls does not build without LLVM. HTTP/2 is required (HTTP/1.1
  draws 429s). The platform's roots by default; `--strict-roots` narrows to
  Mozilla's (refused on Windows ARM64), `--tls-extra-root` adds PEM files;
  neither reaches the webhook. The provider under rustls is `aws-lc-rs`, which
  `prefer-post-quantum` needs; signing is RustCrypto's `hmac` and `sha2`.

### Local processes

- **The browser's DevTools protocol is on a pipe** (`platform/system/pipe.rs`), never a port: a
  port hands the session to any local process.
- The owner's socket admits the same user only (`platform/system/local_socket.rs`; Unix:
  `0600` and `peer_cred`; Windows: a named pipe with a DACL for this user),
  and a connection that does not say who it is within 10 s is let go
  (`browser/owner/server.rs`).
- `login --remote`'s relay page gets JPEG frames and posts input, behind a
  one-visit token and a key in the URL fragment; the protocol never crosses the
  tunnel. It listens on a `0600` Unix socket, on a loopback port only where
  `ssh -L` cannot forward one (`accounts::relay::can_be_forwarded`).
- Rotated cookies are written back from the browser when a command leaves it
  (`browser/headless/write_back.rs`); a login is authoritative.

### Local data

- **Per user, never per directory** (`crates/snob-engine/src/store/paths.rs`
  and `fs_security.rs`, app name `snob-ig`). On Windows the Local directory, not
  Roaming (WAL on a synced folder corrupts SQLite), with a user-only DACL
  written once a process per directory and read back after (`windows_acl`).
- Per account under `accounts/<pk>/`; `shared.db` for what accounts share.
  Kept a week: `answers` (`snob status --answers`, by call name, never path)
  and `mcp_acts` (`snob status --agents`). `watch_posts`, written only by
  `watch::commit_report`: thirty days, and each account's newest 36.
- Jobs under `accounts/<pk>/jobs/<id>/`, `0600` on Unix: a result kept a day,
  a job a week, at most 50.
- **Automations** (`store::automations`, exposed via `automation::automations`):
  one JSON file each in the configuration directory's `automations/`, written
  whole under a lock and named by its id; their runs in `shared.db`
  (`automation_runs`, the newest 100 each, each with what it found in sentences
  and as data, `automations::found`, and a sign of life every 20 s while it goes,
  which tells a run going from one killed: `AutomationRun::running`), what each
  action found last in the reading account's database
  (`automation_marks`). Removing one forgets its runs.
- **An app's log** (`logs/`, `snob_engine::platform::log`): one JSON object a
  line, five files of 1 MiB, nothing older than fourteen days; a command still
  writes its lines to standard error. Every string of a line goes through
  `log::scrub`, the second net under `Secret`, which also hides a reel's
  tracking values, a play's id and the CDN's query keys
  (`log::TRACKING_NAMES`). A crash report stays there too, and is sent
  nowhere.
- **A reel's files for the player** (`reels::fetch::Fetcher`): whole files
  from the CDN into the scratch directory the front hands in, each written
  as a `.part` file removed on every path, a fetch dropped half-way
  included; addresses older than `fetch::REFRESH_AFTER` (30 h, by the wall
  clock) are read again before fetching (`fetch::refreshed`), the files of
  the `fetch::KEPT` (3) nearest reels are kept as the viewer moves, and all
  go on leaving the section, a sign-out and a switch of account. Nothing of
  the feed is stored, and the views' cache is unchanged by it. Saving a reel
  of the feed (`reels::save`) fetches each file after `clear_for_the_person`,
  with the two best tracks held to `media::MAX_BEST_BYTES` together, falling
  back to the progressive file (`posts::MAX_POST_BYTES`), said so, when
  declared heavier.
- **An account's card** (`accounts/<pk>/viewer.json`, `store::viewer`):
  its name, bio and the address of its small picture, kept from what a
  login's check was answered (`login::validate_seeing`), and read again
  from the browser's tab after the app's login and its day's check of the
  session, which sends nothing (`snob_engine::accounts::viewer::look_again`). **Asked
  for once only: right after the app's login**, the account's own profile
  (`snob_engine::accounts::viewer::read_after_login`, one request, both
  through `accounts::login::welcome`), which fills the
  card and the cache with its counters and downloads its small and largest
  pictures, so the welcome, the menu and its own page draw at once. The
  picture (the cache's `pictures/<pk>.jpg`) is one download from the CDN
  when its address changes (`snob_engine::accounts::viewer::picture`). The app draws
  the kept one at once, and a new one comes in once read. Both go on a
  sign-out.
- **The views' cache** (`accounts/<pk>/cache/`, `store::cache`,
  `session::cache`): what the account was last shown of each account,
  by pk (`profiles/<pk>.json`: names, bio, counts, how the two stand, and
  where its largest picture is, `cache::Addresses`, never handed to an
  agent), its
  highlights (`trays/<pk>.json`) and the first page of each of its tabs
  (`grids/<pk>-<tab>.json`), the small pictures it was shown
  (`pictures/<pk>.jpg`), and the other pictures a view drew
  (`cache::Drawing`: an account's largest, a highlight's cover, a post's
  thumbnail), so a view shows the last known values at once while its
  usual requests run. **It adds no request, and spares none but a
  picture already kept**, which is not downloaded again: a post's
  thumbnail, which never changes (`Keeper::fetch_thumb`), and the small
  and the largest picture the app draws of an account
  (`api::content::ProfilePage`, the app's `pictures`, and
  `actions::profile::largest`, which finds the largest from where the last
  profile read named it, after a restart too), so a changed one is
  shown once the kept one is swept; a highlight's cover is downloaded
  again, as it can change. Without a browser (`SNOB_NO_BROWSER`) a kept
  largest picture also spares the by-id request that names its address.
  It is filled only where an answer already arrives (`Acting::profile_named`,
  which a list's resolve, a profile read and the monitor read through; the
  tray `actions::profile::read` asks for; the first page
  `actions::posts::first_page` reads; the counter poll; a picture a view
  downloads from the CDN, `Keeper::fetch_picture`, `fetch_drawing` and
  `fetch_thumb`, the small pictures of a list's rows looked at and the
  thumbnails of a tab's later pages included), and **but for those pictures it
  is never read to decide whether to ask**, so it has no refresh rule but the
  sweep. **Kept by the account that saw it**, so what a private account showed
  one account is never another's; nothing is kept once the session is
  signed out, and the directory is never made where the account's is
  not. One sweep: 30 days unrenewed, then the oldest past 32 MiB
  (`cache::KEPT_FOR`, `AT_MOST`). It goes whole on a sign-out and a `purge`.
- **What is kept, measured** (`snob_engine::local::storage::measure`): by kind
  (databases, cache, browser profiles, jobs, logs, update, scratch, other)
  and per account, **from metadata only**, no database opened.
  `storage::clear_cache` removes the cache and nothing else: never a
  session, a stored list or capture, `watch.toml`, `accounts.toml`, a job or
  its result, a log, a browser profile (each holds a session) or a
  downloaded update. The disk it is all on is asked its size and free room
  (`local::disk::volume`).
- **Forgetting an account's history** (`snob_engine::local::storage::forget_history`)
  deletes from its database what it walked and what the monitor made of it
  (`snapshot_members`, `snapshot_pages`, `scan_pairs`, `snapshots`,
  `watch_marks`, `watch_runs`, `watch_deliveries`, `watch_renames`,
  `watch_renames_sent`, `watch_posts`, `own_writes`, `automation_marks`,
  `username_history`, `accounts`, `users`), its jobs and their results and
  its cache, then `VACUUM`s. **It keeps everything a rule reads
  before sending**: `rate_budget`, `sitting`, `cooldowns`, `account_reads`,
  `answers`, `mcp_acts`, `watch_post_marks` (and the account rows it names),
  `watch_state` and `meta` (`store::db::forget`, whose test fails on a
  table in neither list), and the session, the browser profile, the card,
  `accounts.toml`, `watch.toml` and `shared.db`. Refused while a job runs or
  its `spend.lock` or jobs lock is held; it holds both while it works.
- **One writer at a time**: `session.json` and `watch.toml` are replaced under a
  lock on `<temporary>.lock` (`fs_security::replace_private_alone`);
  `accounts.toml` changes only through `Registry::update`, under
  `accounts.toml.lock`. `watch.toml` and `accounts.toml` are written from a
  template, tested to round-trip.
- **`save_to` is written by the person only**, in `watch.toml`, never a flag;
  snob never writes over a file already there.
- **Reading for a report writes nothing of the account's**: `status`,
  `snapshots`, `changes`, `scans` and `--dry-run` use `Store::read_existing` (no create,
  `query_only`, an older schema migrated in memory), which leaves no `-wal` or
  `-shm` file that was not there before; while another process has the
  database open they stay, and nothing is folded in.
- `snob purge` removes everything but the binary.

### Signing in

**Where the session goes is settled before anything is asked or captured**
(`accounts::login::ready_store`, which every front calls first): the keyring,
or a private file where none answers (`Ready::fell_back`, which a front
says), and a data directory that takes a file. A browser login and a paste
check the directory again before a window opens or the session is sent, so
nobody finishes a two-factor login with nowhere to keep it.

### Signing out

`logout`, `purge` and an agent's `snob_logout`, one sequence
(`accounts::logout::stop_jobs` and `sign_out_everywhere`). **Which accounts leave is
decided from files before anything is asked** (`Leaving::who`): a name is that account,
and only the one the call acts as, or a refusal (`not_this_account`,
`no_such_account`); it never becomes every account. Only a call as `Who::Active`
with no name (`snob logout`) signs out every account found when it acts as none; the
app names the pk it signs out. From the command line, every account (`logout --all`)
and a purge of everything act as no account (`Who::Nobody`), so a list of accounts
that is gone or damaged never keeps them from running; over MCP they act as the
resolved account, to which the yes is bound (docs/mcp.md, "Accounts and hints").

1. Stop the account's jobs and **hold its jobs lock until the session is
   gone**.
2. **Sign it out for every other process** (`browser::owner::sign_out`): its
   `signed-in` list is emptied, under `signed-in.lock`, and a killed save's
   `.session.json.tmp` removed. A walk, the monitor or an agent still holding
   the session is refused its next request with exit 3,
   `IgError::SignedOutHere` ("signed out on this computer", never "expired").
3. Release the browsers; remove the profiles once nothing uses them.

- **A sign-out holds through any later login**, which admits its own session
  only (`AccountPaths::admit_session`). A stored session signed out of is
  refused by every command at its start (`foundations::sentences::SIGNED_OUT_HERE`).
- **An account directory never exists without its `signed-in` list**: a new one
  is built as `accounts/<pk>.making-<pid>-<n>` with the empty list inside and
  renamed into place (`paths::make_signed_out`), so it starts with nobody
  signed in. A directory from before the list existed refuses nobody until its
  first sign-out or login.

### Migrations

A published migration is never edited; add the next numbered file in
`store/db/sql/` (`store/db/sql/shared/` for `shared.db`). No
`PRAGMA foreign_keys` in a migration; rebuild a table by create, copy, drop,
rename (`SQLITE_DBCONFIG_DEFENSIVE` forbids `writable_schema`). Counts are not
`u64` columns (`fallible_uint` is off on purpose): they go through
`store::db::count_to_sql`/`count_from_sql`, and a negative one reads as not
known.

## Updates

- **How snob was installed decides how it is updated** (`platform/update/how.rs`):
  Homebrew, Scoop, WinGet and Cargo by their own command; a script install by
  replacing itself; the `.deb` only by `apt` as root (run on a terminal, printed
  otherwise). A build in a Cargo `target` directory never updates.
- **Every command takes part first** (`platform::update::at_start`): it applies
  a staged version when no other snob runs (`running.lock`) and starts the
  day's check detached (`__update fetch`). `snob mcp`, the owner and jobs take
  no part.
- **Checked against the release's `SHA256SUMS`** on download and before it is
  applied; unpacked by the system's `tar`. Never backward, never a
  pre-release.
- State in `update.json` (`snob update --status`, and `update` in `snob status
  --json`), with `--auto off|notify|download|apply` (default `apply`).
- **Never** in a sandbox (but a `testing` build with `SNOB_TEST_UPDATE_ORIGIN`),
  with `CI` or `SNOB_NO_UPDATE_CHECK` set, or on a pre-release build. No retry.
- **An install is updated as the edition it is** (`platform/update/edition.rs`): the
  app's file beside `snob` is the desktop edition, never a setting. Its three
  binaries (`ffmpeg`, `snob-desktop`, `snob`) come from one archive, are
  written whole beside theirs before any is swapped (`apply::replace_all`),
  `ffmpeg` first, the app next and `snob` last (an older install without
  `ffmpeg` gains it in the same step; an archive without it still updates the
  other two). The app counts as a running snob while it is open
  (`Role::Counted`), so nothing is applied under it. `edition` is in
  `snob update --status --json` and `snob status --json`.

## Rust

- Errors: `thiserror` enums in the libraries below the engine, `anyhow` in
  `snob-engine`, `snob-mcp` and `snob-cli`, with `ExitError` for anything with
  an exit code (`exit::exit_code_for`).
  Instagram's answers are classified in `snob_ig::error` (status codes lie; the
  body says why); everything in `snob_ig::model` but `pk` is optional.
- Lints: `undocumented_unsafe_blocks` and `return_self_not_must_use`, added one
  at a time, each for a defect this codebase had; no `pedantic` or `nursery`.
  The one `unsafe fn` is `snob_engine::store::windows_user::User::of`.
- Every dependency and feature in a `Cargo.toml` says why it is there and why
  its features are what they are; features are narrowed to what is used. No
  OpenSSL and no `ring` on any target; `aws-lc-rs` only as the provider under
  rustls, on the four targets that build it.
- Release profile: `opt-level = "s"`, fat LTO, one codegen unit, stripped,
  **`panic = "abort"`**: no destructor runs on a panic, so durable state is
  committed as it is made, and code fed by a browser never panics.
  The app's release profile (`apps/desktop/Cargo.toml`) aborts too, so a panic
  never leaves it running without one of its tasks. Every process nobody watches
  keeps a crash report in the log's directory, sent nowhere
  (`log::keep_crashes`): the app, which offers it at the next start, `snob mcp`,
  and the processes the commands, the app and a timer start (`unwatched` in
  `main.rs`); a command a person typed shows its panic on the terminal.
- `tokio` with exactly two workers (`main.rs`), so a blocked task cannot starve
  the Ctrl+C handler.
- **Every future `main`, `run` and `dispatch` awaits goes through `boxed`**
  (`main.rs`), a new command's arm included, or a debug build overflows the
  1 MiB main stack on Windows.

## The monitor

- **A run compares against what was last reported** (`watch_marks`), not the
  newest capture; a report is queued before its mark moves.
- **A post is new when its pk was never seen and it was taken after the newest
  one seen** (`snob_core::watch::posts`); a first read lays a baseline and says
  nothing. A `taken_at` more than a day ahead of this machine's clock never
  becomes that floor (`watch::posts::AHEAD_AT_MOST`). **`counts.total` does not
  count posts.**
- The delivery queue is drained once per run, after every account; a report is
  owed for a week. `watch once` exits 1 (`not_delivered`) when one it tried did
  not arrive; `watch deliver` is the drain alone, sending nothing to Instagram.
  Receivers deduplicate on `run_id`, never on the queue's reused row id.
- `watch unit` prints, never installs, a unit running `watch once --when-due`
  every 15 minutes; the schedule is evaluated only in snob, and a run not due
  reads no session and sends nothing. **A run counts from its start.**
- `--every` is a floor from the last run, `--on/--at`, `--days/--months/--at`
  or `--cron` a calendar; the next run is on the calendar and past the floor
  (`--every 2w --on mon`, `--days "first mon"`, which cron cannot say), on the
  wall clock. Cron day-of-month and day-of-week combine with OR; `--days`
  (dates and weekdays of the month, either one) beside `--on` is refused, and
  `--months` narrows either. `watch.toml` says `schema = 3` only when it has
  `days` or `months`.
- A run records when it was due, began and ended (`RunTiming`); late is past
  `watch::LATE_AFTER` (30 min) beyond its jitter. What it reports as spent is
  what the pacer was charged.

## Automations

`snob watch` and the app's automations are one thing: steps on a canvas
joined by arrows (`snob_core::automation`), triggers to actions to filters to
one webhook (`can_join`), a disabled step left out of a run.

- **`watch.toml` is the automation `watch`** (`store::automations::from_watch`),
  and `snob watch` builds its entries from it
  (`snob_engine::automation::automations::watched`); the app writes it back
  only when the file can hold it (`to_watch`, else `Problem::NotInWatchToml`).
  The others are JSON files under the configuration directory's
  `automations/`, no secret in them.
- **What an action reads**: lists and posts are the monitor's tick; the rest
  (`automation::automations::read`: unfollowers, fans, friends, the friends
  two accounts have in common, who of the people you follow follow an account,
  a profile picture) read every list through `actions::lists::list`.
  **Nothing writes to Instagram.** An account's lists or posts are read by one
  automation at most (`clashes_with`), since what has been reported of them is
  kept once.
- **Filters**: verified, unverified, public, private (`filters::Filter`), and
  "changes": what came and went since the last report, against the mark
  `automation_marks` keeps in the reading account's database, moved in the
  transaction that queues the report.
- **When**: each schedule trigger is a `watch.toml` schedule (`Spec`, built in
  one place). `snob watch` (the scheduled mode) and a timer's `watch once
  --when-due` run every automation that is due, from its last start in
  `shared.db`'s `automation_runs` (its history, the newest 100); `watch once
  --automation <id>` runs one now, which `watch start`, `snob_automation_run`
  and the app's "Run now" start through one use case
  (`api::automations::AutomationStart`), **refusing one that cannot run before
  anything is asked or started**, and refusing every run with no `snob` to
  start (`no_helper`). **A manual trigger** (`Step::Manual`)
  is never due: a scheduled run reads only what a schedule leads to, a run by
  hand what every trigger does (`Automation::reads_when`), and one with no
  schedule is `Next::ByHand`, which neither the scheduled mode nor a timer
  waits for. An app automation's webhook gets its own headers
  and **never the keyring's token or signing key**, set up for `watch.toml`'s
  address; its report is event `automation.found`
  (`automation::automations::payload::found_payload`).

## Costs worth knowing

A walk is not compute: about 0.69 s of CPU for a 12,000-follower walk against
some fifteen minutes of pacing. Optimize for requests sent and binary size.

| Setting | Measured | Where |
|---|---|---|
| `opt-level = "s"` | 23.7% off the Windows ARM64 binary; at most +7.7% on CPU-bound exports | `[profile.release]` |
| Static CRT on Windows | +126,976 bytes; imported DLLs 20 down to 11 | `.cargo/config.toml` |
| Feature `xlsx` | about 498 KiB and six crates | `crates/snob-cli/Cargo.toml` |
| Windows keyring without `search` | 863,744 bytes, 11.4% | `Cargo.toml` |
| Feature `mcp-http` | 486,912 bytes, 4.8% of the Windows x86-64 binary | `crates/snob-cli/Cargo.toml`, `crates/snob-mcp/Cargo.toml` |
| Feature `preview` | 102,400 bytes, 0.9% | `crates/snob-cli/Cargo.toml` |

All four features are on by default; `--no-default-features` drops them.
