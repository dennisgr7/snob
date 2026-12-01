# Reels: what the web app sends and gets

## 1. What this is

What Instagram's web app sent and was answered while a person watched reels
in a browser, kept so that it outlives the recording. **Nothing here is built
yet.** It is the input for two later pieces of work: a reels read in the
engine, and a reels viewer in the desktop app.

- **Source**: one recording made with `tools/capture/record.js` on
  **2026-11-21** (10:15 to about 10:35 UTC; 20,046 events). Every doc_id,
  size and count below is from that day. Doc_ids move, so check each one
  against a newer capture before using it.
- **Where in it**: the profile reels tab and two reels opened from it (navs
  4240-5313); the reels tab "for you" (7227-8658, 9047-9220, 9812-12138);
  `/reels/?tab=following` (12184-13475); a reel opened from the home feed
  (14845-16618); an audio page (18263) and saved audio (18198); a keyword
  page reached from a caption's hashtag (10823); explore (3333, 8669, 8960,
  9602, 19030, 19650). A "seq" below is an event's sequence number in that
  file. No marks were typed, so actions are told apart by navs, user events
  and time alone.
- **Corrections** marked "evening" come from a second recording of the same
  day (2026-11-21, from 21:28 UTC, build 1055747125), whose seq numbers are
  its own; where it disagrees with the morning's, the line says so.
- **Placeholders**: `<user>`, `<text>`, `<cursor>`, `<id>`, `<pk>`,
  `<code>`, `<pop>` (a CDN point of presence) stand for values that are
  never written down.
- **"Unconfirmed"** marks a fact seen only once (one call of that name in
  the whole recording), inferred from a handful of cases, or not checked
  against the raw events. Everything else was checked against the raw
  events and held on every case the recording has. A count is the
  recording's, not a rule.
- **Tooling note**: `signals.js` labels some CDN video GETs `log`: its LOG
  pattern (`/Logg(er|ing)|Telemetry|QPL|Falco/`) matches `QPL` inside a
  base64 path segment. 13 such `.mp4` requests in the recording (5 during
  reels) are video pieces, not logging.

## 2. Surfaces and operations

Every GraphQL read below is `POST /api/graphql` with
`fb_api_caller_class=RelayModern`, `server_timestamps=true`,
`__comet_req=7`, and exactly the header names and form fields of an ordinary
`PolarisProfilePageContentQuery` (`x-asbd-id`, `x-csrftoken`,
`x-fb-entry-nonce`, `x-fb-friendly-name`, `x-fb-lsd`, `x-ig-app-id`,
`x-ig-max-touch-points`, the `sec-ch-*` hints; no `X-Root-Field-Name`). The
ads pool alone goes to `/graphql/query` and adds `x-bloks-version-id` and
`x-root-field-name`.

| Surface | Operation | Endpoint | doc_id (2026-11-21) | Root | First page | Next page | Items per answer |
|---|---|---|---|---|---|---|---|
| Reels tab, "for you" (`/reels/`) | `PolarisClipsTabDesktopContainerQuery`, then `PolarisClipsTabDesktopPaginationQuery` | `/api/graphql` | 29389886087287073; 40197976026515010 | `data.xdt_api__v1__clips__home__connection_v2` | `data.container_module`, `first:2`, `useChannelsPagination:false`, 3 flags | `after`, `before`, `data.container_module`, **`data.seen_reels`**, `first:10`, `last`, 3 flags | asked 2, got 2; asked 10, got 15 (unconfirmed: one call each) |
| Reels tab, following (`/reels/?tab=following`) | `PolarisClipsTabDesktopNonProfiledContainerQuery`, then `...NonProfiledPaginationQuery` | `/api/graphql` | 28911978341830874; 30100147269586766 | `data.xdt_api__v1__clips__connected__connection_v2` | as "for you", other `container_module`, no `useChannelsPagination` | as "for you", with **`seen_reels`** | asked 2, got 5; asked 10, got 10 of which 5 new (unconfirmed: one call each) |
| A reel opened from the home feed ("chained") | `PolarisImmersiveFeedPostModalChainedClipsQuery`, then `...PaginationQuery` | `/api/graphql` | 29198214223166733; 28873010442398334 | `data.xdt_api__v1__clips__home__connection_v2` (the same as "for you") | `data.chaining_media_id`, `data.container_module`, `data.should_refetch_chaining_media`, `first:10`, 3 flags | `after`, `before`, the same `data`, `first:10`, `last`, 3 flags; **no seen field** | asked 10, got 4; asked 10, got 15, the first the chaining reel again (unconfirmed: one call each) |
| Profile reels tab (`/<user>/reels/`) | `PolarisProfileReelsTabContentQuery`, then `..._connection` | `/api/graphql` | 28280418711631396; 28237651492507044 (both already pinned in `allowlist/`) | `data.fetch__XDTUserDict.clips_connection`, plus `data.xdt_viewer.user` | `data{include_feed_video:true, page_size:12, target_user_id}`, `user_id` (the profile's pk), ShortDrama flag | `after`, `data` (the same), `first:5`, `id` (the profile's pk), ShortDrama flag | 12; then 5 on 8 of 8 pages |
| A reel opened from the profile tab (`/reel/<code>/`) | REST | `GET /api/v1/media/<pk>/info/` | | `items[]` | none | | 1 (61 KB, 59 KB) |
| Comments of a reel on `/reels/` | `PolarisClipsDesktopCommentsPopoverQuery`; `PolarisPostCommentsContainerQuery`; `PolarisPostCommentsPaginationQuery`; `PolarisPostChildCommentsQuery` | `/api/graphql` | 39609627958651343; 28967752479583802; 29250323357962155; 29474154138887404 | `data.fetch__XDTMediaDict` (header only, 470 B); `data.comments_media.comments_connection`; the same; `data.fetch__XIGComment.child_comments_connection` | `media_id` (+ flags) | `after`, `first:10`, `media_id`, `sort_order:"popular"`, `is_mobile_web:false`, `liked_by_author_badge_enabled:false` | 15 (14 once); then 10, 10, 10, 9; replies 5 (evening: 12, `has_next_page` true and a 90-character `AQHT...` `end_cursor`) |
| Audio page (`/reels/audio/<id>/`) | REST read sent as a POST | `POST /api/v1/clips/music/` | | `payload.items[].media` | form `audio_cluster_id`, `original_sound_audio_asset_id`, `max_id=""` | `max_id` (never sent) | 12 (unconfirmed: one call) |
| Saved audio (`/<user>/saved/audio/`) | REST read sent as a POST | `POST /api/v1/music/playlist/bookmarked/` | | `payload.items[].track` | form `cursor=""` | | 5, no next page (unconfirmed: one list, sent twice) |
| Explore (`/explore/`) | REST | `GET /api/v1/discover/web/explore_grid/` (the morning); `GET /api/v1/discover/topical_explore/` (evening) | | `sectional_items[]` | query below | never asked | 20 media, 19-20 of them clips |
| Keyword page (`/explore/search/keyword/?q=<text>`) | `PolarisKeywordSearchExplorePageRelayQuery` | `/api/graphql` | 30002314729354907 | `data.xdt_fbsearch__top_serp_graphql` | `query`, `search_session_id`, `serp_session_id` | never asked | 8 units of 3 = 24 media, all video (unconfirmed: one call) |
| Ads for both reels tabs (**never sent by snob**) | `PolarisClipsAdsPoolQuery` | `POST /graphql/query` | 29646805054937508 | `data.xdt_injected_reels_units` | section 7 | | 0 or 1 ad |

- The relay flags of every clips feed call: `__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider:false`,
  `__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider:false`,
  `__relay_internal__pv__PolarisShortDramaEnabledrelayprovider:true`. The ads
  pool sends the last two only.
- `container_module`: `clips_tab_desktop_page` ("for you"),
  `clips_tab_desktop_page_non_profiled` (following),
  `clips_viewer_feed_timeline` (chained), `reels_tab` (the ads pool, on both
  tabs).
- `__crn` and `Referer` as sent: the "for you" container
  `comet.igweb.PolarisFeedRoute` from `/` (it left from the home page); its
  pagination `comet.igweb.PolarisClipsTabDesktopProfiledContentRoute` from
  `/reels/<code>/`; the following container `...ProfiledContentRoute` (sent
  from the "for you" tab), its pagination `...NonProfiledContentRoute`; both
  chained calls `comet.igweb.PolarisFeedRoute`, the pagination with Referer
  `/reels/<code>/`; the profile tab's reel `PolarisProfileReelsTabRoute`; the
  audio page `comet.igweb.PolarisClipsAudioRoute`; saved audio
  `PolarisAudioCollectionRoute`.
- Explore's query: `include_fixed_destinations=true`,
  `is_nonpersonalized_explore=false`, `is_prefetch=false`,
  `module=explore_popular`, `omit_cover_media=false`; headers add
  `x-csrftoken`, `x-ig-www-claim`, `x-requested-with`, `x-web-session-id`.
  Answer about 1.0-1.1 MB: `sectional_items[4]`, each `layout_type`
  `one_by_two_left|right`, `layout_content{one_by_two_item.clips{id,
  chaining_info, items[1], max_id (80 chars), more_available, type, design,
  label, content_source, badge_label, tag}, fill_items[4]{media}}`; top level
  `more_available`, `next_max_id`, `max_id`, `rank_token`,
  `session_paging_token`. Fetched twice (req 1590, 18530), 89 s and 48 s
  before an `/explore/` nav although `is_prefetch=false`; no `/explore/` nav
  drew a new one. `explore_grid` was last seen that morning: by the evening
  explore was `GET /api/v1/discover/topical_explore/`
  (`is_nonpersonalized_explore`, `is_prefetch=false`,
  `module=explore_popular`; three calls, one with
  `is_nonpersonalized_explore=true`), answering `sectional_items` beside
  `clusters`, `interests`, `rank_token`, `more_available`, `next_max_id`,
  `max_id` and `session_paging_token`.
- The keyword page's answer: `edges[8]{node{__typename
  "XDTTopSerpMediaGridUnit", rank_token, items[3]}, cursor}`,
  `page_info{has_next_page:true, end_cursor (368 chars)}`, plus
  `xdt_viewer.user`. `PolarisHashtagHeaderActionButtonsQuery`
  (35337906325853853, `{tag_name}`) went with it. A caption's hashtag link
  has href `/explore/tags/<tag>/`; the page then shows the keyword address.
  No `RegisterInRecentSearches` went with this page (it went at 3604, 8870,
  9717, 19230).
- The reel page from the profile tab reads REST only, the shapes
  `allowlist/` already names (`Rest::MediaInfo`, comments, replies): `GET
  /api/v1/media/<pk>/info/`; `GET /api/v1/media/<pk>/comments/?can_support_threading=true&permalink_enabled=false`,
  then `?can_support_threading=true&min_id=<cursor>&sort_order=popular`;
  `/comments/<comment pk>/child_comments/?min_id=&is_chronological=true&paging_direction=view_more`;
  hover cards (`PolarisUserHoverCardContentV2Query`) as names are hovered. It
  asks no clips query and no chaining.
- The comments cursor of GraphQL and REST's `next_min_id` are the same JSON
  `{cached_comments_cursor (17 digits), bifilter_token (base64)}`. A reel's
  comments need nothing the engine lacks; the GraphQL comment doc_ids are not
  in the allowlist.
- **No `/reels/` document was loaded cold** that morning: the 6 documents
  are `/` (3), `/accounts/onetap/` and two helper frames. Known from the
  evening: a cold `/reel/<code>/` answers 302 to `/reels/<code>/`, and that
  document preloads `PolarisClipsTabDesktopContainerSeedMediaQuery`
  (29221387644156782, `{mediaId:"<pk>_<owner pk>"}`, root `xig_fetch_media`)
  and `PolarisClipsTabDesktopContainerQuery` (29389886087287073) with `data`
  `{container_module:"clips_tab_desktop_page", chaining_media_id:"<code>",
  should_refetch_chaining_media:true}`, `first:2`; no REST info is asked.
  What a cold bare `/reels/` embeds is not known.
- **Outside reels, from the same recording**: the stories gallery ran under
  `PolarisStoriesV3ReelPageGalleryQuery` 30276333305287704 and its
  `PaginationQuery` 41115181571413845, where `allowlist/` had pinned
  29088280257466613 and 29455599790792632 (`ReelGallery`,
  `ReelGalleryPage`); `allowlist/` pins the new ones.

## 3. Paging and cursors

Templates, as sent (key order kept):

```text
PolarisClipsTabDesktopContainerQuery (29389886087287073)
{"data":{"container_module":"clips_tab_desktop_page"},"first":2,
 "useChannelsPagination":false, <3 flags>}
  seeded by a reel's address (evening, preloaded by /reels/<code>/):
{"data":{"container_module":"clips_tab_desktop_page","chaining_media_id":"<code>",
         "should_refetch_chaining_media":true},"first":2,
 "useChannelsPagination":false, <3 flags>}

PolarisClipsTabDesktopPaginationQuery (40197976026515010)
{"after":"<cursor>","before":null,
 "data":{"container_module":"clips_tab_desktop_page",
         "seen_reels":"[{\"id\":\"<pk>\"},...]"},
 "first":10,"last":null, <3 flags>}
  after an address-seeded container (evening), "data" also carries
  "chaining_media_id":"<code>","should_refetch_chaining_media":false

PolarisClipsTabDesktopNonProfiledContainerQuery (28911978341830874)
{"data":{"container_module":"clips_tab_desktop_page_non_profiled"},"first":2, <3 flags>}

PolarisClipsTabDesktopNonProfiledPaginationQuery (30100147269586766)
{"after":"<cursor>","before":null,
 "data":{"container_module":"clips_tab_desktop_page_non_profiled","seen_reels":"<JSON string>"},
 "first":10,"last":null, <3 flags>}

PolarisImmersiveFeedPostModalChainedClipsQuery (29198214223166733)
{"data":{"chaining_media_id":"<pk>","container_module":"clips_viewer_feed_timeline",
         "should_refetch_chaining_media":false},"first":10, <3 flags>}

PolarisImmersiveFeedPostModalChainedClipsPaginationQuery (28873010442398334)
{"after":"<cursor>","before":null,"data":{<the same three>},"first":10,"last":null, <3 flags>}

PolarisProfileReelsTabContentQuery (28280418711631396)
{"data":{"include_feed_video":true,"page_size":12,"target_user_id":"<pk>"},
 "user_id":"<pk>", <ShortDrama flag>}

PolarisProfileReelsTabContentQuery_connection (28237651492507044)
{"after":"<cursor>","data":{<the same>},"first":5,"id":"<pk>", <ShortDrama flag>}
```

- **The connection**: `{edges[{node{__typename:"XDTClipsItemDict",
  media:XDTMediaDict}, cursor:""}], page_info{end_cursor, has_next_page:true,
  has_previous_page:false, start_cursor:null}}`; the "for you" one adds
  `gating:null`. `extensions` carries `server_metadata{request_start_time_ms,
  time_at_flush_ms}` and `is_final`, and on "for you" and chained the prefetch
  list (section 6). Each next call's `after` is the previous `end_cursor`
  exactly (3 of 3). The profile tab's edges have `cursor:null`, its
  `end_cursor` is 90 chars, and each `after` equals the previous `end_cursor`.
- **The profile reels tab's next page asked `first:5` on 8 of 8 (2026-11-21)**,
  as on 2026-11-13, and on 11 of 11 that evening; snob sends 5 (`web/vars.rs`
  `REELS_PER_NEXT_PAGE`, 3 from 2026-11-14 until then).
- **`first` does not set the page size**: 2 got 2 and 5; 10 got 15, 10, 4
  and 15.
- **The clips cursor** is base64url (`-`, `_`, `=` padding on some) over
  binary in a Thrift-compact-like layout. It opens with a list header (0x1a,
  then the count and i64 type) whose count is the number of **distinct**
  media pks this feed has handed out so far (served, not watched). The pks
  follow as zigzag varints, each once (the chaining pk occurs once more
  outside the list). It also holds ASCII `s:<hex>`, epoch milliseconds
  1.04-1.05 s before that feed's first query. It grows with the walk:
  `end_cursor` lengths 80 (2 distinct), 116 (4 or 5), 176 (10), 260 (17), 288
  (18), about 12 characters per pk. The page sends it back exactly as handed
  out.
- **Pages overlap**, within and across surfaces: the following pagination
  served its container's 5 reels again first (with fresh `has_liked`), the
  chained pagination served the chaining reel again first, and three reels
  turned up on two surfaces. The six feed answers hold 51 edges and 42
  distinct reels. **A reader dedupes by pk, across surfaces too.**
- **When the next page is asked** (unconfirmed: inferred from 3 triggers and
  2 non-triggers that morning, and 3 more triggers that evening): in the millisecond the address moves to a reel that leaves
  at most 2 organic items after it in the loaded list ("for you" at reel 1 of
  2, following at 3 of 5, chained at 2 of 4); not at 3 left. Whether an
  inserted ad counts in that remainder is not known.
- **The first query leaves before the click event** (102 ms and 79 ms
  before it on the two tabs, 77 ms on the keyword page), consistent with a
  send at pointer press (unconfirmed: the recorder logs `click` only). The
  chained query left 19 ms after its click. `/reels/` renders, then replaces
  its address with `/reels/<code>/` of item 0 about 80 ms after the answer.
- **One container and one pagination per surface in the morning's
  session**, a count and not a rule: in the evening the "for you" visit
  paged twice. Coming back to `/reels/` (9047 by the back button, 9812,
  11023) asked nothing: the Relay store was reused and the feed resumed at
  the last reel. That does not hold after a feed seeded by a reel's address:
  in the evening the rail's "for you" then sent an `/ajax/navigation/` and a
  new container.
  Under `/reels/`, 25 distinct organic reels and 1 ad were watched: "for you"
  17 served plus 1 ad, 14 organic and the ad watched over 3 visits; following
  15 served (10 distinct), 3 watched; chained 19 served (18 distinct), 8
  watched. The two pages of a surface were 3.7 s ("for you", right after a
  2-item first page), 36.6 s (following) and 26.6 s (chained) apart.
  Answers took 0.9-4.7 s.
- **The route**: moving from reel to reel changes the address with no
  request (no `/ajax/navigation/`, no document). `/ajax/navigation/` (form
  `route_url`, `routing_namespace`, `client_previous_actor_id`) goes once per
  entry to the screen with `route_url` `/reels/` or `/reels/?tab=following`,
  a back-button return included, never `/reels/<code>/`; opening a reel from
  the home feed sent none; the caption's hashtag sent `/explore/tags/<tag>/`.
  Each reel's address is pushed 1-6 times at irregular intervals.
- The audio page pages by `max_id` (188 chars, `paging_info{max_id,
  more_available:true}`); explore by `max_id`/`next_max_id`; the keyword page
  by `end_cursor`. None of those second pages was asked.

## 4. What tells Instagram what was watched

**This section decides whether reels can be built under "Nothing ever marks
anything as seen".**

### In the reads themselves

| Key | Where | What it holds | Already refused by | What it would take |
|---|---|---|---|---|
| `data.seen_reels` | both Pagination queries of the reels tabs; not the first pages, not chained, not the profile tab | a **JSON string** (not an array) of `{"id":"<19-digit pk>"}`, no time or watch data: every reel put on screen in that feed so far, in order, the one reached in the same millisecond included (1 id, 30 chars; 3 ids, 88 chars). Served but never shown reels are not in it. Absent, not empty, on the first page. It grows across the pages of one visit and is not reset per page (evening: 1 id, then 2, then 14) | `crates/snob-core/tests/no_seen.rs` (`SEEN` holds `seen_reels`): no `.rs` file may spell it, so **snob cannot send it, not even as `"[]"`** | nothing to add; a snob read leaves the key out |
| the clips cursor (`after`) | every clips pagination | every pk **served** by that feed, as Instagram handed it out | nothing; it is not a seen field | sent back unchanged, as the page does |
| `client_view_state_media_list`, `organic_item_ids`, `paging_token` | `PolarisClipsAdsPoolQuery` only | the client's **loaded** organic list in order (`"<pk>_<owner pk>"`, type 128; 17 while 1 reel had been on screen), and the items new since the last pool call | `no_seen.rs` (`client_view_state_media_list`); in snob's tab `snob_ig::allowlist::refused_app` fails the POST (not in the registry) | never sent in any form |
| `chaining_media_id` | chained queries | the reel the chain starts from | nothing; it is a read's argument | the read's input |

`organic_tracking_token` (332 chars, 344 in info) and `logging_info_token`
(56, 60 or 80 chars) ride on every feed item: tokens for logging, never
needed to read or play.

### Calls of their own

| Call | When | Carries | Refused in snob's tab by | Gap |
|---|---|---|---|---|
| `POST /video/unified_cvc/` | once per play **start** of any inline video: 45 in the session, 30 on `/reels/<code>/` (the ad's included), 2 on `/reel/<code>/`, 5 home-feed autoplays (muted on most), 5 stories, 3 highlights; again when a reel is returned to; a median 44 ms after the address moves (-70 to +976 ms) | form `d` = `{pps:null, ps:{m:<muted>, pf, s:"playing", sa:<nonzero on a resumed play>}, si:<17-char per-play id>, so:"inline::inline", vi:<media pk>}` beside the usual form fields; headers add `x-ig-d`; answer `for (;;);{__ar, rid, payload:{vi, si, d:{c:0}, a:{t:"s"}}, lid}`, 169 bytes | `guard.rs` `EVENTS` (`/video/`, any host, any method) in `judge`; `no_seen.rs` (`unified_cvc`) | none known. The audio page, the keyword grid and explore sent none |
| `graph.instagram.com/logging_client_events` | a ~10 s timer, 46 in the session | form `access_token`, `message` = `{app_id, app_uid, app_ver, claims[], data[{name, time, extra}]}`. Between seq 7000 and 16700: `video_should_start` 43, `video_started_playing` 43, `video_paused` 40, `video_buffering_started`/`_finished` 33 each, `video_audio_enabled` 32, `video_exited` 29, `video_viewed_time` 1, `video_format_changed` 1, `similar_user_impression` 18, `comment_impression` 8, `recommended_user_impression` 5, `instagram_organic_comment_like` 1. Extra fields: `m_pk`, `a_pk`, `a_i`, `pk`, `time_spent_id`, `tracking_token`, `loop_count`, `duration`, `time`, `timeAsPercent`, `lsp`, `playing_audio`, `follow_status`, `nav_chain`, `representation_id`, `playback_format`, `start_delay` | `guard.rs` `EVENTS` (`/logging_client_events`) | none known |
| `/ajax/bz` | 34 in the session, 7 during reels | multipart; body not recorded | `guard.rs` `EVENTS` (`/ajax/bz`) | content unknown |
| `/ajax/bulk-route-definitions/` | as things are shown | `route_urls[]` of what is on screen: 54 `/reels/audio/<id>/` and 39 `/<user>/reels/` in the session; within 7227-16640, 82 `/explore/tags/` routes, 41 audio routes and 139 profile routes | **not refused**: `allowlist/validate.rs` `posted()` admits `BULK_ROUTE_DEFINITIONS` with any form | an existing gap, not reels-only; snob's tab never renders reels, so it sends routes only of what its own page shows |
| `gateway.instagram.com/ws/realtime` (also `/ws/rpsignaling`, `/ws/lightspeed`, `/ws/streamcontroller`, query `x-dgw-*`) | open on every screen, opened 3 times | send-heavy, one tiny answer a frame: 2,229 frames up, ~5.36 MB up against ~31 KB down over the session; during reels 1.82 MB up in 646 frames (max 12,933 bytes), 8.9 KB down in frames of at most 20 bytes; 3.5 MB up outside reels. Frame payloads not recorded that morning; the evening's show the app's Falco telemetry going up (impressions, time spent, playback, page views) and nothing but acks and keepalives coming down | the guard cannot see sockets (`guard.rs` header); `cdp/mod.rs` `REALTIME_HOSTS` (`*edge-chat*`, `gateway.*`) keeps every browser snob starts from resolving the host | none in snob's browsers; what the app does when the host does not resolve is not recorded |
| `/ajax/navigation/` | once per entry to a reels screen | `route_url` `/reels/` or `/reels/?tab=following` | `refused_app`: `navigation()` admits `list_route` alone, which takes `/<name>/reels/` and not `/reels/` | none |
| likes, a save, a comment like | `usePolarisLikeMediaXIGLikeMutation` (27182485238052618) 8 times during reels, `usePolarisSaveMediaSaveMutation` (27365486596441074) once after `PolarisSavedCollectionPickerQuery` (29115677831365401), `PolarisCommentActionsLikeMutation` (27184292767848867) once | writes | `snob_ig::graphql::Mutation` has two variants; `refused_app` fails every other write | none. They show up later as `has_liked:true` |
| share sheet | `PolarisShareSheetV3PostShareBarQuery` (38411409638474248), `...NullStateQuery` (36651079954537487), `...SearchResultsListQuery` (27644281435195796), `PolarisMediaOptionsMenuQuery` (29189284627368481), `POST /async/wbloks/fetch/` (4 during reels) | reads a person's share action asks for | `no_seen.rs` (`ShareSheetV3`); `refused_app` | none |
| `POST /api/v1/clips/music/`, `POST /api/v1/music/playlist/bookmarked/` | the audio pages | reads sent as POSTs | `refused_app` (`posted()` admits only bulk-route-definitions, navigation, `show_many` and registry operations) | to read the audio page, a new REST POST read would have to be named in the allowlist |

The video pieces themselves never reach the page in snob's tab: `judge`
fails `resourceType` `Media` and any `.mp4?`, `.webm?`, `.m3u8?` address
first (`guard.rs` `is_video`), so the app's player never reaches `playing`.
What the guard lets through untouched: **any GET** a page sends
(`Some("GET") => Continue`), matched by a case-sensitive path prefix.

### The consequence

- **Buildable with no seen field**: the profile reels tab (already in the
  registry), a reel's REST info and comments (already allowlisted), and the
  chained feed from a given reel (two new allowlist values; neither call
  carries anything but the cursor, unconfirmed: one call each). That holds
  at most for the home feed's modal chain
  (`PolarisImmersiveFeedPostModalChainedClips*`, not in the evening
  recording): a chain entered by a reel's address is the "for you" surface,
  whose next page carries `seen_reels`, so a reels read must not take that
  route past its first page.
- **"For you" and following, first page only**: the containers carry
  nothing, but answer 2 and 5 reels. Every next page carries `seen_reels` in
  the app. **A snob read must send the pagination without the key**, since
  `no_seen.rs` forbids spelling it and an empty list would have to spell it.
  **Not known**: whether Instagram answers a pagination without
  `seen_reels` the same (status, errors, size), and whether it then repeats
  reels. The cursor already lists every served pk, which may be what dedupes
  on Instagram's side. Until that is known, a paged "for you" or following
  read cannot be built; the chained feed and the profile tab can.
- **Playing marks nothing that snob sends**: what reports a play is
  `unified_cvc`, the event log and (maybe) the socket, all from the page, never
  from a read. The page fetched video of 12 reels it never played, so a CDN
  fetch is not what the page reports as a view; what the CDN records of a
  fetch is not known.
- **No ad is seen** by a read that never sends the pool.

## 5. The reel item

### Where it is

| Surface | Path |
|---|---|
| "for you", chained | `data.xdt_api__v1__clips__home__connection_v2.edges[].node.media` |
| following | `data.xdt_api__v1__clips__connected__connection_v2.edges[].node.media` |
| profile reels tab | `data.fetch__XDTUserDict.clips_connection.edges[].node.media` |
| `/reel/<code>/` | REST `items[]` |
| ads | `data.xdt_injected_reels_units.ad_media_items[].items[]` |
| comments header | `data.fetch__XDTMediaDict` |
| audio page | `payload.items[].media` |

### The clips feed item (76 keys, the same set on all 51 edges)

```text
{ __typename:"XDTMediaDict", pk:<19 digits>, id:"<pk>_<owner pk>", code:<11 chars>,
  taken_at:<epoch>, media_type:2, product_type:"clips",
  original_width, original_height, has_audio:true (51 of 51),
  video_versions:[{type:101|102|103, width, height, url}] (3, one url),
  is_dash_eligible:1, number_of_qualities:2..9, video_dash_manifest:<MPD, 6-19 KB>,
  image_versions2:{candidates[11-14]{url,width,height}, additional_candidates{first_frame{url}}},
  carousel_media:null, carousel_media_count:null,
  user:{pk, id, username:<user>, full_name:<text>, profile_pic_url, profile_pic_url_hd,
        is_verified, is_private, is_embeds_disabled, is_unpublished, is_ai_user:null,
        aigm_account_label_info{is_enabled, attribution_label_text, is_auto_detected, is_manually_enabled},
        friendship_status{following, is_feed_favorite}, show_account_transparency_details, __typename},
  owner_id:{pk, id},
  caption:{text:<text>, pk, has_translation} | null,
  like_count, comment_count, fb_like_count|null, fb_comment_count|null, view_count:null,
  reshare_count|null, media_repost_count|null, share_count_disabled, like_and_view_counts_disabled,
  has_liked, has_viewer_saved:null, saved_collection_ids:null,
  clips_metadata:{is_shared_to_fb,
     original_sound_info:{audio_asset_id:<17 digits>, original_audio_title:<text>, is_explicit,
        audio_filter_infos, ig_artist{id, username, profile_pic_url},
        consumption_info{should_mute_audio_reason_type, is_trending_in_clips}} | null,
     music_info:{music_asset_info{audio_cluster_id:<16 digits>, title, display_artist, is_explicit,
        cover_artwork_thumbnail_uri}, music_consumption_info{should_mute_audio,
        is_trending_in_clips, audio_filter_infos}} | null},
  usertags:{in[{user{...}, position}]}|null, coauthor_producers[], invited_coauthor_producers[],
  collab_follow_button_info|null, location:null | {pk, name}, ai_label_info|null,
  is_paid_partnership, link:null, link_text:null, sharing_friction_info, crosspost_metadata,
  creative_config|null, inventory_source:"recommended_clips_chaining_model",
  logging_info_token, organic_tracking_token, view_state_item_type:128, brs_severity:70|80|90,
  tappable_elements[], floating_context_items[], is_short_drama, is_in_profile_grid, ... (nulls) }
```

- **No `play_count`, `ig_play_count`, `fb_play_count` or `video_duration`**
  in any clips feed; `view_count` is null on all. Duration comes from the
  manifest's `mediaPresentationDuration`.
- `original_sound_info` and `music_info` are exclusive: original sound on
  16/17 ("for you"), 17/19 (chained), 14/15 (following). The feeds never
  carry `audio_type`, `ig_username` of the music, or an audio address: the
  sound is the audio Representation of the item's own manifest.
- No `has_viewed`, `is_seen`, `accessibility_caption`, `video_subtitles_uri`
  or `sponsor_tags` on any reel item of any reels surface.
- `has_liked` is fresh on a repeated edge (2 reels liked between the
  following container and its pagination came back `true`).

### The profile reels tab item (41 keys)

No video address (no `video_versions`, manifest, `number_of_qualities`,
`has_audio`), no `taken_at`, `caption`, `clips_metadata` or reshare counts.
It has `pk`, `id`, `code`, `user{...}`, `product_type`, `play_count`,
`view_count`, `like_count`, `comment_count`, `like_and_view_counts_disabled`,
`image_versions2.candidates` (11-14), `original_width/height`,
`coauthor_producers`, `clips_tab_pinned_user_ids`. With
`include_feed_video:true` it mixes 14 `clips` (`play_count` a number on the
first page's, null on most later; `view_count` null), 32 `feed` videos (3
with `view_count`) and 6 `igtv` (5 with `view_count`,
`like_and_view_counts_disabled` null). To play one, read its REST info.

### REST info, beyond the feed keys

`play_count`, `ig_play_count`, `video_duration` (float s),
`video_subtitles_locale`, `video_versions[]` adding `bandwidth`, `id`,
`progressive_identifier`, `url_expiration_timestamp_us:null`,
`fallback:null`; `image_versions2.candidates[]` adding
`estimated_scans_sizes`, `scans_profile`, `is_spatial_image`;
`additional_candidates{first_frame, igtv_first_frame, smart_frame}`;
`scrubber_spritesheet_info_candidates.default{sprite_urls[1], sprite_width
1500, sprite_height 1232, thumbnail_width 100, thumbnail_height 176,
thumbnails_per_row 15, max_thumbnails_per_sprite 105,
total_thumbnail_num_per_sprite 105, rendered_width 96, thumbnail_duration,
video_length, file_size_kb}` (also on audio page and explore items, never in
GraphQL clips feeds); `clips_metadata` (36 keys) adding `audio_type`
(`"original_sounds"`), `music_canonical_id`,
`audio_ranking_info{best_audio_cluster_id}`, `mashup_info` (15 keys),
`additional_audio_info`, and `original_sound_info` gaining `duration_in_ms`,
`progressive_download_url` (an `.mp4` on fbcdn), `dash_manifest` (audio-only
MPD, 1,843-1,860 chars), `original_media_id`, `time_created`,
`is_original_audio_download_eligible`, `should_mute_audio`,
`original_audio_subtype` (`"default"`); `subtype_name_for_REST__`
`"XDTClipsMedia"`; `has_privately_liked`, `preview_comments:[]`,
`locations:[]` (no `location`), `top_likers`, `facepile_top_likers`,
`media_notes`; `user.friendship_status` adding `is_bestie`, `is_private`,
`is_restricted`, `followed_by`, `is_muting_reel`; `owner` (the same
account), `account_type`, `hd_profile_pic_versions`,
`hd_profile_pic_url_info`, `latest_reel_media`, `fan_club_info`,
`third_party_downloads_enabled`.

### Presence by surface

Y on all, some = present on some and null on others, null = always null, - = key absent.

| Key | "for you" | chained | following | profile tab | REST info | ad | audio page |
|---|---|---|---|---|---|---|---|
| `taken_at` | Y | Y | Y | - | Y | Y | Y |
| `caption` | some | Y | Y | - | Y | Y | Y |
| `play_count` | - | - | - | some | Y | - | Y |
| `ig_play_count` | - | - | - | - | Y | - | Y |
| `fb_play_count` | - | - | - | - | - | - | 2 of 12 |
| `view_count` | null | null | null | some | - | null | - |
| `video_duration` | - | - | - | - | Y | - | Y |
| `video_versions` | Y | Y | Y | - | Y (+bandwidth) | Y (`{type,url}`) | Y (+bandwidth) |
| `video_dash_manifest` | Y | Y | Y | - | Y | Y | Y |
| `has_audio` | Y | Y | Y | - | Y | Y | Y |
| `first_frame` | Y | Y | Y | - | Y | - | Y |
| scrubber sprites | - | - | - | - | Y | - | Y |
| `clips_metadata.audio_type` | - | - | - | - | Y | - | Y |
| `fb_like_count` | some | some | null | - | - | null | Y |
| `reshare_count` | some | some | Y | - | Y | null | - |
| `has_liked` | Y | Y | Y | - | Y | Y | Y |
| `inventory_source`, `logging_info_token` | Y | Y | Y | null | - | null | - |
| `view_state_item_type` | 128 | 128 | 128 | - | - | 1 (on the unit) | Y |
| `link` | null | null | null | - | - | some | - |

### Against the engine

- **Exists**: `snob_ig::model::post::Media` reads `pk`, `code`,
  `media_type`, `product_type`, `taken_at`, `caption.text`, `like_count`,
  `comment_count`, `play_count`, `ig_play_count`, `fb_play_count`,
  `like_and_view_counts_disabled`, `top_likers`, `facepile_top_likers`,
  `media_repost_count`, `reshare_count`, `share_count_disabled`,
  `video_duration`, `has_audio`, `video_dash_manifest`,
  `accessibility_caption`, `is_paid_partnership`, `caption_is_edited`,
  `clips_metadata{audio_type, music_info.music_asset_info{title,
  display_artist, ig_username}, original_sound_info{original_audio_title,
  ig_artist}}`, `music_metadata`, `usertags`, `coauthor_producers`, `user`,
  `location`, `image_versions2.candidates`, `video_versions[]{url, width,
  height}`, `carousel_media`, `original_width/height`, `media_notes`.
  `model::dash::tracks` reads each Representation's width, height,
  bandwidth, codecs, `FBContentLength` and `BaseURL` and picks the widest
  video and the first audio; every manifest here fits it (at most 10
  Representations, at most 19.2 KB, one attribute-less `BaseURL` with
  `&amp;`, against its 32 and 256 KiB). `ReelsTabPage` models the profile tab.
- **Missing**: the two clips connections and the edge's `node.media`; the
  clips and chained operations (none is in `allowlist/`);
  `Media.view_count`; `video_versions[].type`, `bandwidth`, `id`;
  `number_of_qualities`, `is_dash_eligible`; `first_frame` and the scrubber
  sprites; `fb_like_count`, `fb_comment_count`; `has_liked`; `owner_id`;
  audio ids (`audio_asset_id`, `audio_cluster_id`, `music_canonical_id`),
  `is_explicit`; DASH `SegmentBase`, `indexRange`, `Initialization` (needed
  only to stream by range); the prefetch extension; ad markers.
- **The JSON contract** (`snob-core` `model/post.rs`) has `plays`,
  `plays_instagram`, `plays_facebook`, `duration`, `music`,
  `items[].best{width, height, codec, bytes, video_url, audio_url}`, and no
  views, `has_audio`, explicit flag or audio id.
- **A doc to correct**: `Media.video_versions` (`model/post.rs`) says "720
  wide at most"; the progressive file is at most 720 on the **short** side
  (1276x718, 1280x720, 1080x720, 960x720, 984x720, 952x720, 1080x608 in
  explore and saved), some below (576x1024, 628x1118, 644x1148, 480x480,
  360x640). Its "one MP4 with its sound" cannot be checked here: no body is
  recorded and every progressive play was muted (20 of 20 on explore).

## 6. Video delivery

### Renditions

- **Progressive**: `video_versions` is 3 entries, types 101/102/103, **one
  URL** (117 of 117 over every answer). By its `efg` tag H.264:
  `xpv_progressive.INSTAGRAM.CLIPS.C3.720.dash_baseline_1_v1` (144 of 153
  feed URLs), `...576.dash_baseline_1_v1` (6),
  `...720.progressive_h264-basic-gen2_720p` (3); ads `...AD.C3.720...`. At
  most 720 on the short side (720x1280, 720x720, 576x1024 in reels feeds).
  `bandwidth` (REST only) is the whole file's bitrate: bytes x 8 /
  `video_duration` matched it within 1.2% on 40 items. 0.25-4.12 Mbps; the
  largest file fetched 43.4 MB (83 s), then 30.2 MB (80 s), 27.4 MB (117 s).
  Whether it carries sound is not shown by the recording.
- **DASH** (`video_dash_manifest`, on every feed, info, ad and audio page
  item): MPD `profiles="urn:mpeg:dash:profile:isoff-on-demand:2011"`,
  `type="static"`, `minBufferTime="PT2S"`, `mediaPresentationDuration`
  10.0-179.4 s, one Period, **exactly one video and one audio AdaptationSet**
  (54 of 54). `number_of_qualities` = the number of video Representations
  (54 of 54).

```text
<MPD profiles="urn:mpeg:dash:profile:isoff-on-demand:2011" type="static"
     mediaPresentationDuration="PT<s>S" FBManifestTimestamp FBManifestIdentifier>
 <Period id="0" duration="PT<s>S">
  <AdaptationSet id="0" contentType="video" subsegmentAlignment="true" par="9:16" ...>
   <Representation id="<15-17 digits>v" bandwidth codecs mimeType="video/mp4" sar width height
      frameRate="15360/512|11988/400|29917/1000" FBEncodingTag FBContentLength
      FBQualityClass="sd|hd" FBQualityLabel="108p".."1440p" FBPlaybackResolutionMos
      FBPlaybackResolutionMosConfidenceLevel FBPlaybackResolutionCsvqm FBAbrPolicyTags>
     <BaseURL>https://instagram.<pop>.fna.fbcdn.net/o1/v/t2/f2/m<n>/<file>.mp4?...&amp;oh&amp;oe</BaseURL>
     <SegmentBase indexRange timescale FBMinimumPrefetchRange FBPartialPrefetchRange
        FBPartialPrefetchDuration FBFirstSegmentRange FBFirstSegmentDuration="5000".."5033"
        FBSecondSegmentRange FBPrefetchSegmentRange FBPrefetchSegmentDuration>
       <Initialization range="0-<n>"/></SegmentBase>
   </Representation> x number_of_qualities
  </AdaptationSet>
  <AdaptationSet contentType="audio">
   <Representation codecs="mp4a.40.5" mimeType="audio/mp4" audioSamplingRate="44100|48000"
      bandwidth FBEncodingTag="dash_ln_heaac_vbr3_audio" FBContentLength FBAvgBitrate FBPaqMos> ...
  </AdaptationSet>
 </Period></MPD>
```

- **Codecs**: VP9 (`vp09.00.<level>.08...`) on 369 video Representations,
  H.264 on 8: **4 reels have no VP9 at all** (720x1280 `avc1.64001f` and
  360x640 `avc1.4d001e`). Audio is always one HE-AAC (`mp4a.40.5`), 44.1 or
  48 kHz, 40-85 kbps. Encoding tags: `dash_r2evevp9-r1gen2vp9_q<n>`,
  `-hfr_q<n>`, `dash_vp9-basic-gen2_<n>p`, `dash_baseline_<1|3>_v1`,
  `dash_ln_heaac_vbr3_audio`, `dash_baseline_audio_v1`.
- **The best track** (highest bandwidth, also widest) of 45 reels: 1080x1920
  on 25, 1080x1080 on 7, 720x1280 on 10, 576x1024 on 2, 1440x2560 on 1;
  bitrate min/median/p90/max about 265/1208/2860/4311 kbps; size
  0.4/4.1/about 15/35.5 MiB. It is **not** usually smaller than the
  progressive file: lower on 17 of 52 REST items, higher on 35.
- **Every byte is fetched from the CDN without a cookie** (0 of 4,797 media
  requests had one).

### How the page plays it

- On `/reels/` and `/reel/<code>/` every reel played from `blob:` (MSE),
  never from the progressive address. DASH tracks (2,936 requests) are
  `fetch()` GETs with `sec-fetch-dest: empty`, `mode: cors`, `Origin:
  https://www.instagram.com`, answered `Access-Control-Allow-Origin:
  https://www.instagram.com`, with **no Range header**: the range is in the
  query, `bytestart=<n>&byteend=<n>`. Audio is always a separate track
  (`audio/mp4` in the manifest, `content-type: video/mp4` from the CDN).
- The progressive file played only in explore's and the keyword page's
  muted previews: `<video src>` with `Range: bytes=0-`, 206,
  `sec-fetch-dest: video`, `ACAO *`, `accept-encoding: identity`; 107
  requests, 105 ended `net::ERR_ABORTED`, so declared lengths overstate what
  moved. 18 more Range requests were progressive audio (`dest=audio`) on the
  saved-audio list, the audio page and the inbox.
- **Per reel**: the index (`indexRange`, video 56-464 bytes, audio 92-1112)
  of **every** video Representation (42 of 43 reels), the init of those it
  streams, the audio's init and index, then segments: video chunks median
  about 0.9 MB (p10 0.24, p90 2.5), audio median about 26 KB. On 22 of 43
  reels **two** video Representations were streamed (the best and a
  720-wide one, ABR), on 21 one; nothing narrower than 576 was streamed past
  its index.
- **Prefetch**: "for you" and chained answers carry
  `extensions.all_video_dash_prefetch_representations[]`, one per reel:
  `{video_id:<pk>, initial_representation_ids:[], representations[3-10]
  {representation_id, mime_type, codecs, base_url, bandwidth, width, height,
  playback_resolution_mos, playback_resolution_csvqm, segments[3]{start,end}}}`,
  the segments exactly `[Initialization, indexRange, FBFirstSegmentRange]`.
  Following answers have none, yet their new reels were prefetched too.
  Within 3 s of an answer the page fetched 10-36 s of every **new** reel in
  it (video 0.4-11 MB each, past `FBSecondSegmentRange`) plus audio, watched
  or not: 12 reels of these answers were fetched and never shown. A reel
  moved 0.7-33 MB before it became current. Per stretch: 87.0 MiB declared
  (82.8 from the network) for 7 reels in 49 s; 158.7 MiB in 97 s; 108.3 MiB
  for the following stretch; 98.1 MiB for 100 s chained.
- **Cache**: DASH and image answers say `cache-control:
  max-age=1209600, no-transform` (14 days), progressive video mostly none
  (94 of 107). Yet of 1,535 repeated DASH requests only 272 came from the
  browser's cache; 1,123 with the identical URL went to the network again
  and 140 came under a new signed URL. Returning to `/reels/` (9047)
  re-prefetched all 18 reels in about 1 s (56.0 MiB declared, 44.9 from the
  network). Unconfirmed: switching to the following tab re-fetched about 61
  MiB of the "for you" reels, and the return at 9812 about 68.5 MiB.

### Addresses

- **Hosts**: every `.mp4` (3,061) from one `instagram.<pop>.fna.fbcdn.net`
  over HTTPS, paths `/o1/v/t2/f2/m<n>/...` (3,042) or `/o1/v/t16/f2/m<n>/...`
  (19); pictures from `scontent.cdninstagram.com`,
  `scontent-<pop>.cdninstagram.com`, `scontent.<pop>.fna.fbcdn.net`,
  `instagram.<pop>.fna.fbcdn.net`, `external.<pop>.fna.fbcdn.net`. All under
  `cdninstagram.com` and `fbcdn.net`, the two `allowlist::refused_asset`
  accepts; `client::media::is_video` keeps every `.mp4` off the tab and on
  the CdnClient.
- **Expiry** (`oe`, hex epoch, minus the answer's time): VP9 DASH tracks
  104-108 h (about 4.4 days); the audio track, H.264 DASH tracks and the
  progressive file 32-36 h (about 1.4 days; one progressive at about 104 h);
  posters and profile pictures 104-108 h. Every CDN address had `oe`;
  `url_expiration_timestamp_us` was null on all 189 entries that carry it.
- **`efg`** (base64 JSON) of a DASH track: `{vencode_tag:"ig-xpvds.clips.igwww-C3.<tag>",
  video_id:null, oil_urlgen_app_id, client_name:"ig", xpv_asset_id,
  asset_age_days, vi_usecase_id, duration_s, bitrate, urlgen_source:"www"}`;
  a progressive file's lacks `video_id`, `oil_urlgen_app_id`, `client_name`
  and `bitrate`. `vi_usecase_id` 10099 on most clips tracks, 10827 on some,
  10139 on ads, 10100/10826 on stories, 10146 on carousel items.
  **`xpv_asset_id` is the same for every track of one reel** (47 assets, 47
  pks) and joins a fetch to its item. Query keys: `_nc_cat`, `_nc_oc`,
  `_nc_sid`, `_nc_ht`, `_nc_ohc`, `efg`, `ccb`, `_nc_gid`, `_nc_ss`,
  (`_nc_map`), `_nc_zt`, (`_nc_enc`), `oh`, `oe`, plus `bytestart`,
  `byteend`; progressive adds `vs`, `_nc_vs`; some lead with `strext`.
- **Posters**: on `/reels/` the page drew the first (largest, 540-1320 wide)
  candidate on 32 matched draws, the 720x720 square on 12, `first_frame` on
  7. Candidates: `stp=dst-jpg_e15[_s<w>x<h>]_tt6`, square crops
  `c<x>.<y>.<w>.<w>a_...`, some `dst-jpegr`.
- **Subtitles**: `.srt` addresses on fbcdn (`video_subtitles_uri`) exist only
  in REST explore and saved answers; info and audio page items carry only
  `video_subtitles_locale`. None was fetched.

### What a native player needs

- **One file**: progressive `video_versions[0]`, H.264 by its tag, at most 720
  on the short side, nothing to join; size unknown in GraphQL feeds before
  fetching (no `bandwidth`); address good for about 1.4 days; sound not
  shown by the recording.
- **Best quality**: the best video track (VP9 on most, H.264 on 4 of 45) and
  the HE-AAC audio track, joined (`posts::save` `Videos::Best`, through
  ffmpeg) or played as two streams; every size is known up front
  (`FBContentLength`); VP9 good for about 4.4 days, audio about 1.4.
- **Streaming instead of downloading** needs `SegmentBase`,
  `Initialization` and `indexRange` (the `sidx`) and range fetches. The
  page asks ranges by `bytestart`/`byteend` in the query; whether a whole
  `BaseURL` with no range is answered 200 with the full length, and whether
  the CDN answers a client with no `Origin` as it answers the page, is not
  shown.
- **The engine's caps hold every reel here**: the largest progressive file
  (43.4 MB) against `posts::MAX_POST_BYTES` (128 MiB), the largest best
  track (35.5 MiB) against `media::save::MAX_BEST_BYTES` (512 MiB); even
  `media::MAX_STORY_BYTES` (64 MiB) would hold them.
  `client::media::PAGE_ASSET_BYTES` (4 MiB) never applies to a video.
- **What GPUI can and cannot play is not known from the recording.** Nothing
  here says whether it decodes VP9, H.264 or HE-AAC, reads fragmented MP4 or
  plays two streams in sync.

## 7. Ads

- **Ads are never in the organic connections**: 0 of 51 edges.
  Every organic edge is `node.__typename "XDTClipsItemDict"`, `media.__typename
  "XDTMediaDict"`, `product_type "clips"`, `inventory_source
  "recommended_clips_chaining_model"`, `view_state_item_type 128`.
- **They come from `PolarisClipsAdsPoolQuery` alone**, sent 70-540 ms after
  every organic page of both tabs answers (4 calls: req 7264, 7430, 12219,
  13485), never on the chained surface. Variables:

```text
{"api_request":{"client_view_state_media_list":[{"id":"<pk>_<owner pk>","type":128},...],
   "container_module":"reels_tab",
   "paging_token":"{\"total_num_items\":0}"
               | "{\"last_organic_item\":{\"id\":\"<id>\",\"index\":N-1,\"type\":128},\"total_num_items\":N}",
   "skip_ad_insertion":false,
   "current_time_in_seconds_since_midnight":<int, local clock>,
   "organic_item_ids":["<pk>_<owner pk>",...]},
 "ig_www_migration_shadow_mapping_id":"<36 chars>","is_ads_enabled":true, <2 flags>}
```

  `paging_token` restarts at `total_num_items:0` on each surface's first
  pool call; N counts organic items already sent. The lists grew 2, 17 ("for
  you") and 5, 10 (following); `organic_item_ids` 2, 15, 5, 5.
- **An ad unit**: `data.xdt_injected_reels_units.ad_media_items[]` `{__typename
  "XDTAdMediaItem", ad_id, tracking_token, client_gap_rules{target_insertion_position
  (4, 4, 6), min_container_gap_to_previous_ad (1)}, items[1], label (a
  localized "sponsored" word), ad_title, brs_threshold (90/70/90), media_type
  null, display_fb_page_name false, view_state_item_type 1}`. Its item:
  `product_type "ad"`, `media_type 2`, `link` (an `/ads/ig_redirect/`
  address on 2 of 3), `link_text`, `inventory_source null`, no
  `logging_info_token`, `clips_metadata null`, 1 image candidate,
  `video_versions` entries `{type,url}` only, a manifest. Answers held 0
  (195 bytes), 1, 1, 1 ads; the one watched sat at client index 4, its
  `target_insertion_position`.
- **To drop them**: never send the pool, and a read never sees one. Should
  one ever turn up in an organic answer, drop by `product_type "ad"`,
  `view_state_item_type 1` or `__typename "XDTAdMediaItem"`.

## 8. What building it would touch

A checklist from this file's rules, not a design.

- [ ] **An engine action first** (docs/engine.md, "One engine, every front"): a reels read
  in `snob-engine`, then a `snob` command, an MCP tool in
  `crates/snob-mcp/src/tools/` and a control in the app, or an exception
  written on its use case's `SPEC` with its reason, in the same change.
- [ ] **Which surfaces**: the profile tab and `/reel/<code>/` need no new
  call; the chained feed needs two; "for you" and following past their
  first page wait on section 4's unknown. The audio page needs a REST POST
  read, which `posted()` does not admit today.
- [ ] **Allowlist values** (`snob_ig::allowlist`): an `Operation` per new
  query with its friendly name, its doc_id seed and root field, its
  variables' shape and each cursor's shape (the clips cursor is base64url
  binary that grows about 12 characters a pk; it is handed out, never
  built). `allowlist::vouched` follows a moved doc_id.
- [ ] **No seen field**: no `seen_reels`, no ads pool, no `unified_cvc`, no
  event log; `no_seen.rs` already holds the spellings. The
  `gateway.instagram.com` sockets are kept from resolving in every browser
  snob starts (`cdp` `REALTIME_HOSTS`).
- [ ] **The tab's route**: a tab never sits on `/reels/` (`document`,
  `navigation`, `list_route`), so the read leaves from `/` or a profile, as
  the registry's reads do. The app's "for you" container left from `/` under
  `PolarisFeedRoute`; its paginations left with Referer `/reels/<code>/`,
  which a tab on `/` cannot reproduce. Whether Instagram cares is not known.
- [ ] **Pace** (docs/instagram.md, "Talking to Instagram"), argued next to each number from
  what was measured: the person moved reel to reel in 0.9-55.5 s (median
  4.3, p25 2.0, p75 20.9; "for you" median 3.1, chained 4.5; runs of 2.1 to
  16 reels a minute; flicked in 1-3 s or watched 20-55 s; one advance is a
  burst of usually 5-8 wheel ticks scrolling 945 px, one reel's height, 23
  times); the app asked a
  page of 10-15 at most 2 items before the end, so its pages of one surface
  were 3.7, 36.6 and 26.6 s apart; the profile tab's next pages went 0.34-1.0
  s apart while scrolling. Reels pages count in the sitting
  (`IgClient::count_in_the_sitting`) and in the day's budget; the existing
  `STEP_MS` (1-3 s) is faster than any reels pagination seen here.
- [ ] **CDN traffic**: the page moved 80-160 MiB a minute and prefetched
  reels it never showed; a snob read that fetches only what is shown sends
  far less. The CdnClient carries no cookie (as the page's requests) but no
  `Origin` either (unlike them).
- [ ] **Models**: `snob-ig` wire models for the clips connections, the
  edge's `node.media`, `view_count` and the missing fields of section 5 (all
  optional, as everything in `snob_ig::model` but `pk`); `snob-core` JSON
  shapes by addition only (docs/cli.md, "Output contract"), names in its own words; dedupe
  by pk.
- [ ] **MCP**: "No media address reaches an agent": `video_versions`, the
  manifest, the prefetch list, `first_frame`, scrubber sprites,
  `progressive_download_url` and the music addresses all go through
  `answer::without_media_addresses`.
- [ ] **The views' cache**: filled only where an answer already arrives;
  keep a poster (`Keeper::fetch_thumb`), never a video address, which lives
  1.4 to 4.4 days.
- [ ] **The fake Instagram** (`testing/fake-ig/src/world.rs`) has no
  clips home, connected or chained connection and no manifest anywhere; its
  profile reels tab is all `clips` with `play_count` and a caption (the real
  one mixes clips, feed and igtv, with `view_count` on feed and igtv and no
  caption, `taken_at` or `clips_metadata`); it serves next pages of as many
  as `first` asks (snob asks 5) with cursors `AQHTreels<n>` (the real ones:
  90 chars); its `video_versions`
  has 1-2 entries (101/102) where the real ones have 3 with one URL. The
  drift test (`testing/fake-ig/tests/drift.rs`) compares it against
  captures.
- [ ] **Contract snapshots**: one fully populated value of each new JSON
  shape (`insta`).
- [ ] **The app's player**: what GPUI can play is not known (section 6).
  "Never marks as seen" holds in the app as long as it plays from files or
  CDN bytes the engine fetched and sends nothing of the play: no
  `unified_cvc`, no log, no `seen_reels`. Today the app opens no post,
  highlight or story; a player is a new promise, written in docs/app.md
  with how it is kept.
- [ ] **The docs**: docs/mcp.md's tools table, docs/instagram.md's pace
  table and "Open questions" move with it.

## 9. What a next capture should settle

Ready to move into docs/instagram.md, "Open questions".

- **Whether a reels tab pagination is answered without `seen_reels`**
  (status, errors, size, repeated reels). A capture of the app cannot show
  it, since the app always sends the key; it takes one such request sent by
  hand from a browser, never by snob or a test.
- A long "for you" session (3 or more pages): how the cursor grows and
  page sizes past the second. `seen_reels` grows across the pages of one
  visit (evening, three pages).
- Whether an inserted ad counts in the next-page trigger's remainder ("at
  most 2 left", seen on 6 triggers by the evening).
- Several chained pages in a row: page sizes, whether `chaining_media_id`
  stays the first reel, how long its cursor holds.
- A cold load of a bare `/reels/` typed into the address bar: what the
  document embeds. A cold `/reel/<code>/` and `/reels/<code>/` are settled
  (section 2), and what goes up `/ws/realtime` is (section 4).
- A reel opened from explore and from a keyword or hashtag page: which
  chaining query, `container_module` and seen fields they use.
- The second page of the audio page (`max_id`), of explore
  (`max_id`/`next_max_id`) and of the keyword page (`end_cursor`), and of
  saved audio when `more_available` is true.
- Whether doc_ids 29389886087287073, 40197976026515010, 28911978341830874,
  30100147269586766, 29198214223166733 and 28873010442398334 (2026-11-21)
  still hold.
- Whether the progressive `video_versions` file has a sound track, and
  whether a whole-file GET of a DASH `BaseURL` without `bytestart`/`byteend`
  is answered 200 with the full `FBContentLength` (ffprobe on one of each,
  downloaded outside the browser).
- Whether the CDN serves a track to a client with no `Origin` or `Referer`
  as it serves the page's `fetch()` (answers carried `ACAO
  https://www.instagram.com`).
- Whether a signed address fetched after its `oe` is refused, for the
  1.4-day and the 4.4-day classes.
- A reel read through REST info with hidden counts, licensed music, a
  location and a paid partnership, to fill the music fields (`ig_username`
  is absent in feeds), `view_count` against `play_count`, and sponsor fields.
- A reel with subtitles and the request that fetches them (host, format,
  size).
- An ad watched on the following tab (the pool answered ads at positions 4
  and 6, the person stopped at 2), and any reels answer under a cooldown, a
  push-back or for a private account.
- What `/ajax/bz` carries during reels (multipart, body not recorded).
