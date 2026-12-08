# The desktop app

`apps/desktop`: a GPUI window on the engine, linked in process, in a workspace of its
own. It goes from a cold start to somebody signed in and welcomed, and from there to
their scans, profiles, reels and automations.

## A workspace of its own

It has its own `Cargo.lock`: GPUI brings some 500 crates and does not build for musl.
Build and test it from `apps/desktop`. No line of `ci.yml` builds it, and `Formula/`,
`bucket/` and WinGet know nothing of it. `release.yml` builds it into the desktop edition
only once its version is the release's (docs/release.md, "Release and packaging"). GPUI
comes through `gpui-kit`, pinned exactly, everything from crates.io.

The app's `Cargo.lock` holds a second GPUI, `gpui-fast`, that is never built: GPUI's
test support names it as an optional dependency, and Cargo locks what a feature names
whether or not it is enabled.

## What it shows

### The frame

- **Signing in** through snob's own browser window or with a pasted session ID; several
  accounts; signing out; a command palette. **A first way in shows how far it has come**
  (`state::flow::onboarding`, `screens::progress`): choose how to sign in, sign in, and
  read the notice while it is due, as round marks over the name of the step, at the top
  of the panel on the way in's screens and above the notice on Home; one progress bar to
  a screen reader, its value the same words, with no heading and nothing to press. Not
  when an account is added beside another, nor when a session stopped working.
- **The command palette** (Ctrl+K, Cmd+K on macOS, `ui::palette`) lists what the screen
  can do, each command with its drawing, what it does in a line and its keys, under its
  group's heading (Go to, Account, Diagnostics) while nothing is typed. **What is typed
  ranks them** (`state::commands::rank`), whatever the case and the accents: a name that
  starts with it, then one with a word that does, then one that holds it, then one whose
  letters are in it in order from the start of a word; a command found only by what it
  does (by the start of its words) after every name. The arrows keep the row chosen in
  sight, and a legend at the card's foot shows the list's keys, which the card also says
  to a screen reader in a sentence.
- **Once somebody is signed in, the frame opens on a rail of sections** (home, reels,
  automations; Search only where its flag is on, below). The band holds a way back over every step taken (`state::flow`'s
  trail, at most `MOST_STEPS_BACK`; also Alt+Left and the pointer's back button), out of
  the editor and an automation's page first.
- **After a failure worth it, or at the next start after a crash or a failure nobody
  watched, a question over the screen offers an export** of what led to it
  (`ui/offer.rs`, `telemetry::offer`): "Export…" writes the failures' file into a folder
  the person chooses, "Not now" puts it away for every front. **It is answered before
  anything else**: a press outside does nothing, focus starts on "Not now" and stays in
  it, Escape is "Not now", and the palette does not open over it. The shell asks for the
  offer waiting when it loads and again each time this process raises one
  (`TelemetryBackend::offers`), and the app shows a given offer once, and once a run:
  one raised after the person answered one is taken as shown, and a failure within a day
  of an answer raises none (a crash always does). It waits while a
  menu, a question or a sheet is over the screen. The crash card on Home stays: it is
  the report; the question is the record.
- **What scrolls shows through what stays over it.** The band is the frame's color at
  `frame::VEIL`, and a screen's heading stays over its list in the panel's color at the
  same (`ui::scroll::Stays`: Settings, a list of people, Automations and an
  automation's page, a profile's tools in the split layout, a reel's comments), the
  list fading into it. **GPUI blurs nothing inside the window**, so this is a veil of
  plain color, and it is opaque where the system asks for more contrast or less
  transparency. A heading that stays is drawn after its list, so a screen reader meets
  it after the list; Tab still reaches it first (the list is a tab group).
- **On Windows 11 from 22H2 (build 22621) the frame is laid on the system's material**,
  Mica Alt (`Look::backdrop`, `Settings::material`, `system/windows.rs`). The frame's
  root is `Palette::backdrop`, a veil of its color (`#e6e6e6` at 90% light, the frame's
  `#1a1e24` at 92% dark) through which the material shows; the panel stays opaque. The
  band has no color of its own there: it is the material the sides are. **Nothing is
  painted in place of the material**, since nothing can paint it: no corner over the
  panel, which would read as a patch beside the real one. So the panel holds still
  below the band, truly rounded, and the screen scrolls inside it rather than under the
  band; the shadow inside its sides takes the panel's rounded shape. **The light veil
  is not the frame's `#eeeeee`**: over a white desktop no alpha of it sets the panel
  apart. The tokens' tests hold every text color on the frame, the focus ring and the
  panel's edge over a black desktop and over a white one. The window is told in
  the frame's render, from the same look it is drawn with, so the material and the frame
  never disagree, and every change of the look (the system's settings, a theme chosen)
  reaches it. On the material GPUI draws text in grayscale, not ClearType. **Opaque**
  under more contrast, less transparency or the battery saver, below build 22621, with
  `GPUI_DISABLE_DIRECT_COMPOSITION` (what is translucent would land on black), where the
  theme chosen is not the system's (the system's tints the material), and in every test
  build. **Opaque on macOS and Linux**: macOS's vibrancy follows the system's appearance,
  not the theme chosen, and names no material the app can pick; a Linux desktop blurs
  behind a window only on some compositors.
- **What floats over the screen is on glass** (`tokens::Glass`, `ui::parts::glass`): a
  dialog, a menu, the palette, a list of choices and a tip. A neutral fill, white at
  0.86 in the light theme and near black at 0.88 in the dark, the least at which every
  text color holds AA over pure black and pure white (the tokens' tests); what has no
  veil under it, a menu, a list or a tip, at 0.96, so the words under it do not read
  through its own. It has a soft edge, a hairline of light inside its top, and a large
  soft shadow; **no color of its own, never the pink**. A row under the pointer or
  chosen on it lays the text's color over it. It is opaque, the panel with the control line round it and the shadow a card
  had, under more contrast, less transparency and the battery saver. What is part of the
  screen is not glass: the filters' sheet, a reel's comments, the editor's panels, and
  the picture viewer's dark backdrop (its menu is glass).
- **Every dialog has one shape** (`ui::parts::dialog`): a header with the dialog's
  drawing in a tile, its title and an X, what it holds (scrolling where the window is
  short), and its answers at the right of a foot set off by the glass's edge, the one
  that does it last. **The X does what Cancel does**, recorded the same, and is named
  "Close" and the title, apart from the window's own Close; where a dialog's one answer
  was to close ("About this account", what snob recorded, how to connect a client) the X
  is that answer and focus starts on it. The two offers have no X: each is answered
  before anything else, and an X would be a "Not now" that does not say so.
- **Keys are shown as caps, from one table** (`ui::keys`, `ui::parts::kbd`): the account
  menu's Settings and the palette's rows show theirs, the band's way back says them in
  its tip, and each control tells a screen reader the same keys (`aria-keyshortcuts`),
  bound from the same row, so a shortcut shown is the one bound.
- **A picture under the band lights it** (`ui::glow`, `state::glow`), as frosted glass
  would: a profile's posts and its highlights' covers as they scroll under it, and in
  Reels the still of the reel left above, which goes on under it. Each picture is
  read once into a few colors per column, and each color is drawn as a rectangle blurred
  with a deviation of 16 px (a box shadow, GPUI's only blur) and cut at the band, so the
  light follows the scroll and a reel's step with no motion of its own. A color comes in
  over 260 ms from the band's own and goes out over 250 ms when its picture is drawn no
  more (120 ms under less motion). It is held to the band's contrast: 4.5:1 for the
  words in both themes, and the pink name told from it by 1.9:1 and by 0.25 in Oklab,
  so a pink picture pales under it. A frame draws at most 96 such
  rectangles, the most lit pictures keeping their columns and the rest their mean. **The
  reel playing is never read**: it is 52 px under the band, out of the blur's 48 px, and
  reading a video each frame is a cost this does not pay. Nothing glows where the veil
  is opaque (more contrast, less transparency, the battery saver).
- **A control answers the pointer** (`ui::lively`, `state::touch`): a wash that comes
  and goes under it, a flash as it is pressed, and, where the control is a drawing
  alone, the drawing dipping under the press and popping as what it stands for turns
  on. Under less motion the wash is at once and nothing changes size. Rows of a list
  and the window's own buttons keep the plain wash.
- **What is on or off shows the change** (`ui::turns`, `state::touch::slide`): a
  switch's thumb slides across and lands on a spring (`motion::spring`, a little past
  its end once), a box's tick grows into it, and the fill of a segment, a chip or a
  switch's track fades from the state it left. Under less motion each is there at once.
- **What opens over the screen comes in, and its veil lifts after it** (`ui::arrive`):
  a dialog and the palette fade in while they rise onto their place on the spring, their
  glass growing into its place from 8 px inside it on the same spring (no transform, so
  nothing they hold is laid out again), the veil behind darkening with them; the
  account's menu and a list of choices drop from what opened them. A dialog gone leaves
  its glass, with nothing on it, fading and sinking over `motion::MODAL_EXIT` while its
  veil lifts over `motion::VEIL_LIFTS`; a menu closes at once. Under less motion each is
  there at once and gone at once, since the harness takes its pictures as soon as the
  controls hold still and a fade moves none. **At rest all of it is drawn exactly as
  without it**, and asks for no frame.
- **Search follows its development flag** (`search`, shipped off; engine, "Flags"): the
  sections offered are `Place::shown(flags)`, so with it off the rail, the palette and
  `Go` leave it out, and with it on all three offer it. The backend's load carries the
  engine's flags (`Loaded::flags`, read again from `Engine::read_flags_again`), at the
  start and whenever the window is looked at again; `Flow::follow_flags` takes them, and
  a section turned off while it is shown gives way to home and leaves the way back. The
  app has no page or control for the flags. Its screen stays in the code, a title until
  what it shows comes next, and so do its approved pictures; the harness starts the app
  without `SNOB_FLAGS`. Offering it for good takes shipping the flag on and the
  harness's `search` entry in `SCREENS` (`examples/harness/suites.rs`), with its step.

### Home

Home's title greets the person by the first word of the account in use's full name
(`state::greeting`, the `greeting-*` messages): one of the hour's own (morning,
afternoon, evening, night) or a general or playful one, chosen from the hour, the day and
the account, so it does not change on a redraw, and said without a name when the account
has none. The rail and the palette still say "Home". A test build not told the moment
(`ui::now::steady`) greets as at one fixed moment, so the pictures do not depend on the
clock.

Home lists the scans stored (`api::history::Scans`, as `snob scans`): the account in use's
own first, with its counts and what moved since the scan before, then other accounts'
newest first, each row opening its profile. A scan going is said on its row with how far
it is and a Stop; with none, Home says how to make the first. Until it is read here, a
card says what snob records of its use (`telemetry::notice::TEXT`, the words the
command line says once), with "Got it" and "Settings", which opens the usage record's
section; either marks it read for the app (`notice::shown`, `Front::App`). At the end of
a first way in, its last step is shown above the card.

### Reels

The Reels section plays the feed in a fitted 9:16 video column (`state::reels`,
`ui::screens::reels`, `ui::screens::reels_comments`, `ui::shell::reels`,
`backend::engine::reels`, `player/`):

- it checks `ffmpeg` before opening the feed, starts muted (remembered in
  `desktop.json`), and plays silently on the wall clock where there is no sound output or
  the one there asks for no sound for 500 ms (`player::pace`);
- it steps by keys (`j`/`k`, arrows, `PageUp`/`PageDown`, `Space`, `m`, `l`, `c`, `s`)
  and by wheel or touchpad;
- **the reel before and the one after show at the column's top and bottom**
  (`state::reels::column_room`, `PEEK`): dimmed cards the panel cuts, each a still and
  its author, and a click on one steps to it. The one before is the last frame it
  showed; the one after is the first frame of the reel the player already started
  ahead (`PlayerEvent::Peek`), so a peek asks Instagram for nothing. On a step the
  column slides from where the peek was (`state::reels::slide`, `motion::REEL_STEP`);
  under less motion it does not move. A peek is for the pointer alone: the arrows
  beside the reel and the keys are how everything else steps. The reel shown starts
  under the title at any size of text (`TITLE_REACH`), and the title is drawn after
  the column on a veil of the panel, so where a narrow window brings the column under
  it, a peek passes under the title;
- **a step back is drawn at once**: the files of the `KEPT_BEHIND` (3) reels before the
  one shown stay on disk with the picture last drawn of each (`backend::reels`), a reel
  whose files are there opens without the account opened again, and the player keeps the
  reel before started ahead from its first frame (`Player::keep_behind`), so it plays as
  the next one does. What is kept stands alone for `KEPT_ALONE` (250 ms) before the ring
  says the reel is still opening;
- a press on a control over the video (the mute toggle) never reaches the video, which
  pauses on a press going down;
- it reports one play start when frame 0 plays visibly, and pauses without resuming by
  itself on focus loss, hide, sleep, shutdown, rest, or leaving;
- it likes and unlikes through `Heart`, which coalesces presses, on its own task so
  leaving does not abandon a like in flight, and disabled in a cooldown;
- it reads comments and first-page reply threads in a focus-trapped `SnobComments` side
  panel with no text field: the reel's own words whole at the top, then each comment
  with its author's initial in a circle (a comment brings no picture), its likes as a
  heart and a count, and its replies opening under it;
- it shares through `reels-share-menu`: a clean `https://www.instagram.com/reel/<code>/`
  link copied (`system::reel_address`), or the reel saved to Downloads or a chosen folder
  without overwriting (`reels::save`);
- it clears its scratch directory on exit;
- it counts how each reel played on the player's own thread, as sums
  (`player::pace`, `Played`): how its pair was started and how long the first
  frame took from the play asked for, how long it played less its pauses,
  frames shown, late (past their time by more than a frame's interval) or
  skipped, the longest wait between two, stalls (the frames' channel empty
  `STALL_AFTER`, 250 ms, past a frame's time), the sound output's underruns,
  loops, and whether it stayed muted. They are handed over once, when the
  reel stops being the one shown (`Player::close`, saying next, previous,
  left, failed or closed), and recorded without which reel it was; nothing
  of it reaches the play report.

### Automations

- **An introduction** shown once an account, then a grid of cards with its search, each
  the automation's steps in words and when it runs. **A card's menu** (a right press, or
  Shift+F10) offers "Run now" first, then "Rename", "Open editor" and "Delete"
  (`ui::automations_menu`); `watch.toml`'s automation is neither renamed nor deleted from
  the app.
- **The introduction's grid**: 44 px cells drifting down and to the right at about 10 px
  a second, which breathes within a fifth of that once every 17 s, with a wave of light
  across it every 7 s whose crest lights about half the crossings in pink, each at its
  own moment, rising in about 0.4 s and fading over 1.2 s with a short trail back the
  way the wave came. Its lines sit on whole device pixels. It eases in and out over
  600 ms, drifts only while the window is looked at, and stops under less motion (at
  once) and under the battery saver or macOS's Low Power Mode
  (`state::automations::{Drift, DriftingGrid}`). A frame of it reuses its buffers and
  works out its light once a line, not once a stroke.
- **Deleting is asked first**, from the menu or the trash beside an automation's pencil:
  focus starts on "Cancel", Escape is "Cancel", and a yes removes it with its history, its
  library and its webhooks' secrets (`Backend::remove_automation`), then shows the list.
- **An automation's page**: its runs on the left, each said in the app's language with
  what it found, and "Running" while one goes; its flow in words, a pencil to edit, a
  trash, and a run now; and its library (`Backend::automation_library`, docs/engine.md,
  "Automations"), a grid of rounded squares with their pictures (a video or a list of
  accounts shows its drawing) or, chosen above it, a list; each result opened in the
  system's viewer or shown in its folder, one gone said so. "Next run" adds that it waits
  until snob is running when no scheduler
  asked in the last 30 minutes (`Backend::scheduler_alive`).
- **An editor on the engine's automations** (docs/engine.md, "Automations"): steps put
  from the panel (a kind of step at a time, searched on the panel's title line, and held
  at the triggers until the automation has one), moved, joined by an arrow that sticks
  to a step it may join (`state::automations::snapped`), configured in a dialog (a
  schedule, an action's account and consent and "only what changed", a webhook with its
  token and signing key, typed hidden and kept in the keyring), and
  disabled from a node's menu. **"Only what changed" is an action's setting**, on for a
  new one; the panel no longer offers it as a filter, and one drawn before is still shown
  and can be taken off. It is **kept at every change** with undo, and an unfinished one is asked about on
  leaving (discard, or back to the editor). An action's account is suggested as its name
  is typed.
- **A schedule** is chosen by how often it repeats (a year, a month, a week, a day) or
  typed as `watch.toml` writes it (Advanced); **what the choices cannot show opens in
  Advanced and is kept as written** (`state::schedule`).
- **The automations run in the command line's scheduler**, never in the app's process:
  while the app runs, its window open or not, it starts `snob watch once --when-due`
  every 15 minutes of the time of day (`background::Asks`, looked at every minute, so a
  wake from sleep asks within a minute instead of waiting out a timer that stopped),
  which decides what is due (`Backend::run_due_automations`). A test build starts
  nothing.
- **Saving a first automation with a schedule offers, once, to start with the system**
  (`ui::start_offer`, `Prefs::offered_start_with_system`), unless it already does.

### A profile page

From the account's menu (and the palette), the account's own profile page; the same page
for any other account opened from one of its lists:

- the picture, grown from the page into a viewer of its own and back, zoomed, copied or
  saved there; the names and the bio;
- a bar with the view, the layout and the options: open in the browser, "About this
  account" (whose three rows are not read yet), and copying the username, the profile's
  link or its ID;
- the card of the two lists: their counts, which open them, and its action, Scan;
- the highlights, and three tabs (posts, reposts, tagged) whose posts read on as their
  end nears. A post Instagram labels for AI, made or edited with it or detected, is
  marked "AI info". The card sits above the posts or beside them.

### A scan and its results

- **The profile's Scan reads both lists once, as a job of the `snob` beside the app**
  (`jobs::scan::start`; without one it is disabled and says so), after the app's
  question has said what it costs: accounts, time, how many days it waits for the day's
  accounts, what is left of them, and for another account the consent.
- **It never reads past the day's accounts**: it waits for them. `snob scan --same-day`
  and `snob_scan`'s `same_day` read past them on purpose.
- **It offers no yes for a list past one walk's cap** (the engine's
  `ListEstimate::truncated`, past `pager::HARD_PAGE_CAP` pages), a list another snob
  reads, or a pause. Its scan is read to be crossed, and such a list never ends whole,
  so the yes would spend the day's accounts on a scan that shows nothing. `snob scan`, a
  job's `scan` and `snob_scan` walk it, their dry run says so, and what was read is
  served as cut short.
- **It goes on when the page is left or the app closed**, says its list, how far and a
  rest on the page (in the card, as far as the band says), on Home and in the band, and
  can be stopped, what was read kept.
- **A scan that read nothing says so** (`jobs::scan::End::Unchanged`): both lists were
  answered from what is stored because their counters had not moved, so the job ends in
  a second and stores nothing new. The card says, under the counters, that nothing has
  changed since the last scan; without it the page looks as it did and the press seems
  to have done nothing.
- **After it the two lists stay the card's main counts**, and its crossings come small
  under them: its friends (mutual on another's), fans, those not following back and, on
  another's, who of the account in use's following follow it, each opening its set, each
  count of one said in the singular. A line on the scan stored closes the card.
- **A list shows what was stored of it at once**, with when it was last read, is read
  again behind it, and says so when Instagram shows only part of it. Its rows' small
  pictures come as they are looked at. Each row marks how it stands with the account in
  use as the walk read it and snob's own writes since left it (Friend on its own
  followers, You follow them on another's, Requested on either, nothing on its own
  following; `state::people::row_mark`). The usernames of the rows chosen are copied, and
  a list can move out to a window of its own.
- **Once the two lists of an account are stored whole of one moment**, a scan whoever
  made it (`actions::lists::cross::kept`), its profile's counters open the scan's
  results instead, read from what is stored with nothing sent (`api::lists::StoredScan`,
  through the pairs the engine last crossed, `cross::Crossings`, so a set chosen after
  another reads no list again until a newer pair is stored). That is the list screen on
  that set, whose **Filters** button opens at the list's right the sets with the
  engine's counts, one chosen, and beneath it as a branch its subfilters (all, verified,
  not verified, public, private, no profile picture), one at a time (`state::filters`).
  **A row is never under them**: they are a sheet over the rows where the list would
  keep too little room (`state::panel::docks`). A set chosen there takes no step back;
  whether the filters are open is remembered and a subfilter never is; results moved to
  a window of their own have no filters.

### Settings

The theme and the language chosen over the system's, whether the app starts with the
system and whether closing the window keeps it running next to the clock; the agents'
section, the
MCP server's settings as the engine keeps them (`api::mcp`, the same `snob mcp settings`
changes): first the server itself (standard
input and output, and HTTP: where it is served and whether something answers there now,
a look at the loopback address alone, with the address copied on a press); then a grid
of apps, one tile each: Claude, ChatGPT (whose app reads Codex's configuration),
Antigravity, Cursor, Grok Bot, Muse and Other. A tile opens a dialog, headed by the
tile's mark and its name, that shows, in the
app's language, how to add snob to that client and what to add, the one command for
Claude Code (`McpClientConfig::command`) and otherwise the configuration, copied only on
its button; Claude's tile chooses there between Claude Desktop and Claude Code, and
Other shows the `mcpServers` most clients take, and Claude Code, given no command, the
configuration for `.mcp.json`. A client that reaches only a public HTTPS address (Grok Bot,
Muse) opens the same dialog with no configuration made: once a public address is kept it
says to add a custom connector with it, shows it and copies it, and otherwise says how
to serve one, with nothing to copy. Then, folded until opened, the permissions (follow
and unfollow, and a reel's like, each its own switch, how many a day only while there are
any, which yes a chat may give, and the accounts to expose: a line that opens a list of
every account signed in here, picture and name, each with a box ticked until the person
unticks it, which agents can reach (`hidden_accounts`; the app says so when none is
ticked; **the card has no switch**: it is always on in the app, and `api::mcp::Settings`
still keeps and reports it for `snob mcp settings --card`) and the advanced part (where
downloads go, chosen in the system's dialog or back to the default; the address to serve
at and the public one, typed and kept as the engine takes them, a refusal said in the
app's words; and the key, named by its fingerprint, copied, made when there is none,
changed or revoked after a question through `api::mcp::KeyChange`, a key made copied once
and never shown; a key from `SNOB_MCP_KEY` is only copied). The diagnostic data, one
section for what snob records of
its use (`api::telemetry`, as `snob telemetry`) and the app's log: first the level an
export holds (counts, failures or everything, `Depth`; the counts until the person
chooses more, remembered in `desktop.json`), with a lock and the sentence that none of it
leaves the computer. **The app has no switch to stop recording**: the counts are the
least it keeps, and left off by `snob telemetry off` the section turns it on again on a
press; while `SNOB_TELEMETRY=0` or `DO_NOT_TRACK=1` is set it says so and offers nothing.
Then how much is kept and since when, the log's folder, the newest 200 events read as
lines in a view over the page that Escape closes, and the log's detailed switch; then the
export into a folder the person chooses, the file said where it was written, and the
diagnostic report copied. An export offered after a failure holds the failures at
least, or the level chosen when it holds more. Forgetting it all is on the storage's
line of the diagnostic data, beside what it weighs. Last, so what
deletes ends the page, what snob keeps on the computer: the disk it is on, and each account's, signed in or not, with its cache to
clear and its history to delete after a question. A clearing or a deletion is the
shell's and runs on in the engine whatever screen is shown.

Beside the list, a column of its sections (App, Agents (MCP), Diagnostic data, Storage),
marked as the rail marks a place: the one read has a wash, the accent's bar and its words
in the text's color, and `aria_selected`. **The mark follows the list** as the wheel or
the scrollbar's thumb moves it (the last section whose top has reached the list's, or
the last once the list is at its end); a section pressed is brought to the top, and stays
the one marked while the list stays where that left it, even where the end of the list
keeps it from the top. A search narrows the column with the list. Where the window has
no room for the names beside a list 560 points wide, at 800 × 600 or with larger text, it
shows the drawings alone, at the rail's measures, each named by its tip and to a screen
reader. Tab reaches the column after the search and before the list.

### What it does not offer

Each is a use case's `Offer::No` (docs/engine.md, "One engine, every front"), said here
with what the app shows instead:

- **No follow or unfollow**: rows chosen are only copied. The app's one write is a reel's
  like in the Reels section.
- **No reels tab on a profile**, so no reel's plays and no video's views: `snob posts
  --tab reels` and `snob_posts` with `tab` read them.
- **No post opened**, so no post's comments, no comment's `edited` and no post's likers
  (a reel's comments in the Reels section are read as `/reels/` reads them, with
  `edited` shown): `snob post` and `snob_post` read a post's comments, `snob likers` and
  `snob_post_likers` the likers. A post's `ai_label` shows on its tile ("AI info").
- **No story or highlight opened**, so none saved, a story's video at its best
  included: a profile's page shows only that a story is up and the highlights' covers.
  `snob stories`, `snob highlights` and their MCP tools read and save them.
- **No capture listed and nobody named who came or went**: Home says how many moved of
  each list since the scan before (`actions::history::scans`); `snob snapshots`,
  `snob changes` and their MCP tools list the captures and name who.

## How it is put together

- **Every rule of the engine holds here through the engine.** The app builds no
  Instagram client and opens no database of its own: `backend/engine/` (`auth.rs`,
  `automations.rs`, `mcp.rs`, `profile.rs`, `reels.rs`, `scans.rs`, `storage.rs`) calls
  the use cases where the app offers them (`snob_engine::api`), and otherwise what a
  command calls of the engine's modules (the login, a profile's tabs read on, the Reels
  section, storage, a scan's job).
- **A scan is a job of the `snob` beside the app** (`jobs::scan`): its cost is the dry
  run's (`actions::lists::estimate::estimate_for`), and what it stored is the engine's
  pair, crossed and filtered there (`actions::lists::cross::kept_in`, `Scanned::set`,
  `tallies`, `actions::lists::people::followed_by`).
- **A view never waits on the engine**, which runs on a tokio runtime of two threads of
  the app's own (`runtime.rs`). A view asks through `backend::Backend`, made of eight
  traits by area (`AuthBackend`, `ProfileBackend`, `ScansBackend`, `AutomationsBackend`,
  `StorageBackend`, `ReelsBackend`, `McpBackend`, `TelemetryBackend`, in
  `backend/mod.rs`), and is answered on a channel. Two implementations stand side by side: the engine (`backend/engine/`)
  and, in a test build, a script (`backend/scripted/`).
- **`Shell` (`ui/shell.rs`) holds a GPUI `Entity<T>` per section**: `ReelsPage`
  (`ui/shell/reels.rs`), `ScanTracker` (`ui/shell/scanning.rs`), `SettingsPage`
  (`ui/shell/settings.rs`), `AutomationsPage` (`ui/automations.rs`), and `ProfilePage`
  and `PeopleList` (`ui/shell/pages.rs`).
- **What is shown is decided apart from how it is drawn** (`state/`): the screen and why
  (`flow.rs`), the frame's shape and its way between them (`frame.rs`), what the band
  says (`status.rs`), what a pasted ID is (`paste.rs`), what the palette offers and how
  what is typed ranks it (`commands.rs`), what the settings hold, what their search
  shows and which section is read (`settings.rs`, `storage.rs`), what is remembered
  between runs (`prefs.rs`), when the app rests (`rest.rs`), the automations section
  (`automations.rs`), the automation being edited with its undo and its saves (`editing.rs`), its panel of steps (`shelf.rs`), what its
  dialogs turn what is typed into (`steps.rs`), a schedule as its dialog chooses it
  (`schedule.rs`), how a profile is laid out, zoomed, when its tabs read on and when its
  lists ask first (`profile.rs`), which pictures a list asks for and what it copies
  (`people.rs`), a scan's button, question, progress and end (`scan.rs`), the filters of
  its results (`filters.rs`) and its row on Home (`home.rs`), the Reels viewer
  (`reels.rs`, with its wheel accumulator and key table), how wide a panel at a view's
  right is and when a list's is a sheet (`panel.rs`), how often the window is drawn
  while something moves (`frames.rs`), how slow decoration is paced (`pace.rs`), what
  a picture under the band lights it with (`glow.rs`), and what the recorder is told of
  the screens, the flow, the displays, the GPU, how a reel played, the frames and the
  scrolling (`telemetry.rs`). No window, clock or network there.
- **What the app records of its use** (docs/engine.md, "Telemetry") is begun in
  `main.rs` as `app`/`app`, ended as the app quits, and pushed straight onto the
  process's recorder (`TelemetryBackend::record`): each screen entered (`Shell::enter`)
  and overlay opened (the palette, the account's menu, the filters, a reel's comments
  and share menu, the automation editor, a settings section a search leaves alone),
  each step of the flow (`Shell::happened`), the window opened, looked at or away from,
  resized, maximized or full screen, and closed, the displays (how many, the scale, the
  refresh rate) and the GPU (its maker, the number its name gives first, whether a CPU
  stands in), read once a window opens. The Reels viewer records each reel shown, how
  it played (one `ReelPlayed` of the player's sums), what troubled the player (the sound
  failing, opened again or silent, a reel that would not play, one let go of after a
  long pause, at most 64 a visit), a like or its undo once settled, comments opened, a
  save, a link copied, a retry and the feed's end; **never which reel**. The frames
  drawn are one `Frames` a run (`state::telemetry::FramesSum`, a minute at most, from
  the frame meter's summaries), and the scrolling of the area in sight (the panel's, a
  list's, a profile's in the split layout) one `Scrolled` a gesture, once it has held
  still a second (`Scrolling`), never a wheel's tick. **Every control's press is logged and recorded
  in one place**, `ui::input::act!`, with the same `action` tokens the log always had
  and how it was reached (a click, a key, the wheel, the palette, the account's menu,
  heard by `ui::input` before the control acts); `every_screen_and_action_has_its_telemetry_name`
  holds the tokens to the controls both ways and refuses an `action` line written by
  hand.
- **A scan going is the shell's**, read from its job's files every 2 s while the app does
  not rest (`state::scan::READ_EVERY`), at once when it wakes, and of the account in use
  alone: another's is let go of and goes on, and is found again when that account is
  back, as one going at a start is (`Backend::scan_going`).
- **Every moment a screen says is said against one clock** (`ui::now`), read where a
  view is drawn, in this computer's zone; a test build says it in UTC.
- **An automation's page reads its runs again every 2 s only while one goes** or a run
  started there has not shown up (`ui::automations::LIVE_READ_EVERY`,
  `state::automations::reads_again`), never while the app rests or the page is not
  shown. A run goes while the engine says so (`AutomationRun::running`, its sign of
  life).
- **A theme or a language chosen holds whatever the system says**; the contrast is
  always the system's (`ui/look.rs`). **What is kept is measured from the files' sizes**,
  and clearing it removes the cache alone (`snob_engine::local::storage`), never a
  session, a list or a log.
- **A view never calls an operating system** (`system/`): it reads `Settings` and takes
  `Event`s from one trait, which GPUI and the platform listeners answer (`native.rs`,
  `windows.rs`, `macos.rs`, `linux.rs`) and a test speaks for (`simulated.rs`). One
  listener at a time: a window opened again takes over.
  - **Settings parity**: contrast, reduced motion, reduced transparency, battery saver,
    and text size are read and live-observed on Windows (Win32 / Registry), macOS
    (`NSWorkspace` accessibility + `NSProcessInfo` Low Power Mode), and Linux
    (`org.freedesktop.portal.Settings` + `PowerProfiles` over D-Bus).
  - **OS-only online/offline**: Windows (`GetNetworkConnectivityHint`), macOS
    (`Network.framework` `NWPathMonitor`), and Linux (`org.freedesktop.portal.NetworkMonitor`
    with `NetworkManager` fallback) report OS reachability without sending network probes,
    keeping proxy-safe semantics where local/limited access is not forced offline.
  - **Graceful shutdown & wake**: the end of a session (Windows `WM_ENDSESSION`, macOS
    `NSWorkspaceWillPowerOffNotification`, Linux logind `PrepareForShutdown(true)`) is
    said to the app itself as well as to the window, so it is heard with the window
    closed into the tray (`System::sessions_ending`, `background::follow_sessions_ending`).
    The app takes `System::hold_shutdown` (Windows `ShutdownBlockReasonCreate`, macOS
    sudden/automatic termination disabled, Linux logind's `"delay"` inhibitor) and saves
    what must not be lost, `SAVED_WITHIN` (3.5 s) at most: the window's placement when
    one is open, what the browsers kept of each session (`owner::write_back`) and what is
    recorded of its use (`telemetry::flush`). The window pauses Reels. **Nothing is
    closed**: a sign-out can still be canceled, and the app goes on as it was; saving
    again on a later end is safe. The engine is closed and the end of the app recorded
    only on `on_app_quit`. Windows and Linux wait `holds::ACQUIRE_GRACE` (500 ms) for the
    hold to be taken on the window's thread, then for it to be let go, `holds::PATIENCE`
    (4.5 s) at most. On Windows, wake recovery follows user-present
    `PBT_APMRESUMESUSPEND` rather than unattended Modern Standby `PBT_APMRESUMEAUTOMATIC`.
  - **Work-area aware window placement**: saved window bounds are validated and clamped
    against each display's `visible_bounds()` (excluding taskbar, menu bar, and Dock),
    preserving size without global `(x, y)` origins on Wayland; open windows re-clamp
    when displays shrink, and detached lists open on the main window's display.
  - **Single-instance focus handoff**: on Windows, the second start grants
    `AllowSetForegroundWindow(pid)` to the running instance before activation; on Linux,
    it sends its `XDG_ACTIVATION_TOKEN` along, but the running instance does not use it
    yet (GPUI takes a token only for a process's first window), so a Wayland compositor
    may mark the window as asking for attention instead of focusing it. Non-testing Windows runs bind an
    explicit AppUserModelID (`dev.dennisgr7.snob`) early in `main`.
- **A pasted session is sent as the browser it was copied from**, named under the field
  when several are installed. The engine keeps that name with the session and follows
  the browser's later versions (`browser::refresh_user_agent`). The marks beside the
  names are the app's own plain drawings, not the browsers' artwork.
- **The processes the engine starts are the command line's**
  (`platform::system::exe::start_as`): the app points the engine at the `snob` beside it
  and logs when there is none.
- **Every word is in `locales/en/snob.ftl` and `locales/es/snob.ftl`**, chosen by the
  system's language unless one is chosen in the settings, and held to the same messages
  by a test. Spanish belongs there; `language.rs` does not scan `.ftl`. **An engine's
  sentence is never shown as it is written**, in English inside an app that may speak
  another: the backend answers why in a word of the app's (`RunRefused`, `NotKept`), the
  page says it in its own words, and the engine's sentence goes to the log.
- **The app lives next to the clock** (`system::tray`, through `tray-icon`: the
  notification area on Windows, the menu bar on macOS, a StatusNotifierItem over D-Bus
  on Linux, no GTK): a click opens the window, its menu opens it or quits. **Closing the
  window leaves the app there** while "Keep running when the window closes" is on and
  the icon can be seen (`background::when_closed`); on Linux, a background D-Bus watcher
  tracks `org.kde.StatusNotifierWatcher` asynchronously so closing never stalls the UI
  thread and late-starting panels are detected live (without one, e.g. GNOME without its
  AppIndicator extension, closing quits, as it does with the setting off, except on
  macOS where the app stays in the Dock). On Windows, the tray icon reloads at the
  primary monitor's live DPI (`GetDpiForMonitor` / `GetSystemMetricsForDpi`) when
  displays or scaling change. Without a window, a macOS app leaves the Dock
  (`ActivationPolicy::Accessory`). A second start, or the icon, opens the window again.
  A test build puts up no icon.
- **"Start with the system"** (`system::autostart`): the `Run` value of the person's
  own hive on Windows, read with its `StartupApproved` mark (an entry the person turned
  off in Task Manager reads as off, and is never turned back on behind them), a launch
  agent in `~/Library/LaunchAgents` on macOS (checked against `launchctl print-disabled`
  so an item turned off in Login Items reads as off and re-enables when turned back on
  in snob), an XDG autostart entry on Linux. Each starts the app with
  `--background`: the icon, no window. Whether it is on is read from the system every
  time; an entry naming another copy of the app is written again at the start. A test
  build writes none (`Autostart::simulated`). The Windows installer's uninstaller
  removes the entry when it names that install's app (docs/release.md).
- **The icon is a white "s." on a `#be185d` squircle** (`assets/app/`, drawn by
  `generate.py` from the Plex outlines; docs/icons.md says what each system does
  with it). The same path as before: `build.rs` embeds `snob.ico` in the Windows
  executable as resource 1, which GPUI loads for the window class (taskbar,
  Alt-Tab, title bar) and any shortcut to the executable shows. The tray asks
  the same resource for the size the notification area draws (`SM_CXSMICON`);
  Linux uses `assets/tray/color-64.png`, macOS a template. Wayland and X11 match
  the window's app id to the desktop entry the Linux archive carries.

## What it never does

- **Nothing is sent to decide what a start shows**: who is signed in is read from files.
  The same files are read again when the window is looked at again, which is how what
  the command line did meanwhile is seen.
- **The session of the account in use is asked about once a day at most, never in a
  cooldown** (`AuthBackend::expired_session`); a login counts.
- **Nothing is sent to find a network**: the app follows what the system says, and where
  it does not say, assumes one.
- **Nothing it records leaves the computer or names anybody**: a screen, a control, the
  window, a display or a GPU is recorded as numbers and closed tokens of
  `snob_core::telemetry`, never an account, a name, a path or a string the system
  handed over (a GPU's name is read for its maker and a number, and let go).
- **No secret reaches the log, the diagnostic report or a file of the app's.** The report
  makes accounts anonymous and is copied by the person, never sent. **The MCP key reaches
  the clipboard alone**, on the person's press, and the screen names it by its
  fingerprint.
- **A profile page reads what `snob profile` reads, less the stories**
  (`ProfileBackend::profile`, `tiles`, `list`), **and a tab's next page only as the
  person nears its end** (`more_tiles`: one at a time, from the engine's cursor, at the
  engine's pace and past any sitting's rest, which the page shows, at most
  `actions::posts::MOST_PAGES`, stopped when the page is left; one that failed is asked
  again only by the person). It shows what the cache kept of it, its highlights and its
  tabs' first pages at once while those reads run (`profile_kept`, `tiles_kept`, and a
  list's `list_kept`, the engine's list served from what is stored; none sends
  anything), the band saying it loads until they answer. A ring says a story is up, and
  its menu's "Open story" opens nothing, reads nothing and marks nothing as seen.
- **Another account's list is asked about in the app's own question before anything of
  it is shown or sent**, and only a yes opens it and calls `actions::lists::list`
  (`state::profile::asks_first`); shown again any other way, it shows what is stored and
  is not read. **A stored scan of another account, made after a yes on any front, is
  shown again without asking** (its counts on its profile and on Home, and its sets),
  and sends nothing.
- **Home reads only files** (`ScansBackend::scans`, `scan_going`), when it is shown and
  when the window is looked at again, and draws a picture only of an account signed in
  here, as the app keeps it.
- **Nothing of a scan is sent before its question's yes** (pressing Scan reads its cost,
  which sends nothing), and a scan short of whole (a list Instagram caps or stops,
  another walk of it, a push-back, the network, two lists of different moments) shows no
  crossing of its own. **A list a running job claims is not read by the app** and shows
  what is stored, its counter disabled and saying so, from the yes on. The app stops its
  own walks of an account's lists before starting its scan, and **starts none beside one
  that has not ended** within a few seconds (`shell::scanning`), saying why.
- **A post, a highlight and a story are not opened**, and nothing is read for "About this
  account".
- **A row's picture**: a row of a list on screen shows the small picture the cache holds
  or one downloaded from the CDN at the address its list answered, none in a pause and
  none for an account that keeps Instagram's default picture (`filters::no_pfp`), which
  draws its initial (`ProfileBackend::pictures`, `backend::engine::profile`). Every
  picture comes from the CDN, fetched through the account's tab
  (`IgClient::download_capped`), so the rows of a list looked at, a stored one too, can
  start its browser; only without a browser does a largest picture's address cost the
  by-id request (`actions::profile::picture`).
- **A build without the feature `testing` has no test mode**: no `--test-root` or other
  start flag of a test build, no simulated system, no control channel
  (`src/control.rs`). The harness's privacy suite reads both of these off the real
  binary, and `crates/snob-core/tests/sandbox.rs` holds every start flag behind the
  feature in the sources.

## Its tests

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
dev-dependencies) owns the fake Instagram and the app it starts, in a directory of its
own with no real keyring, with the command line's test build beside it (built in the
repository's workspace, `suites::snob_beside`) so a scan's job runs in the same
directory. It writes `target/harness/report.html`. A scenario that fails leaves its last
steps as pictures, one of the window when it failed, and the app's log.

| Suite | What it checks |
|---|---|
| `logic` | `cargo test --features testing`: the state, the backend on the engine against the fake Instagram, the views in process |
| `behavior` | the real binary, driven through its control channel, from a first start to signing out with the keyboard alone |
| `visual` | a picture of every screen in seven looks (light, dark, both with more contrast, twice the text, 800 by 600, 1600 by 1000), against `tests/approved/<os>/`; a test window is the size asked whatever the display (`system/hidden.rs` on Windows) |
| `accessibility` | a name, a role and 24 by 24 on every control; one title a screen; every control reached with Tab |
| `privacy` | no secret in the log, the report or the files; nothing recorded holds the secret or a name or number of the fake world; no test mode in a build without the feature |
| `performance` (nightly) | start, memory and processor at rest, size, against this machine's `tests/baseline/<os>.json`, or `<os>.hidden.json` for a hidden window; fails on 10% worse. And 200 reels moved through, recording and with `SNOB_TELEMETRY=0`: the usage record's file is written at most once every 2 s, and 95 of 100 of the video's frames are drawn within 10% and 2 ms of the run that records nothing |
| `endurance` (nightly) | 200 sleeps and 60 changes of account in one run, which must still answer and not have grown |

- **`logic` links three test binaries**, run by `cargo test` (one process a binary, its
  tests on threads): `tests/app/` (the window in process on the scripted backend, and
  the player; each file a module, `common/` beside them), `tests/engine.rs` and
  `tests/engine_reads.rs`. The two on the engine stay apart: each points every client at
  a fake Instagram of its own, only `engine_reads` sends through a page, and each starts
  the process's log, so neither shares a process. A new file of the window's goes in
  `tests/app/` as a module (`main.rs`). One binary for the window links the app once:
  on a 4-core ARM64 Linux machine (Raspberry Pi 5) with mold, after a source of the app
  is touched, the tests build in 26 s where one binary a file took 64, `cargo test
  --features testing` runs whole in 168 s where it took 201, and the binaries weigh
  1.34 GB where they weighed 4.27, the same 666 tests passing.
- **The control channel** is the local socket of the same user under the test root, one
  JSON request a line. It reads the window's accessibility nodes and acts on one by its
  id, as a screen reader would, or moves the pointer one step at a time, so a drag is
  looked at half-way; it never reaches into a view.
- **`--approve`** takes this run's pictures and numbers as the approved ones. **The
  pictures are committed, a system each; the numbers are a machine's own** and are not,
  so a runner with no baseline records them and fails nothing.
- **A test build lists as many browsers as it is told** (`--browsers`), so a picture is
  of the same ones on every machine. That changes the list alone: a session is still
  sent as a browser that is installed.
- **A test build says the same sizes of what is kept when told** (`--fixed-storage`),
  for the same reason, that every list was last read at one fixed moment
  (`fixed_scan`) and that the MCP settings say one version of snob, 1.2.3
  (`fixed_version`). That changes what is shown alone: clearing the cache still
  removes it.
- **A screen whose content is a path of this machine is audited and not pictured**: the
  visual suite skips the screens of `NOT_PICTURED` (`examples/harness/suites.rs`) once
  reached, since a picture approved on one machine would never match another.
- **A test build says every moment against the now it is told** (`--fixed-now`,
  `ui::now`), so a picture says the same whatever the day it is taken; told one, an
  automation's page does not read its runs again by itself, and the Reels progress bar
  holds at zero.
- **The Reels seams** (feature `testing` only, held by `sandbox.rs` and the privacy
  suite): `--still-reels` serves still frames and silent audio through `MediaOpener`
  without starting `ffmpeg`, while the engine's real feed, fetch, play report and
  scratch cleanup run; `--through-the-browser` sends the requests to `--instagram`
  through the headless browser's tab (which `/reels/` needs against `testing/fake-ig`);
  the control channel's `Said::Front` and `Said::Visible` drive the window's activation
  and visibility.
- **Every scenario starts with the notice read** (`suites::read_the_notice` writes the
  setting's file into its root), so the card is on no picture of Home but `notice`.
  The one scenario that reads it removes the file, and so do the visual and
  accessibility stages at `start`, as a first start finds it, so the way in is pictured
  with its three steps and `notice` pictures the card under the last; `Said::ChosenFolder` answers the next choice of a folder, and
  the harness starts the app without `SNOB_TELEMETRY` and `DO_NOT_TRACK`.
- **A test build's window is never laid on the material**: `Settings::material` is false
  in a simulated system and in any test build, so no picture depends on the desktop. The
  frame's drawing on it runs in process (`tests/app/ui.rs`, a system told it offers it).
- **On Windows the harness hides the app's windows**, whatever the suite: `--window
  shown` (or `SNOB_HARNESS_WINDOW=shown`) shows them, `demo` is always shown, elsewhere
  the choice changes nothing, and the report says which ran. A test build started with
  `--hidden-window` beside `--simulate-system` opens its windows never shown and places
  them, offers them frames and tells one at a time that it is looked at
  (`system/hidden.rs`): the same tests and the same pictures. **A simulated system's
  windows are drawn at 100% whatever the display**, shown or hidden, the scale the
  approved pictures are taken at.
- **A watch fails the run when anything it started shows a window or takes the
  foreground**, heard as it happens and told by a job the harness joins, and fails it too
  when it did not hear the window it shows itself for an instant
  (`examples/harness/watch.rs`). A hidden window is never minimized or maximized however
  its buttons are pressed (`System::minimize`, `zoom`), and in either mode a resize
  neither activates the window nor raises it. **What a hidden run cannot see**: a window
  that never shows, the window's material (Mica Alt), the cost of presenting one
  (`performance` keeps a baseline per mode),
  the system's own activation, minimizing and maximizing, Snap Layouts, and the login
  window of `start-browser`, which no scenario opens. The nightly job runs `quick` shown
  once on Windows.
- **On Linux the harness runs under `xvfb-run` with openbox on that display**
  (`tools/ci/with-a-window-manager.sh`), without which no window is ever looked at and
  Reels never plays. `.github/workflows/desktop.yml` runs the lines above on the five
  runners of `ci.yml`, the nightly suites on a timer; `bash tools/ci/run-desktop.sh` runs
  the Linux ones in Docker under Xvfb, with a browser and openbox in the image
  (`tools/ci/desktop.sh` runs the workflow's lines). The workflow, the container and
  `cargo xtask ci` all start the window manager through that one script.
- **The source-reading guards** of `crates/snob-core/tests/` read `apps/desktop` too,
  from the root.

## What is verified, and what is not

| | |
|---|---|
| Windows 11 x86-64 | lints, the five suites of a change, the two nightly ones |
| The hidden window (Windows) | the visual suite hidden matches every picture approved shown, 233 of 246 to the pixel and the rest but for a caret's blink; the watch, which hears every window shown and every change of the foreground, and the foreground read every millisecond through a whole `quick` saw none of the run's |
| A display scaled past 100% | **not tested**: every run of the harness draws at 100% |
| Linux x86-64 (glibc) in Docker under Xvfb with openbox, on Mesa's CPU Vulkan | lints, and the suites of a change but for the pictures: GPUI does not draw the window to a picture there, and the visual suite says so |
| Windows ARM64, Linux ARM64, Wayland, macOS, GitHub's runners | **not yet**: `desktop.yml` has never run |
| What Windows is set to (contrast theme, animations, transparency, battery saver, text size, network, session end) | read and followed (the battery saver stops the automations' grid); a change is tested by sending the window its message, not by changing the machine |
| Mica Alt behind the frame on Windows 11 | the rule, the build check and the colors' contrast over a black and a white desktop are tested, and the frame on it is drawn in process; the material itself is seen only on a shown window, never pictured |
| The same on macOS and Linux | **not asked yet**: the app follows only the theme there |
| Staying in the Dock on macOS, and opening the window again from it | **written, never run** |
| A screen reader's own reading (Narrator, VoiceOver, Orca), a live region heard | not verified: the tree is checked by role and name, not a reader's speech |
| Windows 11 Snap Layouts over the caption buttons the app draws | yes, when the drag area is a sibling of the buttons |
| The list of several browsers under the field | drawn and audited from a test build told to list three; never seen with several installed |
| The app's own update | the command line replaces it with itself (the desktop edition, docs/engine.md, "Updates"), tested in `crates/snob-cli/tests/sandbox.rs` on Unix only; the app's own update screens still ask a backend that answers none, tested on the scripted backend |
| System notifications | shown through GPUI; on macOS only from inside a bundle, which Snob.app is, never tried |
| Snob.app | built, signed ad hoc and checked by `codesign` in `release.yml`; never opened on a Mac, so neither Gatekeeper's first open nor the app inside it has been seen |
| The Windows installer | built, installed, upgraded over a running copy and uninstalled by `release.yml` on both Windows runners; never run on a person's machine |
| `cargo deny` for this workspace | `supply-chain.yml`, with `apps/desktop/deny.toml` (docs/testing.md) |
| Signing with a certificate | none |

## At rest

**At rest the app asks for no frame** and holds about 85 MiB.

- **Every frame a view asks for is asked through `ui::frames::ask`**, and a run of them
  is logged at the debug level under the target `snob_desktop::frames`
  (`state::frames`), at its end or every 2 s while it goes: `label` (`"video"` while a
  reel plays), `frames`, `mean_ms`, `p95_ms`, `worst_ms`, `hz`, `ended_ms_ago`, the
  `display`, whether the window was `active` and the `power` mode at its last frame, and
  the `thermal` state.
- **Decoration that moves slowly asks for a paced frame** (`ui::frames::pace`,
  `state::pace`): one pending frame a window, due half a refresh short of 33 ms after the
  last frame drawn, and drawn at the first refresh that finds it due, so the
  automations' grid draws every second refresh at 60 Hz and every fifth at 164 Hz, not
  each one. A frame drawn meanwhile pushes it back. Each refresh looks at it with a
  next-frame callback that notifies nothing until it is due; a thread pool timer was
  tried first, and Windows' 15.6 ms tick, firing one early now and then, made it 16 frames
  a second. The grid's place comes from the clock, so a late frame is never a step behind.
  Its geometry costs 22 µs a frame in a release build at 1600 by 1000, against 57 µs
  before (measured 2026-12-07). A hidden window's refreshes come at about 64 Hz, so a
  hidden run drew 32 frames a second both ways; the cut from one a refresh is the app
  test `the_grid_draws_thirty_frames_a_second_not_one_a_refresh`. The loading ring and
  what answers a pointer keep `ui::frames::ask`.
- **The band's glow asks for a frame only while a color comes in or goes out.** Lit and
  still, or following a scroll that draws the window anyway, it asks for none and keeps
  no timer; a picture that glows was already decoded to be drawn, and is reduced to its
  colors once (`tests/app/glow.rs`, `a_glow_arrived_asks_for_no_frame`).
- **Not looked at and still for ten seconds, it rests** (`state/rest.rs`): its own
  process goes to EcoQoS and the lowest priority on Windows, which Task Manager marks
  with its efficiency leaf, and to `SCHED_BATCH` on Linux; macOS's App Nap does the same
  unasked (`power::qos::this_program`). It wakes before the next frame is drawn or the
  window is looked at; the browsers and the `snob` it starts keep their own rule.
- **GPUI wakes every window on each refresh on Windows** (its `VSyncProvider` thread),
  minimized or not: on a 164 Hz display a release build spends 0.9 to 1.2% of one
  processor there, some 10 ms a second, and a debug build 1.6%. **On X11 its main
  thread wakes at 60 Hz the same way** (a timer, nothing drawn): a debug build under
  Xvfb spends 1.0% of one processor at rest, all of it there, measured 2026-12-02.
