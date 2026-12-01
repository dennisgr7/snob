# The desktop app

`apps/desktop`: a GPUI window on the engine, linked in process, in a workspace of its own.

> First draft, 2026-11-29: the sections below `Moved from the old AGENTS.md` were moved
> here whole and not yet rewritten. Where one of them and the code differ, the code is right.

---

Moved from the old AGENTS.md:

`apps/desktop/`: a GPUI window on the engine, linked in process, **from a cold
start to somebody signed in and welcomed**: the frame and its band, signing
in through snob's own browser window or with a pasted session ID, several
accounts, signing out, a command palette, and the settings: the theme and
the language chosen over the system's, the log; the agents' section, the
MCP server's settings as the engine keeps them (`api::mcp`, the same
`snob mcp settings` changes): the writes and how many a day, what a yes in
the chat confirms, any account, the card, where downloads go and the HTTP
address (shown, changed from the command line), the key named by its
fingerprint, and a client's configuration, the address and the key copied
on a press; and last, so what deletes ends the page, what snob keeps on the
computer: the disk it is on, and each account's, signed in or not, with
its cache to clear and its history to delete after a question. A clearing
or a deletion is the shell's and runs on in the engine whatever screen is
shown. Once somebody is signed in the frame
opens on a rail of sections (home, search, reels, automations), and the band
holds a way back over every step taken (`state::flow`'s trail, at most
`MOST_STEPS_BACK`; also Alt+Left and the pointer's back button), out of
the editor and an automation's page first. Home lists the scans stored
(`api::history::Scans`, as `snob scans`), the account in use's own first with
its counts and what moved since the scan before, then other accounts'
newest first, each row opening its profile, a scan going said on its row
with how far it is and a Stop, and with none how to make the first; search
is a title until what it shows comes next; reels plays the feed in a fitted
9:16 video column (`state::reels`, `ui::screens::reels`,
`ui::screens::reels_comments`, `ui::shell::reels`, `backend::engine::reels`,
`player/`), checking `ffmpeg` upfront before opening the feed, starting muted
(remembered in `desktop.json`), playing silently on the wall clock where
there is no sound output or the one there asks for no sound for 500 ms
(`player::pace`), stepping by keys (`j`/`k`, arrows,
`PageUp`/`PageDown`, `Space`, `m`, `l`, `c`, `s`) and wheel/touchpad,
reporting one play start when frame 0 plays visibly, pausing without
auto-resume on focus loss, hide, sleep, shutdown, rest, or leaving, liking
and unliking with `Heart` coalescing (on its own task so leaving does not
abandon an in-flight like, disabled in a cooldown), reading comments and
first-page reply threads in a focus-trapped `SnobComments` side panel with no
text field, sharing via `reels-share-menu` (copying a clean
`https://www.instagram.com/reel/<code>/` link via
the app's `system::reel_address` and saving to Downloads or a chosen folder via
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
copying the username, the profile's link or its ID), the card of the
two lists (their counts, which open them, and its action, Scan), the highlights, and three tabs whose posts read on
as their end nears (a post Instagram labels for AI, made or edited with
it or detected, marked "AI info"), laid out with the card above the posts or beside them.
The profile's **Scan** reads both lists once, as a job of the `snob`
beside the app (`jobs::scan::start`; without one it is disabled
and says so), after the app's question has said what it costs (accounts, time,
how many days it waits for the day's accounts, what is left of them, and for
another account the consent), and offers no yes for a list past one
walk's cap, a list another snob reads or a pause; it goes on when the
page is left or the app closed, says its list, how far and a rest on the
page (in the card, as far as the band says), on Home and in the band, and
can be stopped, what was read kept. After it the two lists stay the card's
main counts, and its crossings come small under them: its friends (mutual
on another's), fans, those not following back and, on another's, who of
the account in use's following follow it, each opening its set, each count
of one said in the singular; a line on the scan stored closes the card. A list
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
is stored with nothing sent (`api::lists::StoredScan`, through the pairs
the engine last crossed, `cross::Crossings`, so a set chosen after another
reads no list again until a newer pair is stored): the list screen on that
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
  (`auth.rs`, `automations.rs`, `mcp.rs`, `profile.rs`, `reels.rs`,
  `scans.rs`, `storage.rs`) calls what a command calls (`snob_engine::{actions::{fetch,
  history, lists, media, posts, profile, writes}, automation::automations,
  jobs, browser, platform::{ffmpeg, files, log, system}, reels,
  session::{account, app, cache}, foundations::exit, accounts::{login, logout,
  viewer}, local::storage}`);
  **a scan is a job of the `snob` beside the app** (`jobs::scan`),
  its cost the dry run's (`actions::lists::estimate::estimate_for`) and what
  it stored the engine's pair, crossed and filtered there
  (`actions::lists::cross::kept_in`, `Scanned::set`, `tallies`,
  `actions::lists::people::followed_by`).
- **A view never waits on the engine**, which runs on a tokio runtime of two
  threads of the app's own (`runtime.rs`). A view asks through
  `backend::Backend` — composed of seven domain sub-traits (`AuthBackend`,
  `ProfileBackend`, `ScansBackend`, `AutomationsBackend`, `StorageBackend`,
  `ReelsBackend`, `McpBackend` in `backend/mod.rs`) — and is answered on a channel; the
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
  (`snob_engine::local::storage`), never a session, a list or a log.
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
  scan `.ftl`. **An engine's sentence is never shown as it is written**, in
  English inside an app that may speak another: the backend answers why in a
  word of the app's (`RunRefused`, `NotKept`), the page says it in its own
  words, and the engine's sentence goes to the log.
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
  never sent. **The MCP key reaches the clipboard alone**, on the person's
  press, and the screen names it by its fingerprint.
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

- **`logic` links three test binaries**, run by `cargo test` (one process a
  binary, its tests on threads): `tests/app/` (the window in process on the
  scripted backend, and the player, each file a module, `common/` beside
  them), `tests/engine.rs` and `tests/engine_reads.rs`. The two on the engine
  stay alone: each points every client at a fake Instagram of its own, only
  `engine_reads` sends through a page, and each starts the process's log, so
  neither shares a process. A new file of the window's goes in `tests/app/`
  as a module (`main.rs`). One binary for the window links the app once
  where each file linked it again: on a Raspberry Pi 5 with mold, after a
  source of the app is touched, the tests build in 26 s instead of 64, `cargo
  test --features testing` runs whole in 168 s instead of 201, and the
  binaries are 1.34 GB instead of 4.27, the same 666 tests passing.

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
  runs the Linux ones in Docker under Xvfb, with a browser in the image and
  a window manager (openbox) on the display, without which no window is
  ever looked at and Reels never plays (`tools/ci/desktop.sh` runs the
  workflow's lines; the workflow, the container and `cargo xtask ci` start
  the window manager with `tools/ci/with-a-window-manager.sh`). The source-reading
  guards of `crates/snob-core/tests/` read `apps/desktop` too, from the root.

### What is verified, and what is not

| | |
|---|---|
| Windows 11 x86-64 | lints, the five suites of a change, the two nightly ones |
| The hidden window (Windows) | the visual suite hidden matches every picture approved shown, 233 of 246 to the pixel and the rest but for a caret's blink; the watch, which hears every window shown and every change of the foreground, and the foreground read every millisecond through a whole `quick` saw none of the run's |
| A display scaled past 100% | **not tested**: every run of the harness draws at 100% |
| Linux x86-64 (glibc) in Docker under Xvfb with openbox, on Mesa's CPU Vulkan | lints, and the suites of a change but for the pictures: GPUI does not draw the window to a picture there, and the visual suite says so |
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
