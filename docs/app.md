# The desktop app

## A workspace of its own

No line of `ci.yml` builds `apps/desktop` (`desktop.yml` does), and `Formula/` and `bucket/`
know nothing of it: Homebrew and Scoop install the command line, and WinGet offers the app as
its own package, `dennisgr7.snob.Desktop` (docs/release.md, "WinGet"). Keep `gpui-kit` pinned with `=`: GPUI is pre-1.0 and breaks between
releases.

To try the app by hand, `cargo try` in `apps/desktop` builds it into `target/try/` with
thin LTO (`[profile.try]`), in some 40% of the time `--release` takes. It is never what
ships: every release and check of one builds `--release`.

The app's `Cargo.lock` holds a second GPUI, `gpui-fast`, that is never built: GPUI's
test support names it as an optional dependency, and Cargo locks what a feature names
whether or not it is enabled.

## What it shows

How it looks, the tokens, the components and the rule for each, is in docs/DESIGN.md.

### The frame

- **What a press ends in is shown, not only said** (`ui::toast`): a refusal, a download, a
  follow, a copy, an export or a switch of account comes up in a toast at the foot of the
  window for a few seconds, and is said to a screen reader with the same words. A like, a
  save or a repost that went through shows in its mark and is only said. The post and story
  viewers keep the notice of their own. An unfollow or a withdrawn request is sent on the
  press, and its toast stays longer with Undo, which follows again (`ui::shell::follow`).
- **The settings open before anyone signs in** (`Shell::settings_reachable`): the start,
  the paste and the browser's screens and a failure draw a settings button in the band, and
  the palette offers the settings, the logs and the report there. Only General, Diagnostics
  and About are listed until an account is in (`state::settings::before_signing_in`). A
  session that expired leaves the start offering the other accounts kept, each a press
  away; a failed sign-in offers the report, holds Try again while Instagram's pause lasts
  or while no browser is installed, and offers the other way in where it can help. Escape
  and the keys that go back leave those screens as their Back does.
- **The loading ring turns only while the window is in front and battery saving is off**
  (`parts::ring`); elsewhere it stands still, so a window looked away from asks for no
  frame. Reduced motion keeps it turning, as a system's own spinner does. It is a view of
  its own, asking for its frames at 30 a second (`frames::pace`), so its turn draws the
  ring alone and not the screen around it.
- **What moves by itself has one rule** (`frames::ambient`, `state::pace::ambient`): it
  stands still with the window not looked at or while saving battery, moves at 30 frames
  a second on battery, and at every refresh only plugged in. Only Windows says it is
  plugged in (`system::Settings::plugged_in`); elsewhere it stays at 30.
- **One screen gives way to the next in about 420 ms** (`Shell::phase`): the one leaving
  fades in 120 ms (`motion::SCREEN_EXIT`), speeding up as it goes (`motion::ease_in`), to
  0.15 (`motion::THROUGH`), and the next comes from there in 300 ms, rising, braking at
  its end. A dialog's veil and glass keep their own exit, braking at its end.
- **Every menu drops in and leaves its glass behind** (`arrive::menu_since`): 6 px in
  `MENU_ENTER`, and on closing its empty glass sinks and fades as a dialog's does
  (`MODAL_EXIT`). Under reduced motion a menu is there at once and leaves nothing.
- **A hover fades in and out** (`lively::Lively`): rows, the palette's results, the
  feed's actions and the tiles' counts wash in and out rather than switch; the window's
  own buttons keep the system's instant hover. A heart turned on pops wherever it is.
- **A picture decoded late fades in** (`pictures::arriving`, `PICTURE_ARRIVES`) on Home
  and a profile's grid; one already there when its place is drawn is simply there.
- **Reduced motion fades what would slide or wait**: the profile's tab underline, the
  switches, the rail's icons and its selection fade where they are, and nothing comes one
  after the other (`Look::stagger`). Everything else that comes one after the other waits
  `motion::stagger`: the same step, up to a ceiling.
- **Home's crash card holds the export question after a crash**
  (`Shell::crash_card_offers_the_export`): "Export…" sits with the report, and Dismiss
  answers both. The question asks in a dialog of its own (`ui/offer.rs`) only after a
  failure, or a crash whose report is gone.
- **GPUI blurs nothing inside the window**, so what scrolls shows through a veil of
  plain color, opaque where the system asks for more contrast or less transparency. **The
  band is opaque on macOS**: words crossing it read sharp behind the title there. A
  heading that stays over its list (`ui::scroll::Stays`) is drawn after it, so a screen
  reader meets it after the list; Tab still reaches it first.
- **What scrolls meets an edge with no fade or shading**: a gradient over GPUI's two-stop
  quads showed its bands however it was eased, so the window, its panels, menus, dialogs
  and the settings draw none. A heading that stays over its list keeps its veil.
- **On the system's material (Mica Alt) nothing is painted in its place**, since nothing
  can paint it: a corner over the panel would read as a patch beside the real one. GPUI
  draws text there in grayscale, not ClearType. **Opaque on macOS and Linux**: macOS's
  vibrancy follows the system's appearance, not the theme chosen, and names no material
  the app can pick; a Linux desktop blurs behind a window only on some compositors.
- **What is part of the screen is not glass**: the filters' sheet, a reel's comments, the
  editor's panels and the picture viewer's dark backdrop. Glass is for what floats over
  it.
- **The glass is frosted, not see-through** (`ui::parts::glass`, `state::frost`): with no
  blur to draw, a glass that let the screen through showed its words sharp and dimmed. Its
  fill is flat, one color, dense enough that nothing sharp reads through it, and a dialog's, the settings'
  and the palette's show the light of the pictures under them, blurred as the band shows
  those under it, from the colors the band reads of them once. Only the pictures a view
  registers for the band's glow (`Glow::under`: a profile's posts and highlights, Home's
  posts, the reels) light it; under anything else it is the fill alone. Menus, lists of choices and
  tips take the same fill and no frost: they are small, brief, and lie over what opened
  them. The strip a section's name goes into over the settings' rows is the glass again,
  its frost drawn once more cut to the strip (`glow::frost_again`), not a veil over them.
- **Every dialog has one shape** (`ui::parts::dialog`), and its X does what Cancel does.
  The two offers have no X: each is answered before anything else, and an X would be a
  "Not now" that does not say so. **The settings are laid on the same card**
  (`dialog::Card`: the veil, the glass, the arrival, the role) with two panes in place of
  a header, a body and answers, since they ask nothing.
- **Keys are shown, bound and announced (`aria-keyshortcuts`) from one table**,
  `ui::keys`, so a shortcut shown is the one bound. Ctrl+1 to 4 (⌘ on macOS) go to the
  rail's sections in their order, and each rail button's tooltip names its key.
- **macOS has a menu bar of its own** (`ui::menus`): the app's (Settings, Hide, Quit), Edit,
  View (Reload, Back, Forward) and Window, each item an action the app answers. An item
  whose action nothing in the window answers is greyed by GPUI. macOS lists the open
  windows in the menu the app names (`system::appkit::name_the_window_menu`), since GPUI
  names it only where it is called "Window" and ours is in the language chosen.
  ⌘F goes to the search of what is shown (the settings', the automations', the editor's
  steps) and opens the palette elsewhere (`Shell::find`). ⌘R reads again Home, a profile or
  the automations (`Shell::reload`): one read at a time, none offline or while Instagram's
  pause lasts, and never a list of people, which would walk it again.
- **Closing and the settings are heard by the app, not only by its window**: ⌘W closes the
  window in front, a list's own included, whatever holds the focus, and the settings asked
  for from a list's window, or with no window open, open in the main one
  (`ui::window::open_settings`).
- **The way back is a section's own** (`state::flow`): going to a section from the rail,
  its key or the palette starts the way back anew, so a section's own screen is a root
  and the band's Back arrow stands there, disabled, where it is always drawn. A step back
  can be taken forward again (⌘] on macOS, Alt+Right elsewhere, a mouse's forward button)
  until another way is taken; a profile is read again as on any visit, and a list of
  someone else's is shown from what was read or asks as the first time.
- **The way in counts no steps**: each of its screens says what it asks. The welcome gives
  way to Enter, Escape or a press before its time is up, and adding an account goes
  straight home without it (`state::flow`).
- **A note under a choice is there only where the choice's name leaves something out**:
  the palette's actions, the editor's kinds of step and the settings say their name alone
  when it is enough.
- **One "⋯" menu holds what a post, a reel or a story offers beyond its marks**: the
  feed's cards, the post viewer, the Reels section and the story viewer open it with the
  same button, and `s` opens it in the viewers. Downloading, copying the link and opening
  on Instagram are there; the story viewer's also has "Go on by itself" and incognito, which
  leave the header room for the name.
- **The reel playing is never read for the band's glow** (`Picture::AsLit`): it is 52 px
  under the band, out of the blur's 48 px, and reading a video each frame is a cost the
  glow does not pay.
- **Search is offered and says only that it is coming** (`ui::screens::search`): its flag
  ships on, so it is on the rail and in the palette. It is laid out as the automations'
  introduction: a "Coming soon" pill over its title, centered over rings that widen from
  the middle and fade (`state::search`), standing still under reduced motion, when saving
  battery or while the window is not looked at, and at every refresh only plugged in
  (`frames::ambient`); the harness pictures it as `search`.

- **On a Mac two fingers move the automation editor's canvas and the picture viewer's
  picture, and a pinch or ⌘ + scroll zooms** (`state::gestures`); elsewhere the wheel zooms.
  ⌘ + drag moves the canvas too, since macOS makes Ctrl + click a right click. The editor's
  hint says each system's own.
- **"Save as…" of one file asks for the file on macOS** (`system::appkit::ask_for_a_file`,
  `NSSavePanel` as a sheet of the window), with the name snob would give it. The file is
  saved to a folder apart and moved to the name chosen (`system::chosen`), so a save that
  fails leaves a file being replaced as it was. Several files, and every save elsewhere,
  ask for a folder, whose button says "Save here".

### Home

- **Two columns where both fit whole** (`state::home::columns`): the feed, up to 820, and
  the summary, 320, beside it, the two together centered and no wider than
  `state::home::WIDEST`; the stories and the posts start at the title's left edge.
  Narrower, or under larger text, the summary is a strip of its cards side by side above
  the feed, wrapping as the width asks. While the tray and the feed cannot be read Home
  is the summary alone, as wide as its cards were. The crash card and the telemetry
  notice stay over both columns; the other accounts' scans are
  listed under the summary's automations.
- **The stories tray pages sideways by arrows** (`ui::screens::feed`): a round arrow sits at
  each end that has more stories past it and moves the tray most of its width; the wheel
  scrolls it too. The arrows are left out of Tab, since every story in the tray is a stop.
- **The tray and the feed are read once an account while the app runs**
  (`ui::shell::home`), the tray first and the feed after it, never both at once: Home
  shown again sends nothing. Home left before they answered lets them go, so the engine
  is free for the screen shown, and reads them when shown next. The summary's profile is its cache's and the automations
  their files: nothing is sent for them.
- **Home is drawn before anything of Instagram's is read**: the summary from files, a
  ring where the feed will be, and the band saying the engine is being prepared
  (`Shell::engine_asked`) until the tray answers. That first read waits for the browser
  to open Instagram's home document, which takes seconds after a start; nothing of it
  runs on the window's thread.
- **The engine reads the tray and the feed's pages** (`api::media::StoriesTray`,
  `api::content::HomeFeed`), through `backend::feed`'s seam: the feed reads its next page
  as a profile's posts do (`state::profile::reads_on`), one at a time, none while a rest
  or a pause is said, and says it is all for now only when Instagram says nothing follows.
  Instagram's cursor stays with the engine's backend, a view holding only its number, let
  go of on a sign-in, a sign-out or a switch. The rings' pictures come as the profiles'
  do; a post's picture is fetched to a scratch folder
  under the stories', a video's has none, and Instagram's suggested posts are left out.
  A refusal or a pause is said, with its end, and nothing is retried. The testing
  build's `--feed-fixtures` answers with `backend::feed::invented`, which the harness's
  `home-feed` pictures, and `home-feed-pressed` with its first post liked and saved.
- **A like, a save or a repost goes out only from a press of a post's heart, bookmark or
  repost** (`api::writes::{LikePost, SavePost, Repost}`), one at a time a post
  (`actions::writes::like::HeartState`, the one state machine of the app's presses):
  presses while one is in flight come to what was pressed last, sent once it answers. Each
  changes at the press and goes back, with one quiet line, if Instagram refuses; a pause
  leaves all three unavailable until it ends. **The press is the yes**: nothing is asked
  before a repost or its undo, the person's own account and act. A repost Instagram's pace
  would hold longer than half a minute goes back at once, saying when the next can go. **The bookmark and the repost know only this run's
  presses**: no read says whether a post is saved or reposted, so both start unpressed
  whatever was done before.
- **A post's download keeps its files in the system's downloads as `snob post -d` does**
  (`api::media::DownloadPost`), on a press of it alone: the post read by its code, each
  item under the name a download gives it and never over a file there, so a press again
  finds them and fetches none. It says it began, then what was kept and how many could not
  be; nothing is asked again. A pause leaves it unavailable with the others. The post
  viewer offers the same download beside its link, for any post it shows, the post read
  again by its code for it. With no downloads folder, both ask for a folder first.
- **The last scan's card folds who came and went**: it says how many came and went, and
  beside each change a stack of up to four overlapping pictures with a "+N" for the rest,
  as a post shows the people tagged in it (`screens::changes`, `state::changes`). A press
  opens it into those accounts, a picture, the username and the name, up to thirty with
  "And N more" after, and a press again folds it; each opens its profile. They come from
  the scan's own changes (`ScanRow::moves`, the people `history::StoredScan` keeps), the
  pictures from the cache first and, for the ones shown only, the way the lists ask for
  theirs. A change with nobody in it shows nothing, and a scan with no scan before it
  keeps its words. **No line of AI agents or downloads today**: the app reads neither; the
  settings' MCP section lists the clients set up.

### Automations

The automations run in the command line's scheduler, never in the app's process: the app
only starts `snob watch once --when-due` (`background::Asks`).

- **The introduction is owed to an account with no automation**, and never covers one
  opened from a notification or the editor (`state::automations::stage`).
- **The list and the page follow the runs**: each look at the runs that finds one starting
  or ending reads them again (`background::automations_changed`), so a card says Running
  while a run goes, and Run now waits for it to end. A list that could not be read says so
  with Try again, never as no automation. A run that failed is drawn in the error's color
  with its icon and offers the log.
- **Leaving an automation as it was opened asks nothing**, whatever it lacks
  (`state::editing::Editing::leaving`); a change that leaves it unable to run asks first,
  and each problem the question names goes to the step it is about with its settings
  open, or to the name (`go_to_the_problem`).
- **The list's search shows from six automations** (`screens::automations::SEARCH_FROM`),
  or while something is typed in it: fewer are read at a glance.
- **The editor's panel is one list** (`state::shelf`): the triggers, then the actions,
  filters and outputs under their headings, all searched at once, and only the triggers
  while the canvas has none. A step added joins the step selected when the two can be
  joined, in the same undo (`Editing::insert_after`). A press on a step that does not move
  it opens its settings, as Enter does; the band's Back leaves the editor.
- **A schedule offers what a person picks**: every day, week or month, or Advanced, whose
  intervals are minutes or hours; a year, or an interval kept in days or weeks, is shown
  as it was saved (`state::schedule::Frequency::offered`). A run's requests are in its
  tooltip and in what a screen reader hears, not a line of their own.
- **A card and its page open the same "⋯" menu** (`screens::automation_menu`): Run now,
  Pause or Resume, Rename, Open editor, Notifications and Delete; the page has no trash
  and no arrow of its own, the band's goes back. **Pause keeps the automation as it is**
  and stops its schedule (docs/engine.md, "Automations"): the card says Paused and the
  page that it runs only when started. `watch.toml`'s schedule is the file's, so it has
  neither Pause nor Delete.

### Notifications

The app tells of the automations' runs through the system's notifications, its window
open or not (`ui::notices`, decided in `state::notices`): a run going, its end, and at
the start what failed or was left waiting while the app was closed.

- **Each system's own center, not GPUI's notifications** (`system::notices`), which hold
  words and buttons alone:

  | | Windows 10 and 11 | macOS | Linux and the BSDs |
  |---|---|---|---|
  | A bar that fills | yes, changed in place | no | dunst, mako, xfce4-notifyd, swaync, notify-osd |
  | A picture | yes, round for an account's | yes | servers that say `icon-static` |
  | Buttons | yes | yes, under "Options" | servers that say `actions` |
  | Pressed with the app closed | nothing | starts the app | nothing |

  What a system cannot show is left out, and where no bar is drawn the words say how far
  the run is. GNOME Shell and Plasma show a run going once and its end in its place.
- **A run is another process's**, so the app looks at the runs every 10 s, every 2 s
  while one goes and every minute while it rests or has no window
  (`state::notices::looks_in`), and a run says how far its list is in `shared.db`
  (docs/engine.md, "Automations"). A look is nobody's act and is recorded as none
  (`Engine::look`). Only a run that reads a list fills a bar; `watch.toml`'s says nothing
  of how far it is.
- **Nothing is told of what the person is looking at**: the automations' screen in the
  window in front.
- **"Open" goes to the automation's page**, where its history is, opening the window
  again when the app is next to the clock; **"Show in folder"** shows the one file a run
  saved selected in its folder (Explorer, Finder; the folder on Linux), and the folder
  when it saved several.
- **"Notifications" in a card's menu** turns them off for one automation
  (`Prefs::quiet_automations`): neither its runs nor what the start says name it, and
  "Notify me" stays quiet too while the app is open.
- **On Windows a toast is pressed only while the app runs**: no COM activator is
  registered, so what says a run goes is taken away when the app leaves.

### Following from a profile

- **One button by another account's names says how the viewer stands**: Follow, Follow
  back, Following or Requested (`state::profile::follow`). It waits for a read of the
  profile, which alone says whether a request is pending: what the cache kept shows no
  button, and the own profile has none.
- **A follow, an unfollow and a withdrawal go at once**: the press is the yes, nothing
  asked first. Each is the person's press of `api::writes::Follow`: one read of the
  profile and the write. **The button is then set from Instagram's answer, with no read of its own**.
- **A follow or an unfollow Instagram's pace would hold longer than half a minute goes
  back at once**, nothing sent, saying when the next can go
  (`snob_ig::pace::PRESSED_WRITE_WAIT`); `snob follow` waits as it always has. In a pause
  or with no network the button is held back with the reads.

### A scan and its results

- **The app offers no yes for a list past one walk's cap** (the engine's
  `ListEstimate::truncated`, past `pager::HARD_PAGE_CAP` pages), a list another snob
  reads, or a pause. Its scan is read to be crossed, and such a list never ends whole,
  so the yes would spend the day's accounts on a scan that shows nothing. `snob scan`, a
  job's `scan` and `snob_scan` walk it, their dry run says so, and what was read is
  served as cut short.
- **A scan of the own account may go unasked**: its question offers "Don't ask again for
  my account" (`Prefs::asks_before_own_scan`, turned back on in Settings > General), and
  then the press starts it, unless the question would warn of something
  (`Question::goes_unasked`): a cap, days of waiting, a read here or elsewhere, a pause
  or a cost unknown. Another account's scan always asks.
- **A profile's lists are one line that keeps its height**: the two counts, the scan's
  button or how far the scan is with its Stop, and "More details". What a scan crossed,
  where it is and how it ended are in its details (`overlays::scan_details`), so nothing
  under the line moves when a scan starts, goes or ends. The button of the details is
  named with what the scan says of itself and marked when it ended short, and **a start
  refused opens them**: the line has no room for why. Under the settings it opens
  nothing and takes no focus: the line opens them once the settings close.
  A "Changes since the last scan" card follows the lists when the scan has one before it:
  the same folded stacks of pictures as Home's, each opening into its accounts. It reads
  the stored scans once for each scan taken and shows nothing while it waits or when no
  one moved.

### Settings

- **The settings are a window over the screen shown, not a screen**
  (`Shell::show_settings`): the screen stays as it was under them, what plays there is
  paused and never plays again by itself, and a screen that changes under them (a session
  that expired) closes them. Escape closes what they ask first, then the languages, then
  them, and the keys that go back do what Escape does; the X and a press outside close
  them too, and focus goes back to what had it. The palette and the account's menu do not
  open over them, and they do not open over a question or over a screen on its way out.
- **What they ask opens over them**: each dialog of theirs is drawn after them with its
  own veil and its own focus trap, and hands focus back into them.
- **One section at a time, and a search across all of them** (`state::settings`): what a
  search finds is listed under each section's name, whatever section was shown. Narrower
  than `two_panes` holds, the sections are a row of drawings over the pane; the smallest
  window still holds both panes at the default text size. The card grows with the app's
  window, from 880 by 640 to 1080 by 800 (`settings::size`), so it is not a small card in
  the middle of a maximized one.
- **The row of updates says what the check at the start cannot** (`state::updates`): the
  version it names is the engine's, the one a newer version is compared with
  (`update::version::written`), and the person's own check (`look_for_update`,
  `update::app::look`) says three things apart: nothing newer is out, nobody answered,
  this copy asks for no update. **It asks GitHub whatever the automatic updates are**,
  and says "up to date" only when GitHub names nothing newer. **In a copy snob replaces
  itself (the install script's, the Windows installer's) the press is consent to the
  version it found, whatever the automatic updates are**: it is fetched as one found at
  the start is, written down as asked for (`asked` in `update.json`), and the button then
  starts the app again into it; the setting is left as it was, and a version
  `--auto download` fetched with no press, or a later one, is not applied at the start.
  With the automatic updates set to notify or download, what the check at the start finds
  in such a copy is offered for a press the same way (`Offer::OnAsk`). **A copy a package
  manager owns, the `.deb`, Snob.app, one snob does not recognize, or one with no `snob`
  beside it is told only that a newer version is out, and offered no install**: how it
  was installed is no concern of the person reading the row. The update is still no use case of the engine: the app calls
  `platform::update::app` itself.
- **The settings' rows are drawn in frames of their own** (`screens::settings::apart`),
  and the settings are built before the frame, not inside it: a debug build keeps every
  local of a function on the stack at once, one set per kind of row, and the main thread
  of a Windows program has 1 MB.
- **About and its acknowledgments ask GitHub for nothing**: the developer's picture is
  built in (`assets/about`), and the marks hand an address to the person's browser, which
  takes only the ones the app carries (`state::about::opens`). The acknowledgments are a
  page of About's, with no category of their own (`settings::opened_from`): its last row
  opens it, focus on its back button, and its back button or Escape goes back, focus on
  that row; a search finds what it holds under About. The projects thanked are those of
  `CREDITS.md` a person meets in the app; the last row leads to the whole file.
- **Its own settings are the engine's** (`api::app::Settings`, docs/mcp.md,
  "Configuration"): the theme, the language, the notification area, starting with the
  system and how much the diagnostic data holds are read and changed through it, so
  `snob app` and an agent change the ones the app shows. The theme and the language are
  read when it starts; the rest each time it is needed.
- **The MCP card has no switch**: it is always on in the app, and `api::mcp::Settings`
  still keeps and reports it for `snob mcp settings --card`.
- **What agents may do** is a line an action under the agents' permissions: ask first,
  always allow or block, each a segment (docs/mcp.md, "What agents may do"). It is said to
  govern agents alone: nothing the app does reads it. An action no agent is offered yet
  is left out, its setting kept, and the writes a day are a count between − and +.
- **The app has no switch to stop recording**: the counts are the least it keeps, and
  left off by `snob telemetry off` the section turns it on again on a press; while a
  variable in the environment turns it off (`DO_NOT_TRACK`, `SNOB_TELEMETRY=0`, `CI`) it
  says which and offers nothing.
- **Allowed clients** lists the clients of `snob mcp --listen --oauth` and those asking
  (`api::mcp::Grants`): each request with the agent it is and the host its code goes to,
  allowed only with the code its page shows, typed (docs/mcp.md, "OAuth"), or refused;
  each grant revoked alone, or all. A client asking is a notification
  (`background::follow_clients_asking`), whose click opens the window if it was closed
  and shows the section once signed in; it allows nothing.

### Stories and highlights

A profile's picture with a story up offers the story or the picture, and each
highlight's cover opens it: the viewer lies over the page under the band
(`ui/screens/stories.rs`, `ui/shell/stories.rs`). Closed, it goes back to what opened
it, or to the cover of the highlight it shows by then, which takes focus.

- **Incognito, on as the app ships, keeps what it shows to itself**: nothing it sends
  marks a story as seen, and its row in the "⋯" menu says so. Turned off in the
  settings, which that row opens, a story of Home's tray is marked seen once a showing,
  once its first frame is on screen and the window is seen, and a video's play is
  reported after it (`crate::looked`, `backend::stories::Stories::looked_at`); once all of
  an account's are, its ring in the tray greys. A profile's stories and a highlight's
  never are: the row says nothing is sent from there. "Open on Instagram", a row of its
  own, says that Instagram counts it as seen there: the person's browser is Instagram's
  own app.
- **One request opens it, and the profile is not read again** (`api::media::StoryViewer`):
  the stories up, or a highlight with those the same window holds, in the order of the
  tray the page already has. A highlight outside what was read is one more request, when
  the person gets to it and no sooner.
- **Only the item shown is fetched**, into files of the visit's own that closing the
  viewer, signing out or switching accounts removes; at most eight items' files are kept
  (`backend::stories::KEPT_FILES`), so a step back shows at once and a long highlight
  never fills the disk. What was coming for an item the person went past stops there.
  Saving the story shown keeps that copy and sends nothing.
- **A photo stays five seconds** (`state::stories::PHOTO_LASTS`, chosen), a video to its
  end, and the viewer closes after the last item. With "Go on by itself" off, remembered
  with the other preferences, a video plays again and a photo stays until the person
  goes on.
- **Its sound is the Reels section's**: muted in one is muted in the other, and a video
  Instagram says has no sound shows no control for it. A video left stops as the step is
  made, its sound with it: none is heard over a photo, or while the next is fetched.
- **A song, whose story it shares, whom it tags and what it was made with are labels**:
  none opens a profile, and no sticker, reply or reaction is drawn.
- **Reduced motion opens it paused**, and the window hidden, minimized, locked or asleep
  pauses it: no story goes by unseen. What a window hidden or minimized paused plays on
  once the window is back and looked at; what the person paused stays paused
  (`state::away`).
- **A video plays as a reel does**, decoded by the system or else by `ffmpeg`; with
  neither the viewer shows the video's cover and the command that installs `ffmpeg`, and
  photos as ever.
- **A story opened from Home's tray has a heart**, pressed or `l`: one like in flight at a
  time, as a reel's, and nothing else is sent with it, no seen. A viewer opened from a
  profile has none, nor has a highlight's item: only a story the tray's gallery served to
  snob's home tab can be liked (`api::writes::LikeStory`).

### Posts and reels

A profile's tabs are Instagram's: its posts, its reels, its reposts and the posts it is
mentioned in. A tile opens its post or reel over the page under the band, by a press,
Enter or Space (`ui/screens/post.rs`, `ui/shell/post.rs`): the media at the left, and at
the right whose it is, its words, its counts and its comments, under the media where the
window or the text leaves no room beside it. Closed, focus goes back to the tile. Its
header says whose it is, then when and where, the date first and the place under it, on
up to two lines of its own, when both do not fit; what is still cut is whole in its
tooltip and in what a screen reader hears.

- **A profile lays itself out by the room it has** (`state::profile::layout_for`): its card
  beside the tabs where both fit, above them where they do not, with nothing to choose.
  Its username is words, not a button; its "⋯" menu copies it.
- **A tab's next page is read as the person scrolls toward its end**, within a window of
  it, or when what was read does not fill the window, which nobody can scroll: a profile
  opened and left as it came reads no page further (`state::profile::reads_on`).
- **A profile or a tab that could not be read offers Try again**, held while Instagram's
  pause or the network's absence lasts; only a press reads it again.
- **A tile under the pointer or focus sends nothing.** Its counts are those the tab's
  page already holds: likes unless they are hidden, comments, and on the Reels tab
  plays. They lie over a blurred copy of its small picture, made on the CPU off the
  window's thread from the file the tile shows, since GPUI blurs nothing
  (`ui/shell/tiles.rs`).
- **Two requests open a post, the pair the web app sends** (`api::content::PostViewer`):
  its first page of comments, then its info, asked about from `/p/<code>/`, or from
  `/reel/<code>/` when it was opened from the Reels tab. Comments Instagram refuses
  leave the post open, and the panel says so.
- **Comments are read on as the panel nears the end of those read**, one page at a time,
  and a thread of replies on a press. A page that could not be read is said once, and
  nothing is read again until "Try again" is pressed.
- **Only the item shown is fetched**, into files of the visit's own that closing the
  viewer, signing out or switching accounts removes; at most six items' files are kept
  (`backend::posts::KEPT_FILES`). Nothing is read ahead.
- **Nothing it sends marks anything as seen, and a reel played here reports no play**,
  which the Reels section does. "Open on Instagram", in the header's "⋯" menu beside
  "Copy link" and the download, is the person's browser, where Instagram counts the
  visit.
- **`j` and `k`, or the header's arrows, open the next and the previous post** of what
  it was opened from: Home's feed, or the profile's tab. Each is opened as a press on it
  would: nothing is read ahead.
- **A post opened from Home has its like, repost and save under the panel**, the
  feed's own marks, sent on a press or `l` as in the feed (`ui::shell::home`); a post
  opened from a profile has none, and its panel no foot.
- **The card takes the shape of the item shown**, so beside the panel the media fills
  its dark stage: the item's own, held between 9:16 and 1.91:1
  (`state::post::layout`); a reel unsaid is 9:16 and a post square. Where an item's
  picture is off from the answer's shape by more than 2%, the card takes the
  picture's, kept for that item. It eases from one shape to the next, the tile's guess
  to the post's and one item's to the next, and under reduced motion changes at once.
- **A step slides**: the picture left stays until the next item's first picture is
  ready, the waiting ring over it past a moment, and then slides out as the next comes
  in from the side stepped to, while the card takes the new item's shape, both whole
  throughout; an item that cannot be shown takes its place at once. Under reduced
  motion the next fades in over it.
- **Its sound is the Reels section's**, and a video waits on its first frame where a
  story's waits: under reduced motion, and with the window hidden, minimized, locked or
  asleep, and plays on as a story's does when that window is back. **Behind another
  window it plays on**, as a reel in its section does: a window that lost the keys and is
  still on the screen is in sight, and only a story waits there, since one that goes by
  is said as seen. **A video plays as a reel
  does**; with neither the system's decoder nor `ffmpeg` the viewer shows its cover and
  the command that installs `ffmpeg`.
- **A comment's or a reply's author is a way to their profile**, their picture and name
  one control: pressed, the viewer closes and the profile opens, and the band's back
  arrow returns to the profile it was opened over. So is the post's owner when the
  viewer is open over someone else's profile. An author the answer names without an id
  is a label, and nothing about a profile is read before the press.
- **A post made with others or tagging them says "@owner and N others"**, its owner's
  picture in front of up to two of theirs: the stack and the words are one button,
  which opens the list of them under the header and pushes the rest down. Its rows
  are the owner, then those it was made with, then those it tags, each once, and each
  is a way to their profile like an author's unless their profile is the one under the
  viewer or the answer names them without an id. The list eases open, the stacked pictures flying to their
  rows and the rest fading in; under reduced motion it fades. Escape folds it before it
  closes the viewer. A post naming nobody keeps its owner's own control.
- **A photo with people placed on it has a round button at its lower left**: it, or a
  press on the photo, shows each of them under their point, a pill kept inside the
  photo and a way to their profile where there is one. Shown, they stay shown from one
  photo to the next; a video's tags have no place, and no button.
- **An author's small picture comes from the CDN once per visit**, as the comments,
  the next page or a thread read whole name them, at most 48 a request
  (`MOST_PICTURES`) and never asked again; until it comes, or when it does not, the
  initial stays. The people's pictures share them: the stack's as the post opens, the
  rest when the list first opens. Closing the viewer lets them go. The Reels panel's
  authors are labels drawn by their initials: it neither opens profiles nor fetches
  pictures.
- **Whom it mentions, its song and its labels are words**: none opens a profile.

### What it does not offer

Each is a use case's `Offer::No` (docs/engine.md, "One engine, every front"), said here
with what the app shows instead:

- **No follow or unfollow from a list**: rows chosen are only copied, since following
  many is what the write regime forbids. One account is followed from its profile
  ("Following from a profile").
- **No post's likers, and no comment or like on a post the viewer shows**: the viewer says
  who liked it as far as the post's own line does ("Liked by"); `snob likers` and
  `snob_post_likers` read the likers. A post is liked, saved and reposted only from Home's
  feed ("Home").
- **No reply to a story, and no reaction but a like**: the viewer opens the stories and highlights of the
  profile shown, and from Home's tray those of the account pressed. `snob stories` reads
  the tray.
- **Nothing agents did is listed**: `snob status --agents` and `snob_status` say what each
  did today, and which agent a grant checked it was.
- **No export previewed**: the list of events draws every line it holds (200 at most) and
  a `full` export is megabytes; "Export…" writes the file where the person chooses, and
  `snob telemetry export --preview` prints it.
- **No capture listed and nobody named who came or went**: Home says how many moved of
  each list since the scan before; `snob snapshots`, `snob changes` and their MCP tools
  list the captures and name who.

## How it is put together

- **On Linux GPUI takes an `XDG_ACTIVATION_TOKEN` only for a process's first window**, so
  a second start sends its token along but the running instance cannot use it yet, and a
  Wayland compositor may mark the window as asking for attention instead of focusing it.
- **The marks beside the browsers' names in the paste screen are the app's own plain
  drawings**, never the browsers' artwork.
- **The account's browser starts when the window opens**, not at the first thing the
  person opens: the window's first session check (`SessionCheck::Opening`) is asked
  whatever the day's check said, and its one request, `api::accounts::Whoami`, loads the
  home document in the browser's home tab, which Home is then read from and the first
  read would have waited for. A
  browser still up loads nothing again. Nothing starts where there is no window (a start
  beside the clock), in a pause, with nobody signed in, or where no browser sends the
  requests, which keeps the day's check; offline it waits for the network, for the
  account the window opened as alone: one switched to, or signed in again, keeps the
  day's check. Left alone the browser closes as before (`snob_engine::browser::IDLE`).
- **A video's sound is decoded once where it is short** (`player::sound`): read to its
  end, up to 16 MiB of samples (43 s of stereo at 48 kHz), it is kept for as long as its
  player has the video, the playing one's and the one before it, and a loop, a resume or a
  change of output reads the copy: each loop then decodes the picture alone.
  A longer sound is decoded each time.
- **A video is decoded by the system, in the app's process** (`system::media`): Media
  Foundation on Windows, AVFoundation on macOS (`AVAssetReader`, VP9 by VideoToolbox's
  supplemental decoder, macOS 11 and later), and GStreamer on Linux, opened when first
  asked and never linked (`libgstreamer-1.0.so.0`, `libgstapp-1.0.so.0`), and offered
  only where it has `uridecodebin`, `qtdemux`, the conversions, `appsink` and an H.264 or
  VP9 decoder. Each gives the same NV12 picture at the size asked and the same stereo
  `f32` sound at the output's rate that `ffmpeg` gave, so the player is the same. A file
  the system cannot open, a system without its decoder, or `SNOB_FFMPEG` set plays with
  `ffmpeg` as before, which also saves every video. **Not tested**: AVFoundation and
  GStreamer were type-checked and linted for their targets from Windows and never run.
- **A sound output that goes is opened again, and is no failure** (`player::pace`): a
  device unplugged, another made the default, or a format changed ends the stream with an
  error or is found by a look each `Config::device_poll`; the sound goes on from where the
  picture is on the new output at its rate, and with no output the video plays on
  silently until one appears. Nothing is offered to export for it: only a sound that
  cannot be started again on the new output is recorded as failed.
- **Only the screen shown and the one before it keep their pictures decoded**
  (`state::pictures`, `ui::pictures`): GPUI keeps every picture it decoded, in memory and
  on the graphics card, so those drawn on neither are let go of a moment after a screen
  is entered, and a screen come back to draws its own again from the files of the
  account's cache, nothing asked of Instagram. An account's own picture stays.
- **What the window's shell is updating, nothing it holds reads back at once**: GPUI
  lends an entity out while it is updated and ends the process (the release build aborts
  on a panic) when it is read or updated again in that time. A press that starts in the
  shell's own listener, the scan button of Home's last scan and of a scan's details
  among them, has the shell find the account, the page and the band's pause and network
  first and hands them to the part it updates (`Shell::press_scan`,
  `Shell::press_scan_of_the_own`); a part reads the shell back only from a task of its
  own or a moment deferred.
- **An engine's sentence is never shown as it is written**, in English inside an app that
  may speak another: the backend answers why in a word of the app's (`RunRefused`,
  `NotKept`), the page says it in its own words, and the engine's sentence goes to the
  log.

## What it never does

- **Looking at a stored list or a post's comments can still start the account's
  browser**: a row's or an author's small picture comes from the CDN through the
  account's tab (`IgClient::download_capped`), and
  only without a browser does a largest picture's address cost the by-id request
  (`actions::profile::picture`).

## Its tests

- **A hidden run on Windows cannot see** a window that never shows, an input indicator
  shown at no size, the window's material (Mica Alt), the cost of presenting one, the
  system's own activation, minimizing and maximizing, Snap Layouts, or the login window
  of `start-browser`, which no scenario opens. `--window shown` runs them, and the
  nightly job runs `quick` shown once on Windows.
- **A filter word** narrows the `visual` and `accessibility` suites as it narrows `behavior`:
  `cargo harness visual post-comments` pictures that screen's seven looks, and the walk
  still reaches every screen up to the last one named, as a whole run does. A screen with a
  picture wanted goes through all its looks, pictured or not, and `LIGHT_FROM_PICTURES` in
  `suites.rs` names the skipped screens that do too: what their looks leave drawn shows in
  pictures taken later. What differs from a whole run's is a caret's blink and a spinner.
  `--approve` leaves an approved picture alone when the new one is of its size and within
  the tolerance of it, so a run writes only the pictures that changed.
- **The pictures the fake Instagram serves are 1080 px**, the size Instagram's are, so
  every one is drawn shrunk. GPUI packs pictures into one atlas with no space between them
  and samples it linearly: a picture drawn larger than it is blends its edge with its
  neighbor's, and which neighbor it has follows the order the pictures decoded in, which
  differs from run to run on CI. At 96 px the tiles' top edges did, by up to 23 pixels in
  10 000.
- **A screen is pictured once it is still and every picture it drew has decoded**: a draw
  answers with `pictures_waiting`, the pictures the screen drew whose decoding has not
  finished, and the harness waits for none. A screen can be still with a row's picture
  not decoded yet, and CI's runner decodes 1080 px ones slower than the pictures are
  taken.
- **The suites that measure nothing run side by side** on Windows with the windows hidden,
  on 8 threads or more (`examples/harness/beside.rs`): `logic` then `behavior` then
  `privacy`'s scenarios in one harness, beside one for `visual` and one for `accessibility`,
  each with its own fake Instagram, on a copy of the test build, since any cargo in the
  app's target links the app there again. Logic's tests beside the scenarios slowed the
  app's closing after a sign-in from 0.3 s to past the 10 s it is given. Privacy's look
  into a release build, `performance` and `endurance` run alone after them, and the report
  and the watch stay the run's. Each line starts with its suite's name. A shown window
  takes the foreground from another, and Xvfb's window manager focuses each window as it
  opens, so elsewhere, on CI's runners of 4 threads and with `--in-order`, they run one
  after another. In order, the walks after `logic` drive the app as its `cargo test` linked
  it last, not as the test build did.
- **A scenario or a screen that fails** leaves its picture and its logs in `failures/` under
  `--out`, which CI keeps: the app's, and the browser owner's beside it
  (`<name>.browser-owner.log`) when one ran. A wait that ran out on "Checking with
  Instagram" is explained by the second: it says when each step of a browser's start was
  reached. `owner-logs/` keeps the same log of every scenario that started a browser,
  passed or not, to compare with.
- **The installed browser is started once before the suites**, outside any step's time
  (`browser_started_once` in `suites.rs`): the first start on a new CI runner can take
  longer than the 30 s a step is given. The run says how long it took.
- **`--through-the-browser`** sends the requests to `--instagram` through the headless
  browser's tab, which `/reels/` needs against `testing/fake-ig`.
- **An app asked to quit has 10 s to log "the app ended"**, and the system then 60 s more
  to take its process down (`Driven::quit`); one that never ends fails with the last lines
  it logged. Measured on a 16-thread Windows machine with twenty busy loops beside a walk,
  every app ended within 0.5 s of being asked, a request of Reels held 60 s by the fake
  Instagram included, and its process went 2 to more than 10 s later, as long when it ended
  itself with `TerminateProcess`. The quits CI saw take more than 10 s after
  `reels-loading`, whose app has just started a browser on a runner of 4 threads, are taken
  to be that.
- **The videos of the scripted backend run at 10 frames a second** (`scripted::slow_video`),
  the harness's at 30. In a test GPUI draws the whole window for each frame, and the task
  that takes the frames gives way only once it has none left: on a machine that draws
  slower than the video plays the test never goes on, its own time limit included, and the
  frames left waiting fill the memory. A debug build on a Raspberry Pi 5 drew about 18 a
  second, and at 30 six tests of `tests/app` never ended there, five of them past 3 GB;
  at 10 each ended in 5 to 11 s under 250 MB. The same runaway is taken to be why
  `tests/app` was killed with `SIGKILL` on `macos-latest` (2026-12-22), with no test failed.
- **What is said to a screen reader is read from `said`**, the last 16 announcements of a
  test build, when another can follow it at once: after a switch of account, Home's feed
  answers right after "Now using", and without the browser it says it could not be read.

## What is verified, and what is not

- **Verified**: Windows 11 x86-64 (lints, the five suites of a change, the two nightly
  ones), and Linux x86-64 (glibc) in Docker under Xvfb with openbox, on Mesa's CPU Vulkan
  (lints and the suites of a change but for the pictures: GPUI does not draw the window
  to a picture there, and the visual suite says so).
- **A hidden window is `WS_EX_NOACTIVATE`** (`system::hidden`): a click or the system cannot
  bring it forward, and nothing calls an activation. The watch (`examples/harness/watch.rs`)
  and the engine's desktop test count a foreground event only when its window is the
  foreground when heard: a hidden window told it is looked at raises one of its own while
  the person's keeps the foreground. The test's loop wakes on anything heard, so its hooks
  ask after a window's process while it is still there.
- **The hidden window on Windows** drew pictures that matched the ones approved shown to
  the pixel but for a caret's blink (measured when there were 246 pictures, 233 to the
  pixel; not measured since); the watch, which hears every window shown and every change
  of the foreground, and the foreground read every millisecond through a whole `quick`,
  saw none of the run's.
- **Not tested**: a display scaled past 100% (every run of the harness draws at 100%);
  Windows ARM64, Linux ARM64, Wayland and macOS; the same material on macOS and Linux,
  where the app follows only the theme; staying in the Dock on macOS and opening the
  window again from it, its menus, its gestures and its save panel, checked by the compiler
  for macOS and never run by the harness; a screen reader's own speech (Narrator,
  VoiceOver, Orca), since the tree is checked by role and name; the list of several
  browsers under the field, drawn and audited from a test build told to list three and
  never seen with several installed.
- **What Windows is set to** (contrast theme, animations, transparency, battery saver,
  text size, network, session end) is read and followed, and a change is tested by
  sending the window its message, not by changing the machine.
- **Windows 11 Snap Layouts** over the caption buttons work when the drag area is a
  sibling of the buttons.
- **System notifications** (`system::notices`): the toasts were seen on Windows 11, with
  their bar, picture and buttons; the D-Bus and the Notification Center ones are
  compiled and their words tested, never seen. On macOS only from inside a bundle, which
  Snob.app is, never tried. Snob.app is built, signed ad hoc and checked by
  `codesign` in `release.yml`, and never opened on a Mac, so neither Gatekeeper's first
  open nor the app inside it has been seen. The Windows installer is built, installed,
  upgraded over a running copy and uninstalled by `release.yml` on both Windows runners,
  never run on a person's machine.
- **No signing with a certificate.**

## At rest

At rest the app asks for no frame and holds about 85 MiB.

- **The browsers its reads go through rest with it** (`System::attended`, `state::rest`):
  in the system's efficient mode while the app rests and for as long as no window is
  open, and back when a window is looked at. Each closes five minutes after its last
  request, with or without a window (`browser::headless::IDLE`).
- **Only the account in use keeps a browser**: changing account, or signing in as another,
  closes the browser of every other account signed in here
  (`Engine::let_go_of_the_browser`), unless a job of that account is going or an
  automation runs. An automation that reads as another account starts that account's
  browser when it runs, as any request does.
- **Closing the window lets go of it on every platform** (`background::Shown` holds its
  shell weakly): whether staying beside the clock or quitting, the GPUI window is closed
  rather than hidden so the D3D11 swapchain, 4× MSAA render target, sprite atlas, and
  `VSyncProvider` thread are torn down. Nothing of the screen is kept, what it played ends
  with it, the app rests (`background::rests`), and clicking the tray icon, a notification,
  or launching a second copy opens a fresh window at Home. **On macOS it opens on the
  screen it was closed on**, with its way back (`ui::window::come_back_to_what_was_left`),
  if the same account is in use. A list of people comes back as it is stored, with nothing
  asked of Instagram: it is read again when the person opens it, and one with nothing
  stored gives way to the page it was opened from (`Pages::come_back_to`).
- **The icon's menu speaks the language chosen**, also when it changes while snob runs
  (`ui::follow_the_tray_words`).
- **On macOS a closed window leaves the app in the Dock**, with its menu bar, as the system's
  apps do. Leaving both for the menu bar icon alone is a setting ("Show only in the menu bar
  when the window closes"), kept apart (`Stored::menu_bar_alone`) from `keep_in_tray`, which
  earlier versions wrote on at every start without anybody choosing it.
- **Working-set trimming in the tray** (`background::TRIM_AFTER`, `system::memory::trim_working_set`):
  after 20 s in the tray with no window open, the app trims its process working set on
  Windows. Setting `SNOB_GPU_LOG=1` logs DXGI dedicated and shared video memory every 5 s
  and on tray close and trim (`system::memory::start_gpu_log`, `system::memory::log_gpu`);
  when unset it spawns no thread and creates no DXGI factory.

- **Every three seconds it reads one file's time** (`mcp-oauth.json`, for a client
  asking) and nothing else unless that time changed: no frame, no database.
- **Every minute it looks at the automations' runs**, their files and a row each of
  `shared.db`, to tell of one that began or ended ("Notifications").

- **GPUI wakes every window on each refresh on Windows** (its `VSyncProvider` thread),
  minimized or not: at the display's own rate, a release build spends about 1% of one
  processor there, and a debug build 1.6%. **On X11 its main thread
  wakes at 60 Hz the same way** (a timer, nothing drawn): a debug build under Xvfb spends
  1.0% of one processor at rest, all of it there, measured 2026-12-02.
