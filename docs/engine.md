# The engine

## The door

- **Only `Engine::open` sets process-wide state**; a second open with another config is
  refused (`engine_open`).
- **The engine starts processes only through `EngineConfig::helper`** (the `snob`
  binary). With `helper: None` every start is refused (`no_helper`) and the browsers run in
  the host's own process. **A host whose binary may arrive while it runs says where it
  looks** (`EngineConfig::find_helper`): a start that finds none asks again, and one found
  is the engine's from then on, the owner of the browsers included
  (`Engine::look_for_the_helper`).
- **A walk's job is made by the engine** (`jobs::make`), whichever front asks for it: the
  app's `api::jobs::JobStart`, `snob __job start` and `--background` all make it there,
  and the one process started is the job's supervisor (`snob __job run`).
- **A host leaving in order calls `Engine::close` before canceling `EngineConfig::stop`**,
  so the browsers' rotated cookies are written back first.

## A use case

- **An agent's call meets what agents may do before its yes** (`Engine::permitted`,
  docs/mcp.md, "What agents may do"): a use case that writes names its actions
  (`UseCase::agents_actions`), and `Cx::confirmed` is true for an act let go there with no
  yes, which `Cx::account` records as `via: "allowed"`. The app's and the command line's
  calls pass by it.

- **Every `Document` is serialized through `snob_core::doc::json`**, so its keys sort the
  same way each time.
- **A look a host takes on a clock of its own goes through `Engine::look`**, which runs
  the use case as `Engine::run` does and records one that answered nowhere: nobody did
  anything. One that failed is recorded as any other.

## Adding an action

Give each use case that both the command line and MCP offer a parity test in
`crates/snob-cli/tests/parity/`.

## Migration status

**A new action is written as a use case; nothing is added to the older path.** The use
cases there are, are the list AGENTS.md keeps between its `api::entries()` markers.

## One engine, every front

A use case left out of a front says why in its `SPEC` (`Fronts`, `Offer::No`), which
`crates/snob-engine/tests/parity.rs` reads. What is not a use case is left out of a front
for these reasons, and a new exception of that kind goes in this list in the same change:

- **The Reels section is the app's alone** (the engine's `reels/`): the feed is a queue
  handed out to be watched, and every page past its first and every play report tells
  Instagram what the viewer showed, which only a front with a screen can say.
- **An agent starts a sign-in and never does one**: `login` is a use case
  (`api::accounts::SignIn`) whose request names an account or nothing and holds no
  credential; the person signs in, in snob's own browser. MCP offers it as `snob_login`
  (docs/mcp.md, "Signing in").
- **A pasted session is the command line's and the app's alone** (`snob login --paste`):
  it is a secret, which a request never holds and an agent never sees.
- **The app does not offer the `login` use case**: its sign-in is a flow of screens of its
  own on `accounts::login`, which draws each step and takes a pasted session too.
- **A post's like, save and repost, and their undoes, are the app's home feed's** until
  a like of a post opened by its address is recorded: each is sent for a post the feed
  served, with the token it was served with, which only snob's browser keeps
  (`api::writes::{LikePost, SavePost, Repost}`). A repost publishes to the person's
  followers, so it waits for a repost from a link besides.
- **A reel's like is the app's heart in its Reels section**: the app does not offer
  `api::writes::Like`, which names a reel by a link (`like::Heart`, `like::send`).
- **A story's like and its undo are the app's story viewer's** (`api::writes::LikeStory`):
  a story is liked from the viewer that shows it, which only the app has, and only one
  the home tray's gallery served to snob's home tab.
- **What the app's person looked at is the app's alone** (`looked/`): a story of Home's
  tray shown with Incognito off is marked seen, and its video's play reported, only
  through a pass the engine gives the host that opened it as `HostKind::DesktopApp`.
  It is no use case, so no front can offer it, and the setting is read again as each
  goes out (`crates/snob-core/tests/layers.rs`).
- **A write a person presses in the app is never held for the write bucket**: a repost or
  a follow it would hold past `snob_ig::pace::PRESSED_WRITE_WAIT` is refused at once,
  `budget_wait` with `retry_at`, nothing charged or sent. A repost's is checked as it is
  sent; a follow's before anything is read (`follow::Request::pressed`), since the
  CLI's and an agent's follow keep the wait they have.
- **MCP never offers `update`**: it replaces the binary the server runs, which then
  refuses every call (`upgraded`); `snob_status` says whether one is waiting.

## Workspace map

**`snob-ig` never drives a browser**: it only defines the page's request shapes.

Inside the engine, **which part a piece belongs to** is a question each part answers:

- `foundations`: does every other part stand on it, naming nothing above it but the store?
  What the host hands in (`host`), a failure (`exit`), a run's facts, the engine's
  sentences, and the values of Instagram's protocol a front may name (`ig`, `pace`,
  `pager`, `shortcode`, `tls`).
- `session`: does it live as long as a call acting as one account? The `Acting`, which
  account that is, its budget and cooldown, the views' cache.
- `accounts`: does it change or report which accounts are signed in, as a sequence of its
  own? Logins (`relay` from another machine), whose session is stored, an account's card,
  `status`, sign-outs and purges.
- `local`: is it the safe face of what is kept on this computer, read with no account in
  use and nothing sent? Directories, secrets, private files and locks, the disk, the old
  layout, `watch.toml`, the development flags, storage.
- `agents`: is it about AI agents alone? The MCP server's settings, key and client
  configurations, and the acts agents asked for.

The parts that may name each other are `crates/snob-core/tests/layers.rs`'s
(`ENGINE_MAY_NAME`, `ENGINE_NAMED_ONLY_BY`).

## Secrets, network and local data

### Secrets

A secret is a `snob_core::Secret`. The session is stored by `store/secrets.rs` and the MCP
key by `agents::mcp_server::key`; neither `SNOB_MCP_KEY` nor `SNOB_MCP_TOKEN` reaches a
child process (`jobs::NEVER_INHERITED`).

### Local data

What snob keeps on this computer, for how long, and what a sign-out or a purge removes is
in `store/` (`paths.rs`, `cache.rs`), `local/storage.rs`, `jobs/mod.rs` and
`platform/log.rs`.

- **`save_to` is written by the person only**, in `watch.toml`, never by a flag; snob never
  writes over a file already there.

### Signing out

The order of a sign-out, shared by `logout`, `purge` and an agent's `snob_logout`, is
`leave` in `accounts/logout.rs`.

## The system's own calls

Why the code in `platform/system/` and `store/` that calls the system is shaped as it is:

- **The browser is created suspended** (`pipe.rs`), so it joins its job before a single
  instruction of it runs: created first, there would be an instant in which a browser
  exists outside the job, and that instant is the whole of what the job protects against.
  The test's own child (`tests/browser_pipe/desktop.rs`) is created suspended for the same
  reason, with a console of its own that has no window, which what it starts shares.
- **The job's handle is closed first** when a browser is let go: closing the last handle
  to the job is what takes the browser down, whether or not anything killed it.
- **The parent's copies of the pipe's ends are closed** once the child has its own: a pipe
  stays open while any handle to either end is, so the reader would never see the browser
  leave.
- **A parent is checked against `getppid` after its pidfd is held** (`parent.rs`): opened by
  pid, it is still this process's parent only if this one has not been adopted meanwhile,
  and asked after, a pid used again cannot pass for it. On Windows, which hands a parent's
  pid to the next process and never changes it here, a process created after this one
  cannot have started it: the parent is gone and the pid is somebody else's.
- **A protected DACL** (`fs_security.rs`, `PROTECTED_DACL_SECURITY_INFORMATION`): without it
  the inherited entries stay. Each ACE type it can produce puts its SID right after the
  access mask, one `u32` past the header.
- **The local socket's owner is set** (`local_socket.rs`), not left to the token's default,
  which for an elevated process is the Administrators group: the owner is what the other
  end checks.
- **The scheduling class goes through the system call** (`power/qos.rs`), since musl does
  not implement the C library's function; moving between `SCHED_OTHER` and `SCHED_BATCH`
  is allowed unprivileged and leaves the nice value alone.
- **A decrypted blob is wiped before `LocalFree`** (`store/secrets.rs`): on the decrypt path
  it is the session in the clear, and the heap gets it back as it is.

## What the browser costs

- **A tab nobody uses is closed** (`headless/idle_tabs.rs`), the home tab and the reels
  tab each on its own clock; the account's tab stays. With nobody waiting on the browser it
  goes after two minutes: longer than `HOME_FRESH`, so a home page read again so late is
  loaded again anyway and the closing costs no document, and longer than the slowest step
  between two pages, so a slowed read of the feed keeps the document its cursor came from.
  The clock is looked at once a minute, so it is three minutes at most. With somebody
  there it goes when an unused browser would (`IDLE`), which matters while a walk keeps
  the browser open. The next read that needs the tab opens it.
- **A tab goes to `about:blank` before it is closed.** A page sends its last requests as it
  is left, and closing the target ends snob's hold on them: a beacon the guard refuses in a
  living tab reached the test server when the tab was closed outright (Chrome 159 on
  Windows, December 2026).
- **The caches the browser makes again are removed past 96 MiB**, before it starts and
  under its profile's lock (`headless/caches.rs`). Nothing of the session is in the list: no
  cookies, no storage, no service worker. The pages' own cache is held to 100 MiB by
  `--disk-cache-size`.
- **A browser with no window keeps no spare page process**
  (`SpareRendererForSitePerProcess`): Chrome holds one ready for the next site, and snob's
  tabs opened no slower without it. Chrome reads the last `--disable-features` alone, so
  the names go in one.
- **Measured, and left out.** On Chromium 156 (Debian, arm64, five interleaved passes over
  a page made for it, December 2026):
  - `--disable-background-networking`, `--metrics-recording-only` and `--mute-audio`
    changed nothing: the same memory, the same processor time, and the browser still spoke
    to its maker.
  - `--disable-gpu` changed nothing either, and would draw in software what a page can read
    of the graphics card.
  - `--process-per-site` saved 45 MB with three tabs open and nothing clear at rest. The
    tabs would share one process, and fall together.
  - Refusing pictures and fonts to the page saved 197 MB with three tabs open. A browser
    that asks for the page and none of its pictures is one Instagram can tell apart, so it
    is not done.
- **A picture is asked through the account's tab** and only falls back to snob's own client
  (`fetch_asset`). It costs about 19 ms more for 400 KB on loopback, and keeps the
  browser's own handshake and headers on a signed address. Videos and tracks are too large
  for the pipe and already go the other way.
- `cargo test --release -p snob-engine --lib what_the_browser_costs -- --ignored
  --nocapture`, on Linux, measures it (`headless/measure.rs`).

## Updates

How snob was installed decides how it is updated, and an install is updated as the edition
it is: `platform/update/` (`how.rs`, `edition.rs`, `apply.rs`) holds the rules, and `app.rs`
the desktop app's part.

**On Windows the desktop edition updates through the release's installer**
(`snob-desktop-v<version>-<target>-setup.exe`), checked against `SHA256SUMS` as an archive
is, and run silently with `/DIR` set to the directory snob lives in, so a copy
`install.ps1` put elsewhere is updated where it is (and is the installer's from then on).
The release stops shipping the desktop zip, and the installer keeps what an archive cannot:
the entry in the person's installed apps, the Start menu, the PATH. A release without the
installer for the target is still taken from its zip. Before the installer runs, each of
`snob.exe`, `snob-desktop.exe` and `ffmpeg.exe` is renamed to `.old` and a copy put back in
its place: a running program's file cannot be written over, the installer would otherwise
close the very copy waiting for it (`/NOCLOSEAPPLICATIONS` as well), and it keeps the app
on an upgrade only when it finds `snob-desktop.exe`. A failed run puts back what it took
away; the `.old` files go at the next start. What runs the installer is `apply::Setup`, so
tests never start one. `install.ps1` installs the desktop edition the same way. The
command line alone, and Linux, keep their archives, whose names are a contract
(docs/release.md).

## The desktop app's settings

The engine is their one owner (`api::app::Settings`): `app.json`, moved once from the
app's `desktop.json`, and the entry that starts the app with the system
(`platform::system::autostart`), which replaces or removes only what snob wrote. Whether
the app is installed, and why that check holds on each system, is in
`local/app_settings.rs`. `incognito` is on unless `app.json` says `false`, a file that
does not read included; only `looked/` acts on it, reading it again as each signal goes.
`keep_in_tray` is off on macOS until somebody turns it on (docs/app.md, "At rest").

## Flags

A development flag never widens a rule of the engine (`crates/snob-core/tests/flags.rs`).
The registry is `snob_core::flags::Flag`; how a build resolves it is `snob_core::flags` and
`local/flags.rs`.

**Removing a flag**, once what it gates ships or is dropped: the code reading it keeps
the branch that stays, then the variant goes. A file still naming its id is left as it is,
and an older snob reading it still knows it.

## Rust

- **Instagram's answers are classified in `snob_ig::error`** (status codes lie; the body
  says why); everything in `snob_ig::model` but `pk` is optional.
- **Every dependency and feature in a `Cargo.toml` says why it is there.** No OpenSSL and
  no `ring` on any target; `aws-lc-rs` only as the provider under rustls, on the four
  targets that build it.
- **`snob`'s release profile is `panic = "abort"`**: no destructor runs on a panic, so
  durable state is committed as it is made, and code fed by a browser never panics.
- **Crash reports**: a native crash (`platform::system::crash`) records no minidump: one
  carries stack memory, which may hold a name or a token.
- **Every future `main`, `run` and `dispatch` awaits goes through `boxed`** (`main.rs`), a
  new command's arm included, or a debug build overflows the 1 MiB main stack on Windows.

## The monitor

`automation::monitor` runs `snob watch` and a timer's `watch once`. Its rules (what a run
compares against, when a post is new, the delivery queue, the schedule, the report's wire
form) are in `automation/monitor/` and `snob_core::watch`.

What it reads of posts, and how often, is docs/instagram.md, "The monitor's posts".

## Automations

`snob watch` and the app's automations are one thing: steps on a canvas joined by arrows
(`snob_core::automation`), run by `automation::automations`, whose code holds the
rules of a run.

- **A run says what it reads as it goes** (`automations::going`): the list it walks and
  how far, in `shared.db`'s `meta` every 2 s at most, for a front that shows a run going
  (`AutomationInspect`'s `Going`). No column: an older snob refuses a newer schema.
- **While the desktop app is open it tells of every run itself**, so it says so each
  minute (`notify::app_tells`) and "Notify me" shows no notification of its own beside
  the app's (`notify::left_to_the_app`).
- **A paused automation keeps its steps and its schedule** (`Automation::paused`) and
  is never due (`next_run` says `Never`) until it resumes; a run started by hand still
  goes. Only a paused file says so, so an older snob reads every other one, and
  `watch.toml` is never paused: its schedule is the file's.

## The system timer

`snob watch unit --install` (`platform::system::service`) puts a timer in place for the
user running it; `service/mod.rs` holds what each system needs.
**Unverified**: a headless browser in Windows session 0 with nobody signed in.

## Telemetry

What snob records of its own use is `snob_core::telemetry` (the vocabulary),
`snob_engine::telemetry` (the recorder) and `store::telemetry` (the file); nothing sends it.

Whether it records is the environment first, then the setting (`telemetry::setting`):
`DO_NOT_TRACK` on records nothing; then `SNOB_TELEMETRY` set to an off value; then
`SNOB_TELEMETRY` set to an on value leaves it to the setting, which is how CI records on
purpose; then `CI` or `GITHUB_ACTIONS` on records nothing; then the setting. A switch is on
as `platform::system::env::flag` reads it: empty, `0`, `false`, `no` and `off` are off. A
development build records as a release does: nothing gates on the build type.

A new use case, call, error class, command, tool or argument, screen, flow event or app
action needs its telemetry token; a test holds each of these but `FlowEvent`.

## Reading what people handed over

`cargo xtask telemetry <export>...` runs the example `telemetry-summary` of `snob-engine` on
exports a person handed over; its source says what it prints.

## Costs worth knowing

A walk is not compute: about 0.69 s of CPU for a 12,000-follower walk against some fifteen
minutes of pacing. Optimize for requests sent and binary size.

| Setting | Measured | Where |
|---|---|---|
| `opt-level = "s"` | 23.7% off the Windows ARM64 binary; at most +7.7% on CPU-bound exports | `[profile.release]` |
| Static CRT on Windows | +126,976 bytes; imported DLLs 20 down to 11 | `.cargo/config.toml` |
| Feature `xlsx` | about 498 KiB and six crates | `crates/snob-cli/Cargo.toml` |
| Windows keyring without `search` | 863,744 bytes, 11.4% | `Cargo.toml` |
| Feature `mcp-http` | 486,912 bytes, 4.8% of the Windows x86-64 binary | `crates/snob-cli/Cargo.toml`, `crates/snob-mcp/Cargo.toml` |
| Feature `preview` | 102,400 bytes, 0.9% | `crates/snob-cli/Cargo.toml` |
| What snob records of its own use | 739,072 bytes, 5.0% of the Linux ARM64 binary; `whoami --offline` from 2.5 to 3.7 ms on a Raspberry Pi 5, its events written as it leaves, 2.8 ms with `SNOB_TELEMETRY=0` | `snob_core::telemetry`, `snob_engine::telemetry` |
