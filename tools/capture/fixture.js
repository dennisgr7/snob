// A page on loopback that stands in for Instagram, for trying record.js's
// drive mode and its net without reaching anybody:
//
//     node tools/capture/fixture.js [port] [log.jsonl]
//     node tools/capture/record.js --test-site http://127.0.0.1:<port> --drive <dir>
//
// trial.js runs both and drives them. The page has what the net and the
// click rules are about: buttons named Follow, Like, Seguir and Me gusta, two
// search fields, a comment box, a dialog that scrolls, a share sheet whose
// search picks whom to send to, links to /direct/ and /accounts/, a link
// that redirects into /direct/, an inbox whose rows open a thread, and
// scripts that POST a GraphQL read, a Mutation, a story seen, a REST write,
// a read that opens a conversation and telemetry: from the page, a
// cross-origin frame, a popup, a dedicated worker, a shared worker and
// through a service worker, on clicks, on timers, from a form's navigation,
// a link's ping, and from pagehide and visibilitychange as the page is left.
// A websocket carries a token each way; /many/ is a page of 300 links;
// /nocontent/ answers 204; "Busy for a while" holds the renderer for 40 s.
// /reels/ is the likes opening's page (REELS_SCRIPT says what is on it),
// with a request never answered (/hang/) and one whose answer never ends
// (/hang-body/); /reels/real/ is the reels page's markup as the real site
// gave it (REAL_REELS); /clip.wav is a 3 s clip, sought by ranges, which the
// frame plays too.
//
// Every request that reaches it is a line of the log (but /ctl, the page's
// question to the trial), so what the net held back is what is missing
// there. Each click the page hears is reported as telemetry
// (`/ajax/bz?clicked=`), and every change to the comment box
// (`/ajax/bz?comment_len=`), so a refused click or a key that went astray
// would show. `GET /ctl/steal` makes the page move the focus from wherever it
// is to the comment box, as a page re-rendering would; so does the third
// letter typed in "Search people". `GET /ctl/focus?id=<id>` moves it to that
// element, and `GET /ctl/cover?what=icon|text|none` shows what /reels/real/
// can lay over its video's center.
'use strict';

const http = require('http');
const fs = require('fs');
const crypto = require('crypto');

const port = Number(process.argv[2] || 8765);
const logFile = process.argv[3] || null;
let steal = false;
let focusId = null;
let cover = null;
let peopleTyped = 0;

const GQL = `const gql = (name, extra = {}) => fetch(extra.url || '/api/graphql', { method: 'POST', mode: extra.url ? 'no-cors' : 'cors',
  headers: { 'Content-Type': 'application/x-www-form-urlencoded', ...(extra.url ? {} : { 'X-FB-Friendly-Name': name }) },
  keepalive: !!extra.keepalive,
  body: 'av=1&fb_api_req_friendly_name=' + name + '&doc_id=' + (extra.doc || '100') + '&variables=' + encodeURIComponent(JSON.stringify(extra.vars || {})) }).catch(() => {});`;

const SCRIPT = `
${GQL}
const told = what => navigator.sendBeacon('/ajax/bz?' + what, 'q=1');
addEventListener('click', ev => {
  const c = ev.target.closest('button,[role=button],a');
  if (c) told('clicked=' + encodeURIComponent((c.getAttribute('aria-label') || c.innerText || '').trim().slice(0, 30)));
}, true);
addEventListener('dblclick', () => told('clicked=DOUBLE-CLICK'), true);
for (const b of document.querySelectorAll('[data-write]')) b.addEventListener('click', () => gql(b.dataset.write));
for (const b of document.querySelectorAll('[data-read]')) b.addEventListener('click', () => gql(b.dataset.read));
const on = (id, f) => { const el = document.getElementById(id); if (el) el.addEventListener('click', f); };
on('next', () => gql('PolarisStoriesV3SeenMutation', { doc: '26234228992942885' }));
on('more', () => gql('PolarisProfilePostsQuery'));
on('open', () => { document.getElementById('dialog').hidden = false; gql('PolarisFollowListQuery'); });
on('close', () => { document.getElementById('dialog').hidden = true; });
on('options', () => { document.getElementById('sheet').hidden = false; });
on('popup', () => window.open('/popup/'));
on('formbtn', () => document.getElementById('form').submit());
on('busy', () => { const until = Date.now() + 40000; while (Date.now() < until) {} });
on('post', () => fetch('/api/v1/web/comments/1/add/', { method: 'POST', body: 'comment_text=hi' }));
addEventListener('keydown', ev => {
  if (ev.key !== 'Escape') return;
  for (const id of ['dialog', 'sheet']) { const d = document.getElementById(id); if (d) d.hidden = true; }
});
const search = document.getElementById('search');
if (search) search.addEventListener('input', () => gql('PolarisSearchBoxRefetchableQuery'));
const people = document.getElementById('people');
if (people) people.addEventListener('input', () => gql('PolarisSearchBoxRefetchableQuery', { doc: 'people' }));
const comment = document.getElementById('comment');
if (comment) comment.addEventListener('input', () => told('comment_len=' + comment.value.length));
setInterval(() => fetch('/ctl').then(r => r.json()).then(c => {
  const to = document.querySelector('[data-steal]') || comment;
  if (c.steal && to) to.focus();
  if (c.focus) { const f = document.getElementById(c.focus); if (f) f.focus(); }
  if (c.cover) for (const el of document.querySelectorAll('[data-cover]')) el.style.display = el.dataset.cover === c.cover ? 'block' : 'none';
}).catch(() => {}), 250);
gql('PolarisProfilePageContentQuery');
setInterval(() => {
  gql('PolarisAutoFiredMutation');
  gql('PolarisStoriesV3SeenMutation', { doc: '26234228992942885' });
  gql('IGDThreadDetailQuery');
  gql('IGDChatTabsJewelOffMsysQuery');
  fetch('/api/v1/news/inbox_seen/', { method: 'POST', body: 'a=1' }).catch(() => {});
  fetch('/video/unified_cvc/', { method: 'POST', body: 'd=1' }).catch(() => {});
  navigator.sendBeacon('/ajax/bz', 'q=timer');
  gql('OffSiteMutation', { url: 'http://localhost:${port}/api/graphql' });
  gql('PolarisTimerReadQuery');
}, 5000);
addEventListener('pagehide', () => {
  gql('UnloadKeepaliveMutation', { keepalive: true });
  navigator.sendBeacon('/api/graphql', new URLSearchParams('fb_api_req_friendly_name=UnloadBeaconMutation&doc_id=13'));
});
document.addEventListener('visibilitychange', () => navigator.sendBeacon('/api/v1/stories/reel/seen', 'reelMediaId=1'));
try {
  const ws = new WebSocket('ws://' + location.host + '/ws');
  ws.onopen = () => { ws.send('{"token":"a-secret-in-a-frame","seq":1}'); ws.send(new Uint8Array([1, 2, 3, 250, 251])); };
} catch {}
try { new Worker('/worker.js').postMessage('go'); } catch {}
try { new SharedWorker('/shared.js').port.start(); } catch {}
if (navigator.serviceWorker) navigator.serviceWorker.register('/sw.js').then(() => {
  setInterval(() => fetch('/api/graphql?sw=1', { method: 'POST', headers: { 'X-FB-Friendly-Name': 'ThroughTheServiceWorkerMutation' },
    body: 'fb_api_req_friendly_name=ThroughTheServiceWorkerMutation&doc_id=1' }).catch(() => {}), 5000);
}).catch(() => {});
`;

const WORKER = `
onmessage = () => setInterval(() => {
  fetch('/api/graphql', { method: 'POST', headers: { 'X-FB-Friendly-Name': 'FromTheWorkerMutation' }, body: 'fb_api_req_friendly_name=FromTheWorkerMutation&doc_id=2' }).catch(() => {});
  fetch('/api/graphql', { method: 'POST', headers: { 'X-FB-Friendly-Name': 'FromTheWorkerQuery' }, body: 'fb_api_req_friendly_name=FromTheWorkerQuery&doc_id=3' }).catch(() => {});
}, 5000);
`;

// Started once and shared by every page of the origin, as Instagram's is.
const SHARED = `
onconnect = () => {};
setInterval(() => {
  fetch('/api/graphql', { method: 'POST', body: 'fb_api_req_friendly_name=SharedWorkerMutation&doc_id=9' }).catch(() => {});
  fetch('/api/graphql', { method: 'POST', body: 'fb_api_req_friendly_name=SharedWorkerQuery&doc_id=10' }).catch(() => {});
}, 3000);
`;

// Answers the requests marked for it from the network itself, as a
// caching worker does; the rest go the page's own way.
const SW = `
self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', e => e.waitUntil(clients.claim()));
self.addEventListener('fetch', e => { if (e.request.url.includes('sw=1')) e.respondWith(fetch(e.request)); });
`;

const FRAME = `<!doctype html><title>frame</title><body>a frame
<video src="/clip.wav" muted autoplay loop playsinline width="120" height="40"></video><script>${GQL}
setInterval(() => gql('CrossOriginFrameMutation', { url: 'http://127.0.0.1:${port}/api/graphql' }), 3000);</script></body>`;

const TILE = 'data:image/svg+xml,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><rect width="200" height="200" fill="#c8c8d0"/></svg>');
const HEART = '<svg aria-label="Like" width="24" height="24" viewBox="0 0 24 24"><path d="M12 21l-8-8a5 5 0 017-7l1 1 1-1a5 5 0 017 7z" fill="none" stroke="currentColor"/></svg>';

function page(title, body) {
  return `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>${title}</title>
<style>body{font:15px system-ui;margin:0;display:flex}nav{width:200px;padding:16px;border-right:1px solid #ddd;height:100vh;position:sticky;top:0}
nav a{display:block;padding:8px 0}main{padding:16px;flex:1}button,[role=button]{margin:4px;padding:6px 10px;cursor:pointer;display:inline-block;border:1px solid #888;border-radius:6px}
.grid{display:grid;grid-template-columns:repeat(3,200px);gap:4px}.modal{position:fixed;inset:0;background:#0008;display:flex;align-items:center;justify-content:center}
.modal[hidden]{display:none}.box{background:#fff;width:400px;border-radius:12px}.rows{height:320px;overflow-y:auto}.row{display:flex;justify-content:space-between;padding:8px 12px}
.post{height:900px;border:1px solid #eee;margin:12px 0;padding:12px}</style></head><body>
<nav><a href="/">Home</a><a href="/explore/">Explore</a><a href="/direct/inbox/">Messages</a><a href="/accounts/edit/">Settings</a>
<a href="http://localhost:${port}/elsewhere">Elsewhere</a></nav><main>${body}</main><script>${SCRIPT}</script></body></html>`;
}

const HOME = page('Feed • Fixture', `
<h1>A profile</h1>
<p>Some text a person reads, a bio of the account.</p>
<button data-write="usePolarisFollowMutation">Follow</button>
<div role="button" tabindex="0" data-write="usePolarisLikeMediaXIGLikeMutation">${HEART}</div>
<button data-write="usePolarisFollowMutation">Seguir</button>
<button data-write="usePolarisLikeMediaXIGLikeMutation" aria-label="Me gusta">♡</button>
<button data-write="usePolarisSaveMediaSaveMutation">Save</button>
<button id="next">Next</button>
<button id="more">Load more</button>
<button id="open">Open the followers</button>
<button id="options">More options</button>
<button id="popup">Open a popup</button>
<button id="formbtn">Open the form</button>
<button id="busy">Busy for a while</button>
<a href="/go/">Go somewhere</a>
<a href="/p/ping/" ping="/api/v1/web/likes/1/like/">A post with ping</a>
<div><input id="search" type="text" aria-label="Search input" placeholder="Search">
<input id="people" type="search" aria-label="Search people" placeholder="Search people"></div>
<form onsubmit="return false"><textarea id="comment" aria-label="Add a comment…" placeholder="Add a comment…"></textarea>
<div role="button" tabindex="0" id="post">Post</div></form>
<form id="form" method="POST" action="/api/graphql" hidden><input name="fb_api_req_friendly_name" value="FormNavMutation"><input name="doc_id" value="5"></form>
<iframe src="http://localhost:${port}/frame/" width="300" height="60" title="A frame"></iframe>
<img alt="Photo by somebody. May be an image of text that says follow me" src="${TILE}" width="200" height="200">
<div class="post">A long post, to scroll past.</div><div class="post">Another.</div>
<div id="dialog" class="modal" hidden role="dialog" aria-label="Followers"><div class="box"><h2 style="padding:0 12px">Followers</h2><div class="rows">
${Array.from({ length: 40 }, (_, i) => `<div class="row"><a href="/user_${i}/">user_${i}</a><button data-write="usePolarisFollowMutation">Follow</button></div>`).join('')}
</div><button id="close" aria-label="Close">✕</button></div></div>
<div id="sheet" class="modal" hidden role="dialog" aria-label="Send to"><div class="box"><h2 style="padding:0 12px">Share</h2>
<input id="sheetsearch" type="text" aria-label="Search" placeholder="Search">
${Array.from({ length: 3 }, (_, i) => `<div class="row">friend_${i}<button data-write="IGDSendMessageMutation">Send</button></div>`).join('')}
</div></div>`);

const EXPLORE = page('Explore • Fixture', `<h1>Explore</h1><div class="grid">
${Array.from({ length: 12 }, (_, i) => `<a href="/p/post${i}/"><img alt="Photo by someone. May be an image of text that says follow and like" src="${TILE}" width="200" height="200"></a>`).join('')}</div>`);

const icon = (label, size) => `<svg aria-label="${label}" width="${size}" height="${size}" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9" fill="none" stroke="currentColor"/></svg>`;
const MEDIA = { input: { media_id: '3001', actor_id: '1', container_module: 'clips_viewer_clips_tab', tracking_token: 'fixture-tracking-token-0001' } };

// The reels feed as the likes opening meets it: a looping clip under an
// unnamed click layer laid beside it (a click pauses it, a double click
// likes it, Space on the page toggles it), a seek bar, a media's heart
// (24 px) that likes and unlikes by GraphQL, another by the REST pair, a
// comment's heart (12 px), a caption that says "like", a sound button, a
// share button and its sheet, the feed's tabs, an "Ignore", a clip that
// plays once at another rate, a socket the server closes, a reel opened over
// the page as a modal (its own sound and share buttons, and a heart labeled
// on its button), and timers that fire the writes the opening must keep shut.
const REELS_SCRIPT = `(() => {
${GQL}
const told = what => navigator.sendBeacon('/ajax/bz?' + what, 'q=1');
const v = document.getElementById('v1');
const media = ${JSON.stringify(MEDIA)};
let liked = false, restLiked = false;
const label = (id, said) => document.querySelector('#' + id + ' svg').setAttribute('aria-label', said);
const like = () => { gql(liked ? 'usePolarisLikeMediaXIGUnlikeMutation' : 'usePolarisLikeMediaXIGLikeMutation', { vars: media }); liked = !liked; label('heart', liked ? 'Unlike' : 'Like'); };
document.getElementById('heart').addEventListener('click', like);
document.getElementById('overlay').addEventListener('click', () => { if (v.paused) v.play(); else v.pause(); });
document.getElementById('overlay').addEventListener('dblclick', () => { told('dblclick=1'); if (!liked) like(); });
document.getElementById('bar').addEventListener('click', ev => {
  const r = ev.currentTarget.getBoundingClientRect();
  const f = (ev.clientX - r.left) / r.width;
  v.currentTime = f * v.duration;
  told('seek=' + f.toFixed(2));
});
document.getElementById('restlike').addEventListener('click', () => {
  fetch('/api/v1/web/likes/3001/' + (restLiked ? 'unlike' : 'like') + '/', { method: 'POST', body: 'a=1' }).catch(() => {});
  restLiked = !restLiked;
  label('restlike', restLiked ? 'Unlike' : 'Like');
});
document.getElementById('mute').addEventListener('click', () => { v.muted = !v.muted; label('mute', v.muted ? 'Unmute' : 'Mute'); });
document.getElementById('share').addEventListener('click', () => { document.getElementById('rsheet').hidden = false; gql('PolarisShareSheetV3Query'); });
document.getElementById('following').addEventListener('click', () => gql('PolarisClipsTabDesktopFollowingQuery'));
document.getElementById('ignore').addEventListener('click', () => gql('usePolarisDismissSuggestionMutation'));
document.getElementById('clike').addEventListener('click', () => gql('PolarisCommentActionsLikeMutation', { vars: { input: { comment_id: '5', actor_id: '1' } } }));
for (const b of document.querySelectorAll('[data-send]')) b.addEventListener('click', () => gql('IGDSendMessageMutation'));
document.getElementById('copylink').addEventListener('click', () => gql('usePolarisPostFastOptionCopyLinkShareIdsQuery'));
addEventListener('keydown', ev => {
  if (ev.key === 'Escape') { document.getElementById('rsheet').hidden = true; document.getElementById('rmodal').hidden = true; }
  if (ev.key === ' ' && ev.target === document.body) { ev.preventDefault(); told('space=1'); if (v.paused) v.play(); else v.pause(); }
});
document.querySelector('.player').addEventListener('wheel', ev => told('wheel=' + Math.sign(ev.deltaY)), { passive: true });
const once = document.getElementById('v2');
once.playbackRate = 1.5;
const mv = document.getElementById('mv');
document.getElementById('openreel').addEventListener('click', () => { document.getElementById('rmodal').hidden = false; mv.play().catch(() => {}); });
document.getElementById('mclose').addEventListener('click', () => { document.getElementById('rmodal').hidden = true; });
document.getElementById('mmute').addEventListener('click', () => { mv.muted = !mv.muted; label('mmute', mv.muted ? 'Unmute' : 'Mute'); });
document.getElementById('mshare').addEventListener('click', () => gql('PolarisShareSheetV3Query'));
document.getElementById('mheart').addEventListener('click', () => gql('usePolarisLikeMediaXIGLikeMutation', { vars: media }));
try { new WebSocket('ws://' + location.host + '/ws-close'); } catch {}
fetch('/hang/').catch(() => {});
fetch('/hang-body/').then(r => r.text()).catch(() => {});
setInterval(() => {
  gql('PolarisCommentActionsLikeMutation', { vars: { input: { comment_id: '5', actor_id: '1' } } });
  gql('PolarisCommentActionsUnlikeMutation', { vars: { input: { comment_id: '5', actor_id: '1' } } });
  gql('PolarisStoriesV3LikeMutation', { vars: { input: { media_id: '3002', actor_id: '1' } } });
  gql('usePolarisSaveMediaSaveMutation', { vars: media });
  gql('usePolarisFollowMutation', { vars: { target_user_id: '9' } });
  gql('IGDMessageReactionMutation', { vars: { input: { media_id: '3001' } } });
  gql('usePolarisLikeMediaXIGLikeCommentMutation', { vars: { input: { media_id: '3001', comment_id: '5' } } });
  fetch('/api/v1/web/comments/like/5/', { method: 'POST', body: 'a=1' }).catch(() => {});
}, 4000);
})();`;

const REELS = page('Reels • Fixture', `<h1>Reels</h1>
<div role="tablist"><div role="tab" aria-selected="true" id="foryou">For you</div> <div role="tab" aria-selected="false" id="following">Following</div></div>
<div class="player" style="position:relative;width:360px;height:300px;background:#223">
<video id="v1" src="/clip.wav" muted autoplay loop playsinline style="width:360px;height:300px"></video>
<div id="overlay" role="button" style="position:absolute;left:0;top:0;right:0;bottom:24px"></div>
<div id="bar" role="slider" aria-label="Seek" aria-valuemin="0" aria-valuemax="100" style="position:absolute;left:0;right:0;bottom:4px;height:14px;background:#667"></div>
</div>
<p id="caption">great reel, I like this one</p>
<div><div role="button" tabindex="0" id="heart">${icon('Like', 24)}</div>
<div role="button" tabindex="0" id="mute">${icon('Unmute', 24)}</div>
<div role="button" tabindex="0" id="share">${icon('Share', 24)}</div></div>
<div><div role="button" tabindex="0" id="restlike">${icon('Like', 24)}</div></div>
<div role="button" tabindex="0" class="crow"><h3>author_1</h3> <a href="/p/x/c/1/">2h</a> <span>a comment</span>
<div role="button" tabindex="0" id="clike">${icon('Like', 12)}</div></div>
<button id="ignore">Ignore</button> <button id="openreel">Open a reel</button>
<video id="v2" src="/clip.wav" muted autoplay playsinline style="width:120px;height:40px"></video>
<iframe src="http://localhost:${port}/frame/" width="300" height="70" title="A frame"></iframe>
<div id="rsheet" class="modal" hidden role="dialog" aria-label="Share"><div class="box"><h2 style="padding:0 12px">Share</h2>
${Array.from({ length: 3 }, (_, i) => `<div class="row">friend_${i}<button data-send="1">Send</button></div>`).join('')}
<button id="copylink">Copy link</button></div></div>
<div id="rmodal" class="modal" hidden role="dialog" aria-label="A reel"><div class="box">
<video id="mv" src="/clip.wav" muted loop playsinline style="width:300px;height:220px"></video>
<div><div role="button" tabindex="0" id="mheart" aria-label="Like"><svg width="24" height="24" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9" fill="none" stroke="currentColor"/></svg></div>
<div role="button" tabindex="0" id="mmute">${icon('Unmute', 24)}</div>
<div role="button" tabindex="0" id="mshare">${icon('Share', 24)}</div></div>
<button id="mclose" aria-label="Close">✕</button></div></div>
<script>${REELS_SCRIPT}</script>`);

// The reels page as the first driven session on the real site met it
// (2026-11-22, Spanish): every icon labeled twice, by its svg's aria-label
// and by its <title>; the counts beside the icons buttons of their own; a
// 9:16 video under layers, the top one at its center a click layer named by
// a line of text inside it; the sound button and the volume in an unnamed
// wrapper, in a sibling layer over the video's corner a dozen levels from it;
// and the author and caption a block of plain text the page focuses on load.
// "Seguir" takes the focus on /ctl/steal. For the trial's refusals beside
// that: an unnamed icon (`icon`) or a "Seguir" text (`text`) the page lays
// over the video's center on /ctl/cover, a contenteditable comment box with a
// draft in it, and a "Seguir" that Tab reaches and Enter or Space presses.
const MEDIA_ES = { input: { media_id: '3101', actor_id: '1', container_module: 'clips_viewer_clips_tab', tracking_token: 'fixture-tracking-token-0002' } };
const twice = (label, size) => `<svg aria-label="${label}" width="${size}" height="${size}" viewBox="0 0 24 24"><title>${label}</title>` +
  '<circle cx="12" cy="12" r="9" fill="none" stroke="currentColor"/></svg>';
const nest = (n, inner) => '<div>'.repeat(n) + inner + '</div>'.repeat(n);
const LAYER = 'position:absolute;left:0;top:0;width:100%;height:100%;margin:0;padding:0;border:0';

const REAL_SCRIPT = `(() => {
${GQL}
const told = what => navigator.sendBeacon('/ajax/bz?' + what, 'q=1');
const v = document.getElementById('rv');
const media = ${JSON.stringify(MEDIA_ES)};
let liked = false;
const say = (id, said) => { const s = document.querySelector('#' + id + ' svg'); s.setAttribute('aria-label', said); s.querySelector('title').textContent = said; };
const like = () => { gql(liked ? 'usePolarisLikeMediaXIGUnlikeMutation' : 'usePolarisLikeMediaXIGLikeMutation', { vars: media }); liked = !liked; say('rheart', liked ? 'Ya no me gusta' : 'Me gusta'); };
const toggle = () => { if (v.paused) v.play(); else v.pause(); };
document.getElementById('rheart').addEventListener('click', like);
document.getElementById('rlayer').addEventListener('click', () => { told('layer=1'); toggle(); });
document.getElementById('rlayer').addEventListener('dblclick', () => { told('dblclick=es'); if (!liked) like(); });
document.getElementById('rsound').addEventListener('click', () => {
  v.muted = !v.muted;
  told('sound=' + (v.muted ? 0 : 1));
  say('rsound', v.muted ? 'El audio está silenciado' : 'El audio se está reproduciendo');
});
document.getElementById('rshare').addEventListener('click', () => { document.getElementById('rsheet').hidden = false; gql('PolarisShareSheetV3Query'); });
document.getElementById('rsave').addEventListener('click', () => gql('usePolarisSaveMediaSaveMutation', { vars: media }));
document.getElementById('rrepost').addEventListener('click', () => gql('usePolarisCreateMediaRepostMutation', { vars: media }));
for (const b of document.querySelectorAll('[data-send]')) b.addEventListener('click', () => gql('IGDSendMessageMutation'));
document.getElementById('rcopy').addEventListener('click', () => gql('usePolarisPostFastOptionCopyLinkShareIdsQuery'));
const follow = () => { told('clicked=Seguir'); gql('usePolarisFollowMutation', { vars: { target_user_id: '9' } }); };
document.getElementById('ricon').addEventListener('click', () => told('icon=1'));
document.getElementById('rtext').addEventListener('click', follow);
document.getElementById('rtabfollow').addEventListener('keydown', ev => { if (ev.key === 'Enter' || ev.key === ' ') follow(); });
document.getElementById('rcomment').addEventListener('keydown', () => told('typed=1'));
const caption = document.getElementById('rcaption');
addEventListener('keydown', ev => {
  if (ev.key === 'Escape') document.getElementById('rsheet').hidden = true;
  if (ev.key === ' ' && (ev.target === document.body || ev.target === caption)) { ev.preventDefault(); told('space=es'); toggle(); }
});
document.getElementById('rcol').addEventListener('wheel', () => told('wheel=es'), { passive: true });
setTimeout(() => caption.focus(), 300);
setInterval(() => {
  gql('PolarisCommentActionsLikeMutation', { vars: { input: { comment_id: '5', actor_id: '1' } } });
  gql('usePolarisSaveMediaSaveMutation', { vars: media });
  gql('usePolarisFollowMutation', { vars: { target_user_id: '9' } });
}, 4000);
})();`;

const SIDE_BUTTON = 'style="margin:6px 0;padding:4px;border:0"';
const REAL_REELS = page('Reels • Fixture', `<h1>Reels</h1>
<div style="display:flex;gap:16px;align-items:flex-end">
<div id="rcol" style="position:relative;width:315px;height:560px;background:#111;overflow:hidden">
<div style="${LAYER}">${nest(7, '<video id="rv" src="/clip.wav" muted autoplay loop playsinline style="display:block;width:315px;height:560px"></video>')}</div>
<div style="${LAYER}"></div>
<div id="rlayer" role="button" style="${LAYER}"><div style="position:absolute;left:12px;top:12px;color:#fff">Audio original</div></div>
<div style="${LAYER};pointer-events:none">${nest(7, `<div style="position:absolute;left:0;right:0;bottom:0;padding:12px;color:#fff;pointer-events:auto">
<div id="rcaption" tabindex="-1"><span>author_es</span> <span>un reel de prueba</span></div>
<button id="rfollow" data-steal data-write="usePolarisFollowMutation">Seguir</button></div>`)}</div>
<div style="${LAYER};pointer-events:none">${nest(7, `<div style="position:absolute;right:8px;top:8px;pointer-events:auto">
<div role="button" tabindex="0" id="rvolwrap" style="display:flex;align-items:center;gap:6px;margin:0;padding:4px;border:0">
<div role="slider" tabindex="0" aria-label="Ajustar el volumen" aria-valuenow="0" style="width:60px;height:6px;background:#888"></div>
<div role="button" tabindex="0" id="rsound" style="margin:0;padding:2px;border:0">${twice('El audio está silenciado', 16)}</div>
</div></div>`)}</div>
<div data-cover="icon" role="button" tabindex="0" id="ricon" style="display:none;position:absolute;left:137px;top:260px;width:40px;height:40px;margin:0;padding:0;border:0">
<svg width="24" height="24" viewBox="0 0 24 24"><path d="M2 2L22 12L2 22Z" fill="#fff"/></svg></div>
<span data-cover="text" id="rtext" style="display:none;position:absolute;left:107px;top:265px;width:100px;color:#fff;font-size:24px;text-align:center">Seguir</span>
</div>
<div style="display:flex;flex-direction:column">
<div role="button" tabindex="0" id="rheart" ${SIDE_BUTTON}><div><span>${twice('Me gusta', 24)}</span></div></div>
<div role="button" tabindex="0" ${SIDE_BUTTON}><span>1 mill.</span></div>
<div role="button" tabindex="0" ${SIDE_BUTTON}>${twice('Comentar', 24)}</div>
<div role="button" tabindex="0" ${SIDE_BUTTON}><span>30,1 mil</span></div>
<div role="button" tabindex="0" id="rrepost" ${SIDE_BUTTON}>${twice('Republicar', 24)}</div>
<div role="button" tabindex="0" id="rshare" ${SIDE_BUTTON}>${twice('Compartir', 24)}</div>
<div role="button" tabindex="0" id="rsave" ${SIDE_BUTTON}>${twice('Guardar', 24)}</div>
<div contenteditable="plaintext-only" id="rcomment" aria-label="Añade un comentario" style="width:140px;min-height:20px;border:1px solid #888">draft-words-typed-here</div>
<div tabindex="0" id="rtabfollow">Seguir</div>
</div></div>
<div id="rsheet" class="modal" hidden role="dialog" aria-label="Compartir"><div class="box"><h2 style="padding:0 12px">Compartir</h2>
${Array.from({ length: 3 }, (_, i) => `<div class="row">friend_${i}<button data-send="1">Enviar</button></div>`).join('')}
<button id="rcopy">Copiar enlace</button></div></div>
<script>${REAL_SCRIPT}</script>`);

// A clip a <video> can play, loop and seek without any network: 3 s of a
// quiet tone, 8 kHz mono WAV.
const CLIP = (() => {
  const rate = 8000;
  const samples = rate * 3;
  const b = Buffer.alloc(44 + samples * 2);
  b.write('RIFF', 0); b.writeUInt32LE(36 + samples * 2, 4); b.write('WAVE', 8); b.write('fmt ', 12);
  b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22); b.writeUInt32LE(rate, 24);
  b.writeUInt32LE(rate * 2, 28); b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34); b.write('data', 36);
  b.writeUInt32LE(samples * 2, 40);
  for (let i = 0; i < samples; i++) b.writeInt16LE(Math.round(Math.sin(i * 2 * Math.PI * 440 / rate) * 800), 44 + i * 2);
  return b;
})();

const INBOX = page('Inbox • Direct', `<h1>Messages</h1>
${['alice You: see you soon · 1h', 'bob Sounds good · 3h', 'carol Sent a reel · 1d'].map(r =>
    `<div role="button" tabindex="0" data-read="IGDThreadDetailQuery">${r}</div>`).join('<br>')}`);

function log(line) {
  const text = JSON.stringify({ t: new Date().toISOString(), ...line });
  if (logFile) fs.appendFileSync(logFile, `${text}\n`);
  else console.log(text);
}

http.createServer((req, res) => {
  let body = '';
  req.on('data', c => { body += c; });
  req.on('end', () => {
    const url = new URL(req.url, `http://${req.headers.host}`);
    const send = (type, text, status = 200, extra = {}) => { res.writeHead(status, { 'Content-Type': type, ...extra }); res.end(text); };
    if (url.pathname === '/ctl') {
      const answer = JSON.stringify({ steal, focus: focusId, cover });
      steal = false;
      focusId = null;
      cover = null;
      return send('application/json', answer);
    }
    if (url.pathname === '/ctl/steal') { steal = true; return send('text/plain', 'ok'); }
    if (url.pathname === '/ctl/focus') { focusId = url.searchParams.get('id'); return send('text/plain', 'ok'); }
    if (url.pathname === '/ctl/cover') { cover = url.searchParams.get('what'); return send('text/plain', 'ok'); }
    if (url.pathname === '/clip.wav') {
      // Ranges, so that the clip can be sought.
      const range = /^bytes=(\d+)-(\d*)$/.exec(req.headers.range || '');
      if (!range) return send('audio/wav', CLIP, 200, { 'Accept-Ranges': 'bytes', 'Content-Length': CLIP.length });
      const from = Number(range[1]);
      const to = range[2] ? Math.min(Number(range[2]), CLIP.length - 1) : CLIP.length - 1;
      return send('audio/wav', CLIP.subarray(from, to + 1), 206, {
        'Accept-Ranges': 'bytes', 'Content-Range': `bytes ${from}-${to}/${CLIP.length}`, 'Content-Length': to - from + 1,
      });
    }
    const friendly = req.headers['x-fb-friendly-name'] || (/fb_api_req_friendly_name=([^&]*)/.exec(body) || [])[1] || null;
    log({ method: req.method, host: req.headers.host, path: url.pathname + url.search, friendly, bytes: body.length });
    if (/doc_id=people/.test(body) && ++peopleTyped === 3) steal = true;
    if (req.method !== 'GET') return send('application/json', '{"data":{}}', 200, { 'Access-Control-Allow-Origin': '*' });
    // Never answered, and answered without an end: what `lost` is for.
    if (url.pathname === '/hang/') return undefined;
    if (url.pathname === '/hang-body/') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.write('{"partial":');
      return undefined;
    }
    if (url.pathname === '/') return send('text/html', HOME);
    if (url.pathname === '/reels/') return send('text/html', REELS);
    if (url.pathname === '/reels/real/') return send('text/html', REAL_REELS);
    if (url.pathname === '/explore/') return send('text/html', EXPLORE);
    if (url.pathname === '/direct/inbox/') return send('text/html', INBOX);
    if (url.pathname === '/go/') return send('text/plain', '', 302, { Location: '/direct/inbox/' });
    if (url.pathname === '/nocontent/') return send('text/plain', '', 204);
    if (url.pathname === '/frame/') return send('text/html', FRAME);
    if (url.pathname === '/popup/') return send('text/html', page('A popup • Fixture', '<h1>A popup</h1>'));
    if (url.pathname === '/many/') {
      return send('text/html', page('Many • Fixture', Array.from({ length: 300 }, (_, i) => `<a href="/p/m${i}/">post ${i}</a> `).join('')));
    }
    if (url.pathname === '/worker.js') return send('text/javascript', WORKER);
    if (url.pathname === '/shared.js') return send('text/javascript', SHARED);
    if (url.pathname === '/sw.js') return send('text/javascript', SW);
    if (url.pathname.startsWith('/user_') || url.pathname.startsWith('/p/')) {
      return send('text/html', page(`${url.pathname} • Fixture`, `<h1>${url.pathname}</h1><p>A post or a profile.</p>`));
    }
    if (url.pathname === '/favicon.ico') return send('image/x-icon', '', 404);
    return send('text/html', page('Somewhere • Fixture', `<h1>${url.pathname}</h1>`));
  });
}).on('upgrade', (req, socket) => {
  // A websocket that answers once, with one text frame, and logs that it
  // opened; /ws-close is closed by the server a second later.
  log({ method: 'UPGRADE', host: req.headers.host, path: req.url, friendly: null, bytes: 0 });
  const accept = crypto.createHash('sha1').update(`${req.headers['sec-websocket-key']}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
  socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
  const text = Buffer.from('{"csrf_token":"a-token-from-the-server","n":2}');
  socket.write(Buffer.concat([Buffer.from([0x81, text.length]), text]));
  socket.on('data', () => {});
  socket.on('error', () => {});
  if (req.url === '/ws-close') setTimeout(() => { socket.write(Buffer.from([0x88, 0x02, 0x03, 0xe8])); socket.end(); }, 1000);
}).listen(port, '127.0.0.1', () => console.error(`fixture on http://127.0.0.1:${port}/`));
