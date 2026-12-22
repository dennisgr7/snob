# Talking to Instagram

## Hard lines

Each is held by the code named, in `crates/snob-core/tests/` unless a path says otherwise.

- **Five writes, ever: follow, unfollow, a like, a post's save and a post's repost, a like,
  a save and a repost each with taking it back.** A like is of a reel, of a post of the
  home feed or of a story of Home's tray; a save and a repost are of a post of the home
  feed, and a repost goes to the person's followers. `snob_ig::graphql::Mutation` has
  twelve variants (those five and their undoes) and `client/write.rs` is the only file
  that writes. A like, a save or a repost goes out only on a person's act, or an agent's
  under the person's own setting in "What agents may do" (docs/mcp.md), never from an
  automation, the monitor, a webhook or a schedule (`writes.rs`). The command line and
  MCP offer the follow, the unfollow and the like of a reel; the desktop app offers all
  five.
- **Nothing marks anything as seen but a reel the app's Reels viewer showed, and, with
  Incognito off, a story of Home's tray the app's story viewer showed** (`no_seen.rs`,
  `layers.rs`). Only the engine the desktop app opens may make what says so
  (`snob_engine::looked`), and Incognito is on unless the person turned it off; the
  command line, MCP, the automations and the monitor never mark a story, whatever
  `app.json` says.
- **The user's own browser is never touched**, its cookie store included
  (`no_user_browser.rs`).
- **A human pace, and a hard stop on the first push-back** (`persons_pace.rs`,
  `no_retry_loops.rs`).
- **Every call snob may send is a value in `snob_ig::allowlist`**; call sites pass those
  values, never a path or a name (`allowlist_only.rs`).
- **Consent before enumerating someone else's lists**, asked before the account is
  resolved (`consent_confinement.rs`, `crates/snob-cli/tests/consent.rs`).

The writes claim, and what is marked as seen, is stated in six places that move together:
the `.deb` `extended-description` in `crates/snob-cli/Cargo.toml`, the winget
`Description` that `packaging/render.sh` writes, `README.md`, the website's
`src/lib/content.ts` and `src/pages/design-system.astro` (in `dennisgr7/snob-web`), and the
command line's `--help` (`crates/snob-cli/src/cli.rs`), which says only what the command
line offers. Nothing checks them. The manifests under `packaging/winget/` carry the words of the version
released, and `render.sh` brings them up to date at the next release (docs/release.md,
"Release and packaging").

## Talking to Instagram

Every number is a named constant in code; where it came from is below, and a change to one
needs its reason written here in the same change.

### Transport

The transport is `browser::headless`, `browser::owner` and `snob_ig::client`; their code
holds it.

### Allowlist

`snob_ig::allowlist` and `headless::guard` hold it, with the tests beside them.

### Headers

Every value is the page's, or computed from the User-Agent of the browser actually
installed; what cannot be computed is left out (`client_hints.rs`,
`client/headers.rs`). An absent header is honest, an invented one is not. TLS handshake,
HTTP/2 settings and header order are never imitated.

### Pace

The numbers are in `snob_ig::pace`, `snob_core::budget` and
the engine's `store/db/rate_budget.rs`, pinned by `the_default_pace_is_the_documented_one` and
`the_budget_numbers_are_the_documented_ones`. **Slower is always acceptable; a faster number
is argued for here, by the constant's name.** None of them is a published rate.

- **The cadence is the web app's, per user action, and snob is slower than it**:
  `STEP_MS` (1 to 3 s between pages), `DWELL_MS` (1.5 to 4 s before a list's first page),
  `COMMENT_STEP_MS` (2 to 5 s between pages of a post's comments) and `ACCOUNTS_PER_PAGE`
  (12). A recorded session paged a list at a median of 1.2 s a page (26 pages in 37.5 s,
  no pause) and opened profiles 0.6 to 2.1 s apart; a person clicked a list 2.55 s after
  its profile opened, at the median, between 1.1 and 4.5 s (recording of 2026-10-01); a
  post's "load more" came 2.3, 4.5 and 7.5 s apart (capture of 2026-11-13, three samples,
  so an estimate). The app asks `count=12` of both lists and gets 8 to 12 back
  (`ACCOUNTS_PER_PAGE_FEWEST`, only what an estimate takes for a walk's most pages) though
  an endpoint serves up to fifty: a list is read in the pages the app reads it in.
- **A sitting**: `PAGES_PER_SITTING` (40 pages, about 480 accounts, a long scroll and about a
  quarter of the day's accounts) and `SITTING_PAUSE_MS` (5 to 15 minutes), long enough to
  refill the pace bucket and short enough to stay inside a walk's claim (`CLAIM_TTL_SECS`,
  `store/db/snapshots.rs`). The rest is owed, not taken on the spot: whatever walks the
  account next pays what is left of it (`snob_core::budget::Sitting`), and a sitting not
  full and left alone for the longest rest ends.
- **Only the answers' time slows it** (`SLOW_FACTOR` 2, `SLOW_SAMPLES` 5, `SLOW_WINDOW`
  10 minutes, `SLOW_CEILING` 60 s): a step or a dwell lasts at least twice the median of the
  latest five healthy answers (three at least), which keeps snob's share of the server's
  time to a third; it never shortens a wait. `x-ig-capacity-level` and `x-ig-peak-time` are
  recorded and never acted on: they describe a datacenter, not an account.
- **`RECONNECT_WAITS_SECS`** (5, 10, 20, 40, 60 s, two and a quarter minutes in all) is an
  added wait for a walk that finds the machine slept; the ordinary retries (2, 4, 8 s) are
  for a server that failed.
- **The volume is what an account is judged on**: Meta's paper on the system that issues
  these warnings (arXiv 2502.17693, February 2025) weighs each request by the accounts it
  returns, so the ceiling that binds is the accounts a day (2,000, `ACCOUNTS_PER_DAY`; 1,000
  for a week after a push-back, `ACCOUNTS_PER_DAY_AFTER_PUSH_BACK`, `PUSH_BACK_MEMORY`). It
  is a ceiling and not a target: the nearest measured number published is the default of
  misiektoja/instagram_monitor 4.0 (September 2026), and InstagramUnfollowers users were
  logged out for automated activity at about 1,600 in one sitting that month. Meta's "200
  calls per user per hour" is the Graph API's, and a recorded session in which nothing was
  refused says what the app does, not how far past it one may go.
- **The buckets under it** (`rate_budget.rs`, GCRA): the pace bucket's `PACE_EMISSION_MS`
  (3.83 s, the average per page of InstagramUnfollowers: 1,250 ms before a request, 1,150 ms
  after a page and 10,000 ms every seventh page) with a burst of twenty emissions, which lets
  a sitting at the walker's mean step through unpaced; the daily bucket of about two thousand
  requests; and the write bucket, one follow or unfollow every fifteen minutes
  (`WRITE_EMISSION_MS`) with a burst of three, 99 in any 24 hours (`WRITES_IN_A_DAY`). With
  the app's `show_many` a list page is two requests, so the pace bucket paces a sitting after
  about fourteen pages, not forty: slower, and left so. Field reports for 2026 put an
  established account at 100 to 150 follow actions a day and a new one at 10 to 30, and agree
  that what a service reacts to is the burst, not the daily total; so the write bucket is a
  floor under the gap between two writes, and leaves room for the follows made in the app,
  which it cannot see.

The Reels section, a reel's like, a
post's like and save from the home feed, and taking a repost back are paced by the person
alone (`Pacer::clear_for_the_person`, `persons_pace.rs`). A repost publishes, so it pays the
write bucket as a follow does; one the bucket would hold longer than half a minute is
refused at once, saying when, with nothing sent or charged
(`Pacer::clear_to_send_pressed_write`). A follow or an unfollow pressed in the app is
held to the same half minute before anything is read (`follow::refuse_a_long_wait`); the
CLI's waits for the bucket.

`--max-wait` refuses a wait for the budget before anything is charged; it never cuts a
sitting's rest. No test pins the second half.

### Push-back and retries

The cooldowns are `snob_core::budget`'s, pinned by `the_cooldowns_are_the_documented_ones`:
2 hours after a throttle (`RATE_LIMIT_COOLDOWN`), 12 after an action block
(`ACTION_BLOCK_COOLDOWN`), 30 minutes after a challenge (`CHALLENGE_COOLDOWN`), short because
waiting does not clear a challenge, the person opening the link does: it only keeps a
scheduled run from knocking again at once. Push-backs on two different accounts within an hour
(`COMMON_BRAKE_WINDOW`) stop every account until the later cooldown ends, since then Instagram
is answering the machine. A status alone earns a cooldown only at 429 and a retry only at 500
and above; a 401 or 403 with no telling body ends the session, which is stricter than any
cooldown, and a body naming a push-back outranks the status
(`no_status_alone_earns_a_retry_below_500_or_a_cooldown_but_429`,
`a_body_that_names_a_push_back_outranks_a_403`). `IgError::reaction` is the single authority (`no_retry_loops.rs`). Once the tab's listener
hears a push-back on the app's own calls, the tab's guard fails every request the browser
pauses, snob's own included (`guard::judge_heard`), because a fetch begun before the
push-back can be paused after it.

### Consent

`actions::lists::list`, `actions::posts::likers` and `crates/snob-cli/tests/consent.rs`
hold it, with `consent_confinement.rs`.

### The write regime

`client/write.rs` is the only file that sends a write, and the regime is
that file's. A follow, an unfollow, a reel's like and its undo take one account or one reel per
invocation on every front, with no flag that batches. MCP's write tools are held to one
target; nothing holds the command line's `follow`, `unfollow`, `like` and `unlike`. A
post's like, save and repost, and their undoes, take one post the home feed served, from
snob's browser's home tab alone, at the person's pace but for a repost's: the token the feed served the post with
stays in the engine (`headless::live`), and a post it did not serve is refused with
nothing sent. A story's like and its undo take one story the home tray's gallery served,
from the home tab at the person's pace, sent from the story's own address
(`/stories/<owner>/<story pk>/`, under the story viewer's route): the tab's own
`pushState` moves it there, which sends nothing, and back to `/` before it is asked
anything else. The like goes alone: the web sends the story's seen beside it, which snob
sends only as the app shows a story with Incognito off, never with the like.

A story's seen is the web's (`PolarisStoriesV3SeenMutation`, recorded on 2026-12-17):
the story, its owner and when it was taken, and the moment, in seconds, the tab stamps
as it sends; a video's play goes after it as a reel's play report does, under the story
viewer's route. Both go from the home tab, from the story's own address, for a story
the tray's gallery served (`snob_ig::web::ServedStory`), at the person's pace, and are
never tried again. The recording sent them from `/stories/<owner>/`; snob uses the
story's own address, as for its like. The web adds `qpl_active_flow_ids` and
`fb_api_analytics_tags` to the form, which snob leaves out.

### Identity is the pk

An account is its numeric `pk`, never its username; `snob_core::Pk` holds it.

### Stored lists

**The account's own writes reach its stored lists** (`own_writes::apply`, `stand`), said
as such and never passed off as a walk; history (`snapshots`, `changes`) and the monitor,
its webhook included, show captures as they were. No check keeps `actions/history.rs` or
`automation/monitor/` from calling `own_writes`.

### A run nobody is left to want stops

`platform/system/parent.rs` holds it.

### The monitor's posts

`automation/monitor/posts.rs` holds it.

### The home page

The stories tray and the home feed's first page are read off the signed-in home document
`/`, which preloads both (`adp_PolarisStoriesV3TrayContainerQueryRelayPreloader`,
`adp_PolarisFeedTimelineRootV2QueryRelayPreloader`: 11 of 11 home documents in the
captures of 2026-11-13 to 2026-12-17). Nothing beyond the document is sent for them:
`IgClient::home` reads what the tab holds and loads `/` only when the tab is elsewhere or
loaded it over a minute ago (`HOME_FRESH`).

**The home page has a tab of its own** in snob's browser (`page::Tab::Home`), which goes
nowhere but `/`: what it preloads, the feed's next pages and the story gallery over its
tray go from it, so a scan walking from a profile in the account's tab and the home feed
never take each other's document away. Who the document was served to is read off the
account's tab when it holds one, else off the home tab, so the desktop app's session check
as its window opens loads the one home document Home is then read from. The account's tab
still opens on `/` the first time it is used, as a person's browser does: in a browser
that already holds the home tab that is a second home document, once per browser.

**A next page of the feed** is `PolarisFeedRootPaginationCachedQuery_subscribe` on
`/graphql/query`, as the app asks it while the home page is scrolled: 17 of 17 recorded on
2026-12-17, each after the `end_cursor` of the page before. Its number appears in no
document or route definition, so it is pinned and never vouched; its variables are written
out in `web::home_page_variables` (`first: 12`, `variant: "home"`, the device id the
document hands out in `PolarisSiteData`, the ads' four switches all `"0"`, ten flags). **The
app's own is refused under any number** (`Operation::never_the_apps`): 16 of the 17 carried
its report of what it showed and for how long, and a document left in the tab must not page
by itself. snob's carries no such report (as the first page after a reload did not) and is
asked only from the home tab while it is on `/`; one that has left gives none
(`IgClient::home_feed_page`), and the read says to start again from the first page. Each
page is paced as a page of a grid is, its sitting's rest paid first, and counted in the
sitting. The recorded pages came 4 to 51 seconds apart, nine in one go before a reload,
which is why a read takes ten pages at most (`actions::home::MOST_FEED_PAGES`). The first
page's preloads still hold on that build: their markers, `first: 3` and the same ten flags
(the 2026-12-07 flag `PolarisDSA16EntrypointEnabled` is gone), and snob reads only the
markers. **Reading the tray marks nothing as seen**: the captures mark a story
seen only with `PolarisStoriesV3SeenMutation`, from `/stories/`, which snob sends only
for a story the app showed with Incognito off (`no_seen.rs`). **A ring's state is `unseen` or `seen`, never "partly seen"**: a reel's
`seen` is when the newest story the viewer saw of it was posted, and nothing else in the
tray says which of the stories up those were. Of the 962 rings of the captures' trays, 492
had `seen` 0, 349 at least `latest_reel_media` and 121 in between; of the 67 of those 121
whose stories were read in the same capture, 23 had a `seen` older than every story up,
so a ring between the two may hold nothing the viewer saw. A `seen` of 0 says only that
none was seen, which `unseen` already says. In the feed an `ad` is left out and counted, an `explore_story` (a post of
an account not followed) is kept and marked `suggested`, and every post carries
`following` as the answer says it. `snob_ig::model::home` holds the shapes, with the
captures' counts.

## Known walls

What Instagram does that snob can only report:

- **Truncated lists.** A walk short of the declared size past
  `pager::TRUNCATION_THRESHOLD` (10,000, a guess) ends `StopReason::Truncated`,
  which is no success and no baseline. Some accounts' `following` hits it every
  time, so `watch status` treats a list never read as unhealthy.
- **Profiles that answer 400** (some business accounts, read without a
  browser through `web_profile_info`; the browser's profile query answered
  one with its counters): the id comes from search, with no counters, so
  truncation and freshness cannot be judged (`sentences::counters_unknowable`).
- **A name nobody owns, a deactivated account's and one that blocks the
  viewer look alike** to a signed-in viewer: the route definitions answer
  each with a bare `{"error": true}` and the profile document is a 200 served
  as `PolarisErrorRoute` (capture of 2026-12-07). Signed out, the one that
  blocks was served its profile's document, its pk in its route props; a name
  nobody owns and a deactivated one were not (taken as given).
  `actions::profile::not_shown` tells them apart by looking signed out.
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

- **What Instagram's player does with a refusal that comes late.** A video the page asks
  for is refused (`headless::guard`), and past a page's first few the refusal is held five
  seconds (`cdp::connection`, `VIDEO_HELD_FOR`). The player was seen asking again about
  370 times a second with every refusal answered at once, and on a test page a retry sent
  on each refusal came once in the hold; what the real player does with one that takes
  five seconds was not captured. The log says: `request=video` with `times`, a line every
  30 s at `debug`.
- **Freezing a tab nobody waits on** (`Page.setWebLifecycleState`). Measured on Chrome 158
  on Windows, December 2026: with focus emulation on, as snob's tabs have it, a frozen page
  went on asking; with it off the page stopped, and saw `blur`, `visibilitychange` and
  `freeze`, then `resume`, `visibilitychange` and `focus` on the way back. What
  Instagram's app sends on those is not known, so no tab is frozen.
- **Whether a cursor of the feed holds on another home document.** Each page of 2026-12-17
  went after the cursor of the page before on the same document; after the reload the
  chain began again from the new document's first page. snob asks a next page only from the
  document it came from, and does not know what Instagram answers otherwise.
- **The feed's "Following" view** (`/?variant=following`, opened inside the app on
  2026-12-17): its route definition preloads the same first-page query with
  `variant: "following"` and `"pagination_source": "following"` in its `data`, and the tray
  with `{"is_following_feed": true, "reason": "web_following"}` (Home's says `false`,
  `"web_home"`). Its next pages are the same pagination query with those two values; they
  answered `pagination_source: "following"` and plain posts only, no ad and no suggestion.
  snob reads Home's feed alone.
- **The separate tray query** (`PolarisStoriesV3TrayContainerQuery`, sent once on
  2026-12-17): it went out from `/accounts/onetap/`, the page after a two-factor sign-in
  that offers to save the login, with the first page's query, as the app moved to Home on
  its own before `/` was loaded. Home's document preloads the tray, so snob never needs it.
- what the tray holds for a live broadcast or a story of several authors: the four trays of
  2026-12-17 held only `user_reel`s and an empty `broadcasts`; their reels gained
  `latest_wearables_reel_media_long` and `unseen_wearables_media_igids`, which snob does not
  read; and why some plain `media` nodes of the feed say `following: false` (a
  collaboration?)
- the paths and thresholds the listener counts as push-back
  (`headless/listen.rs`): no capture has drawn one;
- whether Instagram varies on `Sec-Fetch-*` (`client/headers.rs`);
- what a `__req` sent twice on one document draws (`web::AppCalls`): the app's counter
  does not see the numbers snob takes, so its next call sends snob's last again, after
  every call of snob's. The log says the first of each document at `debug` and the rest
  at `trace`; a capture of the real app beside snob's calls would say whether anything
  answers differently;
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
  The gallery's two moved again by the recording of 2026-12-17 and gained
  the legal report's flag; the standalone viewer and the highlights page
  were not sent there, so theirs are still 2026-11-21's.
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
- what the app sends as a person goes along a profile's highlights: the
  desktop app reads one window for the highlight opened and one more for
  each highlight outside it the person gets to (`highlights_window`), where
  the app's viewer pages the tray with a query of its own that no capture
  holds;
- what a story viewer shows beyond its picture, read from the captures of
  2026-11-21 alone (`model::ReelItem`): `wearable_attribution_info` on 1
  item of 289, its title in the viewer's language, so whether other glasses
  say another `attribution_type` is not recorded; a music sticker's
  `should_mute_audio` `true` on 1 of 51, which snob takes as a video with
  no sound to play (`actions/media/story.rs`), without having heard what
  the app plays then; and how long the app shows a photo, never measured:
  the desktop app's five seconds are chosen (`state::stories::PHOTO_LASTS`);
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
- the shape of a tag's `position` on a photo: no capture holds a tag with
  one. snob reads `[x, y]` as fractions of the photo from its top left and
  takes anything else as no position (`model::Usertag`), and the desktop
  app draws a tag only where one was read;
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
