'use strict';

const INSTAGRAM = /(^|\.)instagram\.com$/;
const SITE_HOST = 'www.instagram.com';
const GRAPHQL = /^\/(api\/graphql|graphql\/query|ads\/igwww_ads_graphql)\/?$/;

const QUIET_MUTATIONS = new Set();

const WRITE_DOCS = new Set([
  '26938887309082050', '26510485515280697',
  '27030919246576984',
  '27182485238052618', '28051398997871885', '29100661379564082',
  '27184292767848867',
  '27365486596441074', '27326721586982367', '27203919972607144',
  '27164117649908518',
  '27933176649688558', '26656683127335602',
  '26585026644496092',
  '28610511871940857', '35145786021736253', '29046425138349150', '27297512486584094',
]);

const WRITE_ROOT = /^(xig_media_(un)?(like|save)|xig_comment_(un)?like|xig_clear_search_history|xig_fbsearch_register_recent_search_click|xdt_(create|delete|mark|update|remove|send|share|follow|unfollow|block|mute)_|ig_browser_terminal_consent|caa_login|create_|xfb_two_)|_(mutation|like|unlike|save|unsave|follow|unfollow|seen|delete|send|share)$/;

const STORY_SEEN = {
  name: /Stor(y|ies).*Seen|Reel.*Seen/i,
  root: /^xdt_mark_story_reel_seen$/,
  doc: new Set(['26234228992942885']),
  path: /\/(media|reels?|stories\/reels?)\/([\d_]+\/)?seen\b|mark_story_reel_seen/i,
};

const SHARE_TOKEN = /CopyLinkShareIds/;

const OPENS_A_CONVERSATION = /^(IGDThread|IGDInbox|IGDChatTab(?!sJewel)|PolarisDirectInbox)/;
const DIRECT_GET = /^\/api\/v1\/direct_v2\/(threads|inbox|pending_inbox)\b/;

const SITE_READS = [
  [/^\/ajax\/navigation\/?$/, 'the route of an in-app navigation'],
  [/^\/ajax\/route-definition\/?$/, 'the definition of a route'],
  [/^\/ajax\/bulk-route-definitions\/?$/, 'the definitions of the routes a page links to'],
  [/^\/api\/v1\/friendships\/show_many\/?$/, 'how the viewer stands with a list of accounts'],
  [/^\/api\/v1\/clips\/music\/?$/, 'the reels of an audio'],
  [/^\/api\/v1\/music\/playlist\/bookmarked\/?$/, 'the audios the viewer bookmarked'],
  [/^\/api\/v1\/web\/fxcal\/ig_sso_users\/?$/, 'the Facebook account linked, fired on load'],
];
const BLOKS = /^\/async\/wbloks\/fetch\/?$/;
const BLOKS_READ = /^(com\.bloks\.www\.ig\.about_this_account(\.[a-z_]+)?|com\.instagram\.privacy\.activity_center\.[a-z_]+_(screen|next))$/;

const PLAY_REPORTS = true;
const VIEW_COUNT = /^\/video\/unified_cvc\/?$/;

function describePlayReports(playReports = PLAY_REPORTS) {
  return {
    letThrough: playReports,
    viewCount: `POST /video/unified_cvc/: ${playReports ? 'let through' : 'held as a seen mark'}`,
    realtime: 'websocket frames (/ws/realtime: impressions, time spent): never filtered, so let through',
  };
}

const SITE_TELEMETRY = [
  [/^\/ajax\/(bz|qm|bnzai)\/?$/, 'the event log'],
  [/^\/logging(_client_events|\/)/, 'the event log'],
  [/^\/sync\/instagram\/?$/, 'the cookie sync with Facebook, fired on load'],
];

const LIKE_NAMES = new Set(['usePolarisLikeMediaXIGLikeMutation', 'PolarisAPILikePostMutation']);
const UNLIKE_NAME = /^(use)?Polaris[A-Za-z0-9]*Unlike[A-Za-z0-9]*Mutation$/;
const MEDIA_OR_POST = /Media|Post/;
const NOT_A_MEDIA_LIKE = /Comment|Reply|Replies|Caption|Stor(y|ies)|Save|Follow|Share|Message|Thread|Direct|IGD|React|Emoji|Repost|Note|Collection|Highlight|Live|Seen/i;
const LIKE_ROOT = { like: 'xig_media_like', unlike: 'xig_media_unlike' };
const LIKE_DOCS = { like: new Set(['27182485238052618', '28051398997871885']), unlike: new Set(['29100661379564082']) };
const LIKE_INPUT = new Set(['media_id', 'actor_id', 'client_mutation_id', 'container_module', 'tracking_token']);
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

function likeOf(req) {
  let url;
  try { url = new URL(req.url); } catch { return null; }
  if (String(req.method || '').toUpperCase() !== 'POST') return null;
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

const mediaKey = media => String(media).split('_')[0];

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

function siteOf(origin) {
  const url = new URL(origin || `https://${SITE_HOST}`);
  return { origin: url.origin, host: url.host };
}

function onSite(host, site) {
  return INSTAGRAM.test(host) || host === site.host;
}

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

function refusedPath(href, site = siteOf()) {
  let url;
  try { url = new URL(href, site.origin); } catch { return 'an address that cannot be read'; }
  if (url.origin !== site.origin) return `${url.host || url.href.slice(0, 40)} is off the site`;
  const path = url.pathname.toLowerCase();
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

Object.freeze(LikeGate.prototype);
Object.freeze(LikeGate);
module.exports = Object.freeze({
  decide, refusedPath, siteOf, describeNet, describePlayReports, likeOf, LikeGate, PLAY_REPORTS, SITE_HOST,
});
