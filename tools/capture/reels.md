# Reels: what the web app sent on the surfaces snob does not read

A record of one capture, not instructions: what Instagram's web app sent and was
answered while a person watched reels in a browser, kept for what the code has not taken
up. It was the input for the reels read in the engine and the Reels viewer in the app;
those exist now.

## 1. What this is now

- **Built, so no longer recorded here**: the reels tab "for you" and its pagination, the
  profile reels tab, a reel's comments, its REST info and its like, and the play report
  and `seen_reels`, which only the app's Reels viewer sends (`snob_ig::allowlist::ops`
  `ClipsHome`, `ClipsHomePage`, `ClipsSeedMedia`, `ProfileReels*` and the comment
  operations; `crates/snob-ig/src/web/reels.rs` and `web/play.rs`;
  `crates/snob-engine/src/reels/`; docs/instagram.md, "Open questions", holds what is
  still unconfirmed about them).
- **Still only here**: the following tab, the chained feed from a reel of the home feed,
  the audio page, saved audio, explore, the keyword page and the ads pool (sections 2 to
  4 and 7); what the reel item and its video look like on them (sections 5 and 6); and
  the questions no capture has settled (section 8).
- **Source**: one recording made with `tools/capture/record.js` on **2026-11-21** (10:15
  to about 10:35 UTC; 20,046 events). Every doc_id, size and count below is from that
  day. Doc_ids move, so check each one against a newer capture before using it.
- **Where in it**: `/reels/?tab=following` (navs 12184-13475); a reel opened from the
  home feed (14845-16618); an audio page (18263) and saved audio (18198); a keyword page
  reached from a caption's hashtag (10823); explore (3333, 8669, 8960, 9602, 19030,
  19650); the ads pool (req 7264, 7430, 12219, 13485). A "seq" below is an event's
  sequence number in that file. No marks were typed, so actions are told apart by navs,
  user events and time alone.
- **Corrections** marked "evening" come from a second recording of the same day
  (2026-11-21, from 21:28 UTC, build 1055747125), whose seq numbers are its own; where it
  disagrees with the morning's, the line says so.
- **Placeholders**: `<user>`, `<text>`, `<cursor>`, `<id>`, `<pk>`, `<code>`, `<pop>` (a
  CDN point of presence) stand for values that are never written down.
- **"Unconfirmed"** marks a fact seen only once (one call of that name in the whole
  recording), inferred from a handful of cases, or not checked against the raw events.
  Everything else was checked against the raw events and held on every case the
  recording has. A count is the recording's, not a rule.
- **Tooling note**: `signals.js` labels some CDN video GETs `log`: its LOG pattern
  (`/Logg(er|ing)|Telemetry|QPL|Falco/`) matches `QPL` inside a base64 path segment. 13
  such `.mp4` requests in the recording (5 during reels) are video pieces, not logging.

## 2. Surfaces and operations

Every GraphQL read below is `POST /api/graphql` with `fb_api_caller_class=RelayModern`,
`server_timestamps=true`, `__comet_req=7`, and exactly the header names and form fields
of an ordinary `PolarisProfilePageContentQuery` (`x-asbd-id`, `x-csrftoken`,
`x-fb-entry-nonce`, `x-fb-friendly-name`, `x-fb-lsd`, `x-ig-app-id`,
`x-ig-max-touch-points`, the `sec-ch-*` hints; no `X-Root-Field-Name`). The ads pool
alone goes to `/graphql/query` and adds `x-bloks-version-id` and `x-root-field-name`.

| Surface | Operation | Endpoint | doc_id (2026-11-21) | Root | First page | Next page | Items per answer |
|---|---|---|---|---|---|---|---|
| Reels tab, following (`/reels/?tab=following`) | `PolarisClipsTabDesktopNonProfiledContainerQuery`, then `...NonProfiledPaginationQuery` | `/api/graphql` | 28911978341830874; 30100147269586766 | `data.xdt_api__v1__clips__connected__connection_v2` | `data.container_module`, `first:2`, 3 flags (no `useChannelsPagination`) | `after`, `before`, `data.container_module`, **`data.seen_reels`**, `first:10`, `last`, 3 flags | asked 2, got 5; asked 10, got 10 of which 5 new (unconfirmed: one call each) |
| A reel opened from the home feed ("chained") | `PolarisImmersiveFeedPostModalChainedClipsQuery`, then `...PaginationQuery` | `/api/graphql` | 29198214223166733; 28873010442398334 | `data.xdt_api__v1__clips__home__connection_v2` (the same as "for you") | `data.chaining_media_id`, `data.container_module`, `data.should_refetch_chaining_media`, `first:10`, 3 flags | `after`, `before`, the same `data`, `first:10`, `last`, 3 flags; **no seen field** | asked 10, got 4; asked 10, got 15, the first the chaining reel again (unconfirmed: one call each) |
| Audio page (`/reels/audio/<id>/`) | REST read sent as a POST | `POST /api/v1/clips/music/` | | `payload.items[].media` | form `audio_cluster_id`, `original_sound_audio_asset_id`, `max_id=""` | `max_id` (never sent) | 12 (unconfirmed: one call) |
| Saved audio (`/<user>/saved/audio/`) | REST read sent as a POST | `POST /api/v1/music/playlist/bookmarked/` | | `payload.items[].track` | form `cursor=""` | | 5, no next page (unconfirmed: one list, sent twice) |
| Explore (`/explore/`) | REST | `GET /api/v1/discover/web/explore_grid/` (the morning); `GET /api/v1/discover/topical_explore/` (evening) | | `sectional_items[]` | query below | never asked | 20 media, 19-20 of them clips |
| Keyword page (`/explore/search/keyword/?q=<text>`) | `PolarisKeywordSearchExplorePageRelayQuery` | `/api/graphql` | 30002314729354907 | `data.xdt_fbsearch__top_serp_graphql` | `query`, `search_session_id`, `serp_session_id` | never asked | 8 units of 3 = 24 media, all video (unconfirmed: one call) |
| Ads for both reels tabs (**never sent by snob**) | `PolarisClipsAdsPoolQuery` | `POST /graphql/query` | 29646805054937508 | `data.xdt_injected_reels_units` | section 7 | | 0 or 1 ad |

- The relay flags of every clips feed call: `__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider:false`,
  `__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider:false`,
  `__relay_internal__pv__PolarisShortDramaEnabledrelayprovider:true`. The ads pool
  sends the last two only.
- `container_module`: `clips_tab_desktop_page_non_profiled` (following),
  `clips_viewer_feed_timeline` (chained), `reels_tab` (the ads pool, on both tabs).
- `__crn` and `Referer` as sent: the following container
  `comet.igweb.PolarisClipsTabDesktopProfiledContentRoute` (sent from the "for you" tab),
  its pagination `...NonProfiledContentRoute`; both chained calls
  `comet.igweb.PolarisFeedRoute`, the pagination with Referer `/reels/<code>/`; the
  audio page `comet.igweb.PolarisClipsAudioRoute`; saved audio
  `PolarisAudioCollectionRoute`.
- Explore's query: `include_fixed_destinations=true`,
  `is_nonpersonalized_explore=false`, `is_prefetch=false`, `module=explore_popular`,
  `omit_cover_media=false`; headers add `x-csrftoken`, `x-ig-www-claim`,
  `x-requested-with`, `x-web-session-id`. Answer about 1.0-1.1 MB: `sectional_items[4]`,
  each `layout_type` `one_by_two_left|right`, `layout_content{one_by_two_item.clips{id,
  chaining_info, items[1], max_id (80 chars), more_available, type, design, label,
  content_source, badge_label, tag}, fill_items[4]{media}}`; top level `more_available`,
  `next_max_id`, `max_id`, `rank_token`, `session_paging_token`. Fetched twice (req 1590,
  18530), 89 s and 48 s before an `/explore/` nav although `is_prefetch=false`; no
  `/explore/` nav drew a new one. `explore_grid` was last seen that morning: by the
  evening explore was `GET /api/v1/discover/topical_explore/` (`is_nonpersonalized_explore`,
  `is_prefetch=false`, `module=explore_popular`; three calls, one with
  `is_nonpersonalized_explore=true`), answering `sectional_items` beside `clusters`,
  `interests`, `rank_token`, `more_available`, `next_max_id`, `max_id` and
  `session_paging_token`.
- The keyword page's answer: `edges[8]{node{__typename "XDTTopSerpMediaGridUnit",
  rank_token, items[3]}, cursor}`, `page_info{has_next_page:true, end_cursor (368
  chars)}`, plus `xdt_viewer.user`. `PolarisHashtagHeaderActionButtonsQuery`
  (35337906325853853, `{tag_name}`) went with it. A caption's hashtag link has href
  `/explore/tags/<tag>/`; the page then shows the keyword address. No
  `RegisterInRecentSearches` went with this page (it went at 3604, 8870, 9717, 19230).
- **No `/reels/` document was loaded cold** that morning: the 6 documents are `/` (3),
  `/accounts/onetap/` and two helper frames. What a cold bare `/reels/` embeds is not
  known.

## 3. Paging and cursors

Templates, as sent (key order kept):

```text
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
```

- **The connection**: `{edges[{node{__typename:"XDTClipsItemDict", media:XDTMediaDict},
  cursor:""}], page_info{end_cursor, has_next_page:true, has_previous_page:false,
  start_cursor:null}}`; "for you" adds `gating:null`. `extensions` carries
  `server_metadata{request_start_time_ms, time_at_flush_ms}` and `is_final`, and on
  "for you" and chained the prefetch list (section 6). Each next call's `after` is the
  previous `end_cursor` exactly (3 of 3).
- **`first` does not set the page size**: 2 got 2 and 5; 10 got 15, 10, 4 and 15.
- **The clips cursor** is base64url (`-`, `_`, `=` padding on some) over binary in a
  Thrift-compact-like layout. It opens with a list header (0x1a, then the count and i64
  type) whose count is the number of **distinct** media pks this feed has handed out so
  far (served, not watched). The pks follow as zigzag varints, each once (the chaining
  pk occurs once more outside the list). It also holds ASCII `s:<hex>`, epoch
  milliseconds 1.04-1.05 s before that feed's first query. It grows with the walk:
  `end_cursor` lengths 80 (2 distinct), 116 (4 or 5), 176 (10), 260 (17), 288 (18),
  about 12 characters per pk. The page sends it back exactly as handed out.
- **Pages overlap**, within and across surfaces: the following pagination served its
  container's 5 reels again first (with fresh `has_liked`), the chained pagination
  served the chaining reel again first, and three reels turned up on two surfaces. The
  six feed answers hold 51 edges and 42 distinct reels. A reader dedupes by pk, across
  surfaces too.
- **When the next page is asked** (unconfirmed: inferred from 3 triggers and 2
  non-triggers that morning, and 3 more triggers that evening): in the millisecond the
  address moves to a reel that leaves at most 2 organic items after it in the loaded
  list ("for you" at reel 1 of 2, following at 3 of 5, chained at 2 of 4); not at 3
  left. Whether an inserted ad counts in that remainder is not known.
- **The first query leaves before the click event** (102 ms and 79 ms before it on the
  two tabs, 77 ms on the keyword page), consistent with a send at pointer press
  (unconfirmed: the recorder logs `click` only). The chained query left 19 ms after its
  click. `/reels/` renders, then replaces its address with `/reels/<code>/` of item 0
  about 80 ms after the answer.
- **One container and one pagination per surface in the morning's session**, a count and
  not a rule: in the evening the "for you" visit paged twice. Coming back to `/reels/`
  (9047 by the back button, 9812, 11023) asked nothing: the Relay store was reused and
  the feed resumed at the last reel. That does not hold after a feed seeded by a reel's
  address: in the evening the rail's "for you" then sent an `/ajax/navigation/` and a new
  container. Under `/reels/`, 25 distinct organic reels and 1 ad were watched: "for you"
  17 served plus 1 ad, 14 organic and the ad watched over 3 visits; following 15 served
  (10 distinct), 3 watched; chained 19 served (18 distinct), 8 watched. The two pages of
  a surface were 3.7 s ("for you", right after a 2-item first page), 36.6 s (following)
  and 26.6 s (chained) apart. Answers took 0.9-4.7 s.
- **The route**: moving from reel to reel changes the address with no request (no
  `/ajax/navigation/`, no document). `/ajax/navigation/` (form `route_url`,
  `routing_namespace`, `client_previous_actor_id`) goes once per entry to the screen with
  `route_url` `/reels/` or `/reels/?tab=following`, a back-button return included, never
  `/reels/<code>/`; opening a reel from the home feed sent none; the caption's hashtag
  sent `/explore/tags/<tag>/`. Each reel's address is pushed 1-6 times at irregular
  intervals.
- The audio page pages by `max_id` (188 chars, `paging_info{max_id,
  more_available:true}`); explore by `max_id`/`next_max_id`; the keyword page by
  `end_cursor`. None of those second pages was asked.
- **How the person moved**: reel to reel in 0.9-55.5 s (median 4.3, p25 2.0, p75 20.9;
  "for you" median 3.1, chained 4.5; runs of 2.1 to 16 reels a minute; flicked in 1-3 s
  or watched 20-55 s; one advance is a burst of usually 5-8 wheel ticks scrolling 945
  px, one reel's height, 23 times); the profile tab's next pages went 0.34-1.0 s apart
  while scrolling.

## 4. What tells Instagram what was watched

In the reads themselves:

- **`data.seen_reels`** is on both Pagination queries of the reels tabs (the following
  one among them); not on the first pages, not on the chained queries, not on the
  profile tab. It is a **JSON string** (not an array) of `{"id":"<19-digit pk>"}`, no time
  or watch data: every reel put on screen in that feed so far, in order, the one reached
  in the same millisecond included (1 id, 30 chars; 3 ids, 88 chars). Served but never
  shown reels are not in it. Absent, not empty, on the first page. It grows across the
  pages of one visit and is not reset per page (evening: 1 id, then 2, then 14).
- **The clips cursor** (`after`) lists every pk **served** by that feed: it is not a seen
  field. `chaining_media_id` is the reel a chain starts from.
- **`client_view_state_media_list`, `organic_item_ids`, `paging_token`** ride on the ads
  pool only (section 7). `organic_tracking_token` (332 chars, 344 in info) and
  `logging_info_token` (56, 60 or 80 chars) ride on every feed item: tokens for logging,
  never needed to read or play.

What a chained feed carries: the home feed's modal chain
(`PolarisImmersiveFeedPostModalChainedClips*`, not in the evening recording) carries
nothing but the cursor (unconfirmed: one call each). A chain entered by a reel's address
is the "for you" surface, whose next page carries `seen_reels`.

Calls the page makes of its own, none of them part of a read:

- `POST /video/unified_cvc/` once per play **start** of any inline video: 45 in the
  session, 30 on `/reels/<code>/` (the ad's included), 2 on `/reel/<code>/`, 5 home-feed
  autoplays (muted on most), 5 stories, 3 highlights; again when a reel is returned to; a
  median 44 ms after the address moves (-70 to +976 ms). The audio page, the keyword grid
  and explore sent none.
- `graph.instagram.com/logging_client_events` on a ~10 s timer, 46 in the session: form
  `access_token`, `message` = `{app_id, app_uid, app_ver, claims[], data[{name, time,
  extra}]}`. Between seq 7000 and 16700: `video_should_start` 43,
  `video_started_playing` 43, `video_paused` 40, `video_buffering_started`/`_finished` 33
  each, `video_audio_enabled` 32, `video_exited` 29, `video_viewed_time` 1,
  `video_format_changed` 1, `similar_user_impression` 18, `comment_impression` 8,
  `recommended_user_impression` 5, `instagram_organic_comment_like` 1. Extra fields:
  `m_pk`, `a_pk`, `a_i`, `pk`, `time_spent_id`, `tracking_token`, `loop_count`,
  `duration`, `time`, `timeAsPercent`, `lsp`, `playing_audio`, `follow_status`,
  `nav_chain`, `representation_id`, `playback_format`, `start_delay`.
- `/ajax/bz`: 34 in the session, 7 during reels; multipart, body not recorded.
- `/ajax/bulk-route-definitions/` as things are shown, `route_urls[]` of what is on
  screen: 54 `/reels/audio/<id>/` and 39 `/<user>/reels/` in the session; within
  7227-16640, 82 `/explore/tags/` routes, 41 audio routes and 139 profile routes.
- `gateway.instagram.com/ws/realtime` (also `/ws/rpsignaling`, `/ws/lightspeed`,
  `/ws/streamcontroller`, query `x-dgw-*`), open on every screen, opened 3 times:
  send-heavy, one tiny answer a frame: 2,229 frames up, ~5.36 MB up against ~31 KB down
  over the session; during reels 1.82 MB up in 646 frames (max 12,933 bytes), 8.9 KB
  down in frames of at most 20 bytes; 3.5 MB up outside reels. Frame payloads not
  recorded that morning; the evening's show the app's Falco telemetry going up
  (impressions, time spent, playback, page views) and nothing but acks and keepalives
  coming down.
- Writes during reels: `usePolarisLikeMediaXIGLikeMutation` (27182485238052618) 8
  times, `usePolarisSaveMediaSaveMutation` (27365486596441074) once after
  `PolarisSavedCollectionPickerQuery` (29115677831365401),
  `PolarisCommentActionsLikeMutation` (27184292767848867) once. They show up later as
  `has_liked:true`.
- The share sheet: `PolarisShareSheetV3PostShareBarQuery` (38411409638474248),
  `...NullStateQuery` (36651079954537487), `...SearchResultsListQuery`
  (27644281435195796), `PolarisMediaOptionsMenuQuery` (29189284627368481), `POST
  /async/wbloks/fetch/` (4 during reels): reads a person's share action asks for.

**The page fetched video of 12 reels it never played**, so a CDN fetch is not what the
page reports as a view; what the CDN records of a fetch is not known.

## 5. The reel item on these surfaces

| Surface | Path |
|---|---|
| following | `data.xdt_api__v1__clips__connected__connection_v2.edges[].node.media` |
| chained | `data.xdt_api__v1__clips__home__connection_v2.edges[].node.media` |
| ads | `data.xdt_injected_reels_units.ad_media_items[].items[]` |
| audio page | `payload.items[].media` |

Presence of keys by surface (Y on all, some = present on some and null on others, null =
always null, - = key absent; "for you", the profile tab and REST info are built):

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

- **No `play_count`, `ig_play_count`, `fb_play_count` or `video_duration`** in any clips
  feed; `view_count` is null on all. Duration comes from the manifest's
  `mediaPresentationDuration`.
- `original_sound_info` and `music_info` are exclusive: original sound on 17/19
  (chained), 14/15 (following). The feeds never carry `audio_type`, `ig_username` of the
  music, or an audio address: the sound is the audio Representation of the item's own
  manifest.
- No `has_viewed`, `is_seen`, `accessibility_caption`, `video_subtitles_uri` or
  `sponsor_tags` on any reel item of any reels surface.
- `has_liked` is fresh on a repeated edge (2 reels liked between the following container
  and its pagination came back `true`).
- **A doc to correct**: `Media.video_versions` (`crates/snob-ig/src/model/post.rs`) says
  "720 wide at most"; the progressive file is at most 720 on the **short** side
  (1276x718, 1280x720, 1080x720, 960x720, 984x720, 952x720, 1080x608 in explore and
  saved), some below (576x1024, 628x1118, 644x1148, 480x480, 360x640). Its "one MP4
  with its sound" cannot be checked here: no body is recorded and every progressive play
  was muted (20 of 20 on explore).

## 6. Video delivery

- **Progressive**: `video_versions` is 3 entries, types 101/102/103, **one URL** (117 of
  117 over every answer). By its `efg` tag H.264:
  `xpv_progressive.INSTAGRAM.CLIPS.C3.720.dash_baseline_1_v1` (144 of 153 feed URLs),
  `...576.dash_baseline_1_v1` (6), `...720.progressive_h264-basic-gen2_720p` (3); ads
  `...AD.C3.720...`. At most 720 on the short side (720x1280, 720x720, 576x1024 in
  reels feeds). `bandwidth` (REST only) is the whole file's bitrate: bytes x 8 /
  `video_duration` matched it within 1.2% on 40 items. 0.25-4.12 Mbps; the largest file
  fetched 43.4 MB (83 s), then 30.2 MB (80 s), 27.4 MB (117 s). Whether it carries sound
  is not shown by the recording.
- **DASH** (`video_dash_manifest`, on every feed, info, ad and audio page item): MPD
  `type="static"`, `minBufferTime="PT2S"`, `mediaPresentationDuration` 10.0-179.4 s, one
  Period, **exactly one video and one audio AdaptationSet** (54 of 54).
  `number_of_qualities` = the number of video Representations (54 of 54). Codecs: VP9 on
  369 video Representations, H.264 on 8: **4 reels have no VP9 at all** (720x1280
  `avc1.64001f` and 360x640 `avc1.4d001e`). Audio is always one HE-AAC (`mp4a.40.5`),
  44.1 or 48 kHz, 40-85 kbps.
- **The best track** (highest bandwidth, also widest) of 45 reels: 1080x1920 on 25,
  1080x1080 on 7, 720x1280 on 10, 576x1024 on 2, 1440x2560 on 1; bitrate
  min/median/p90/max about 265/1208/2860/4311 kbps; size 0.4/4.1/about 15/35.5 MiB. It is
  **not** usually smaller than the progressive file: lower on 17 of 52 REST items,
  higher on 35.
- **Every byte is fetched from the CDN without a cookie** (0 of 4,797 media requests had
  one).
- **How the page plays it**: on `/reels/` and `/reel/<code>/` every reel played from
  `blob:` (MSE), never from the progressive address. DASH tracks (2,936 requests) are
  `fetch()` GETs with `sec-fetch-dest: empty`, `mode: cors`, `Origin:
  https://www.instagram.com`, answered `Access-Control-Allow-Origin:
  https://www.instagram.com`, with **no Range header**: the range is in the query,
  `bytestart=<n>&byteend=<n>`. Audio is always a separate track. The progressive file
  played only in explore's and the keyword page's muted previews: `<video src>` with
  `Range: bytes=0-`, 206, `sec-fetch-dest: video`, `ACAO *`, `accept-encoding:
  identity`; 107 requests, 105 ended `net::ERR_ABORTED`, so declared lengths overstate
  what moved. 18 more Range requests were progressive audio (`dest=audio`) on the
  saved-audio list, the audio page and the inbox.
- **Per reel**: the index (`indexRange`, video 56-464 bytes, audio 92-1112) of **every**
  video Representation (42 of 43 reels), the init of those it streams, the audio's init
  and index, then segments: video chunks median about 0.9 MB (p10 0.24, p90 2.5), audio
  median about 26 KB. On 22 of 43 reels **two** video Representations were streamed (the
  best and a 720-wide one, ABR), on 21 one; nothing narrower than 576 was streamed past
  its index.
- **Prefetch**: "for you" and chained answers carry
  `extensions.all_video_dash_prefetch_representations[]`, one per reel: `{video_id:<pk>,
  initial_representation_ids:[], representations[3-10]{representation_id, mime_type,
  codecs, base_url, bandwidth, width, height, playback_resolution_mos,
  playback_resolution_csvqm, segments[3]{start,end}}}`, the segments exactly
  `[Initialization, indexRange, FBFirstSegmentRange]`. Following answers have none, yet
  their new reels were prefetched too. Within 3 s of an answer the page fetched 10-36 s of
  every **new** reel in it (video 0.4-11 MB each, past `FBSecondSegmentRange`) plus audio,
  watched or not: 12 reels of these answers were fetched and never shown. A reel moved
  0.7-33 MB before it became current. Per stretch: 87.0 MiB declared (82.8 from the
  network) for 7 reels in 49 s; 158.7 MiB in 97 s; 108.3 MiB for the following stretch;
  98.1 MiB for 100 s chained. The page moved 80-160 MiB a minute.
- **Cache**: DASH and image answers say `cache-control: max-age=1209600, no-transform`
  (14 days), progressive video mostly none (94 of 107). Yet of 1,535 repeated DASH
  requests only 272 came from the browser's cache; 1,123 with the identical URL went to
  the network again and 140 came under a new signed URL. Returning to `/reels/` (9047)
  re-prefetched all 18 reels in about 1 s (56.0 MiB declared, 44.9 from the network).
  Unconfirmed: switching to the following tab re-fetched about 61 MiB of the "for you"
  reels, and the return at 9812 about 68.5 MiB.
- **Expiry** (`oe`, hex epoch, minus the answer's time): VP9 DASH tracks 104-108 h (about
  4.4 days); the audio track, H.264 DASH tracks and the progressive file 32-36 h (about
  1.4 days; one progressive at about 104 h); posters and profile pictures 104-108 h. Every
  CDN address had `oe`; `url_expiration_timestamp_us` was null on all 189 entries that
  carry it.
- **`efg`** (base64 JSON) of a DASH track: `{vencode_tag:"ig-xpvds.clips.igwww-C3.<tag>",
  video_id:null, oil_urlgen_app_id, client_name:"ig", xpv_asset_id, asset_age_days,
  vi_usecase_id, duration_s, bitrate, urlgen_source:"www"}`; a progressive file's lacks
  `video_id`, `oil_urlgen_app_id`, `client_name` and `bitrate`. `vi_usecase_id` 10099 on
  most clips tracks, 10827 on some, 10139 on ads, 10100/10826 on stories, 10146 on
  carousel items. **`xpv_asset_id` is the same for every track of one reel** (47 assets,
  47 pks) and joins a fetch to its item.
- **Posters**: on `/reels/` the page drew the first (largest, 540-1320 wide) candidate on
  32 matched draws, the 720x720 square on 12, `first_frame` on 7.
- **Subtitles**: `.srt` addresses on fbcdn (`video_subtitles_uri`) exist only in REST
  explore and saved answers; info and audio page items carry only
  `video_subtitles_locale`. None was fetched.

## 7. Ads

- **Ads are never in the organic connections**: 0 of 51 edges. Every organic edge is
  `node.__typename "XDTClipsItemDict"`, `media.__typename "XDTMediaDict"`,
  `product_type "clips"`, `inventory_source "recommended_clips_chaining_model"`,
  `view_state_item_type 128`.
- **They come from `PolarisClipsAdsPoolQuery` alone**, sent 70-540 ms after every organic
  page of both tabs answers (4 calls: req 7264, 7430, 12219, 13485), never on the chained
  surface. Variables:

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

  `paging_token` restarts at `total_num_items:0` on each surface's first pool call; N
  counts organic items already sent. The lists grew 2, 17 ("for you") and 5, 10
  (following); `organic_item_ids` 2, 15, 5, 5. `client_view_state_media_list` is the
  client's **loaded** organic list in order (type 128; 17 while 1 reel had been on
  screen).
- **An ad unit**: `data.xdt_injected_reels_units.ad_media_items[]` `{__typename
  "XDTAdMediaItem", ad_id, tracking_token, client_gap_rules{target_insertion_position
  (4, 4, 6), min_container_gap_to_previous_ad (1)}, items[1], label (a localized
  "sponsored" word), ad_title, brs_threshold (90/70/90), media_type null,
  display_fb_page_name false, view_state_item_type 1}`. Its item: `product_type "ad"`,
  `media_type 2`, `link` (an `/ads/ig_redirect/` address on 2 of 3), `link_text`,
  `inventory_source null`, no `logging_info_token`, `clips_metadata null`, 1 image
  candidate, `video_versions` entries `{type,url}` only, a manifest. Answers held 0 (195
  bytes), 1, 1, 1 ads; the one watched sat at client index 4, its
  `target_insertion_position`.
- Snob never sends the pool, so a read never sees an ad. Should one turn up in an organic
  answer, it is told by `product_type "ad"`, `view_state_item_type 1` or `__typename
  "XDTAdMediaItem"`.

## 8. What a next capture should settle

- Several chained pages in a row: page sizes, whether `chaining_media_id` stays the first
  reel, how long its cursor holds.
- A cold load of a bare `/reels/` typed into the address bar: what the document embeds.
- A reel opened from explore and from a keyword or hashtag page: which chaining query,
  `container_module` and seen fields they use.
- The second page of the audio page (`max_id`), of explore (`max_id`/`next_max_id`) and of
  the keyword page (`end_cursor`), and of saved audio when `more_available` is true.
- Whether an inserted ad counts in the next-page trigger's remainder ("at most 2 left",
  seen on 6 triggers by the evening).
- Whether doc_ids 28911978341830874, 30100147269586766, 29198214223166733 and
  28873010442398334 (2026-11-21) still hold.
- Whether a reels tab pagination is answered without `seen_reels` (status, errors, size,
  repeated reels). A capture of the app cannot show it, since the app always sends the
  key; it takes one such request sent by hand from a browser, never by snob or a test.
- A reel read through REST info with hidden counts, licensed music, a location and a paid
  partnership, to fill the music fields (`ig_username` is absent in feeds), `view_count`
  against `play_count`, and sponsor fields.
- A reel with subtitles and the request that fetches them (host, format, size).
- An ad watched on the following tab (the pool answered ads at positions 4 and 6, the
  person stopped at 2), and any reels answer under a cooldown, a push-back or for a
  private account.
- What `/ajax/bz` carries during reels (multipart, body not recorded).
- What the CDN records of a fetch of a video the page never played (section 4).
