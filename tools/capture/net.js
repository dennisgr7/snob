// The read-only net: what the page may send, and what the agent may click,
// once the agent has the window (drive.js `takeover`). Never before: the
// owner's own phase of a recording is recorded as it is.
//
// **What the page may send** (`decide`), whatever was clicked: a write, a
// story marked as seen, or a call nobody has judged is held back before it
// leaves. It fails closed: a GraphQL call whose name says Mutation is held
// unless `QUIET_MUTATIONS` names it, and so is one with no name; a request
// that is not a GET is held unless a list below names its path. Telemetry
// goes out (the event log, `/ajax/bz`, the video view count), so the session
// looks like any other. Every list was read off the recordings of
// 2026-11-13, 2026-11-14 and 2026-11-21; the names of what marks something
// seen are `crates/snob-core/tests/no_seen.rs`'s, and what snob itself may
// send is `snob_ig::allowlist`, which this does not replace.
//
// **Where the agent may go** (`refusedPath`): no page off the site or in a
// part of it where a message or a setting is a click away. What it may press
// is clicks.js's; this file is never reloaded, --dev-reload or not.
//
// **The likes opening** (record.js `--let-likes <n>`, off by default): a
// media's like and its undo, and nothing else that writes, by name, number
// and variables (`likeOf`, `LikeGate`): at most n likes a session, and an
// unlike only of a media this session's net let a like through for, so a
// like the owner made himself is never taken back; each one recorded. Every
// other write stays held whatever the flags: follow, unfollow, comment, a
// comment's like, save, share, block, report, message, a story's like, reply
// or reaction, and every seen mark.
'use strict';

const INSTAGRAM = /(^|\.)instagram\.com$/;
const SITE_HOST = 'www.instagram.com';
const GRAPHQL = /^\/(api\/graphql|graphql\/query|ads\/igwww_ads_graphql)\/?$/;

// Mutations the page fires by itself that change nothing a person can see.
// Empty: every Mutation in the three recordings was the login's, the cookie
// banner's, or a person's act (a like, a save, a repost, a story seen, a
// search kept, the history cleared), and the agent's phase begins after all
// of them.
const QUIET_MUTATIONS = new Set();

// The numbers of the writes the recordings hold, for a call that comes
// without its name or under a new one.
const WRITE_DOCS = new Set([
  '26938887309082050', '26510485515280697', // story like, unlike
  '27030919246576984', // recent search kept
  '27182485238052618', '28051398997871885', '29100661379564082', // post like, unlike
  '27184292767848867', // comment like
  '27365486596441074', '27326721586982367', '27203919972607144', // save, unsave
  '27164117649908518', // search history cleared
  '27933176649688558', '26656683127335602', // repost, repost undone
  '26585026644496092', // cookie consent
  '28610511871940857', '35145786021736253', '29046425138349150', '27297512486584094', // login, 2FA
]);

const WRITE_ROOT = /^(xig_media_(un)?(like|save)|xig_comment_(un)?like|xig_clear_search_history|xig_fbsearch_register_recent_search_click|xdt_(create|delete|mark|update|remove|send|share|follow|unfollow|block|mute)_|ig_browser_terminal_consent|caa_login|create_|xfb_two_)|_(mutation|like|unlike|save|unsave|follow|unfollow|seen|delete|send|share)$/;

const STORY_SEEN = {
  name: /Stor(y|ies).*Seen|Reel.*Seen/i,
  root: /^xdt_mark_story_reel_seen$/,
  doc: new Set(['26234228992942885']),
  path: /\/(media|reels?|stories\/reels?)\/([\d_]+\/)?seen\b|mark_story_reel_seen/i,
};

// A query that mints a share link tied to the account (no_seen.rs: the
// link "Copy link" asks for).
const SHARE_TOKEN = /CopyLinkShareIds/;

// The reads that open a conversation, held so that no thread's messages load
// in the agent's phase: opening one sends its read receipt over the realtime
// websocket, which nothing here can filter. The 2026-11-21 recording sent
// the chat tab's two from a profile and from /reels/, not only from /direct/.
// The badge count and the jewel (`IGDBadgeCountOffMsysQuery`,
// `IGDChatTabsJewelOffMsysQuery`) are counts every page asks for, and go.
const OPENS_A_CONVERSATION = /^(IGDThread|IGDInbox|IGDChatTab(?!sJewel)|PolarisDirectInbox)/;
const DIRECT_GET = /^\/api\/v1\/direct_v2\/(threads|inbox|pending_inbox)\b/;

// Not GETs, on the site, that only read. Each was answered with data and
// changed nothing in the recordings.
const SITE_READS = [
  [/^\/ajax\/navigation\/?$/, 'the route of an in-app navigation'],
  [/^\/ajax\/route-definition\/?$/, 'the definition of a route'],
  [/^\/ajax\/bulk-route-definitions\/?$/, 'the definitions of the routes a page links to'],
  [/^\/api\/v1\/friendships\/show_many\/?$/, 'how the viewer stands with a list of accounts'],
  [/^\/api\/v1\/clips\/music\/?$/, 'the reels of an audio'],
  [/^\/api\/v1\/music\/playlist\/bookmarked\/?$/, 'the audios the viewer bookmarked'],
  [/^\/api\/v1\/web\/fxcal\/ig_sso_users\/?$/, 'the Facebook account linked, fired on load'],
];
// The Bloks screens of "About this account" (2026-11-13 and 2026-11-21) and
// those of "Your activity" with their next pages (2026-11-21); any other
// Bloks app is held (an `..._action_handler` among them), since Bloks also
// carries the report flows and the activity center's deletions.
const BLOKS = /^\/async\/wbloks\/fetch\/?$/;
const BLOKS_READ = /^(com\.bloks\.www\.ig\.about_this_account(\.[a-z_]+)?|com\.instagram\.privacy\.activity_center\.[a-z_]+_(screen|next))$/;

// **Play reports, let through on purpose.** A video that plays reports
// itself twice: `POST /video/unified_cvc/` (the view count, with how long and
// how far it played) and frames on the realtime websocket (`/ws/realtime`:
// impressions and time spent), which nothing here filters at all. Both reach
// Instagram once the agent has the window, because the reels recording (spec
// B2, B4, B5) is about what they carry and what the app does after them. So
// the views of other people's videos go up on the owner's behalf, which snob
// itself never does. record.js writes this decision into the recording's
// first event (`describePlayReports`).
const PLAY_REPORTS = true;
const VIEW_COUNT = /^\/video\/unified_cvc\/?$/;

function describePlayReports(playReports = PLAY_REPORTS) {
  return {
    letThrough: playReports,
    viewCount: `POST /video/unified_cvc/: ${playReports ? 'let through' : 'held as a seen mark'}`,
    realtime: 'websocket frames (/ws/realtime: impressions, time spent): never filtered, so let through',
  };
}

// What a session sends of itself, let out so the session looks like any.
const SITE_TELEMETRY = [
  [/^\/ajax\/(bz|qm|bnzai)\/?$/, 'the event log'],
  [/^\/logging(_client_events|\/)/, 'the event log'],
  [/^\/sync\/instagram\/?$/, 'the cookie sync with Facebook, fired on load'],
];

// The likes opening. The like's name is the current build's and the
// 2026-11-13 post page's; the unlike's on the current build is not known, so
// it is admitted by a pattern that names a media or a post and none of
// `NOT_A_MEDIA_LIKE` (a comment, a reply, a caption, a story, a save, a
// follow, a share, a message, a reaction, a repost). Either way the call
// must carry its name once in the header and once in the body alike, one
// doc_id of digits, and variables `{input}` holding only `LIKE_INPUT`'s keys
// with a media's id: the keys every like and unlike of the 2026-11-13 and
// 2026-11-21 recordings carried, and nothing a comment, a story or a person
// would need. None of those calls sent a root, so a root is checked when one
// is sent and guards nothing otherwise; the variables are what does.
const LIKE_NAMES = new Set(['usePolarisLikeMediaXIGLikeMutation', 'PolarisAPILikePostMutation']);
const UNLIKE_NAME = /^(use)?Polaris[A-Za-z0-9]*Unlike[A-Za-z0-9]*Mutation$/;
const MEDIA_OR_POST = /Media|Post/;
const NOT_A_MEDIA_LIKE = /Comment|Reply|Replies|Caption|Stor(y|ies)|Save|Follow|Share|Message|Thread|Direct|IGD|React|Emoji|Repost|Note|Collection|Highlight|Live|Seen/i;
const LIKE_ROOT = { like: 'xig_media_like', unlike: 'xig_media_unlike' };
const LIKE_DOCS = { like: new Set(['27182485238052618', '28051398997871885']), unlike: new Set(['29100661379564082']) };
const LIKE_INPUT = new Set(['media_id', 'actor_id', 'client_mutation_id', 'container_module', 'tracking_token']);
// Form keys of another way to name a query than doc_id.
const OTHER_QUERY_KEYS = ['query_id', 'query_hash', 'queries', 'batch_name', 'method'];
const ONCE = ['doc_id', 'variables', 'fb_api_req_friendly_name'];
const REST_LIKE = /^\/api\/v1\/web\/likes\/(\d+(?:_\d+)?)\/(like|unlike)\/?$/;

function mediaOf(variables) {
  let vars;
  try { vars = JSON.parse(variables); } catch { return null; }
  if (!vars || typeof vars !== 'object' || Array.isArray(vars)) return null;
  if (Object.keys(vars).join() !== 'input') return null;
  const input = vars.input;
  if (!input || typeof input !== 'object' || Array.isArray(input)) return null;
  for (const [k, v] of Object.entries(input)) {
    if (!LIKE_INPUT.has(k) || (typeof v !== 'string' && typeof v !== 'number')) return null;
  }
  const id = input.media_id;
  if (id === undefined || !/^\d+(_\d+)?$/.test(String(id))) return null;
  return String(id);
}

// A form's keys that are sent more than once, or that name a query another
// way: a server that reads the last copy, or the other key, would run what
// was not judged.
function formTricks(post) {
  let form;
  try { form = new URLSearchParams(post); } catch { return 'a body that is not a form'; }
  for (const k of ONCE) if (form.getAll(k).length > 1) return `${k} sent more than once`;
  for (const k of OTHER_QUERY_KEYS) if (form.has(k)) return `a query named by ${k}`;
  return null;
}

function likeDirection(name) {
  if (LIKE_NAMES.has(name)) return 'like';
  if (UNLIKE_NAME.test(name) && MEDIA_OR_POST.test(name) && !NOT_A_MEDIA_LIKE.test(name)) return 'unlike';
  return null;
}

// { dir, via, name, doc, media } when `req` is a media's like or unlike
// and nothing else, or null.
function likeOf(req) {
  let url;
  try { url = new URL(req.url); } catch { return null; }
  if (String(req.method || '').toUpperCase() !== 'POST') return null;
  // A link's ping is not a press of a heart.
  if (/^ping$/i.test(req.type || '') || header(req.headers, 'ping-to')) return null;
  const post = typeof req.postData === 'string' ? req.postData : '';
  const rest = REST_LIKE.exec(url.pathname);
  if (rest) return { dir: rest[2], via: 'rest', name: `POST /api/v1/web/likes/<id>/${rest[2]}/`, doc: null, media: rest[1] };
  if (!GRAPHQL.test(url.pathname)) return null;
  if (!post.includes('=') || formTricks(post)) return null;
  const form = new URLSearchParams(post);
  const said = header(req.headers, 'x-fb-friendly-name');
  const sent = form.get('fb_api_req_friendly_name');
  if (!said || said !== sent) return null;
  const dir = likeDirection(said);
  if (!dir) return null;
  const root = header(req.headers, 'x-root-field-name');
  if (root && root !== LIKE_ROOT[dir]) return null;
  const doc = form.get('doc_id') || '';
  if (!/^\d+$/.test(doc)) return null;
  const other = dir === 'like' ? 'unlike' : 'like';
  if (LIKE_DOCS[other].has(doc) || (WRITE_DOCS.has(doc) && !LIKE_DOCS[dir].has(doc))) return null;
  const media = mediaOf(form.get('variables'));
  if (!media) return null;
  return { dir, via: 'graphql', name: said, doc, media };
}

// The part of a media's id both routes share: GraphQL sends `<pk>_<owner>`
// where the REST address has `<pk>`.
const mediaKey = media => String(media).split('_')[0];

// How many likes a session lets out: at most `most`. An unlike goes only for
// a media whose like this gate let through and that no unlike has taken back
// yet, so unlikes never outnumber likes and none undoes a like made before.
// No pace of its own: a like goes out as the press is made.
class LikeGate {
  constructor(most) {
    this.most = most;
    this.liked = 0;
    this.unliked = 0;
    this.refused = 0;
    this.open = new Set();
  }

  judge(like) {
    const what = `${like.dir === 'like' ? 'a like' : 'an unlike'} of media ${like.media} (${like.name})`;
    const key = mediaKey(like.media);
    if (like.dir === 'unlike') {
      if (!this.open.has(key)) {
        this.refused++;
        return { pass: false, class: 'like', like, why: `${what}: held, not liked in this session (an unlike goes only after a like let through here)` };
      }
      this.open.delete(key);
      this.unliked++;
      return { pass: true, class: 'like', like, why: `${what}: let through, it takes back this session's like` };
    }
    if (this.liked < this.most) {
      this.liked++;
      this.open.add(key);
      return { pass: true, class: 'like', like, why: `${what}: let through, ${this.liked} of the ${this.most} --let-likes allows` };
    }
    this.refused++;
    return { pass: false, class: 'like', like, why: `${what}: held, the ${this.most} likes --let-likes allows are spent` };
  }
}
const OTHER_TELEMETRY = [
  [/(^|\.)facebook\.com$/, /^\/ajax\/(bz|qm)\/?$/, 'Facebook event log'],
  [/(^|\.)fbsbx\.com$/, /^\/paid_ads_pixel\/logging\/?$/, 'ads pixel'],
  [/(^|\.)google\.com$/, /^\/(ccm|rmkt)\/collect\b/, 'Google ads pixel'],
];

// A GET that tells: the spellings of no_seen.rs that are paths, and signing
// out, which the web app has done by GET.
const TELLING_GET = /media\/seen|reels\/seen|mark_?(as_?)?seen|inbox_seen|mark_su_seen|\/logout\b|logout\/?$/i;

function header(headers, wanted) {
  for (const [name, value] of Object.entries(headers || {})) {
    if (name.toLowerCase() === wanted) return value;
  }
  return '';
}

function field(post, name) {
  if (typeof post !== 'string' || !post.includes('=')) return '';
  try { return new URLSearchParams(post).get(name) || ''; } catch { return ''; }
}

// `site` is the origin snob treats as Instagram's own: www.instagram.com, or
// a loopback page under the test flag.
function siteOf(origin) {
  const url = new URL(origin || `https://${SITE_HOST}`);
  return { origin: url.origin, host: url.host };
}

function onSite(host, site) {
  return INSTAGRAM.test(host) || host === site.host;
}

// { pass, class, why } for one request about to leave: `class` is read,
// telemetry, write, seen, message or unknown, and only the first two pass (a
// story seen too, under `letSeen`). With `likes`, a LikeGate, a media's like
// or unlike is class `like` and the gate decides; a call that looks like
// one and is not admitted is held as a write, marked `likeShaped`.
function decide(req, { site = siteOf(), letSeen = false, likes = null, playReports = PLAY_REPORTS } = {}) {
  let url;
  try { url = new URL(req.url); } catch { return { pass: false, class: 'unknown', why: 'an address that cannot be read' }; }
  if (!/^https?:$/.test(url.protocol)) return { pass: true, class: 'read', why: url.protocol };
  const method = String(req.method || 'GET').toUpperCase();
  const path = url.pathname;
  const host = url.host;
  const hold = (cls, why) => ({ pass: cls === 'seen' && letSeen, class: cls, why });
  if (likes && method === 'POST' && onSite(host, site)) {
    const like = likeOf(req);
    if (like) return likes.judge(like);
    const named = header(req.headers, 'x-fb-friendly-name') || field(typeof req.postData === 'string' ? req.postData : '', 'fb_api_req_friendly_name');
    if (/likes\//.test(path) || (/[Ll]ike/.test(named) && MEDIA_OR_POST.test(named))) {
      const verdict = decide(req, { site, letSeen, playReports });
      return verdict.pass ? verdict : { ...verdict, likeShaped: true };
    }
  }

  if (method === 'GET' || method === 'HEAD' || method === 'OPTIONS') {
    if (STORY_SEEN.path.test(path)) return hold('seen', `GET ${path} marks a story seen`);
    if (TELLING_GET.test(path)) return hold('write', `GET ${path} tells rather than asks`);
    if (onSite(host, site) && DIRECT_GET.test(path)) return hold('message', `GET ${path} opens a conversation`);
    return { pass: true, class: 'read', why: 'GET' };
  }
  if (method !== 'POST') return hold('write', `${method} ${path}`);

  const post = typeof req.postData === 'string' ? req.postData : '';
  if (onSite(host, site)) {
    if (GRAPHQL.test(path)) return graphql(req, post, path, hold);
    if (STORY_SEEN.path.test(path)) return hold('seen', `POST ${path} marks a story seen`);
    if (VIEW_COUNT.test(path)) {
      return playReports ? { pass: true, class: 'telemetry', why: 'a play report (the video view count), let through: PLAY_REPORTS' }
        : hold('seen', `POST ${path} reports a video played`);
    }
    for (const [re, why] of SITE_TELEMETRY) if (re.test(path)) return { pass: true, class: 'telemetry', why };
    for (const [re, why] of SITE_READS) if (re.test(path)) return { pass: true, class: 'read', why };
    if (BLOKS.test(path)) {
      const app = url.searchParams.get('appid') || '';
      return BLOKS_READ.test(app) ? { pass: true, class: 'read', why: `Bloks ${app}` }
        : hold('unknown', `Bloks app ${app || 'unnamed'} is not one judged a read`);
    }
    return hold(path.startsWith('/api/v1/') ? 'write' : 'unknown', `POST ${path} is not on the list of reads`);
  }
  for (const [hostRe, pathRe, why] of OTHER_TELEMETRY) {
    if (hostRe.test(url.hostname) && pathRe.test(path)) return { pass: true, class: 'telemetry', why };
  }
  return hold('unknown', `POST ${url.hostname}${path} is off the site and not known telemetry`);
}

function graphql(req, post, path, hold) {
  const said = header(req.headers, 'x-fb-friendly-name');
  const sent = field(post, 'fb_api_req_friendly_name');
  // The header and the body name the same call: one that says two things cannot be judged.
  if (said && sent && said !== sent) {
    return hold('unknown', `a GraphQL call named ${said} in its header and ${sent} in its body`);
  }
  const trick = post.includes('=') ? formTricks(post) : null;
  if (trick) return hold('unknown', `a GraphQL call with ${trick} cannot be judged`);
  const name = said || sent;
  const doc = field(post, 'doc_id');
  const root = header(req.headers, 'x-root-field-name');
  const what = name || (doc ? `doc_id ${doc}` : path);
  if (STORY_SEEN.name.test(name) || STORY_SEEN.root.test(root) || STORY_SEEN.doc.has(doc)) {
    return hold('seen', `${what} marks a story seen`);
  }
  if (!name) return hold('unknown', `a GraphQL call with no name (${what}) cannot be judged`);
  if (OPENS_A_CONVERSATION.test(name)) return hold('message', `${name} opens a conversation`);
  if (/Mutation/.test(name) && !QUIET_MUTATIONS.has(name)) return hold('write', `${name} is a Mutation`);
  if (WRITE_DOCS.has(doc)) return hold('write', `${what} has the number of a write`);
  if (root && WRITE_ROOT.test(root)) return hold('write', `${what} answers under ${root}`);
  if (SHARE_TOKEN.test(name)) return hold('write', `${name} mints a share link`);
  return { pass: true, class: 'read', why: name };
}

// What the net holds back, for the recorder's terminal at the takeover.
function describeNet({ letSeen = false, likes = null, shareSheet = false } = {}) {
  return [
    likes
      ? `every GraphQL Mutation but a media's like and unlike: LIKES LET THROUGH, --let-likes ${likes.most} (at most ${likes.most} likes, and an unlike only of a like let through this session, each recorded); a comment's like, a story's, a save, a follow, a share and a message stay held`
      : 'every GraphQL Mutation (none is let through), and any GraphQL call with no name',
    'any GraphQL call with no name, or whose header and body name two calls',
    `a story marked as seen (PolarisStoriesV3SeenMutation, media/seen)${letSeen ? ': LET THROUGH, --let-seen' : ''}`,
    'the reads that open a conversation (IGDThread*, IGDInbox*, the chat tab, PolarisDirectInbox*, direct_v2 threads)',
    'the numbers and root fields of every write the recordings hold, and the "Copy link" share token',
    'every POST under /api/v1/ but show_many, an audio\'s reels and the bookmarked audios',
    'every other POST but the route reads, the sync with Facebook, "About this account" and the telemetry',
    'every PUT, PATCH and DELETE, and a GET that signs out or marks something seen',
    'from every tab, frame, popup and worker (shared and service workers too), and from a page being left',
    'let out: telemetry (/ajax/bz, /ajax/qm, logging_client_events, ad pixels)',
    'LET OUT ON PURPOSE, the play reports (PLAY_REPORTS): /video/unified_cvc/ counts a view of every video that plays, on the owner\'s behalf',
    'not filtered: websocket frames (the realtime gateway: impressions, time spent); /direct/ is refused to the agent for that reason',
    ...(shareSheet ? ['the agent may open the share sheet (--let-share-sheet); sending from it and "Copy link" stay refused'] : []),
  ];
}

// Why the agent may not go to `href`, or null. Relative to `site`.
function refusedPath(href, site = siteOf()) {
  let url;
  try { url = new URL(href, site.origin); } catch { return 'an address that cannot be read'; }
  if (url.origin !== site.origin) return `${url.host || url.href.slice(0, 40)} is off the site`;
  const path = url.pathname.toLowerCase();
  // /accounts/ is settings, the profile's editor, the password and signing
  // out; nothing a look needs (the activity feed is the heart icon's panel).
  for (const [re, why] of [
    [/^\/direct(\/|$)/, 'messages, whose traffic is a websocket no net here can filter'],
    [/^\/accounts(\/|$)/, 'settings, editing and signing out'],
    [/^\/create(\/|$)/, 'making a post'],
    [/^\/challenge(\/|$)/, 'a verification'],
    [/^\/(emails|session|logout|ads)(\/|$)/, 'account plumbing'],
    [/\/logout\b/, 'signing out'],
  ]) if (re.test(path)) return `${url.pathname} is ${why}`;
  return null;
}

// Frozen, so that nothing loaded later (clicks.js under --dev-reload gets
// refusedPath and siteOf from here) can change what decides.
Object.freeze(LikeGate.prototype);
Object.freeze(LikeGate);
module.exports = Object.freeze({
  decide, refusedPath, siteOf, describeNet, describePlayReports, likeOf, LikeGate, PLAY_REPORTS, SITE_HOST,
});
