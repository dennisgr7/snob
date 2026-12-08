# Talking to Instagram

Read this before changing anything that sends a request, paces one, reads an answer or
stores a list: the transport, the allowlist, the pace, push-back, consent, the three
writes, and what Instagram does that snob can only report.

## Hard lines

Each is enforced by code or a test, never by convention alone.

| Rule | Enforced by |
|---|---|
| **Three writes, ever: follow, unfollow, and a reel's like (with taking it back).** No block, remove-follower, comment, a comment's like, a post's like, save, message, share. **A like goes out only on a person's act: a typed `snob like`, an agent's call behind `--allow-writes` and its yes, or a press in the app's Reels section; never from an automation, the monitor, a webhook or a schedule.** A like names a reel: an item whose `product_type` is `clips`. | `snob_ig::graphql::Mutation` has four variants (`Follow`, `Unfollow`, `LikeReel`, `UnlikeReel`) and no wildcard arm in its matches, so a fifth is a compile error; `the_only_mutations_are_the_four_that_carry_the_three_writes` pins `Mutation::ALL`. `crates/snob-ig/src/client/write.rs` is the only file that writes; each write takes a `Mutation`, never a path. The allowlist admits the like and the unlike only in their recorded form, compared whole (`allowlist::like_variables_hold`; `the_apps_own_like_and_unlike_are_refused_under_any_number`, `a_like_shaped_otherwise_is_refused`). A like is refused before it is sent unless its item is a reel: `actions::writes::like::reel_code` refuses, sending nothing, a link that cannot be a reel's (a `/p/`, `/tv/` or story address, a malformed code), and `actions::writes::like::is_a_reel` an item whose `product_type` is not `clips`, read after its page and before the like is armed (`a_post_link_is_refused_and_nothing_is_sent`, `an_item_that_is_not_a_reel_is_refused_before_the_like_is_armed`). `crates/snob-core/tests/layers.rs` keeps `actions::writes::like` named by no other part of the engine. Agents' likes count in `mcp_acts`. |
| **Nothing ever marks anything as seen but a reel the app's Reels viewer showed**: stories, highlights, posts (a feed's or a profile's video too), the activity feed, threads, comments, search history, time spent, view counts and the event log stay unmarked. A reel the viewer showed is told as instagram.com tells it: one play report per play start (`/video/unified_cvc/`), and the reels made current since the last page in the feed's next page (`seen_reels`). The command line and MCP have no viewer and send neither. | `crates/snob-core/tests/no_seen.rs` fails on any known spelling of such a call in any `.rs` file, but at each opening's one line in its one file (`OPENINGS`: the list and the report in `web/reels.rs` and `web/play.rs`, the like's names and numbers in `graphql.rs`, and its roots in `allowlist/ops.rs`); `snob_ig::allowlist` refuses every call it does not name. `snob_ig::graphql::Report` has one variant (`Play`, `the_one_report_is_a_reels_play`). A report and a page's list of reels shown are built only from a `snob_ig::model::clips::ServedReel`, which only `snob-ig`'s reader of a clips answer mints (compile-fail doc tests in `model/clips.rs`, `a_story_highlight_or_post_video_cannot_be_reported`), and the engine hands one on only as a `reels::ShownReel`, made only when the viewer makes that reel current (`Feed::make_current`; `every_reel_a_page_names_was_made_current_in_the_viewer`). **The app's own feed calls, its navigation to `/reels/` and its play report are refused under any number, as a write is; snob's go out only armed, from the reels tab** (`the_apps_own_clips_pagination_is_refused_under_its_pinned_number`, `the_apps_own_play_report_is_refused`, `a_cold_reels_document_sends_no_clips_call_of_its_own`). The browser's owner lets a page and a report name only reels snob's own pages served on the reels tab's document, a report from its own reel's address, each play id once (`headless::live::Served`). The tab's guard fails every event but snob's armed play report. A source guard keeps the feed and the report out of the command line, MCP and the engine but `reels/` and `browser/` (`the_feed_and_the_report_are_the_apps_alone`). |
| **The user's own browser is never touched**, its cookie store included. | Login is a window on snob's own profile, a pasted `sessionid`, or `login --remote`, which relays snob's browser; the password reaches snob only as keystrokes relayed there, kept nowhere. Opening a profile in the browser (the terminal list's `w`, the app's "Open in the browser") hands the system's default browser an account's address on instagram.com and nothing else, as any link would, and reads nothing from it; the app refuses any other address (its `system::profile_address` and `opens`, tested). |
| **A human pace, and a hard stop on the first push-back.** Slower is always acceptable; faster is argued for in the code, next to the number. **The desktop app's Reels section and a reel's like are paced by the person alone, as instagram.com's reels are**: they charge no bucket, count in no sitting and wait for nothing, and stop on the first push-back like everything else. | "Talking to Instagram". `Pacer::clear_for_the_person` checks the cancel and the cooldown and charges nothing; `crates/snob-core/tests/persons_pace.rs` finds it paid only in `ask_page`'s arms of the section's asks, the play report and the like, and before each file of a reel (`reels/fetch.rs`, `reels/save.rs`), and finds `LikeReel` and `UnlikeReel` on no path to the write bucket; `a_like_waits_for_no_write_bucket`. |
| **Consent before enumerating someone else's lists**, asked before the account is resolved. | `actions::lists::list`; `crates/snob-cli/tests/consent.rs`. |

The writes claim is stated in five places that move together: the `.deb`
`extended-description` in `crates/snob-cli/Cargo.toml`, the winget locale
manifest `packaging/render.sh` renders from it, `crates/snob-ig/src/lib.rs`,
`README.md`, and `web/src/lib/content.ts`. **`render.sh`'s still says two
writes until the release after 0.9.0** (docs/release.md, "Release and packaging").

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
  `Acting::open` and a login's check), so a program running it, the desktop app
  included, has nothing to remember; **a client pointed at Instagram without
  a page refuses to send** unless `SNOB_NO_BROWSER` chose that
  (`IgError::NoBrowser`, `client/transport.rs`). Under `SNOB_NO_BROWSER`, what
  only the page answers (a profile's posts and tabs, the reels) is refused with
  nothing sent (`IgError::BrowserOnly`): that choice working, never offered for
  export.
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
- **A profile not shown to the account is looked at signed out**
  (`Ask::SignedOut`, `headless::signed_out`): its document alone, in a tab of
  a browser context of its own with no cookie and scripts off, so the app never
  starts and sends nothing; dressed and guarded as the account's tab is, and
  closed with its context once read, so no look keeps anything for the next.
  Only `snob profile` and the app's profile page ask it, once a name answers no
  profile (`actions::profile::not_shown`); paid as one read.
- **Every browser snob starts cannot resolve Instagram's realtime hosts**,
  the login window included: `edge-chat` and `gateway.instagram.com`, whose
  sockets the guard cannot see (`cdp::REALTIME_HOSTS`, one
  `--host-resolver-rules` switch). The login window has no guard; it is
  asked for the session every 250 ms (`cdp::POLL_INTERVAL`, sending
  nothing) and closed once it is set.
- REST reads take one path on both transports, `IgClient::rest_read`
  (`client/ask.rs`).
- **Whoever opens a client may be told how each request went**
  (`snob_ig::observe`): an `Observer` handed to the pacer
  (`Pacer::observed_by`), which every client on that pacer and its CDN
  client tell after each request goes, with the call by its name in snob's
  vocabulary (`observe::op_of`, never a path or a variable), how it left,
  its status, how long it took, its size, the page of a walk it belongs to
  (`Pacer::walking_page`), the body **to be read for its structure only**,
  and the class of a refusal; an answer that does not decode, each wait the
  budget imposed and each file off the CDN once it ends are told too. **It
  only watches**: it cannot send, repeat, delay or refuse anything, and a
  refused intent, a cooldown, a cancel and what the tab answers from its
  document send nothing and tell nothing. The engine records what it is
  told (docs/engine.md, "Telemetry").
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
  never cuts a sitting's rest. A login's check is held to it too (the
  front's `OpenConfig`, which `login::by_paste` and `by_browser` take).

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
own calls in the tab are listened to for push-back too (`headless/listen.rs`),
each answer heard before the browser's next message is read; once one is
heard, the tab's guard fails every request the browser pauses, snob's own
included (`guard::judge_heard`): a fetch begun before the push-back can be
paused after it.
A cooldown a client starts is told to its pacer's observer (`Observer::cooled`),
which records it and changes nothing.
**A push-back on any call of the Reels section** (a page of the feed, its
navigation, a play report, a page of comments) **or on a like starts the
cooldown and stops the section**: the feed and its comments send nothing
more, the files of a reel included, each waiting on the person's pace.
A play report's push-back inside a 200 (a Comet error, `model/comet.rs`)
is classified as any answer is.
**The one exception is a signed-out look** (`Ask::SignedOut`), the owner's
choice: what anybody signed out is served is no answer to the account, so a
429 or a login or challenge page there is a look nobody can read, never a
cooldown; the browser then loads no other signed-out page while it runs
(`Live::signed_out_held`), and nothing is sent again.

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

**Follow and unfollow.** Every front runs them through one use case,
`api::writes::Follow`, on `snob_engine::actions::writes::follow`;
`commands/follow.rs` hands it the terminal to ask at and `-y`'s yes, and
prints. One account per invocation and no flag that batches; checked from
files first (`Gate::clear`), then asked before the request (`-y` answers in
advance, and `snob mcp` asks in its own confirmation and then runs with that
yes, so the engine does not ask again); paid from the write bucket on top of
the read buckets; refused without a CSRF token; sends `Origin`; follows no
redirect; and **once in flight it is not abandoned on Ctrl+C**, the one
exception to "Ctrl+C cancels at once". The app offers neither (docs/app.md).

**A reel's like and its undo.** Every front but the app's heart runs them
through one use case, `api::writes::Like`, on
`snob_engine::actions::writes::like`; `commands/like.rs` (`snob like`,
`snob unlike`) hands it the terminal to ask at and `-y`'s yes, and prints.
An agent's act is recorded under its verb and the reel's code before the
reel's page is read. One reel per invocation, by its link or its code, and
no flag that batches. **A reel alone**: the web's like is one mutation for a
post and a reel, so a link that cannot be a reel's (`/p/`, `/tv/`, a
story's, another site's, a malformed code) is refused before anything is
read (`like::reel_code`, in the use case's `ahead`, which `snob mcp` runs
before asking), and an item whose `product_type` is not `clips` after its page is read and before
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

`automation::monitor::posts`: an entry with `[account.posts]` has its profile and one
page of its grid read after its lists (up to `posts::UNTIL_PAGES`, 3, while
nothing seen before turns up), from the browser only. **At most once an hour per
account** (`READ_AT_MOST_EVERY`), nothing in a cooldown, no retry. Files go to
`save_to`, bounded per account and run (`commands/watch/posts.rs`: 1 GiB, no
file started after ten minutes).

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
- **A name nobody owns, a deactivated account's and one that blocks the
  viewer look alike** to a signed-in viewer: the route definitions answer
  each with a bare `{"error": true}` and the profile document is a 200 served
  as `PolarisErrorRoute` (capture of 2026-12-07). Signed out, the one that
  blocks was served its profile's document, its pk in its route props; a name
  nobody owns and a deactivated one were not (taken as given). So a profile
  read looks at the name signed out once it answers no profile
  (`actions::profile::not_shown`): shown there, it is `blocks_viewer`; shown
  to nobody, `no_such_account`; a look nobody can read (a login wall, a
  push-back, no browser) leaves it `no_such_account` and says so. Any other
  error in the signed-in answers stops the read
  (`model::web::route_answer`, `document_is_the_error_page`).
- **A collaboration accepted later** keeps its old `taken_at`: the monitor does
  not report it. **More new posts between two runs than three pages hold** are
  reported as far as three pages go, and said incomplete
  (`snob posts <name> --pages N` reads further).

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
    `session::cache::known_named`'s;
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
