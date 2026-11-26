# AGENTS.md

Rules for anyone, human or agent, changing this repository. `CLAUDE.md` points
here. Code comments cite this file by section name ("Known walls", "Costs worth
knowing", "Stories are handed to the system viewer", the write regime, ...), so
**rename a section only together with the comments that cite it**
(`grep -rn AGENTS.md crates`).

This file is the map and the rules that span files. What a module does, and
why, is in that module: **read a file's `//!` header before changing it.**

## What snob is

**snob is a desktop app**: a native Instagram client, installed with its
tools beside it in one package (the desktop edition) — the command line, the
MCP server for AI agents, the automations (the monitor, `snob watch`) and
webhooks. Servers and containers take the tools alone (the cli edition,
"Release and packaging").

| Part | Where | Binary |
|---|---|---|
| The app | `apps/desktop`, a GPUI window on the engine; not released yet | `snob-desktop` |
| The command line and the MCP server | `crates/snob-cli` (the crate keeps that name), `crates/snob-mcp` | `snob` |
| What both run on | `crates/snob-engine` and below | |

The version is in `[workspace.package]` of `Cargo.toml`; the app's is
`0.0.0` until it ships, then the same.

The command line walks followers and following and crosses them
(`unfollowers`, `fans`, `friends`, `scan`); shows profiles, stories, highlights,
posts and reels and downloads their media; reads Instagram's data export
(`import dyi`) and its own stored lists (`snapshots`, `changes`, `scans`)
without sending anything; monitors accounts (`watch`, with webhooks); serves agents (`snob
mcp`); and updates itself (`snob update`). The command line, the MCP server and
the app all sit on `snob-engine`, the one engine (see "One engine, every front").

It signs in as the user, speaks Instagram's **web** API (`www.instagram.com`,
never the mobile API), and by default sends every request from a headless
Chromium-based browser installed on the machine, on a profile of its own.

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
    on `snob_engine::runtime::cache::known_named`, read from the account's
    database, nothing sent): the command line and MCP take a name as written.
  - The app alone copies a username, a profile's link or ID, a reel's link
    (`https://www.instagram.com/reel/<code>/`, built locally by
    `platform::system::reel_address` with nothing sent), or the usernames of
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

  A new exception goes in this list in the same change. An unlisted gap is a bug.
- Parity is a review rule, not yet a test: nothing fails when a front falls
  behind.

## Hard lines

Each is enforced by code or a test, never by convention alone.

| Rule | Enforced by |
|---|---|
| **Three writes, ever: follow, unfollow, and a reel's like (with taking it back).** No block, remove-follower, comment, a comment's like, a post's like, save, message, share. **A like goes out only on a person's act: a typed `snob like`, an agent's call behind `--allow-writes` and its yes, or a press in the app's Reels section; never from an automation, the monitor, a webhook or a schedule.** A like names a reel: an item whose `product_type` is `clips`. | `snob_ig::graphql::Mutation` has four variants (`Follow`, `Unfollow`, `LikeReel`, `UnlikeReel`) and no wildcard arm in its matches, so a fifth is a compile error; `the_only_mutations_are_the_four_that_carry_the_three_writes` pins `Mutation::ALL`. `crates/snob-ig/src/client/write.rs` is the only file that writes; each write takes a `Mutation`, never a path. The allowlist admits the like and the unlike only in their recorded form, compared whole (`allowlist::like_variables_hold`; `the_apps_own_like_and_unlike_are_refused_under_any_number`, `a_like_shaped_otherwise_is_refused`). A like is refused before it is sent unless its item is a reel: `actions::writes::like::refuse_ahead` refuses, sending nothing, a link that cannot be a reel's (a `/p/`, `/tv/` or story address, a malformed code), and `actions::writes::like::is_a_reel` an item whose `product_type` is not `clips`, read after its page and before the like is armed (`a_post_link_is_refused_and_nothing_is_sent`, `an_item_that_is_not_a_reel_is_refused_before_the_like_is_armed`). `crates/snob-core/tests/layers.rs` keeps `actions::writes::like` named by no other part of the engine. Agents' likes count in `mcp_acts`. |
| **Nothing ever marks anything as seen but a reel the app's Reels viewer showed**: stories, highlights, posts (a feed's or a profile's video too), the activity feed, threads, comments, search history, time spent, view counts and the event log stay unmarked. A reel the viewer showed is told as instagram.com tells it: one play report per play start (`/video/unified_cvc/`), and the reels made current since the last page in the feed's next page (`seen_reels`). The command line and MCP have no viewer and send neither. | `crates/snob-core/tests/no_seen.rs` fails on any known spelling of such a call in any `.rs` file, but at each opening's one line in its one file (`OPENINGS`: the list and the report in `web/reels.rs` and `web/play.rs`, the like's names and numbers in `graphql.rs`, and its roots in `allowlist/ops.rs`); `snob_ig::allowlist` refuses every call it does not name. `snob_ig::graphql::Report` has one variant (`Play`, `the_one_report_is_a_reels_play`). A report and a page's list of reels shown are built only from a `snob_ig::model::clips::ServedReel`, which only `snob-ig`'s reader of a clips answer mints (compile-fail doc tests in `model/clips.rs`, `a_story_highlight_or_post_video_cannot_be_reported`), and the engine hands one on only as a `reels::ShownReel`, made only when the viewer makes that reel current (`Feed::make_current`; `every_reel_a_page_names_was_made_current_in_the_viewer`). **The app's own feed calls, its navigation to `/reels/` and its play report are refused under any number, as a write is; snob's go out only armed, from the reels tab** (`the_apps_own_clips_pagination_is_refused_under_its_pinned_number`, `the_apps_own_play_report_is_refused`, `a_cold_reels_document_sends_no_clips_call_of_its_own`). The browser's owner lets a page and a report name only reels snob's own pages served on the reels tab's document, a report from its own reel's address, each play id once (`headless::live::Served`). The tab's guard fails every event but snob's armed play report. A source guard keeps the feed and the report out of the command line, MCP and the engine but `reels/` and `browser/` (`the_feed_and_the_report_are_the_apps_alone`). |
| **The user's own browser is never touched**, its cookie store included. | Login is a window on snob's own profile, a pasted `sessionid`, or `login --remote`, which relays snob's browser; the password reaches snob only as keystrokes relayed there, kept nowhere. Opening a profile in the browser (the terminal list's `w`, the app's "Open in the browser") hands the system's default browser an account's address on instagram.com and nothing else, as any link would, and reads nothing from it; the app refuses any other address (its `platform::system::profile_address` and `opens`, tested). |
| **A human pace, and a hard stop on the first push-back.** Slower is always acceptable; faster is argued for in the code, next to the number. **The desktop app's Reels section and a reel's like are paced by the person alone, as instagram.com's reels are**: they charge no bucket, count in no sitting and wait for nothing, and stop on the first push-back like everything else. | "Talking to Instagram". `Pacer::clear_for_the_person` checks the cancel and the cooldown and charges nothing; `crates/snob-core/tests/persons_pace.rs` finds it paid only in `ask_page`'s arms of the section's asks, the play report and the like, and before each file of a reel (`reels/fetch.rs`, `reels/save.rs`), and finds `LikeReel` and `UnlikeReel` on no path to the write bucket; `a_like_waits_for_no_write_bucket`. |
| **Consent before enumerating someone else's lists**, asked before the account is resolved. | `actions::lists::list`; `crates/snob-cli/tests/consent.rs`. |

The writes claim is stated in five places that move together: the `.deb`
`extended-description` in `crates/snob-cli/Cargo.toml`, the winget locale
manifest `packaging/render.sh` renders from it, `crates/snob-ig/src/lib.rs`,
`README.md`, and `web/src/lib/content.ts`. **`render.sh`'s still says two
writes until the release after 0.9.0** ("Release and packaging").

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
| `snob-engine` | The sole public door for all three fronts (`crates/snob-engine/src/lib.rs`), organized into six blocks plus the isolated Reels section, test sandbox, and hidden test fixtures: **`platform/`** (`system/`: `pipe.rs`, `child.rs`, `detach.rs`, `interrupt.rs`, `parent.rs`, `local_socket.rs`, `power/`, `exe.rs`, `seat.rs`, `env.rs`, `random.rs`, `sync.rs`; `files.rs`; `ffmpeg/` join and reel playback `play.rs`; `log.rs` filter and file logger; `update/`); private **`store/`** (absorbed from former `snob-store`: SQLite `db/` and migrations in `db/sql/`, `paths.rs`, `fs_security.rs`, `secrets.rs`, `registry.rs` `accounts.toml`, `config.rs` `watch.toml`, `automations.rs`, `layout.rs`, `cache.rs`, `disk.rs`, `viewer.rs`, `windows_user.rs`); **`browser/`** (`installed.rs`, `cdp/`, `headless/`, `owner/`); **`runtime/`** (`app.rs` `App` with injected `OpenConfig` and no mutable engine process globals; `host.rs` `Front` with `Progress`, `Ask`, and task-local `Notices` via `with_notices`; `account.rs`, `login.rs` with `failure_of`, `logout.rs`, `viewer.rs`, `cache.rs`, `storage.rs`, `status.rs`, `purge.rs`, `mcp_acts.rs`, `relay/`, `exit.rs`, `sentences.rs`, `facts.rs` with `Viewer`, `Held`, `ConsentInAdvance`, `Provenance`, plus safe value/config/path/secret/TLS/pacing facades); **`actions/`** (`lists/` with consent, cooldown, freshness, walks, estimates `estimate::estimate_for`, retention, crossings and scan `cross.rs` `kept`, `Scanned::tallies`, `people::followed_by`; `profile.rs`; `posts/` `grid.rs`, `comments.rs`, `likers.rs`, `save.rs`, `document.rs`; `stories.rs`; `highlights.rs`; `media/` `story.rs`, `save.rs`; `fetch.rs`; `history.rs` `scans`, `scan_of`, `unfinished_after`; `import.rs` with `dyi-zip`; `writes/` `follow.rs`, `like.rs`); **`reels/`** (the desktop app's isolated Reels feed `feed.rs`, `reel.rs`, `shown.rs`, `fetch.rs`, `played.rs`, `comments.rs`, `save.rs`); **`automation/`** (`watch/` runner, delivery, status, tick, stored, posts, check, preflight, schedule, webhook, wire; `automations/`; `jobs/` with clap-free `line.rs` and `scan.rs`'s `End`); **`sandbox`** (`testing` feature); and `#[doc(hidden)] pub mod fixtures`. | Depend on `clap`, `console`, `indicatif`, `ratatui`, `crossterm`, `dialoguer`, or on `snob-mcp`/`snob-cli`; ask anybody anything itself; decide how anything looks. |
| `snob-mcp` | `snob mcp`: the server over stdio and, with its `http` feature, over HTTP (`http.rs`); domain-split `tools/` (`accounts.rs`, `automations.rs`, `content.rs`, `jobs.rs`, `lists.rs`, `writes.rs`), typed `answer.rs`, `front.rs` (`ServerEnv`, `McpFront`), `key.rs`, `config.rs`, `args.rs`. Calls `snob-engine` **in-process** via `front.rs` for all inline tools and pre-flight checks, spawning child processes only for long background walk jobs (`snob __job start`, `automations::run_now`) and engine-managed `browser-owner`. | Build an Instagram client or open a database directly; depend on `snob-cli`, its tests included (the lines it builds are parsed in `crates/snob-cli/tests/mcp_lines.rs`). |
| `snob-cli` | The `snob` binary and its library: thin CLI/TUI/exporters (`cli.rs`, `main.rs`, `commands/` including `follow.rs` and `like.rs`, `output/`, `report.rs`, `progress.rs`, `front.rs`, `ui/`, and the clap-tied half of jobs `jobs/argv.rs`, `jobs/start.rs`, `jobs/dispatch.rs`), `snob mcp`, and internal detached workers (`__browser-owner`, `__job start|run`, `__update`, `watch once --automation`). Inline-only hidden MCP flags (`--check-ahead`) were removed. Names what it uses of the engine and of the server by their own crates (`snob_engine::`, `snob_mcp::`). | |
| `apps/desktop` | Independent GPUI workspace linking `snob-engine` in-process: `Backend` split into 6 domain sub-traits (`AuthBackend`, `ProfileBackend`, `ScansBackend`, `AutomationsBackend`, `StorageBackend`, `ReelsBackend`) with parallel `engine/` and `scripted/` modules; `Shell` decomposed into GPUI `Entity<T>` section views (`ReelsPage`, `ScanTracker`, `SettingsPage`, `AutomationsPage`, `ProfilePage`, `PeopleList`). | Depend on `snob-store`, `snob-ig`, `rusqlite`, `keyring-core`, `reqwest` in builds, terminal crates, `snob-mcp`, or `snob-cli` (`layers.rs`). |
| `snob-fake-ig` | `testing/fake-ig`: the fake Instagram the tests talk to (`world.rs`; its reels feed, documents, play report, like and comments, `clips.rs`) and a tab on it with no browser (`tab.rs`). Never published. | Depend on anything above `snob-ig`; be named outside `[dev-dependencies]` by any crate (`layers.rs`). |

Inside `snob-cli` and `snob-engine`:

- **A command reaches Instagram and the account's database through an `App`**
  (`App::open` / `App::open_with`, with the front `front::front` makes and
  injected `OpenConfig`), never by building a client or opening a store itself.
  The exceptions say so in their header: `status`, `--dry-run`, `fetch`,
  `update`, `whoami`, `snapshots`, `changes`, `scans`.
- **`actions::lists` returns data and where it came from, never how it looks**;
  the sentences it returns are `runtime::sentences`, plain text, and the
  commands' wording and printing live in `commands` and `report.rs`. Every list
  comes out of `actions::lists::list`, its checks in a fixed order (cooldown,
  `--offline`, consent, cooldown again, counter poll, freshness, walk); it knows
  nothing of delivery. **But a stored scan, `actions::lists::cross::kept`**: the
  newest pair of whole captures of one moment, served as `serve_stored` serves
  a list, sending nothing (`scan --offline`); its sets and their counts under
  each narrowing are `cross::set` and `Scanned::tallies`, never a front's.
- **The engine is handed what it needs from the front**, never reaches for it:
  who watches a walk and who answers the consent question
  (`runtime::host::Front`), where a notice goes (`runtime::host::with_notices`
  per task, and `tell_notices_to` as fallback), what to undo before a forced
  exit (`platform::system::interrupt::before_a_forced_exit`), how a job's stored
  command line reads (`automation::jobs::Check`, the command line's
  `jobs::argv::walk_of`; **a front that runs no job reads one with
  `automation::jobs::line::read`**, the clap-free reader `argv::check` shares
  its flags with, and a test holds the two to one answer), and the binary to
  start for its own processes (`platform::system::exe::start_as`, this binary
  unless told).
- **Every process the engine starts takes `platform::system::exe::globals()` first**
  (the owner, an automation's run, a scan's job): empty but in a test app, where
  they are its sandbox (`exe::start_with`); the command line passes its own
  and sets none. A test build logs each process it starts, which the
  harness's privacy suite holds to the sandbox.
- **The engine's parts stand on each other one way**, held by
  `crates/snob-core/tests/layers.rs`, which reads its sources: `store`,
  `runtime::host`, `runtime::exit` and `runtime::facts` name nothing else in the
  engine; `platform::system` names only `runtime::host` and `store`;
  `platform::files` only `runtime::host`; `platform::ffmpeg` only
  `platform::system`; `platform::log` only `platform::system` and `store`;
  `platform::update` only `platform::files`, `platform::system`,
  `runtime::exit`, `runtime::host` and `store`; `runtime::sentences` only
  `runtime::exit`, `runtime::facts` and `store`; `browser` only
  `platform::system`, `runtime::host`, `runtime::sentences` and `store`;
  `actions::lists` nothing of `automation::watch`, `automation::automations`,
  `actions::posts`, `actions::media` or `actions::profile`; `actions::media` no
  post; `automation::watch` is named by `automation::automations` alone, and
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
  `runtime::sentences::label`, `actions::lists::retention`,
  `actions::media::Bounds` and `runtime::facts` were. **A log line's target is
  its module**: moving one changes what a saved `SNOB_LOG` selects, so it gets
  a row in `platform::log::MOVED_IN_THE_ENGINE`.
- `commands/watch/say.rs` is prose (rewording is free);
  `automation/watch/wire.rs` is protocol (`SENT_SCHEMA = 1`, `PRINTED_SCHEMA = 2`):
  an edit there is an integration change.

## Build, lint, test: what CI runs

Toolchain pinned in `rust-toolchain.toml` (`1.100.0`); bump it together with
`tools/ci/Dockerfile`. `rust-version = "1.95"` is the floor for `cargo install
--git`. Everything that resolves dependencies takes `--locked`.

`.github/workflows/ci.yml` (pushes to `main` and `dev`, every pull request):

```bash
# lint (ubuntu-latest)
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo clippy -p snob-cli --all-targets --no-default-features --locked -- -D warnings
cargo test --doc -p snob-ig --locked   # its compile-fail tests; nextest runs no doc test
bash packaging/render.sh <version> SHA256SUMS   # then git diff --exit-code on Formula, bucket, packaging/winget

# test: ubuntu-latest, ubuntu-24.04-arm, windows-latest, windows-11-arm, macos-latest
# Windows and macOS (Linux never compiles their cfg code):
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run --profile ci --workspace --locked
SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run --profile ci --workspace --all-features --locked
# Linux, against musl, in a session bus with gnome-keyring unlocked, and the
# archive's ffmpeg installed (Windows and macOS install none yet):
SNOB_TEST_REQUIRE_FFMPEG=1 dbus-run-session -- bash -c '
  set -euo pipefail
  echo "" | gnome-keyring-daemon --unlock --components=secrets
  cargo nextest run --profile ci --workspace --locked --target "$(uname -m)-unknown-linux-musl"
  cargo nextest run --profile ci --workspace --all-features --locked --target "$(uname -m)-unknown-linux-musl"'
```

- The render check is skipped while the version is unreleased; **never
  hand-edit `Formula/`, `bucket/` or `packaging/winget/`**.
- Job **build** (pushes only): `cargo build --release --locked --target
  <triple> -p snob-cli` for the five targets, `--version`, a static check of the
  musl binaries, and the `.deb` with `cargo-deb@3.8.0`.
- `supply-chain.yml` (pushes, pull requests, Mondays): `cargo deny check
  advisories sources licenses`, never a bare `cargo deny check` (`bans` is off
  on purpose). Every `ignore` in `deny.toml` says why and when it goes.
- `weekly.yml` (Mondays, manual): `feature-powerset` (`cargo hack check
  --workspace --feature-powerset --no-dev-deps` on Linux and Windows, without
  `--locked`, which refuses the lockfile `--no-dev-deps` prunes),
  `fuzz` (`cargo-fuzz` in `fuzz/` on Linux under pinned nightly), `mutants`
  (`cargo-mutants` with `nextest` on `snob-core` and `snob-ig`, report-only), and
  `coverage` (`cargo-llvm-cov` with `nextest` over `--workspace --all-features
  --locked` on Windows).
- Locally on Windows the lines above run as written; they skip `cfg(unix)`
  code. `bash tools/ci/run.sh` runs the Linux job in Docker; `tools/ci/ci.sh`
  stays in step with `ci.yml`.
- The test lines need `cargo-nextest` (`cargo install --locked
  cargo-nextest@0.9.150`, the version CI pins). Of each pair, the first runs
  snob as it ships and the second adds the `testing` seam and the binary-level
  tests. `cargo xtask affected -- --profile agent` is the quick local loop, and the
  full default profile runs before a pull request (CI keeps running everything).
- **Never export `RUSTFLAGS`**: it replaces `.cargo/config.toml` instead of
  merging, silently dropping `+crt-static` and `/Brepro` on Windows. Add a flag
  to a table there, or to a second config file as `release.yml` does.

## Tests

- Unit tests in `#[cfg(test)] mod tests` at the bottom of the file; integration
  tests in `crates/<crate>/tests/`, fixtures in `tests/common/`. **A test name
  is a sentence stating the property**
  (`only_a_walk_against_a_test_server_skips_the_waits`).
- **No test reaches Instagram; never walk a real account's lists without the
  limiter.** HTTP is mocked with `wiremock` or served by the fake Instagram in
  `testing/fake-ig` (`world.rs`). `IgClient::is_live` decides by address:
  waits are off against a local server and on against instagram.com, and no
  caller can choose otherwise.
- **No test touches the real keyring** (service `snob-ig`): every
  `SecretStore::new(` in test code has `.with_service(` in the same statement
  (`crates/snob-core/tests/keyring.rs` reads the source). Binary-level tests use
  `--sandbox-root`: the file backend, a keyring namespace of its own, and every
  file the run touches under one directory.
- **The `testing` feature** (`snob-cli/testing` -> `snob-engine/testing` ->
  `snob-ig/testing`) is the
  only seam that points snob elsewhere (`--sandbox-root`, `--ig-base-url`,
  `--through-the-browser`, `point_every_client_at`, `SANDBOX_BASE`,
  `with_page`, and `snob_engine::sandbox`, which confines whichever program
  runs the engine to one directory). A release binary has none of it:
  `crates/snob-core/tests/sandbox.rs` fails when a seam name appears without
  `#[cfg(feature = "testing")]` directly above it. `--workspace` alone runs no
  binary-level test; never narrow the CI line with `--test`, which skips the
  bin's own unit tests.
- **A test that starts a job stops it and waits for its lock before its
  `TempDir` drops**, a panic included.
- **Browser tests** skip when no browser starts, fail under
  `SNOB_TEST_REQUIRE_BROWSER=1`, and never run as root. Under nextest each
  test is a process of its own, so they run in parallel (measured on 16 and 4
  cores) and the `ci` profile retries them; `.config/nextest.toml` serializes
  the `keyring` group. Under `cargo test`, give them `--test-threads=1`.
- **Real-ffmpeg tests** (`crates/snob-engine/tests/ffmpeg_play.rs`, a reel
  played from clips made at test time) skip when no ffmpeg is found and fail
  under `SNOB_TEST_REQUIRE_FFMPEG=1`, which CI sets on the runners it installs
  one on (Linux, and `tools/ci/`); on Windows and macOS they skip on purpose
  until a pinned build is installed there. Every other ffmpeg test uses
  `common::fake_ffmpeg`.
- **A test listens on loopback only**: Windows Firewall asks about any
  program listening elsewhere, and a test binary is a new program every
  build. The one test that must hold a wildcard (`snob-mcp`'s `http.rs`)
  runs on CI or with `SNOB_TEST_WILDCARD=1`.
- **Source-reading guards** in `crates/snob-core/tests/`: `no_seen.rs` (with
  its `OPENINGS`, each spelled once in its one file and used, and the story
  seen and every other spelling none will ever let out, `NEVER_OPENED`),
  `keyring.rs`, `sandbox.rs`, `nextest.rs`, `persons_pace.rs`
  (the person's pace, `Pacer::clear_for_the_person`, paid in `ask_page`'s
  arms of the section's asks, the play report and the like alone, and
  before each file of a reel in `reels/fetch.rs` and `reels/save.rs`; a
  reel's like on no path to the write bucket), `layers.rs` (which crate may
  depend on which, from the manifests, that fronts depend only on `snob-engine`
  and `snob-core` and never name `snob-store`, `snob-ig`, `rusqlite`,
  `keyring-core` (`FORBIDDEN_IN_FRONTS`) or `reqwest` in builds
  (`FORBIDDEN_IN_FRONT_BUILDS`), which part of the engine may name
  which, from its sources, that nothing outside `reels/` and `browser/`
  names the feed or the play report, and that `apps/desktop/src` names no
  crossing or filter of its own), and `language.rs`, which scans
  `rs sql md toml yml yaml sh ps1 rb json` (this file too) for Spanish (escape
  `i18n-allow`), British spelling (`spelling-allow`), runs of spaces in a
  sentence in `.rs` (`layout-allow`), and a `snob ...` command to type back
  containing an at sign (no escape). `.agents/` and `pnpm-lock.yaml` are
  skipped. `no_seen.rs` has one escape: a test that a seen call is refused
  may build its spelling from pieces, said so beside it, in test code only.
- **Property tests** (`proptest`, in each parser's `mod tests`): a parser fed
  by a person, a browser or Instagram is checked never to panic on any input
  (the release profile aborts), with the rules its documentation states. A new
  parser of outside input gets one.
- **Contract snapshots** (`insta`, `.snap` files in `snapshots/` beside the
  test): one fully populated value of each main JSON shape a person, a
  script, an agent or a webhook reads: an account, a post, its comments,
  replies and likers, a grid, stories, a profile, `status`, the webhook's
  payload, an MCP list page, the error object, the stored scans (`scans`)
  and a like (`a_like_serializes_to_the_contract_shape`).
  Not pinned yet: `snapshots`,
  `changes`, `account list`, `watch status`, `watch automations` (its runs'
  `found`, `automations::said`), `highlights`, `update`, the
  monitor's printed report (`PRINTED_SCHEMA`) and `status`'s `update` key. A changed `.snap` is a
  contract change ("Output contract"): regenerate with `INSTA_UPDATE=always`
  only on purpose, and read its diff. CI fails on a mismatch.
- **Weekly deep checks** (`.github/workflows/weekly.yml`): `fuzz/` holds the
  standalone `cargo-fuzz` workspace for outside-input parsers, built without
  `testing` under a pinned nightly (`cargo +nightly-2026-11-01 fuzz run
  <target>` on Linux/macOS); `cargo mutants --test-tool=nextest -p snob-core
  -p snob-ig` measures suite sensitivity in the pure crates (report-only, so
  surviving equivalents do not fail CI); `cargo llvm-cov nextest --workspace
  --all-features --locked` measures coverage locally or exports LCOV.
- Migrations: the `validate()` tests run the whole chain of both databases.
- Hand-run: `cargo test -p snob-cli --features testing --test headless
  serve_the_fake_world -- --ignored --nocapture` serves the fake Instagram for
  `SNOB_TEST_SERVE_SECS` (`serve_the_website_world` is what
  `web/video/record.sh` records); `cargo test -p snob-fake-ig --test drift --
  --ignored --nocapture` compares `World` answers against `SNOB_CAPTURES` (or
  `tools/capture/out`); `tools/parity/tui.sh` diffs two builds' views in tmux.

## Talking to Instagram

Every number is in code with its source beside it; change one only with a
documented reason in the same place.

### Transport

- **By default every request leaves from a tab on instagram.com** in the
  headless browser, sent with `fetch()`: handshake, HTTP/2, cookies, client
  hints and `Referer` are the browser's (`browser::headless`,
  `snob_ig::client::page`). `SNOB_NO_BROWSER=1` sends with `reqwest`, and
  Instagram can tell.
- **The engine hands itself its browsers** (`browser::owner::ensure`, at
  `App::open` and a login's check), so a program running it, the desktop app
  included, has nothing to remember; **a client pointed at Instagram without
  a page refuses to send** unless `SNOB_NO_BROWSER` chose that
  (`IgError::NoBrowser`, `client/transport.rs`).
- One browser per account, run by the owner process (`browser::owner`, hidden
  `__browser-owner`), closed `headless::IDLE` (5 min) after its last request;
  a browser that shows no tab within `launch::TAB_WAIT` (5 s) is started once
  more, and the owner's log says why a start failed. `SNOB_NO_OWNER=1` makes
  a command run its own. Nothing that spends no network starts a browser.
- **The Reels section and a reel's like go from a second tab** of the
  account's browser (`Tab::Reels`, `launch::open_reels_tab`), dressed and
  guarded as the account's tab is, and closed with the browser; a call
  carries its tab, and both send through one `Live`, a request at a time.
  **The section enters as a person clicks in** (`live::Entered`): the
  feed's container from a fresh `/`, the recorded navigation to `/reels/`,
  then the tab's own `pushState` to `/reels/<code>/` of the reel current,
  the one address a page, a play report, a comment call or the feed's like
  is sent from, under the clips route (`graphql::CLIPS_ROUTE`). A visit is
  the life of that document: one whose app calls are no longer kept is
  refused at once and the feed starts a new visit. A like by link loads the
  reel's own document, `/reels/<code>/`, in the same tab, which ends any
  visit of the feed there. **Neither has a path without a browser**:
  under `SNOB_NO_BROWSER` the like refuses with nothing sent.
- **Every browser snob starts cannot resolve Instagram's realtime hosts**,
  the login window included: `edge-chat` and `gateway.instagram.com`, whose
  sockets the guard cannot see (`cdp::REALTIME_HOSTS`, one
  `--host-resolver-rules` switch). The login window has no guard; it is
  asked for the session every 250 ms (`cdp::POLL_INTERVAL`, sending
  nothing) and closed once it is set.
- REST reads take one path on both transports, `IgClient::rest_read`
  (`client/ask.rs`).
- The API client follows no redirect; the transport follows them itself, pays
  for every hop, and never leaves instagram.com.

### Allowlist

- **Every call snob may send is a value in `snob_ig::allowlist`**; call sites
  pass those values, never a path or a name.
- **The account's tab never leaves the site**: a request or a call naming
  another origin is refused before any browser starts (`headless/site.rs`,
  against `snob_ig::client::site`).
- **The tab's guard** (`headless::guard`) pauses every request the page makes
  and every document: GETs go on, a POST only if `allowlist::refused` lets it,
  and the app's call after each signed-in document to
  `/api/v1/web/fxcal/ig_sso_users/` only with its form (`fb_dtsg`, then the
  `jazoest` of that token: `guard::claim_form`), whose answer alone hands out
  `X-IG-WWW-Claim`. The view count, the event log and the Facebook sync always
  fail, **but snob's own play report, as it was armed, from the reels tab**,
  and so do a request whose address cannot be read and **one paused
  on its way off Instagram and its CDN, whatever its method**
  (`guard::off_the_site`); the ad-conversion pixels' hosts are paused by
  address (`guard::PIXELS`), so their scripts and pictures fail too.
- **A follow, an unfollow or a reel's like goes out only as snob's own
  write**: armed just before it is fetched (`guard::Armed`), with its tab
  and frame, spent by the first POST from that frame matching it exactly;
  every other write, the app's under any `doc_id`, fails
  (`allowlist::refused_app`). A like goes from the reels tab alone, its
  variables rebuilt and compared whole (`allowlist::like_variables_hold`).
- **The Reels section's calls are held as writes are**
  (`Operation::armed_only`, `allowlist::a_held_call`): the feed's container
  and pages (`ClipsHome`, `ClipsHomePage`), the navigation to `/reels/`, a
  reel's four comment calls and the play report go out only as snob's own,
  armed per request from the reels tab, and **the app's own are refused
  under any number, from either tab**, in a POST's form and in a GET's
  query (`held_in_a_get`), so a cold reels document, whose app pages the
  feed by itself, sends nothing of it. None is vouched for: each goes under
  its pinned number. Their variables are held to their recorded shapes
  (`clips_variables_hold`, with `comments_variables_hold` rebuilt and
  compared whole; the play report's 24-field form, `play_report`, and its
  `d` rebuilt and compared whole, `play_holds`); a reel's own document (`/reels/<code>/`) is
  the reels tab's alone (`allowlist::document_of`). **The browser's owner
  holds them to what snob's own pages served on the reels tab's document**
  (`headless::live::Served`): a page, a play report, a comment call or the
  feed's like names only a reel served there, from that reel's address; a
  play id is reported once; a thread is read only under a comment, and a
  next page of comments only after a cursor, that snob's own pages of
  comments handed out there.
- A read's `doc_id` is pinned and follows the app when it moves
  (`allowlist::vouched`); a write's starts from a captured seed
  (`Mutation::seed_doc_id`) and is looked for in the page's JavaScript when
  refused. **The grid's next page, the profile's tabs, the story and
  highlight viewers and a post's likers are never vouched for**: the app
  sends them only on a click, so they go out under their pinned numbers alone
  (`Operation::doc_id`).
- A post's likers are the likers dialog's query (`Operation::PostLikers`),
  from the post's page, whose answer names no count: the count is the
  post's. The REST likers go out without a browser, and once in its place
  where the query's answer says it is not served
  (`IgError::query_not_served`, never a push-back, a challenge or a dead
  session).
- A post is opened as the app opens one: its first page of comments, then
  its info (`posts::open`, `posts::open_link`). A tab's post read for a save
  (`posts::filled`) and a link's likers (`posts::fetch_link`) send its info
  alone, which the app never does, rather than a page of comments nothing
  reads.
- A story is read as the app reads a ring clicked: through the gallery over
  the home tray's whole leading run of reels not seen, opened at the
  account, when the account is anywhere in that run, else through the
  standalone viewer (`snob_ig::client::read`'s `stories`,
  `model::web::tray_ids`). A viewer's first window holds up to two reels
  before the one asked for and three from it, and is read for that one by
  its id; one that holds other reels but not it is an error, never nothing
  up (`client/ask.rs`'s `in_the_window`).
- Cursors and pages go out only in the shapes Instagram hands out (comments,
  a profile's tabs, threads of replies, the reels feed and a reel's
  comments: `allowlist/` has each), handed back as they came. The Reels
  section reads a thread's first page of replies alone: its next page's
  shape was never recorded ("Open questions").

### Headers

Every value is the page's, or computed from the User-Agent of the browser
actually installed; what cannot be computed is left out (`client_hints.rs`,
`client/headers.rs`). An absent header is honest, an invented one is not. TLS
handshake, HTTP/2 settings and header order are never imitated.
`X-IG-Max-Touch-Points` is the one the app's own calls on the document carry,
else the tab's `navigator.maxTouchPoints` (`PageValues::touch_points`), and
is left out without a browser.

### Pace

| What | Value | Where |
|---|---|---|
| Accounts asked for per list page | 12 (the app's) | `pace::ACCOUNTS_PER_PAGE` |
| Between pages of one action | 1 to 3 s | `STEP_MS` |
| Between pages of comments, and threads of replies | 2 to 5 s | `COMMENT_STEP_MS` |
| Before a list | 1.5 to 4 s | `DWELL_MS` |
| A sitting, and the rest after it | 40 pages; 5 to 15 min | `PAGES_PER_SITTING`, `SITTING_PAUSE_MS` |
| Most pages of one walk | 2,000 | `pager::HARD_PAGE_CAP` |
| Comment pages and reply threads of one post read | 20 and 10 | `posts::MOST_COMMENT_PAGES`, `MOST_THREADS` |
| Slow answers | a wait lasts at least twice the median of the latest 5 healthy answers of 10 min (3 needed), at most 60 s | `SLOW_*`, `budget::SlowRule` |

- **The sitting outlives the process** (table `sitting`, `budget::Sitting`): the
  page that fills one draws the rest, and the next page any walk of the account
  reads, in any process, waits it out. Grid, tab, comment and reply pages count
  in it (`IgClient::count_in_the_sitting`).
- **Slow answers lengthen waits, never shorten them** (`Pacer::slowed`). Load
  headers are recorded in `answers` and never acted on.
- `--max-wait` refuses a wait for the budget before anything is charged; it
  never cuts a sitting's rest.

The persistent budget under the pace (GCRA, `store/db/rate_budget.rs`):

| Bucket | Allows | Where |
|---|---|---|
| Pace | one request per 3.83 s sustained, a burst of 20 | `PACE_EMISSION_MS`, `PACE_BURST_MS` |
| Daily | about 2,000 requests | `DAILY_EMISSION_MS` |
| Follows and unfollows, on top of both | 3 in a row, then one per 15 min; 99 in 24 h | `WRITE_EMISSION_MS`, `WRITES_IN_A_DAY` |
| Accounts read off lists | 2,000 in any 24 h; 1,000 for a week after a push-back | `budget::accounts_per_day` |

`--same-day` reads past the day's accounts on purpose; an agent gets it only
on a yes, asked even for the account's own lists (`tools/lists.rs`'s `same_day`).

**The Reels section and a reel's like are paced by the person alone**, as
instagram.com's reels are. `Pacer::clear_for_the_person` checks the cancel
and the cooldown and nothing else: no bucket is charged, nothing counts in
the sitting or the day's accounts, and nothing waits, a sitting's rest a
walk began included. `IgClient::ask_page` pays with it the section's asks
(`Ask::Reels`: the container, a page, the navigation, a reel's info, its
comments), the play report (`Ask::Played`) and the like and its undo
(`Ask::Write` of `LikeReel` and `UnlikeReel`), **which pay no write
bucket**; `reels::fetch` and `reels::save` call it before each file from
the CDN, which has no pacer. A page of the feed is asked when at most two
loaded reels follow the current one (`feed::LEFT_WHEN_ASKED`), a page of
comments as the panel nears its end (`comments::LEFT_WHEN_ASKED`), one in
flight at a time, with no cap of snob's: `COMMENT_STEP_MS` and
`posts::MOST_COMMENT_PAGES` are a post's. **Their answers are not timed**
(`ask_page`'s `timed`): they neither lengthen nor shorten the slow-answer
rule, and `snob status --answers` does not show them. Lists, the monitor and
automations keep their pace and budgets, and nothing of the section is
charged to them. A like by link's read of the reel's document is an
ordinary read, paid as any. A cooldown stops all of it.

### Push-back and retries

**The first push-back stops the run and starts a cooldown**, during which
nothing is sent, not even the counter poll; stored lists are served with a
dated warning.

| Answer | Cooldown |
|---|---|
| Throttle (`RateLimited`) | 2 h, `RATE_LIMIT_COOLDOWN` |
| Action block (`FeedbackRequired`) | 12 h, `ACTION_BLOCK_COOLDOWN` |
| Challenge or checkpoint | 30 min, `CHALLENGE_COOLDOWN` |
| Push-backs on two different accounts less than an hour apart | every account, until the later cooldown ends (`budget::common_brake`, `shared.db`) |

The durations are pinned by `the_cooldowns_are_the_documented_ones`. The app's
own calls in the tab are listened to for push-back too (`headless/listen.rs`).
**A push-back on any call of the Reels section** (a page of the feed, its
navigation, a play report, a page of comments) **or on a like starts the
cooldown and stops the section**: the feed and its comments send nothing
more, the files of a reel included, each waiting on the person's pace.
A play report's push-back inside a 200 (a Comet error, `model/comet.rs`)
is classified as any answer is.

**Retries.** `IgError::reaction` is the single authority; never write a retry
loop of your own against Instagram.

- A list page that failed on the network or drew a 5xx is retried by
  `pager::fetch_page`, `Pace::network_retries` times (3; 2 for another
  account's lists) after a doubling backoff (from 2 s; 3 s).
- A walk that finds the machine slept reloads and waits for the network
  (`RECONNECT_WAITS_SECS`).
- A write refused in a way that says it did not happen is sent once more under a
  rediscovered `doc_id`; one that may have happened (5xx, redirect, unreadable
  200) never is. A like by link looks for it in its reel's document's
  bundles; a like from the app's feed has none to look in (`like::send`)
  and is not sent again.
- A page of the feed, a page of comments and a play report are never sent
  again: a page refused because its document was let go of starts a new
  visit instead.
- A post's likers are asked once by the REST read in the dialog's place, and
  only where the dialog's query was not served
  (`IgError::query_not_served`); never after a push-back, a challenge or a
  dead session.
- **A push-back, a challenge, a dead session: never.**

`SNOB_IGNORE_COOLDOWN` exists so a bug of ours cannot lock anyone out; it stays
out of the help and out of an MCP child's environment.

### Consent

- **Walking another account's lists asks first, before resolving it.** No
  terminal and no `-y` is exit 130, `consent_required`, nothing spent; a no is
  `declined`.
- `likers` asks too, for every post, the viewer's own included. Its answer
  (about a hundred accounts) is charged to the day's accounts, and a day with
  fewer than `posts::LIKERS_AT_MOST` (150) left is refused before asking.
- `stories`, `highlights`, `posts`, `post` and `profile` do not ask: consent
  covers somebody's followers and following, and `profile` walks only the
  viewer's own following.
- `watch once` has no `-y`: the monitor's consent is `watch.toml`. An entry with
  `lists = false` reads posts only and needs none. An automation's is the yes
  stored with its action (`Account::consent`), and one that walks another
  account's lists without it is not finished (`Problem::NoConsent`).

### The write regime

Three writes, and `client/write.rs` is the only file that sends one.

**Follow and unfollow.** `snob_engine::actions::writes::follow` performs them;
`commands/follow.rs` asks, unless it was already told yes, and
prints. One account per invocation and no flag that batches; asked before the
request (`-y` answers in advance, and `snob mcp` asks in its own confirmation
and then runs with that yes, so the engine does not ask again);
paid from the write bucket on top of the read buckets; refused without a CSRF
token; sends `Origin`; follows no redirect; and **once in flight it is not
abandoned on Ctrl+C**, the one exception to "Ctrl+C cancels at once". A front
that links the engine calls the same function, `follow::run`, or its three
steps (`refuse_ahead`, `profile_of`, `write`) when it keeps something between
the lookup and the write, as the command line names an agent's act by its pk;
one that has already asked passes that yes and is not asked again. The app
offers neither ("Desktop app").

**A reel's like and its undo.** `snob_engine::actions::writes::like` performs them;
`commands/like.rs` (`snob like`, `snob unlike`) asks unless told yes,
records an agent's act and prints. One reel per invocation, by its link or
its code, and no flag that batches. **A reel alone**: the web's like is one
mutation for a post and a reel, so a link that cannot be a reel's (`/p/`,
`/tv/`, a story's, another site's, a malformed code) is refused before
anything is read (`like::refuse_ahead`, which `snob mcp` also runs in-process
before asking), and an
item whose `product_type` is not `clips` after its page is read and before
the like is armed (`like::is_a_reel`, reason `not_a_reel`). **The reel's
page is read first**: the reels tab loads `/reels/<code>/` and takes the
item and its token from the document's preloader (`like::reel_by_link`,
one ordinary read); a like that would change nothing is answered from it
with nothing more sent, and only then is the question asked (`-y` answers
in advance; `snob mcp` asks in its own confirmation). The like goes from
that document (`IgClient::like_from_the_page`): **browser only**
(`SNOB_NO_BROWSER` refuses it, nothing sent); refused without a CSRF token;
armed in the guard for that one reel; sends `Origin`; follows no redirect;
**paid as the person's pace, no write bucket, refused in a cooldown**; and
not abandoned on Ctrl+C. A like reaches no stored list (`own_writes` holds
follows alone).

**In the app a press is the yes, and pressing again takes it back**
(`like::Heart`, ready for the Reels screen): at most one like in flight;
presses meanwhile change only the state wanted, and one more goes when it
answers only if that still differs from what Instagram said; an answer that
leaves the reel as it was sends nothing more; a press refused before it was
sent (a cooldown, no CSRF token) frees the heart. `like::send` sends it on a
task of its own, so **leaving the screen does not abandon it**.

### Identity is the pk

- **An account is its numeric `pk`, never its username.** `snob_core::Pk` has
  no `Deref`, no arithmetic and no `ToSql`/`FromSql`; SQLite goes through
  `store::db::pk_to_sql`/`pk_from_sql`. Crossings are by pk; a test asserts
  unfollowers + friends = following and fans + friends = followers.
- A name that cannot be a username (`model::possible_username`: 1 to 30 of
  `[A-Za-z0-9._]`, one leading at sign dropped, never `.` or `..`) is refused by
  clap, exit 2, before anything is asked or spent.

### Stored lists

- A list's counter is polled before any walk (`actions::lists::freshness`); nothing
  moved, nothing walked.
- Each walked page commits in its own transaction: stopping is saving.
- **The account's own writes reach its stored lists**: its following gains
  and loses the accounts it followed and unfollowed through snob (a follow
  that became a request follows nobody), said as such
  (`own_writes::apply`), and a row of any list, walked now or stored (a
  list, `scan`'s `followed_by`, an agent's page, the app), that a write
  made after the page that read it names stands as the write left it, a
  request as requested (`own_writes::stand`, by the page's time in
  `snapshot_pages`, so a write made while a walk ran or before its resume
  reaches the rows read before it); never passed off as a walk. History
  (`snapshots`, `changes`) and the monitor, its webhook included, show
  captures as they were.
- **How a row stands with the viewer is the walk's** (`you_follow`,
  `you_requested`, `snapshot_members.standing`): from the `show_many` the
  browser sends after each page, absent without a browser, before the app
  sent its token, where `show_many` did not answer for the row (passed
  over, the row left out or half answered), or on a list stored before; a
  crossing's rows carry their base list's. "Friend" is said only of a row
  of the viewer's own followers that it follows (the app's mark, the
  `snob_list` description); the command line says "you follow them" or
  "you requested".
- `no-pfp` is Instagram's flag where a list row carried it
  (`has_anonymous_profile_picture`, kept as `users.pfp_anonymous`, which a
  new address without it clears), else the file its address names
  (`filters::no_pfp`, `is_default_avatar`): a list stored before migration
  023, or an answer with no flag; a profile read through the browser, whose
  answer carries no flag, is told by its address (`GraphUser::into_profile`).
- **A stored scan is a pair, not two lists**: the newest pair of whole
  captures of one moment (`actions::lists::cross::kept`,
  `store::db::snapshots::pairs`, `actions::lists::cooldown::same_moment`), so a
  list read alone after a scan leaves it as it was, dated; what moved of it
  (`actions::history::scans`, `snob scans`, Home) is
  between two such pairs, captures as they were. **Two lists a scan or a
  crossing read as one moment are a pair however far apart their captures
  were taken** (`cross`'s `record`, table `scan_pairs`), when that run
  walked each or found its counter unchanged, dated by that run
  (`Pair::at`, `crossed_at` in `snob scans`): a scan that walks nothing is
  stored as the scan it showed, and a crossing served from storage crosses
  such a pair.
- **Old captures are swept by one rule** (`store::db::snapshots::prune`), after a
  walk that finished whole, the monitor's or not: whole captures older than 30
  days go, except the one each `watch_marks` row points at, each list's two
  newest whole captures (the pair `snob changes` compares by default), and every
  unfinished one.

### A run nobody is left to want stops

A process a program drives (a pipe or socket on standard input or output)
watches its parent and stops, as on `SIGTERM`, when it goes (`platform/system/parent.rs`). Not
at a terminal, into a file, under `nohup` or `setsid`, under pid 1, or in the
processes snob detaches. `SNOB_NO_PARENT_WATCH` turns it off, out of the help.

### The monitor's posts

`automation::watch::posts`: an entry with `[account.posts]` has its profile and one
page of its grid read after its lists (up to `posts::UNTIL_PAGES`, 3, while
nothing seen before turns up), from the browser only. **At most once an hour per
account** (`READ_AT_MOST_EVERY`), nothing in a cooldown, no retry. Files go to
`save_to`, bounded per account and run (`commands/watch/posts.rs`: 1 GiB, no
file started after ten minutes).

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
- **The MCP key** (`snob-mcp`, `key.rs`): `snob_mcp_` and 43 base64url
  characters, nothing else accepted. Keyring only, whatever `--no-keyring`
  says; where there is none, `SNOB_MCP_KEY` in the server's environment, which
  wins wherever it is set. Clients read theirs from `SNOB_MCP_TOKEN`. Printed
  only to a terminal unless `--print`, otherwise named by a 12-digit
  fingerprint. Neither variable reaches a child (`automation::jobs::NEVER_INHERITED`).
- The webhook's token and signing key live in the keyring, never in
  `watch.toml`, and stay `Secret` until the request is made
  (`automation::watch::webhook::Webhook`).

### Network clients

`reqwest` is configured only in `snob_ig::http`. **No cookie jar**: the
`cookies` feature is off workspace-wide, so `.cookie_store(true)` does not
compile; the session is an explicit header on the one client meant to carry it.

| Client | Rules |
|---|---|
| Instagram API | carries the session; redirects followed by the transport, inside instagram.com |
| CDN (`client/cdn.rs`, `http::plain`) | HTTPS, CDN hosts only, never instagram.com; no credential argument exists |
| Webhook (`automation/watch/webhook.rs`, `http::plain`) | no redirect; `User-Agent: snob/<version>`; `http://` only to private networks; `X-Snob-Signature: sha256=<hex>` over the exact bytes; retried, since it is the user's server |
| Updater (`platform/update/github.rs`, `http::plain_download`) | HTTPS to GitHub's release hosts only, every redirect held to them |

- A webhook body is `format` under `[webhook]` or `--webhook-format`
  (`automation::watch::wire::outgoing`): snob's JSON, or the summary alone for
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
  `ssh -L` cannot forward one (`runtime::relay::can_be_forwarded`).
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
  and as data, `automations::said`, and a sign of life every 20 s while it goes,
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
  session, which sends nothing (`snob_engine::runtime::viewer::look_again`). **Asked
  for once only: right after the app's login**, the account's own profile
  (`snob_engine::runtime::viewer::read_after_login`, one request), which fills the
  card and the cache with its counters and downloads its small and largest
  pictures, so the welcome, the menu and its own page draw at once. The
  picture (the cache's `pictures/<pk>.jpg`) is one download from the CDN
  when its address changes (`snob_engine::runtime::viewer::picture`). The app draws
  the kept one at once, and a new one comes in once read. Both go on a
  sign-out.
- **The views' cache** (`accounts/<pk>/cache/`, `store::cache`,
  `runtime::cache`): what the account was last shown of each account,
  by pk (`profiles/<pk>.json`: names, bio, counts, how the two stand), its
  highlights (`trays/<pk>.json`) and the first page of each of its tabs
  (`grids/<pk>-<tab>.json`), the small pictures it was shown
  (`pictures/<pk>.jpg`), and the other pictures a view drew
  (`cache::Drawing`: an account's largest, a highlight's cover, a post's
  thumbnail), so a view shows the last known values at once while its
  usual requests run. **It adds no request, and spares none but a
  picture already kept**, which is not downloaded again: a post's
  thumbnail, which never changes (`Keeper::fetch_thumb`), and the small
  and the largest picture the app draws of an account (the app's
  `ProfileBackend::profile`, `pictures` and `full_picture`), so a changed one is
  shown once the kept one is swept; a highlight's cover is downloaded
  again, as it can change. Without a browser (`SNOB_NO_BROWSER`) a kept
  largest picture also spares the by-id request that names its address.
  It is filled only where an answer already arrives (`App::profile_named`,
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
- **What is kept, measured** (`snob_engine::runtime::storage::measure`): by kind
  (databases, cache, browser profiles, jobs, logs, update, scratch, other)
  and per account, **from metadata only**, no database opened.
  `storage::clear_cache` removes the cache and nothing else: never a
  session, a stored list or capture, `watch.toml`, `accounts.toml`, a job or
  its result, a log, a browser profile (each holds a session) or a
  downloaded update. The disk it is all on is asked its size and free room
  (`runtime::disk::volume`).
- **Forgetting an account's history** (`snob_engine::runtime::storage::forget_history`)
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

### Signing out

`logout`, `purge` and an agent's `snob_logout`:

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
  refused by every command at its start (`runtime::sentences::SIGNED_OUT_HERE`).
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

## The MCP server

`snob mcp` (`crates/snob-mcp`, feature `mcp` of `snob-cli`; `rmcp` pinned
exactly): a stdio
server an agent's client starts, or with `--listen` (feature `mcp-http`) the
same over HTTP on loopback (`snob-mcp`'s feature `http`), behind the MCP key. `snob mcp config <client>`
prints a client's snippet and never writes it.

### In-process calls and background jobs

- **Reads, writes, pre-flight checks, automation listing/starting, job
  status/canceling, and stored lookups run in-process against `snob-engine`**
  via `front.rs` (`ServerEnv`, `McpFront` with task-local notices via
  `runtime::host::with_notices`), under the same rules, pacing, and
  `spend.lock` (`OpenConfig`) as the terminal (`tools/`, `answer.rs`).
- **Child processes are spawned only for long background walks and
  engine-managed workers**: `snob_list` and `snob_scan` when walking spawn
  `snob __job start` (`child.rs`), `snob_automation_run` calls
  `automations::run_now` (spawning `snob watch once --automation`), and the
  engine manages `browser-owner` (`__browser-owner`) lazily.
- Background walk jobs (`child::Launch`) get the server's globals,
  `--max-wait` (5 min, `snob_mcp::MAX_WAIT`, when the server has none; an
  hour, `JOB_MAX_WAIT`, for a job's walk), `--stop-when-stdin-closes`, and
  `--spend-alone`, which takes `accounts/<pk>/spend.lock` before any request
  (held: `busy`); inline calls take the same `spend.lock` in-process via
  `OpenConfig`.
- **A child job runs in its own process group** (`child::Launch`): closing its
  input is its stop, and it is killed only after `child::GRACE`.
- Arguments are checked, never passed through, and a refusal says back at most
  40 characters of what it refused (`tools::echoed`). A tool not offered is
  JSON-RPC -32602. Everything handed back goes through `printable` and is
  typed/bounded (`answer.rs`); a child job's output is read up to
  `MOST_OUTPUT` / `MOST_SAID`, and past that the child is stopped and the call
  fails.

### Tools

Inline tools execute directly on `snob-engine` (matching the command line's
engine actions); walking `snob_list` / `snob_scan` calls run `snob __job
start`, and `snob_automation_run` starts `snob watch once --automation`.

| Tool | Matches | Asks a yes | Offered |
|---|---|---|---|
| `snob_status` | `status` | no | always |
| `snob_list` | a list or crossing, filtered by `--hide`/`--only` (`verified`, `private`, `no-pfp`), with `--max-age` (a minute to a year, only in mode `auto`); a walk runs as a job (all three are the job's allowed flags too) | another account's lists | always |
| `snob_scan` | `scan`: the five counts of both lists and `followed_by` (cut to one answer, `answer::bounded_scan`), filtered by `hide`/`only` (`verified`, `private`, `no-pfp`); a walk runs as a job, `dry_run` and `stored` inline (`stored` is the stored scan, `actions::lists::cross::kept`) | another account's lists | always |
| `snob_whoami` | `whoami --json`, `--offline` sends nothing; a dead session is an answer (exit 3, 4, 5 too), `storage_path` left out | no | always |
| `snob_job`, `snob_jobs`, `snob_job_cancel` | job status, listing, and cancel (`jobs::show_doc`, `list_jobs`, `cancel_doc` in-process) | no | always |
| `snob_profile` | `profile`, inline | no | always |
| `snob_posts` | a grid or tab, at most 3 pages | no | always |
| `snob_post` | a post, its comments and replies | no | always |
| `snob_post_likers` | `likers` | yes | always |
| `snob_stories`, `snob_highlights` | `stories`, `highlights` | no | always |
| `snob_pfp` | `pfp --json --embed`, and saved into `--downloads-dir` with `save` | no | always (`save` with `--downloads-dir`) |
| `snob_snapshots`, `snob_changes` | stored captures; nothing sent | no | always |
| `snob_scans` | `scans --format json`: each stored scan, own account first, its counts with own writes standing and what moved since the scan before, paged as the captures are; nothing sent | no | always |
| `snob_post_download` | `post --download` into `--downloads-dir` | no (the client's prompt) | with `--downloads-dir` |
| `snob_fetch` | `fetch <url> --into=<downloads dir> --json`: one file from the CDN, never over one there | no | with `--downloads-dir` |
| `snob_stories_download`, `snob_highlights_download` | `stories -d`, `highlights <n> -d`, with `--json`, into `--downloads-dir`; a story's videos with `quality` (`compat` unless asked) | no | with `--downloads-dir` |
| `snob_follow`, `snob_unfollow` | `follow`, `unfollow` | yes | with `--allow-writes` |
| `snob_like`, `snob_unlike` | `like`, `unlike` of a reel named by its link or code (`reel`), inline; a post refused, its link before anything is read | yes | with `--allow-writes` |
| `snob_logout` | `logout --only=<name>` | yes, naming the account | always |
| `snob_accounts` | `account list --json` | no | with `--any-account` |
| `snob_account_use`, `snob_logout_all`, `snob_purge` | `account use <name>`, `logout --all`, `purge --yes` (one account's as its `--account`); none takes `as_account` | yes (`About::Accounts`) | with `--any-account` |
| `snob_automations` | `watch automations --json`: each automation, its schedules as `watch.toml` writes them, its problems, its next run and newest runs (whether each is still running, what it found as data); nothing sent | no | always |
| `snob_automation_run` | `watch start <id> --json`: a run started now (`automations::run_now`), apart from the call, which reads what the automation's steps lead to | yes (`About::Automation`) | always |

`snob_list` and `snob_scan` take `same_day` (`--same-day`), always on a yes.

**Never offered**: `login`, `import dyi`, `update`, setting up or changing an
automation, and **a path or file name as an argument** ("One engine, every
front" says why). The list depends on the server's flags alone.

### The yes

- **Asked in a form the client shows**; for a client with none, the call answers
  `status: "confirmation_required"` with a question and a `confirmation` token
  the agent hands back on a yes. A no, dismissal or timeout in a form is never a
  reason to ask in the chat.
- `--confirm-in-chat none|lists|all` (`all` on stdio, `lists` with `--listen`)
  limits **the chat route only**; signing out, changing the accounts here and
  starting an automation's run go through the chat only under `all`.
- **The yes comes from the client, not provably from the person**, so the gate
  on a write is the client's own prompt: keep the writes on "ask". **The
  question is snob's words and the validated username or reel code only**
  (`tools::Question`; a like's is `actions::writes::like::question`), never
  text another person wrote, a reel's author or caption included.
- **A yes counts once, for the command it was given for** (`seal.rs`): an HMAC
  ticket over its kind, a nonce, a deadline (10 min) and the command with its
  account (`Plan::binding`); a nonce is spent once (4,096 kept, full refuses).
  Bound to the MCP session where a request has one; a stateless HTTP call has
  none.
- **What can be refused for nothing is refused before asking**
  (`Server::refused_ahead`), **in-process**, via `tools::refused_ahead`
  (which delegates to `runtime::mcp_acts::check_ahead` and list/content
  pre-flight checks), sending nothing.
- **Every act on a yes is recorded** in `mcp_acts` before its first request.
  Agents' writes (follows, unfollows, likes and their undoing) past
  `--max-writes-per-day` are refused with nothing sent (exit 1, `mcp_write_cap`, `retry_at`); attempts count, and what a
  person types is neither recorded nor counted.

### Limits

| Limit | Value | Where |
|---|---|---|
| Calls at once; of them reaching Instagram; writes | 4; 1; 1 | `limits.rs` |
| Calls a minute | 60 | `limits.rs` |
| A list page | 200 accounts, 30,000 bytes | `answer::PAGE`, `PAGE_BYTES` |
| Lists held for later pages | 4, 30 min, 16 MiB | `pages.rs` |
| A child's output; its messages | 64 MiB; 4 MiB | `child::MOST_OUTPUT`, `MOST_SAID` |
| A job's wait in a call | 20 s default, at most 50; a task's 5 s | `tools::WAIT_SECONDS`, `MOST_WAIT_SECONDS`, `tasks::WAIT_SECONDS` |
| Posts named in `until` | 24 | `tools::MOST_UNTIL` |
| One download call | 1 GiB or 2 min, then no new file | `tools::SAVE_AT_MOST`, `SAVE_WITHIN` |
| Items named in a post's download; in a tray's | 20; 100 | `tools::MOST_ITEMS`, `MOST_TRAY_ITEMS` |
| Small pictures | 512 KiB each, 4 MiB a listing | `actions::media::MAX_SMALL_PICTURE`, `MOST_SMALL_PICTURES` |
| Agents' writes on an account | 10 in any 24 h by default, at most 99 | `mcp_acts::WRITES_A_DAY`, `MOST_WRITES_A_DAY` |

Permits are **taken before anything is asked and never queued**: past a limit a
call answers `busy` at once. A page handed back from a list the server holds
runs nothing, takes no permit and is not counted.

### Lists, jobs and posts

- **A list comes back a page at a time** (`{total, count, offset, items,
  next_offset}`, without `pfp_url`), and **a page past the first never walks**.
  The server applies `limit`. **A list is never handed back as more than it
  is**: `served` says where and when it came from, and a walk cut short answers
  `complete: false`, its `served` entry `limited` and the failure's code
  `list_limited` when Instagram said it shows only part of the list.
- **A list that may be walked is a job** (`tools::Run::Job`), answered inline
  when it ends within `wait_seconds`, else with its `job_id`. One job per
  account. A client that declared MCP Tasks gets a task with the job's id
  (`tasks.rs`), unless the call names `as_account`. People start the same job
  with `--background`. **`scan` is one too** (`jobs::argv::check` takes it, with
  both lists as its claim), though a person has no `--background` for it.
- **A finished job's list is held by the server that handed back a page of it**
  (`pages.rs`, under the job and the account the call acts as), so the
  `snob_job` pages after it do not re-read the job file; a server that signs an
  account out forgets every list it holds.
- **Jobs** (`automation/jobs/mod.rs`): the supervisor runs this binary
  (`platform::system::exe::program`), never a path from disk, and checks the
  stored command line again (`snob-cli`'s `jobs::argv`, handed in as
  `jobs::Check`). **Stopping is a `stop` file, never a signal.** An account
  sees only its own jobs.
- **No media address reaches an agent** (`answer::without_media_addresses` for
  posts, stories and highlights; `pfp_url` is left out of every account,
  `answer::LEFT_OUT`).
  Pictures asked for (`pictures: true`) come back as MCP image content, never a
  video; `snob_pfp` hands back the profile picture the same way (a picture over
  `MAX_SMALL_PICTURE` is a `missing` entry), saved into
  `--downloads-dir` as `<user>-<digest>` (`actions::media::short_digest`) only with
  `save`, so a changed picture is a new file and the same one is not written
  again.
- **Files only into the directory the person named** (`--downloads-dir`, which
  must exist), under the names every download gets, and **none written over**
  (`actions::media::save_named`). A push-back ends the run (`actions::media::ends_the_run`).
  **Stories and highlights are saved by their ids**: `stories -d --json` and
  `highlights <n> -d --json` (`output::media::Telling`,
  `actions::media::save_telling`) name a file `<user>-story-<pk>` or
  `<user>-highlight-<pk>` (`actions::media::stable_stem`), never by a tray position,
  which moves as stories come and go and would make a name another story's. The
  command line's own `-d` keeps `<user>-<number>`. A highlight is one number a
  call: a whole tray is not a document of items.
- A post is told apart by `pk` and `code`; `until` stops a grid at the first
  page holding a post the reader has (`actions::posts::reached`, never a pinned one).
  Comments, replies and changes come back bounded, with what was left out
  counted.

### Accounts and hints

- A server acts as `--account` or `SNOB_ACCOUNT`, else the active account; **a
  call that names none acts as whichever is active when it runs**.
- `--any-account` (refused beside `--account` and `SNOB_ACCOUNT`) offers
  `snob_accounts` and `as_account` on every other tool but `snob_logout`,
  passed as `acting_as` to the engine (and `--account` to any background job).
  Budget, cooldown, `spend.lock`, `mcp_acts` and jobs stay per
  account; a yes is bound to its account; the server's limits stay the server's.
- `snob_logout` always names the account; `logout --only` refuses
  (`not_this_account`) unless the run resolved it.
- **Signing in is the person's**: a failure for want of a session carries
  `answer::SIGN_IN`, and every hint meant for a person at a terminal is replaced
  by one for the agent (`answer::agent_hint`).

### Over HTTP

`snob mcp --listen` (`snob-mcp`, `http.rs`):

- **Loopback only** (else exit 2); TLS is the tunnel's job; `--public-url`
  (https) adds the tunnel's host. **On Unix, `--listen socket`** serves on
  `mcp.sock`, `0600`, this user or root only; refused on Windows.
- **The key is mandatory** (none: exit 1), checked before the body is read.
- **The server does not prove itself to its clients**: whoever binds the port
  while snob is not listening is handed the key. `--listen` on a port is for a
  machine where nobody else runs code; `socket` closes that gap.
- **`Host` and `Origin` checks guard browsers only**; against any other caller
  the key is the only control.
- **The tunnel's provider sees the key and every answer in plain text.** Startup
  and the README say so.

| Limit | Value |
|---|---|
| Path | `/mcp` only |
| Body | 256 KiB within 30 s |
| Sessions | 8 (the idlest without a call closes for a new one); 30 min idle |
| Connections | 32, counted against those that have shown the key |
| First request; headers and idle | 2 s; 10 s, 16 KiB buffer |

- `snob mcp config <client> --remote <url>` prints the address and how to send
  the key from `SNOB_MCP_TOKEN`, never a command or the key.
- Ctrl+C stops every child and **waits for their answers to be written**
  before exiting 130.

### Upgrades

`snob mcp config` prints a path that outlives an upgrade (`config::stable_exe`).
**A server whose binary changed refuses every call (`upgraded`)**; the client
restarts it. Codex's snippet carries `tool_timeout_sec` from
`snob_mcp::longest_call`.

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

## Output contract

- **Standard output carries data only**; progress, prompts, warnings and
  full-screen views go to standard error.
- `--format json|ndjson|csv|xlsx|md|table` and `-o <file>` for lists and
  documents; `--json` for status commands; `-o -` is standard output. Not a
  terminal means JSON and no view; `--no-interactive` forces printing.
- **The JSON shapes are the types in `snob-core` (`model.rs`)**, separate from
  `snob-ig`'s wire models. A shape change is a contract change; fields are
  added, never removed or redefined.
- **A value that depends on the route says so in its doc**: `pinned` on a
  post read from the posts grid or the reels tab is pinned by the account
  read to its posts grid (the reels tab's own pin is not read), never on the
  tagged and reposts tabs; on a post read alone, pinned by any of its
  authors. A
  list's account carries `pfp_anonymous`, `you_follow` and `you_requested`
  only when known; a post carries `views` beside `plays`, which are not the
  same count; a post's `ai_label` is said where the answer carried the label,
  a grid's or a tab's, and a post read alone by its link may say none; a
  liker carries `is_private` only from the REST read, never from the likers
  dialog's query a browser sends.
- **A like's `--json` object** (`commands/like.rs`'s `as_json`, pinned by
  `a_like_serializes_to_the_contract_shape`) carries `action` (`like` or
  `unlike`), `reel` (`{code, pk}`, with `pk` as text, as a post's pk is),
  `outcome` (`like::Outcome::token`: `liked`, `unliked`, `already_liked`,
  `not_liked`, `declined` with exit 130, `unchanged`), `changed`, `liked`
  and `viewer`. In `snob status --agents --json`, each act carries `reel`
  (`{code}` for a like or unlike, else `null`), with `target.username`
  `null` for a like so a code is never presented as a username.
- **When the result would have been JSON, a failure is also one JSON object on
  the last line of standard error** (`report::error_json_for`): `code`, `exit`,
  `message`, `hint`, `url`, `cooldown_until` and `retry_at` (epoch seconds), and
  a finer `reason` (`ExitError::with_reason`): `busy`, `mcp_write_cap`,
  `walked_elsewhere`, `nothing_stored`, `stored_moments`, `different_moments`,
  `budget_wait`,
  `consent_required`, `declined`, `no_such_account`, `no_such_snapshot`,
  `not_delivered`, `not_this_account`, `too_many_jobs`, `job_stopping`,
  `no_such_job`, `refused_argv`, `list_limited`, `not_a_reel`.

| Exit | Token | Means |
|---|---|---|
| 0 | `ok` | worked (a list cut short by `--limit` or `--max-pages` too) |
| 1 | `error` | failed, or a result refused as incomplete |
| 2 | | bad command line (clap); nothing done |
| 3 | `no_session` | no session, a dead one, or signed out here |
| 4 | `challenge` | the account needs verifying |
| 5 | `rate_limited` | throttled or in cooldown (`snob status` exits 5 in cooldown whatever was asked) |
| 130 | `interrupted` | Ctrl+C, a confirmation not given, a wait past `--max-wait`, standard input closing under `--stop-when-stdin-closes`, the driving program gone |

One vocabulary for `runtime/exit.rs`, `snob_core::watch::RunOutcome`,
`watch_runs.outcome` and the `--json` `outcome`.

- **Every string another person wrote goes through
  `snob_core::model::printable`** before a terminal, a JSON list or a report. It
  removes `Cc`, `Cf` and every `Default_Ignorable_Code_Point`, keeping a
  variation selector only after a symbol that takes one
  (`takes_a_presentation`) or a keycap base.
- **No at sign in a command handed over to be typed back**: PowerShell eats an
  unquoted one, and the command answers about the user's own account.

## Code conventions

### Comments

**Few, only the necessary ones:**

- every `// SAFETY:`;
- where a magic number came from (a capture and its date, a measurement, a
  paper);
- a non-obvious why the code cannot say;
- the guard escapes;
- one short `//!` header per module: what it is for, which rule it keeps;
- one short sentence on a public item whose name does not say it.

No narration, no history, no rationale repeated in several places: one home per
rule. Bold marks the claim a reader must not miss.

### Language

English, **US spelling**. A test enforces it (`language.rs`).

### Rust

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
- `tokio` with exactly two workers (`main.rs`), so a blocked task cannot starve
  the Ctrl+C handler.
- **Every future `main`, `run` and `dispatch` awaits goes through `boxed`**
  (`main.rs`), a new command's arm included, or a debug build overflows the
  1 MiB main stack on Windows.

### Terminal UI

- `ratatui` draws; keys come through `ui/browser/input.rs`, never
  `console::Term::read_key`. `ui::tui::Tui` is the one claim on the terminal,
  restored on drop; a frame leaves in one write, and an unchanged one writes
  nothing.
- **A color is named by its role** (`ui/theme.rs`: accent, ok, warn, error,
  info), each one of the 16 ANSI colors; `SNOB_THEME=brand` is the one
  exception. The selection is reverse video.
- A view entered from another is lent its guard and scratch directory; from
  the profile card never call `ui::stories::browse` or
  `ui::highlights::browse`.
- **A fetch a key starts runs under a `Busy`** (`ui/browser/busy.rs`) that says
  what is going on and that `q` or Ctrl+C stops it.
- **A view's keys are in a table beside its binding** (`KEYS`, shown by `?`),
  and a test presses every key it names: change both together. `h j k l` are
  the arrows.
- `stories` and `highlights` are separate commands because a highlight has a
  tray level and an items level (`snob highlights someone 2`); `posts` has both
  too. Shared flags: `cli::MediaActionArgs`.

### Stories are handed to the system viewer

A view writes the file into the session's scratch directory
(`ui/browser/scratch.rs`) and opens it with `opener` in the user's own viewer.
**The one thing drawn in the terminal is a still picture** (`ui/preview.rs`,
feature `preview`): on `p`, or small beside the text once the cursor rests.
Never a video, never anything marked as seen. Where the terminal is known to
draw pixels it gets kitty's protocol, iTerm2's images or sixel
(`ui/graphics.rs`), elsewhere half blocks; the terminal is never asked, and
`SNOB_IMAGES` overrides the guess.

### The monitor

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

### Automations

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
  --automation <id>` runs one now, which the app starts
  (`automation::automations::run_now`). **A manual trigger** (`Step::Manual`)
  is never due: a scheduled run reads only what a schedule leads to, a run by
  hand what every trigger does (`Automation::reads_when`), and one with no
  schedule is `Next::ByHand`, which neither the scheduled mode nor a timer
  waits for. An app automation's webhook gets its own headers
  and **never the keyring's token or signing key**, set up for `watch.toml`'s
  address; its report is event `automation.found`
  (`automation::automations::wire::found_payload`).

## Platforms

Releases: `x86_64-pc-windows-msvc` (`x86-64-v2`, Windows 11 only),
`aarch64-pc-windows-msvc`, `x86_64-unknown-linux-musl`,
`aarch64-unknown-linux-musl` (static), `aarch64-apple-darwin`; no Intel macOS.
The five triples appear in `ci.yml`, `release.yml`, `deny.toml` and
`packaging/render.sh`: a new target touches all four. The desktop edition
adds `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu` for the app
alone (`release.yml`'s job `desktop`,
`platform::update::edition::APP_TARGET`, `install.sh`).

Platform code compiles only on that OS's CI job. The engine's is under
`platform/system/`, but for what a browser alone needs (`browser/`) and the
relay (`runtime/relay/`):

| File | Windows (`windows-sys`) | Unix (`libc`) |
|---|---|---|
| `platform/system/pipe.rs` | handle list and job object | CDP pipe on fds 3 and 4, own process group |
| `platform/system/child.rs` | a job each, joined suspended; `CREATE_NO_WINDOW`; a pipe one frame large | own process group; `F_SETPIPE_SZ` (Linux) |
| `platform/system/detach.rs` | own handle list, out of the job | `setsid` |
| `platform/system/local_socket.rs` | named pipe, user DACL (`store/windows_user.rs`) | `0600` socket, `peer_cred` |
| `browser/owner/end_of_session.rs` | hidden window hearing the session end | |
| `platform/system/parent.rs` | ToolHelp, `OpenProcess`, `WaitForSingleObject` | `pidfd` (Linux), `kqueue` (macOS), `getppid` |
| `browser/headless/`, `browser/cdp/` | | `kill(pid, 0)`, `gethostname`, refusing root |
| `runtime/relay/`, `snob-mcp`'s `http/socket.rs` | | `peer_cred` against `geteuid` |
| `platform/system/power/` | power requests, EcoQoS | logind inhibitor, `SCHED_BATCH` (Linux); `caffeinate` (macOS) |
| `store/paths.rs`, `store/fs_security.rs` | the data directory's DACL | scratch root opened with `O_NOFOLLOW`, `0700` |
| `store/disk.rs` | `GetDiskFreeSpaceExW` | `statvfs` |
| `snob_ig::awake` | `QueryUnbiasedInterruptTime` | |
| `platform/update/` | | `access(W_OK)`, `exec` |

Static CRT and `/Brepro` on Windows come from `.cargo/config.toml`.

## Known walls

What Instagram does that snob can only report:

- **Truncated lists.** A walk short of the declared size past
  `pager::TRUNCATION_THRESHOLD` (10,000, a guess) ends `StopReason::Truncated`,
  which is no success and no baseline. Some accounts' `following` hits it every
  time, so `watch status` treats a list never read as unhealthy.
- **Lists Instagram limits.** A page whose `should_limit_list_of_followers`
  (or `_followings`) is `true` for the list walked ends the walk there as
  `StopReason::Truncated`, whatever the declared size (`pager::Limited`):
  never a success, a baseline or a stored whole list, kept with
  `snapshots.limited` so the next walk is told before it starts, is
  priced as that one page by `--dry-run`, MCP's `dry_run` and a job's time
  left (`estimate::ListEstimate::limited`), and `watch status` says why the
  list is never reported. Absent or `false` changes
  nothing. The capture of 2026-11-21 showed it once, on another account's
  followers: one page of 49 to a request for 12, no cursor. Every front says
  it: the command line's warning and summary, MCP's `limited` and
  `list_limited`, the app's list line, and the monitor's and automations'
  refusals (the monitor's report adds `run.lists[].limited`).
- **Profiles that answer 400** (some business accounts, read without a
  browser through `web_profile_info`; the browser's profile query answered
  one with its counters): the id comes from search, with no counters, so
  truncation and freshness cannot be judged (`report::counters_unknowable`).
- **Private accounts the viewer does not follow**: refused before any walk;
  their grid is not asked for.
- **A collaboration accepted later** keeps its old `taken_at`: the monitor does
  not report it. **More new posts between two runs than three pages hold** are
  reported as far as three pages go, and said incomplete
  (`snob posts <name> --pages N` reads further).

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

## Open questions

Assumptions not yet confirmed against the real app. Settle them with a capture
(`tools/capture/record.js`, redacted into the ignored `tools/capture/out/`;
`summarize.js` reads them). What the captures of 2026-11-21 (morning and
evening) did not take, and the next one should: a thread of replies' second
page (click the control under a thread that says more), a smaller account's
followers and another account's following, mutual followers, the viewer's
own followers walked to their end, likers of a reel and of a second post, a
story the server reports seen and an unseen one after it, the standalone
story viewer (a ring opened on a profile, with a video story and with
nothing up), a private account's tab with posts, a reels tab with a pinned
reel, the tagged tab of an account with tagged posts, "About this account"
for an account with former usernames and for one that hides its country,
and a push-back. And by hand, outside the recorder: snob's own tab with the
realtime hosts unresolved, its `navigator.maxTouchPoints` on a touch screen,
and one comparison of the REST and Relay tokens' hashes.

- the paths and thresholds the listener counts as push-back
  (`headless/listen.rs`): no capture has drawn one;
- whether Instagram varies on `Sec-Fetch-*` (`client/headers.rs`);
- what a call without `X-FB-Entry-Nonce` draws (`web::AppCalls`): every Relay
  and route call of 2026-11-21 carried its document's, and none went
  without it;
- whether the app's REST token is its document's Relay token: nearly every
  REST POST of both captures of 2026-11-21 carried the `jazoest` of the
  Relay calls on its document (384 of 386 in the evening), against the one
  REST token across three loads of 2026-10-01 (`web::AppCalls::rest_token_sent`,
  `headless/listen.rs`); a `jazoest` is a checksum, so compare the tokens'
  hashes once to settle it. snob takes the token from the app's
  `ig_sso_users` call, sent on every signed-in document;
- `pager::TRUNCATION_THRESHOLD`: no capture reached a list that pages past
  it. Another account's followers came as one page of 49 to a request for
  12, with `should_limit_list_of_followers: true` and no cursor (2026-11-21,
  one large public account), which ends a walk as truncated whatever the
  size (`pager::Limited`, `FriendshipsPage::limits`); whether smaller
  accounts and another account's following are limited too, whether 49 is
  fixed, and whether the flag ever comes with a cursor is not recorded. A
  following list's last page has no `next_max_id` and says `has_more` and
  `big_list` false, and its cursors are decimal offsets (2026-11-21, which
  the fake follows). `mutual_followers`' own page keys were never read; the
  fake gives them as the followers' (`testing/fake-ig/src/world.rs`). A
  truncated list should be looked at for the first page's
  `self_deactivated_followers` group, which snob does not read (`model.rs`'s
  `FriendshipsPage`);
- **Instagram without `gateway.instagram.com`** (`cdp::REALTIME_HOSTS`),
  to check by hand with a real account: that `snob profile`, `snob stories`
  (the tray) and `snob posts` load, and `snob login --browser` with
  two-factor finishes, with nothing in the owner's log that follows from the
  missing sockets, and whether the app then sends its telemetry another
  way. What goes up `/ws/realtime` is the app's telemetry (impressions, time
  spent, playback, page views), and all that came down on 2026-11-21 was
  acks and keepalives; what comes down when a message or a notification
  arrives is not recorded;
- which requests a login needs, so that the login window could have a guard:
  a two-factor login of 2026-11-21 sent, on www.instagram.com,
  `PolarisCookieMutation`, `useCDSWebLoginMutation`,
  `TwoStepVerificationRootQuery`, `useTwoFactorLoginValidateCodeMutation`,
  `CAAFetaSavePasswordInterstitialDialogQuery` and
  `useIGCreateNoncesMutation`, recorded with every value redacted (`cdp`,
  `login.rs`); the documents, scripts and hosts it needs, and a login with a
  challenge or without two-factor, are not listed yet;
- that the ad-conversion pixels come only from the hosts `guard::PIXELS`
  names: a script, a style, a font or a picture from another is not paused
  (`headless/guard.rs`); `cdn.fbsbx.com`, left out, served only pictures of
  posts, reels and comments in four captures;
- what `navigator.maxTouchPoints` says in snob's headless tab on a touch
  screen: the captures' 20 came from a headful browser (`headless/tab.rs`);
- a profile's tabs, the story and highlight viewers and a post's likers
  (`posts --tab`, `stories`, `highlights`, `likers`): their `doc_id`s are
  seeds from the captures of 2026-11-21, where eight of them had moved since
  2026-11-14 and none between that morning's build and the evening's; the
  likers dialog's is one click's, and the tagged tab's next page and the
  standalone viewer were not sent in the evening (`Operation::doc_id`).
  Where the app keeps them: no document, route definition, navigation or API
  answer holds one, the bootloader hands out a tab's content module
  (`PolarisProfile<Tab>TabContent.react`) before its first query, and the
  recorder keeps no JavaScript body. Also what a moved one answers (the
  fake's answer for a retired likers query is a model,
  `IgError::query_not_served`), what the tab of a private account with posts
  answers (one with none answered its grid and tray empty, without an
  error), and whether a grid, reels or reposts cursor (`AQHT...`) holds in
  another session of the browser: the app sends the tab's navigation on
  every arrival, as snob does before reading on in a new browser
  (`posts::grid::After`); a tagged cursor is a post's pk, and an empty
  tagged tab ends on the cursor `"None"`;
- whether the REST likers (`Rest::Likers`) are still served anywhere: the
  one click on the evening of 2026-11-21 sent the dialog's query, and snob
  sends the REST read only without a browser or once where the query is not
  served (`client/posts.rs`'s `media_likers`); likers of a reel and of a
  second post are not recorded;
- what `clips_tab_pinned_user_ids` holds once a reel is pinned to the reels
  tab: `[]` or null on every reels-tab item of four captures and on a post
  read alone; in the explore grid, which snob does not read, a list of user
  pks as `timeline_pinned_user_ids` is. snob does not read it
  (`posts/grid.rs`);
- whether a feed or IGTV video served in the reels tab (38 of 52 on the
  morning of 2026-11-21, none of 67 that evening) is a reel to the reader:
  snob lists it by its `product_type`, with its `view_count` as its
  `views`, its `plays` null (`posts/mod.rs`);
- how the app builds the story gallery's `reel_ids` for a reel the server
  reports seen: a reel anywhere in the home tray's leading run of reels not
  seen opens the gallery over that run, in the home document's order when
  no later tray query was sent, so snob does that and takes the standalone
  viewer for a reel outside the run (`snob_ig::client::read`,
  `model::web::tray_ids`). One the client alone held seen (its seen call
  held by the recorder) opened the gallery over the whole tray (2026-11-21);
  snob never holds a reel seen and does not send that. A reel the server
  reports seen, an unseen reel after a seen one, an open after a later tray
  query, and a muted or live reel are not recorded;
- what the standalone viewer answers for an account with nothing up, or sent
  from another page than the account's own (one call recorded, from the
  profile, with a reel). The gallery's first window holds up to two reels
  before `initial_reel_id` and three from it (2026-11-21), and is read for
  the one asked for wherever it sits (`client/ask.rs`'s `in_the_window`);
- the second page of a thread of replies, never captured: a short REST
  thread says `has_more_head_child_comments` with a `next_min_child_cursor`
  (`AQHT...`, 2026-11-21), and snob reads the first page and logs the
  answer's keys when it says there is more (`RepliesPage::more`); on
  2026-11-14 three threads handed out fewer replies than they counted and
  said no more (`posts/comments.rs`). The control that loads more was never
  clicked;
- whether a post read alone carries its AI label: the one info answer of
  2026-11-21 carried no `ai_label_info`, only a top-level
  `gen_ai_detection_method` that said `NONE` where a grid's label said
  otherwise, so snob reads `ai_label_info` wherever it comes and keeps a
  grid's or a tab's where the info read after it carries none
  (`Media::ai_label`, `posts/mod.rs`);
- when the profile query's `profile_context_links_with_user_ids` carries a
  link with neither name nor id: seen with 4 to 6 and with 21 mutual
  followers and two names, not with 9 and two nor when every mutual is
  named; snob drops a link with no name and never reads `id`, null on every
  link (`model/web.rs`);
- whether `web_profile_info`, read without a browser, flags a default
  avatar: no capture holds its answer for one, and it is not told by its
  address as the browser's profile is (`model/web.rs`);
- **what the desktop app waits for**:
  - "About this account" is a Bloks screen, not a Relay operation: a POST to
    `/async/wbloks/fetch/` under the app id
    `com.bloks.www.ig.about_this_account`, keyed by the account's pk
    (`params`: `referer_type`, `target_user_id`), and a second app id,
    `com.bloks.www.ig.about_this_account.former_usernames`, keyed by its
    `fbid_v2`. Both answer a Bloks tree of interface text in the viewer's
    language: the date joined as a month and a year, the country or a
    sentence saying it is not shared, and the former usernames as a count
    alone, so **the web never gives the former names** and that row can show
    at most their count. The country and whether it is shown are plain
    values in the answer's `data[]`, under the keys
    `IG_ABOUT_THIS_ACCOUNT:about_this_account_country` and
    `..._country_visibility`, so they can be read without the labels; a
    verified account's answer of 2026-11-21 had no former-usernames row (no
    change of name shown, the second app id not called) and a Verified row
    without a date, which another verified account's had. Reading it needs a
    registry entry for the one app id (`snob_ig::allowlist` names no
    `/async/wbloks/fetch/`, and the guard refuses the app's own call) and a
    reader of the tree by its structure, never its localized labels, that
    never panics, offered on every front. The app's dialog says "Not read
    yet" on those three rows until the engine has that read;
  - the highlights tray offers its 150 by 150 cover alone
    (`cover_media.cropped_image_version`, again on 2026-11-21), which the
    app draws cut to 72 by 100: a taller one is an item of the highlight, a
    request the profile page does not make;
  - how long a list row's picture address holds: its `oe` says 104 to 108
    hours after the answer (about 4.4 days; a profile's, a hover card's, a
    search's and a highlight cover's alike; a reel's video file and every
    audio track about 1.5 days, a story's or a highlight's video file 1.5
    days on most and 4.4 on some, for no reason the captures show), and
    nothing reads it; the CDN refusing at `oe` was never observed, so a
    stored list older than about four days may ask for dead addresses
    (`Backend::pictures`);
  - the web's search reads accounts snob has never read
    (`PolarisSearchBoxRefetchableQuery`, once typing pauses, answering no
    `is_private`, relationship or counter), but the box opens from explore
    with a read of recent searches (`PolarisSearchNullStateQuery`) and a
    click on a result sends the register-in-recent-searches write, both
    history calls snob must not send, so a suggestion stays
    `runtime::cache::known_named`'s;
- **the Reels section and a reel's like** (built on the 2026-11-21 and
  2026-11-22 recordings; awaiting a second recording):
  - a thread of replies' next page in the reels surface is not built
    (`reels/comments.rs`; `Thread::more` records Instagram's word) and waits
    on a capture;
  - how near its end each panel asks for more: `feed::LEFT_WHEN_ASKED` is 2
    (recorded 2026-11-22), while `comments::LEFT_WHEN_ASKED` is 5 (an
    unmeasured guess); the fake serves 10 comments on a first page against
    15 recorded (`testing/fake-ig/src/clips.rs`);
  - the four comment `doc_id`s (`Operation::of_reel_comments`, seeds from
    2026-11-21) are never vouched for, so a moved one stops answering until
    re-recorded; whether reading comments sends anything besides the
    event-log impression (blocked by the guard) is unconfirmed;
  - a reel heavier than `media::MAX_BEST_BYTES` is saved as its smaller
    progressive file, said so (`reels::save`);
  - the app's feed like (`actions::writes::like::send`) passes no bundles, so
    a rotated `doc_id` is rediscovered only by a like by link;
  - the Comet error envelope for a push-back on `/video/unified_cvc/` was
    never recorded (`model/comet.rs` feeds its words to `error::classify`;
    an unrecognized error becomes `Unexpected` and does not stop the feed,
    and `listen::pushed_back` does not read `for (;;);` bodies), nor the
    source of `X-FB-Entry-Nonce` on a play report;
  - still to record (with the defaults built meanwhile): unmuting and muting
    on a reel with sound (`m` follows the sound choice, toggling sends
    nothing); pausing and resuming with Space or the control (no report on
    resume, also after letting go of processes); flicking past reels before
    their first frame (listed in `seen_reels`, not reported); returning to a
    reel already played (a new play start with a new `si`, listed once);
    five or more mid-visit pages (confirming the restart rule); a like and
    undo on a reel opened by link (`/reel/<code>/` to `/reels/<code>/`) and
    what a cold `/reels/<code>/` document sends by itself ("for you" shape
    with the seed preloader's token and `client_mutation_id` from 1, app's
    own clips calls refused); comments on `/reels/` (current `doc_id`s, two
    pages, a thread past 15 replies with "view more" twice); outside the
    browser on downloaded files, ffprobe and ten loops of a real DASH pair,
    whole-file `BaseURL` without a byte range, no `Origin`, and past `oe`;
    the two unexplained non-zero `sa` values in earlier recordings; and
    `pushState` vs `replaceState` history entries;
  - what no web recording can show: how Instagram treats `seen_reels` naming
    no ads with no ads pool, event log or realtime telemetry; whether
    `seen_reels` or the cursor keeps a reel from repeating within a visit;
    whether `has_liked` is fresh when the "for you" feed serves a reel
    again; and whether `so` ever differs from `inline::inline`;
- keys the fake Instagram sends that captures never showed
  (`testing/fake-ig`'s drift test lists them): the highlights tray's
  `node.user.pk` (`{username,
  id}` alone in every tray call of 2026-11-21), and a story item's
  `video_versions` in the standalone viewer's answer (one recorded, a
  picture). Where snob reads one it is optional, so a test may pass on a key
  the real query never sends. Each leaves the fake once a capture of the
  case that should carry it (a video story in the standalone viewer) still
  lacks it.

## Website

`web/`: a static Astro site (Tailwind 4) on Cloudflare Workers from `dist/`
(`wrangler.jsonc`, `snob.dennisgr7.dev`). `web/worker/index.ts` runs for the
hero's videos only, to answer byte ranges, and sets its own headers. Workers
Builds deploys `main` and previews every other branch. Node `24.22.3`, pnpm
`12.18.0` via Corepack, exact versions, a 24 h release quarantine and an
install-script allowlist (`web/pnpm-workspace.yaml`).

`.github/workflows/web.yml`, on changes under `web/`:

```bash
cd web
pnpm install --frozen-lockfile
pnpm exec playwright install --with-deps chromium
pnpm check && pnpm build && pnpm test   # Playwright against `wrangler dev` serving dist/
```

- `web/DESIGN.md` is the reasoning behind the look; a change to the look starts
  there.
- **Every word on the page is in `web/src/lib/content.ts`** (shared by the HTML,
  `llms.txt` and `index.md`), and **it may promise nothing the README and
  `--help` do not.** The version is read from `Cargo.toml`; never copy it.
- Scripts are hashed into the CSP: no `is:inline` code, no `style` attributes;
  everything works without JavaScript.
- `pnpm brand` regenerates `public/` images; `bash web/video/record.sh` then
  `pnpm video` re-film the hero (both committed) when a view it shows changes.

## Desktop app

`apps/desktop/`: a GPUI window on the engine, linked in process, **from a cold
start to somebody signed in and welcomed**: the frame and its band, signing
in through snob's own browser window or with a pasted session ID, several
accounts, signing out, a command palette, and the settings: the theme and
the language chosen over the system's, the log, and what snob keeps on the
computer: the disk it is on, and each account's, signed in or not, with
its cache to clear and its history to delete after a question. A clearing
or a deletion is the shell's and runs on in the engine whatever screen is
shown. Once somebody is signed in the frame
opens on a rail of sections (home, search, reels, automations), and the band
holds a way back over every step taken (`state::flow`'s trail, at most
`MOST_STEPS_BACK`; also Alt+Left and the pointer's back button), out of
the editor and an automation's page first. Home lists the scans stored
(`history::scans`, as `snob scans`), the account in use's own first with
its counts and what moved since the scan before, then other accounts'
newest first, each row opening its profile, a scan going said on its row
with how far it is and a Stop, and with none how to make the first; search
is a title until what it shows comes next; reels plays the feed in a fitted
9:16 video column (`state::reels`, `ui::screens::reels`,
`ui::screens::reels_comments`, `ui::shell::reels`, `backend::engine::reels`,
`player/`), checking `ffmpeg` upfront before opening the feed, starting muted
(remembered in `desktop.json`), stepping by keys (`j`/`k`, arrows,
`PageUp`/`PageDown`, `Space`, `m`, `l`, `c`, `s`) and wheel/touchpad,
reporting one play start when frame 0 plays visibly, pausing without
auto-resume on focus loss, hide, sleep, shutdown, rest, or leaving, liking
and unliking with `Heart` coalescing (on its own task so leaving does not
abandon an in-flight like, disabled in a cooldown), reading comments and
first-page reply threads in a focus-trapped `SnobComments` side panel with no
text field, sharing via `reels-share-menu` (copying a clean
`https://www.instagram.com/reel/<code>/` link via
`platform::system::reel_address` and saving to Downloads or a chosen folder via
`reels::save` without overwriting), and clearing its scratch directory on exit;
automations has an
introduction shown once an account, a grid of cards with its search (each
the automation's steps in words and when it runs), an automation's page
(its runs on the left, each said in the app's language with what it
found, and "Running" while one goes; its flow in words, a pencil to
edit, a run now), and an editor on the engine's automations
("Automations"): steps put from the panel (a kind of step at a time,
searched on the panel's title line, and held at the triggers until the
automation has one), moved, joined by an arrow that sticks to a step it
may join (`state::automations::snapped`) and configured in a dialog (a
schedule, an action's account and consent, a webhook), disabled from a
node's menu, **kept at every change** with undo, and an unfinished one
asked about on leaving (discard, or back to the editor). A schedule is
chosen by how often it repeats (a year, a month, a week, a day) or typed
as `watch.toml` writes it (Advanced); **what the choices cannot show
opens in Advanced and is kept as written** (`state::schedule`). An
action's account is suggested as its name is typed. The automations run
in the command line's scheduler, never in the app. From the account's
menu (and the palette), the account's own **profile page**, the same page
for any other account opened from one of its lists: the picture (grown from the page into a
viewer of its own and back, zoomed, copied or saved there), the names,
the bio, a bar with the view, the layout and the options (open in the
browser, "About this account", whose three rows are not read yet, and
copying the username, the profile's link or its ID), the counters that
open the two lists, the highlights, and three tabs whose posts read on
as their end nears (a post Instagram labels for AI, made or edited with
it or detected, marked "AI info"), laid out with the card above the posts or beside them.
The profile's **Scan** reads both lists once, as a job of the `snob`
beside the app (`automation::jobs::scan::start`; without one it is disabled
and says so), after the app's question has said what it costs (accounts, time,
how many days it waits for the day's accounts, what is left of them, and for
another account the consent), and offers no yes for a list past one
walk's cap, a list another snob reads or a pause; it goes on when the
page is left or the app closed, says its list, how far and a rest on the
page, on Home and in the band, and can be stopped, what was read kept. After it
the counters add its friends (mutual on another's), fans, those not
following back and, on another's, who of the account in use's following
follow it, each opening its set, and say each count of one in the
singular. A list
shows what was stored of it at once, with when it was last read, and is
read again behind it, and says so when Instagram shows only part of it;
its rows' small pictures come as they
are looked at, each row marks how it stands with the account in use as
the walk read it and snob's own writes since left it (Friend on its own
followers, You follow them on another's, Requested on either, nothing on
its own following; `state::people::row_mark`), the usernames of the rows chosen are copied, and a list
can move out to a window of its own. Once the two lists of an account are
stored whole of one moment, a scan whoever made it (`actions::lists::cross::kept`),
its profile's counters open the scan's **results** instead, read from what
is stored with nothing sent (`Backend::scan_set`): the list screen on that
set, whose **Filters** button opens at the list's right the sets with the
engine's counts, one chosen, and beneath it as a branch its subfilters
(all, verified, not verified, public, private, no profile picture), one at a
time (`state::filters`); **a row is never under them**, which are a sheet
over the rows where the list would keep too little room
(`state::panel::docks`). A set chosen there takes no step back, whether the
filters are open is remembered and a subfilter never is, and results moved
to a window of their own have no filters.

**A workspace of its own**, with its own `Cargo.lock`: GPUI brings some 500
crates and does not build for musl. Build and test it from that directory;
no line of `ci.yml` builds it, and `Formula/`, `bucket/` and WinGet know
nothing of it. `release.yml` builds it into the desktop edition only once
its version is the release's ("Release and packaging"). GPUI comes through
`gpui-kit`, pinned exactly, everything from crates.io.

### How it is put together

- **Every rule of this file holds there through the engine.** It builds no
  Instagram client and opens no database of its own: `backend/engine/`
  (`auth.rs`, `automations.rs`, `profile.rs`, `reels.rs`, `scans.rs`,
  `storage.rs`) calls what a command calls (`snob_engine::{actions::{fetch,
  history, lists, media, posts, profile, writes}, automation::{automations,
  jobs}, browser, platform::{ffmpeg, files, log, system}, reels,
  runtime::{account, app, cache, exit, login, logout, storage, viewer}}`);
  **a scan is a job of the `snob` beside the app** (`automation::jobs::scan`),
  its cost the dry run's (`actions::lists::estimate::estimate_for`) and what
  it stored the engine's pair, crossed and filtered there
  (`actions::lists::cross::kept_in`, `Scanned::set`, `tallies`,
  `actions::lists::people::followed_by`).
- **A view never waits on the engine**, which runs on a tokio runtime of two
  threads of the app's own (`runtime.rs`). A view asks through
  `backend::Backend` — composed of six domain sub-traits (`AuthBackend`,
  `ProfileBackend`, `ScansBackend`, `AutomationsBackend`, `StorageBackend`,
  `ReelsBackend` in `backend/mod.rs`) — and is answered on a channel; the
  parallel implementations are the engine (`backend/engine/`) and, in a test
  build, a script (`backend/scripted/`).
- **`Shell` (`ui/shell.rs`) holds GPUI `Entity<T>` section views** rather than
  monolithic state: `ReelsPage` (`ui/shell/reels.rs`), `ScanTracker`
  (`ui/shell/scanning.rs`), `SettingsPage` (`ui/shell/settings.rs`),
  `AutomationsPage` (`ui/automations.rs`), plus `ProfilePage` and
  `PeopleList` (`ui/shell/pages.rs`).
- **What is shown is decided apart from how it is drawn** (`state/`): the
  screen and why (`flow.rs`), the frame's shape and its way between them
  (`frame.rs`), what the band says (`status.rs`), what a pasted ID is
  (`paste.rs`), what the palette offers (`commands.rs`), what the settings
  hold and what their search shows (`settings.rs`, `storage.rs`), what is
  remembered between runs (`prefs.rs`), when the app rests (`rest.rs`),
  the automations section (`automations.rs`), the automation being edited
  with its undo and its saves (`editing.rs`), its panel of steps
  (`shelf.rs`), what its dialogs turn what is typed into (`steps.rs`), a
  schedule as its dialog chooses it (`schedule.rs`), how a profile is laid
  out, zoomed, when its tabs read on and when its lists ask first
  (`profile.rs`), which pictures a list asks for and what it copies
  (`people.rs`), a scan's button, question, progress and end (`scan.rs`),
  the filters of its results (`filters.rs`) and its row on Home
  (`home.rs`), the Reels viewer (`reels.rs`, with its wheel accumulator and
  key table), how wide a panel at a view's right is and when a list's is
  a sheet (`panel.rs`), and how often the window is drawn while something
  moves (`frames.rs`). No window, clock or network there.
- **A scan going is the shell's, read from its job's files every 2 s
  while the app does not rest** (`state::scan::READ_EVERY`), at once when
  it wakes, and of the account in use alone: another's is let go of and
  goes on, and is found again when that account is back, as one going at
  a start is (`Backend::scan_going`).
- **Every moment a screen says is said against one clock** (`ui::now`),
  read where a view is drawn, in this computer's zone; a test build says
  it in UTC.
- **An automation's page reads its runs again every 2 s only while one
  goes** or a run started there has not shown up
  (`ui::automations::LIVE_READ_EVERY`, `state::automations::reads_again`),
  never while the app rests or the page is not shown. A run goes while
  the engine says so (`AutomationRun::running`, its sign of life).
- **A theme or a language chosen holds whatever the system says**; the
  contrast is always the system's (`ui/look.rs`). **What is kept is measured
  from the files' sizes** and clearing it removes the cache alone
  (`snob_engine::runtime::storage`), never a session, a list or a log.
- **A view never calls an operating system** (`system/`): it reads `Settings`
  and takes `Event`s from one trait, which GPUI and Windows answer
  (`native.rs`, `windows.rs`) and a test speaks for (`simulated.rs`). One
  listener at a time: a window opened again takes over.
- **A pasted session is sent as the browser it was copied from**, named
  under the field when several are installed. The engine keeps that name
  with the session and follows the browser's later versions
  (`browser::refresh_user_agent`). The marks beside the names are the app's
  own plain drawings, not the browsers' artwork.
- **The processes the engine starts are the command line's**
  (`platform::system::exe::start_as`): the app points the engine at the `snob`
  beside it and logs when there is none.
- **Every word is in `locales/en/snob.ftl` and `locales/es/snob.ftl`**, chosen
  by the system's language unless one is chosen in the settings, and held to
  the same messages by a test. Spanish belongs there; `language.rs` does not
  scan `.ftl`.
- **Closing the window is leaving, but on macOS**, where the app stays in the
  Dock and a click there opens the window again (`main.rs`).

### What it never does

- **Nothing is sent to decide what a start shows**: who is signed in is read
  from files. The same files are read again when the window is looked at
  again, which is how what the command line did meanwhile is seen.
- **The session of the account in use is asked about once a day at most,
  never in a cooldown** (`AuthBackend::expired_session`); a login counts.
- **Nothing is sent to find a network**: the app follows what the system
  says, and where it does not say, assumes one.
- **No secret reaches the log, the diagnostic report or a file of the
  app's.** The report makes accounts anonymous and is copied by the person,
  never sent.
- **A profile page reads what `snob profile` reads, less the stories**
  (`ProfileBackend::profile`, `tiles`, `list`), **and a tab's next page only as
  the person nears its end** (`more_tiles`: one at a time, from the
  engine's cursor, at the engine's pace and past any sitting's rest, which
  the page shows, at most `actions::posts::MOST_PAGES`, stopped when the page
  is left; one that failed is asked again only by the person). It shows what
  the cache kept of it, its highlights and its tabs' first pages at once
  while those reads run (`profile_kept`, `tiles_kept`, and a list's
  `list_kept`, the engine's list served from what is stored; none sends
  anything), the band saying it loads until they answer: a ring says a
  story is up and its menu's "Open story" opens nothing, reads nothing and
  marks nothing as seen. **Another account's list is asked about in the
  app's own question before anything of it is shown or sent**, and only a
  yes opens it and calls `actions::lists::list` (`state::profile::asks_first`);
  shown again any other way, it shows what is stored and is not read. **A
  stored scan of another account, made after a yes on any front, is shown
  again without asking** (its counts on its profile and on Home, and its
  sets), and sends nothing; **Home reads only files** (`ScansBackend::scans`,
  `scan_going`), when it is shown and when the window is looked at again,
  and draws a picture only of an account signed in here, as the app keeps
  it. **Nothing of a scan is sent before its question's yes**
  (pressing Scan reads its cost, which sends nothing), and a scan short of
  whole (a list Instagram caps or stops, another walk of it, a push-back,
  the network, two lists of different moments) shows no crossing of its
  own. **A list a running job claims is not read by the app** and shows
  what is stored, its counter disabled and saying so, from the yes on; the
  app stops its own walks of an account's lists before starting its scan,
  and **starts none beside one that has not ended** within a few seconds
  (`shell::scanning`), saying why.
  A
  post, a highlight and a story are not opened, and nothing is read for
  "About this account". A row of a list on screen shows the small picture
  the cache holds or one downloaded from the CDN at the address its list
  answered, none in a pause and none for an account that keeps Instagram's
  default picture (`filters::no_pfp`), which draws its initial
  (`ProfileBackend::pictures`, `backend::engine::profile`). Every picture comes
  from the CDN, fetched through the account's tab
  (`IgClient::download_capped`), so the rows of a list looked at, a stored
  one too, can start its browser; only without a browser does a largest
  picture's address cost the by-id request (`actions::profile::picture`). No
  follow or unfollow is offered: rows chosen are only copied; the app's one
  write is a reel's like in the Reels section.
- **A build without the feature `testing` has no test mode**: no
  `--test-root` or other start flag of a test build, no simulated system,
  no control channel (`src/control.rs`). The harness's privacy suite reads
  both of these off the real binary, and `crates/snob-core/tests/sandbox.rs`
  holds every start flag behind the feature in the sources.

### Its tests

```bash
cd apps/desktop
cargo fmt --check
cargo clippy --all-targets --features testing --locked -- -D warnings
cargo clippy --all-targets --locked -- -D warnings
cargo harness quick     # what a change is judged by
cargo harness all       # and the two suites that run nightly
cargo harness demo      # the test build, by hand, on a fake Instagram
cargo harness quick --window shown   # the window on the screen (Windows)
```

`cargo harness` (`examples/harness/`, an example so that it links only
dev-dependencies) owns the fake Instagram and the app it starts, in a
directory of its own with no real keyring, with the command line's test
build beside it (built in the repository's workspace, `suites::snob_beside`)
so a scan's job runs in the same directory, and writes
`target/harness/report.html`. A scenario that fails leaves its last steps as
pictures, one of the window when it failed, and the app's log.

| Suite | What it checks |
|---|---|
| `logic` | `cargo test --features testing`: the state, the backend on the engine against the fake Instagram, the views in process |
| `behavior` | the real binary, driven through its control channel, from a first start to signing out with the keyboard alone |
| `visual` | a picture of every screen in six looks (light, dark, both with more contrast, twice the text, 800 by 600), against `tests/approved/<os>/` |
| `accessibility` | a name, a role and 24 by 24 on every control; one title a screen; every control reached with Tab |
| `privacy` | no secret in the log, the report or the files; no test mode in a build without the feature |
| `performance` (nightly) | start, memory and processor at rest, size, against this machine's `tests/baseline/<os>.json`, or `<os>.hidden.json` for a hidden window; fails on 10% worse |
| `endurance` (nightly) | 200 sleeps and 60 changes of account in one run, which must still answer and not have grown |

- **The control channel** is the local socket of the same user under the test
  root, one JSON request a line. It reads the window's accessibility nodes
  and acts on one by its id, as a screen reader would, or moves the pointer
  one step at a time, so a drag is looked at half-way; it never reaches into
  a view.
- `--approve` takes this run's pictures and numbers as the approved ones.
  **The pictures are committed, a system each; the numbers are a machine's
  own** and are not, so a runner with no baseline records them and fails
  nothing.
- **A test build lists as many browsers as it is told** (`--browsers`), so a
  picture is of the same ones on every machine. That changes the list alone:
  a session is still sent as a browser that is installed.
- **A test build says the same sizes of what is kept when told**
  (`--fixed-storage`), for the same reason, and that every list was last
  read at one fixed moment (`fixed_scan`). That changes what is shown
  alone: clearing the cache still removes it.
- **A test build says every moment against the now it is told**
  (`--fixed-now`, `ui::now`), so a picture says the same whatever the day
  it is taken; told one, an automation's page does not read its runs
  again by itself, and the Reels progress bar holds at zero.
- **Reels test seams** (`testing` feature only, guarded by `sandbox.rs` and
  the privacy suite): `--still-reels` serves deterministic still frames and
  silent audio through `MediaOpener` without spawning `ffmpeg` while keeping
  the real engine feed, fetch, play-report, and scratch-cleanup paths active;
  `--through-the-browser` routes requests to `--instagram` through the
  headless browser tab (required for `/reels/` against `testing/fake-ig`);
  `Said::Front(bool)` and `Said::Visible(bool)` drive window activation and
  visibility transitions.
- **On Windows the harness hides the app's windows**, whatever the suite:
  `--window shown` (or `SNOB_HARNESS_WINDOW=shown`) shows them, `demo` is
  always shown, elsewhere the choice changes nothing, and the report says
  which ran. A test build started with `--hidden-window` beside
  `--simulate-system` opens its windows never shown and places them,
  offers them frames and tells one at a time that it is looked at
  (`system/hidden.rs`): the same tests and the same pictures. **A
  simulated system's windows are drawn at 100% whatever the display**,
  shown or hidden, the scale the approved pictures are taken at. A watch
  fails the run when anything it started shows a window or takes the
  foreground, heard as it happens and told by a job the harness joins,
  and fails it too when it did not hear the window it shows itself for an
  instant (`examples/harness/watch.rs`). A hidden window is never
  minimized or maximized however its buttons are pressed
  (`System::minimize`, `zoom`), and in either mode a resize neither
  activates the window nor raises it. **What a hidden run cannot see**: a window that
  never shows, the cost of presenting one (`performance` keeps a baseline
  per mode), the system's own activation, minimizing and maximizing, Snap
  Layouts, and the login window of `start-browser`, which no scenario
  opens. The nightly job runs `quick` shown once on Windows.
- `.github/workflows/desktop.yml` runs the lines above on the five runners of
  `ci.yml`, the nightly suites on a timer; `bash tools/ci/run-desktop.sh`
  runs the Linux ones in Docker under Xvfb, with a browser in the image
  (`tools/ci/desktop.sh` stays in step with the workflow). The source-reading
  guards of `crates/snob-core/tests/` read `apps/desktop` too, from the root.

### What is verified, and what is not

| | |
|---|---|
| Windows 11 x86-64 | lints, the five suites of a change, the two nightly ones |
| The hidden window (Windows) | the visual suite hidden matches every picture approved shown, 233 of 246 to the pixel and the rest but for a caret's blink; the watch, which hears every window shown and every change of the foreground, and the foreground read every millisecond through a whole `quick` saw none of the run's |
| A display scaled past 100% | **not tested**: every run of the harness draws at 100% |
| Linux x86-64 (glibc) in Docker under Xvfb, on Mesa's CPU Vulkan | lints, and the suites of a change but for the pictures: GPUI does not draw the window to a picture there, and the visual suite says so |
| Windows ARM64, Linux ARM64, Wayland, macOS, GitHub's runners | **not yet**: `desktop.yml` has never run |
| What Windows is set to (contrast theme, animations, transparency, battery saver, text size, network, session end) | read and followed; a change is tested by sending the window its message, not by changing the machine |
| The same on macOS and Linux | **not asked yet**: the app follows only the theme there |
| Staying in the Dock on macOS, and opening the window again from it | **written, never run** |
| A screen reader's own reading (Narrator, VoiceOver, Orca), a live region heard | not verified: the tree is checked by role and name, not a reader's speech |
| Windows 11 Snap Layouts over the caption buttons the app draws | yes, when the drag area is a sibling of the buttons |
| The list of several browsers under the field | drawn and audited from a test build told to list three; one browser on the machine it was written on |
| The app's own update | the command line replaces it with itself (the desktop edition, "Updates"), tested in `crates/snob-cli/tests/sandbox.rs` on Unix only; the app's own update screens still ask a backend that answers none, tested on the scripted backend |
| System notifications | shown through GPUI; on macOS only from inside a bundle |
| `cargo deny` for this workspace, packaging, signing, an installer | none |

**At rest the app asks for no frame** and holds about 85 MiB. Every frame
a view asks for is asked through `ui::frames::ask`, and a run of them is
logged at the debug level under the target `snob_desktop::frames`
(`state::frames`), at its end or every 2 s while it goes: `label` (`"video"`
while a reel plays), `frames`,
`mean_ms`, `p95_ms`, `worst_ms`, `hz`, `ended_ms_ago`, the `display`,
whether the window was `active` and the `power` mode at its last frame,
and the `thermal` state. **Not looked
at and still for ten seconds, it rests** (`state/rest.rs`): its own process
goes to EcoQoS and the lowest priority on Windows, which Task Manager marks
with its efficiency leaf, and to `SCHED_BATCH` on Linux; macOS's App Nap
does the same unasked (`power::qos::this_program`). It wakes before the
next frame is drawn or the window is looked at; the browsers and the
`snob` it starts keep their own rule. GPUI wakes
every window on each refresh on Windows (its `VSyncProvider` thread),
minimized or not: on a 164 Hz display a release build spends 0.9 to 1.2% of
one processor there, some 10 ms a second, and a debug build 1.6%.

The app's `Cargo.lock` holds a second GPUI, `gpui-fast`, that is never built:
GPUI's test support names it as an optional dependency, and Cargo locks what
a feature names whether or not it is enabled.

## Release and packaging

1. Changes land on `dev` by pull request; Dependabot targets `dev` weekly
   (cargo updates lockfile-only).
2. A release commit sets the version (subject `Snob CLI X.Y.Z`); `dev` goes to
   `main` by pull request, reviewed by `claude-code-review.yml`. **The
   release after 0.9.0's commit also moves `packaging/render.sh`'s
   description to the three writes**, in the `.deb`'s words: CI renders the
   released version's manifests and fails on any difference, and 0.9.0's
   say two.
3. Push a tag `vX.Y.Z` on `main`. `release.yml` refuses one that is not an
   ancestor of `origin/main` or disagrees with `Cargo.toml`, builds the five
   targets reproducibly, publishes `SHA256SUMS` and a provenance attestation,
   runs `packaging/render.sh`, commits "Point the formula and the manifest at
   vX.Y.Z" to `main` and cherry-picks it onto `dev`.
4. `Formula/snob.rb` and `bucket/snob.json` are read straight from this
   repository; `packaging/winget/` goes to `microsoft/winget-pkgs` by hand.
   All three install the cli edition. `packaging/install.sh` and
   `install.ps1` install the latest release (`SNOB_VERSION`,
   `SNOB_INSTALL_DIR`, `SNOB_EDITION=desktop|cli`): the desktop edition
   where `SHA256SUMS` lists it for the machine, else the cli edition, said
   so. A release up to 0.9.0 is verified as signed in `dennisgr7/snob-cli`,
   the repository's name then.

**Two editions of one release**, archived by `packaging/package.sh` alone
(the one definition of what each holds; it rebuilds 0.9.0's archives byte
for byte):

| Edition | Archive | Holds | Targets |
|---|---|---|---|
| desktop | `snob-desktop-v<version>-<target>` | `snob-desktop`, `snob` and `ffmpeg` (with its LGPL v2.1 license and source offer) | the two Windows ones, and Linux as `-gnu` (GPUI needs glibc); no macOS until there is a bundle |
| cli | `snob-v<version>-<target>`, and the `.deb` | `snob` | the five |

- The cli archive keeps the name every released snob updates from and
  Homebrew, Scoop and WinGet install from.
- The desktop edition's `snob` is the file the cli archive for that machine
  holds, taken out of it, never built twice; on Linux, the static one.
- The desktop edition's `ffmpeg` is a minimal LGPL build made per target by
  `packaging/ffmpeg/build.sh` from the source archive pinned (URL and SHA-256)
  in `packaging/ffmpeg/source.env`.
- **The app ships only when `apps/desktop/Cargo.toml` says the tag's
  version**; at `0.0.0` job `desktop` is skipped and the release is the cli
  edition's alone. Any other version is refused by `check` and by
  `crates/snob-core/tests/layers.rs`.
- `packaging/docker/Dockerfile` builds the cli edition into an image from a
  released binary checked against `SHA256SUMS`: Chromium, no root, no
  keyring (`--no-keyring`, `SNOB_MCP_KEY`), no self-update, data under
  `/data`. `release.yml`'s job `image` publishes it for each release, for
  amd64 and arm64, as `ghcr.io/dennisgr7/snob:<version>`, and `:latest`
  when it is the newest version, attested like the archives.

Workflows pin every action to a commit SHA with its version in a comment, and
start from `permissions: contents: read`. `claude.yml` and
`claude-code-review.yml` take effect only once identical on `main`.

## Git

- Work goes to `dev`; `main` takes only what `dev` has. Topic branches are named
  by kind and subject (`feat/ssh-remote-login`, `deps/rustls-0.23.46`) and
  merged into `dev` by pull request.
- Commit subjects are English sentences in the imperative, saying what the
  change does for the person using snob, with no type prefix and no final
  period ("Bind the tunnel's near end to loopback by name"). The body, wrapped
  at about 72 columns, says why: the failure, the change, what was measured.
  Dependency bumps name the advisories they answer.
- Never commit what snob produces (exports at the root, `tools/capture/out/`,
  anything under `/docs/`). A new root-level `.md` is ignored unless
  `.gitignore` lists it.
