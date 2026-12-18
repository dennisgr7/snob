// Records what a browser does while somebody walks Instagram by hand.
//
//     node tools/capture/record.js [address to open first] [options]
//
//   --drive <dir>        also run the commands drive.js leaves in <dir>, so
//                        that an agent can browse once the owner hands it the
//                        window (drive.js says how)
//   --let-seen           in drive mode, let a story be marked as seen once the
//                        agent has the window (held back by default)
//   --let-likes <n>      in drive mode, let at most <n> likes of a media out
//                        once the agent has the window, and the unlike of
//                        each of them, and nothing else that writes (net.js
//                        says how a like is told apart); the agent may then
//                        press a media's heart and double-click a video
//   --let-share-sheet    in drive mode, let the agent open a share sheet;
//                        sending from it and "Copy link" stay refused
//   --dev-reload         in drive mode, from the takeover on, read the click
//                        rules (clicks.js) and the page side of driving.js
//                        again from disk before each drive command, so that a
//                        rule proved wrong on the real page is fixed without
//                        signing in again; a version that does not load is
//                        not taken. The net (net.js) is never read again, and
//                        clicks.js runs in a context of its own. That guards
//                        against a mistake in an edit, not against an edit
//                        meant to get past the net
//   --ws-payloads <n>    keep the first <n> bytes of every websocket frame
//                        (text through the redaction, binary as base64)
//   --test-site <origin> a page served on loopback stands in for
//                        www.instagram.com, for trying the recorder and the
//                        net without reaching anybody
//   --no-pace            with --test-site only: the agent's acts are not paced
//   --out <dir>          with --test-site only: where events.jsonl goes
//
// **Drive mode has two phases.** Until drive.js sends `takeover`, the window
// is the owner's and the recorder records exactly as it does without the
// flag: nothing is held back, nothing is paced. From `takeover` to the end of
// the recording the read-only net (net.js) holds back every write and every
// story marked seen, from any tab and whoever clicked, and the agent's acts
// keep a human pace (driving.js). The takeover is a `takeover` event, every
// command a `drive` event, every request the net stopped a `held` event with
// its redacted body; a `user` event the agent's act caused carries `during`,
// the number of its `drive`, as far as timing tells. The net is the
// browser's own request interception, on from launch and letting everything
// through until the takeover, so that a shared worker and a page being left
// are under it too; a shared worker's requests, which no Playwright event
// reports, are `req` events with `via: "browser"` (the request only: its
// answer is not recorded).
//
// Launches the installed Chrome with a throwaway profile, opens instagram.com,
// and writes one JSON line per event to out/<timestamp>/events.jsonl until
// the last tab is closed. Log in inside that window: it is not your everyday
// profile, it lives in a temporary directory Playwright owns, and it is
// deleted with the browser when the recording ends. Nothing of the session
// touches out/.
//
// **Say what you are doing as you do it**: type a line in this terminal and
// press Enter, and it is written into the recording as a `mark`, between the
// calls that came before it and the ones that come after ("opening a
// carousel from the grid"). Enter alone is a mark with no note. That is how
// whoever reads the recording tells one thing you did from the next. `/quit`
// stops the recording, as closing the last tab does, and as Ctrl+C does;
// all three end it in order.
//
//   mark   a line typed in the terminal, numbered, with the tabs' addresses
//   tab    a tab appeared: the first one, or one a link was opened in
//   nav    the main frame moved: full navigations and SPA pushState alike
//   load   a page finished loading, with its title
//   req    a request leaving, any host, with the time it left (pacing), the
//          operation's name when it has one, and for anything but a GET to
//          instagram.com its post data: a beacon gets no answer, so this is
//          the only place its payload is ever seen (to any other host, the
//          size of what was sent and nothing of it)
//   api    a call to instagram.com (any subdomain) and its answer: every
//          XHR, fetch and beacon, every request that is not a GET, and
//          anything under /api/, /graphql/, /ajax/, /web/ or /logging,
//          with request headers, post data, response headers and the body
//   doc    an HTML document, with its body: on a cold load the profile header
//          or the post is embedded in the page rather than fetched
//   media  a picture or a piece of video from the CDN: both sets of headers
//          (range, content-type, content-length, content-range) and the
//          address whole, whose query says which rendition it is and when
//          it expires; no body
//   other  everything else, static assets mostly: method, url, status, type,
//          size on the wire, and no body
//   failed a request that never got an answer, with the reason
//   lost   a request still unanswered, or an answer still being read, when
//          the recording ended (an answer's headers and body are read for
//          30 s at most, then written without them)
//   user   what the person did: click (the element, never typed text), key
//          (named keys and shortcuts only, Space outside a text field;
//          characters are counted, not kept, each with its time; in a
//          password or one-time-code field only that something was typed),
//          scroll, wheel, focus and visibility changes, history moves, and
//          a video's source and size
//   video  a <video> element's state at each media event (play, playing,
//          pause, seeking, seeked, ended, volumechange, ratechange, and
//          `looped` when a loop starts over): time, duration, loop, muted,
//          paused, its shown size, which element (a number per document) and
//          which frame, in every frame
//   console, pageerror, log
//          the page's console, uncaught errors, and the browser's own log
//          (interventions, violations, network notices)
//   ws     a websocket opened or closed (by itself, or as its page moved on,
//          its tab closed or the recording ended: `why`), and each frame's
//          direction and size (and its first bytes under --ws-payloads)
//   start  the first event: what the session was allowed to send (the play
//          reports net.js lets through, and the drive flags)
//   takeover, drive, held, like
//          drive mode: see above; a probe's `drive` keeps what it read
//          (`probe`), and under --dev-reload a `drive` says what was read
//          again before it (`reload`) and the rules' version then (`rules`),
//          as the takeover does; `like` is each like or unlike under
//          --let-likes, let through or held, with its request; both carry
//          the request's headers and the browser's `networkId` for it, but
//          no `rid` (the interceptor's request is not Playwright's)
//
// `req`, `api`, `media`, `other` and `failed` share a `rid`, so the time a
// request left can be put beside its answer, and a request with no answer
// found. A `req` or `api` that tells Instagram something rather than asking
// carries a `signal` (`seen`, `log`, `mutation`, `rest-post`) and the
// seen-fields it `carries`: see signals.js. **Those are the calls snob never
// sends**; they are recorded so that they are recognized, not copied.
//
// Each run writes into its own out/<timestamp>/, so an earlier recording is
// never overwritten.
//
// Each event is one line, whatever is in it (a line separator in a caption
// is written escaped). Secrets are redacted before anything is written: the
// cookie header keeps its cookie *names* and loses the values, and the csrf
// token, the LSD and DTSG tokens and the session id are replaced wherever
// they appear, in headers, post data and bodies, by pattern and by structure
// (sanitize.js). A redacted value that may be compared leaves a salted hash
// (`h=`), so equal values can be told equal; the salt lives in this
// process's memory only, and a password, a two-factor code and every value of
// a login call leave no hash at all. On top of that, every secret met where
// it is secret by position is remembered for the length of the run and taken
// out by value wherever else it appears, and the finished file is swept once
// more for the values learned after a line was written. Presence and order
// are findings; values are not. What is left still holds real usernames,
// media ids and visible text, as the bodies do: a look's entries keep each
// entry's name (up to 80 characters of a username, a caption or a comment)
// and path, and a `like` event its media's id and the viewer's in its body.
// So out/ is gitignored; delete it once the findings are written down.
//
// **What is put into the page cannot be seen by it.** The listeners that
// report clicks and scrolls run in an isolated world (as an extension's
// content script does): they share the document and its events with the
// page's scripts and nothing else, so no global, no patched function and no
// binding is there for the app to find, and none of the listeners changes
// what an event does. Marks are typed in the terminal for the same reason:
// a shortcut would have to be a key the page hears. What the page can
// notice is what it notices of anybody: its window losing focus while a
// mark is typed, which is recorded too (`user`, `window-blur`). That the
// browser is driven over the DevTools protocol at all is as it was before:
// nothing here adds to what a page could tell of that.
//
// Needs Node and the `playwright` package. It is resolved from the global
// install when it is not local, so `npm i -g playwright` is enough; the
// browser is the Chrome already on the machine, not Playwright's Chromium,
// because Instagram treats Chrome for Testing differently from Chrome.
//
// Read it back with summarize.js.
'use strict';

const path = require('path');
const fs = require('fs');
const readline = require('readline');
const { execSync } = require('child_process');
const {
  scrubEvent, scrubText, scrubQuery, learn, scrubKnown, sweep, late, redacted, newSalt, jsonLine,
} = require('./sanitize');
const { signalOf } = require('./signals');
const { siteOf, LikeGate, describePlayReports } = require('./net');
const { Driver, DEV_RELOAD_BANNER } = require('./driving');

function playwright() {
  try {
    return require('playwright');
  } catch {
    const globalRoot = execSync('npm root -g', { encoding: 'utf8' }).trim();
    return require(path.join(globalRoot, 'playwright'));
  }
}

const MAX_BODY = 8 * 1024 * 1024;

// `x-mid` and `x-web-device-id` repeat the `mid` and `ig_did` cookies, whose
// values the cookie header loses.
const SECRET_HEADERS = new Set([
  'cookie', 'set-cookie', 'x-csrftoken', 'x-fb-lsd', 'x-ig-www-claim',
  'authorization', 'x-fb-dtsg', 'x-mid', 'x-web-device-id',
]);

// The server hands state back in `ig-set-*` and `x-ig-set-*` headers (the
// www-claim among them); their names are findings, their values are not.
function isSecretHeader(key) {
  return SECRET_HEADERS.has(key) || key.startsWith('ig-set-') || key.startsWith('x-ig-set-');
}

const once = (whole, value, put) => (value.startsWith('<redacted') ? whole : put(redacted(value)));

function redactText(s) {
  if (!s) return s;
  let out = s;
  for (const key of ['csrf_token', 'token', 'async_get_token', 'fb_dtsg', 'machine_id']) {
    out = out.replace(new RegExp(`"${key}":"([^"]*)"`, 'g'), (m, v) => once(m, v, r => `"${key}":"${r}"`));
  }
  return scrubQuery(out
    .replace(/sessionid=([^;&"\s]*)/g, (m, v) => once(m, v, r => `sessionid=${r}`))
    .replace(/fb_dtsg(_ag)?=([^&"\s]*)/g, (m, ag, v) => once(m, v, r => `fb_dtsg${ag || ''}=${r}`))
    .replace(/(^|[?&])lsd=([^&"\s]*)/g, (m, at, v) => once(m, v, r => `${at}lsd=${r}`)));
}

// Which cookies travel is a finding; their values are not, and each leaves
// its hash.
const cookiePairs = text => text.split(';').map(c => {
  const at = c.indexOf('=');
  return at < 0 ? c.trim() : `${c.slice(0, at).trim()}=${redacted(c.slice(at + 1).trim())}`;
}).join('; ');

function redactHeaders(headers) {
  const out = {};
  for (const [name, value] of Object.entries(headers || {})) {
    const key = name.toLowerCase();
    if (!isSecretHeader(key)) {
      out[name] = value;
    } else if (key === 'cookie') {
      out[name] = cookiePairs(value);
    } else if (key === 'set-cookie') {
      out[name] = value.split('\n').map(line => cookiePairs(line.split(';')[0])).join('\n');
    } else {
      out[name] = redacted(value);
    }
  }
  return out;
}

// Cookies that are not secrets and whose text is all over the data: the
// account's own id and the window's size.
const PLAIN_COOKIES = new Set(['ds_user_id', 'wd']);

function learnCookie(pair) {
  const at = pair.indexOf('=');
  if (at < 1) return;
  const name = pair.slice(0, at).trim();
  if (!PLAIN_COOKIES.has(name)) learn(name, pair.slice(at + 1));
}

// Hands sanitize.js every secret these headers hold, before they are
// redacted, so that the same text is removed wherever else it appears.
function learnHeaders(headers) {
  for (const [name, value] of Object.entries(headers || {})) {
    const key = name.toLowerCase();
    if (key === 'cookie') value.split(';').forEach(learnCookie);
    // Playwright joins several Set-Cookie headers with a newline.
    else if (key === 'set-cookie') value.split('\n').forEach(line => learnCookie(line.split(';')[0]));
    else if (isSecretHeader(key)) value.split(/\s+/).forEach(part => learn(key, part));
  }
}

// The tokens a form or a query carries by name, and the two-factor login's
// context, also where an address is sent inside a form field.
function learnFields(text) {
  if (typeof text !== 'string') return;
  let decoded = text;
  try { decoded = decodeURIComponent(text); } catch { /* not encoded */ }
  for (const form of new Set([text, decoded])) {
    for (const [, name, value] of form.matchAll(/(?:^|[?&])(fb_dtsg(?:_ag)?|lsd|encrypted_context)=([^&"\s#]+)/g)) {
      learn(name, value);
    }
  }
}

function hostOf(url) {
  try { return new URL(url).hostname; } catch { return ''; }
}

// Instagram's hosts, and under --test-site the loopback page standing in.
let INSTAGRAM = /(^|\.)instagram\.com$/;
const API_PATH = /^\/(api\/|graphql\/|ajax\/|web\/|logging)/;
const CALLS = new Set(['xhr', 'fetch', 'eventsource', 'ping']);

// A call to Instagram, on whatever subdomain (`graph.` takes the logging,
// `i.` some of the REST API): anything a script sent, anything that is not
// a GET, and the API's paths however they were asked. Facebook's hosts are
// left to `other` on purpose: what the app syncs with them is credentials,
// and nothing a post needs.
function isApi(url, method, type) {
  if (!INSTAGRAM.test(hostOf(url))) return false;
  let pathname = '';
  try { pathname = new URL(url).pathname; } catch { /* no path */ }
  return method !== 'GET' || CALLS.has(type) || API_PATH.test(pathname);
}

const CDN = /(^|\.)(cdninstagram\.com|fbcdn\.net)$/;
const STATIC = new Set(['script', 'stylesheet', 'font']);

// A picture or a piece of video: the CDN's hosts but for the one that
// serves the app's own code, and anything the browser loaded as media.
function isMedia(url, type) {
  const host = hostOf(url);
  if (type === 'media') return true;
  return CDN.test(host) && !host.startsWith('static.') && !STATIC.has(type);
}

// The body a request sends, when it is text. A compressed or binary body
// cannot be read for secrets, so only its size is kept.
function postOf(request) {
  const buffer = request.postDataBuffer();
  if (!buffer) return null;
  if (buffer.length > MAX_BODY) return `<truncated:${buffer.length}>`;
  const text = buffer.toString('utf8');
  return Buffer.from(text, 'utf8').equals(buffer) ? text : `<binary:${buffer.length}>`;
}

// The world the listeners below live in, and the one function it is given.
const WORLD = 'snob-capture';
const BINDING = '__snobRecord';

// Runs in an isolated world of every document, before the page's own
// scripts. Reports what the person does, never what they type: a key event
// names Enter, Tab, the arrows and the like, and printable characters are
// only counted, each with its time. It only listens: every listener is
// passive or reads and returns, and nothing here is visible from the page's
// world (see the top of this file), which is why `history` is not wrapped to
// hear pushState; `nav` already reports those.
const USER_SCRIPT = `(() => {
  if (globalThis.__snobRec) return; globalThis.__snobRec = true;
  const send = e => { try { ${BINDING}(JSON.stringify(e)); } catch {} };
  const frame = window === top ? 'top' : String(location.origin + location.pathname).slice(0, 120);
  const describe = el => {
    if (!el || !el.closest) return null;
    const link = el.closest('a');
    const t = el.closest('button,[role=button],[role=link],[role=tab],[role=menuitem],[role=dialog]') || link || el;
    const text = (t.getAttribute('aria-label') || t.innerText || t.getAttribute('alt') || '').trim().slice(0, 80);
    return { tag: t.tagName.toLowerCase(), role: t.getAttribute('role'), text,
             href: link ? link.getAttribute('href') : null, type: t.getAttribute('type') };
  };
  addEventListener('click', ev => send({ ev: 'click', target: describe(ev.target), x: ev.clientX, y: ev.clientY }), true);
  addEventListener('auxclick', ev => send({ ev: 'auxclick', button: ev.button, target: describe(ev.target) }), true);
  // A character is any key of one code point but a shortcut (Ctrl without
  // Alt, or Meta); AltGr, which Windows reports as Ctrl and Alt, types one.
  // In a password or one-time-code field nothing but that something was
  // typed is told: no count, no times, no key.
  const editable = el => !!el && (el.isContentEditable || el.tagName === 'TEXTAREA' ||
    (el.tagName === 'INPUT' && !/^(button|submit|reset|checkbox|radio|range|color|file|image)$/i.test(el.type || '')));
  const secretField = el => !!el && el.tagName === 'INPUT' &&
    (/^password$/i.test(el.type || '') || /(current|new)-password|one-time-code/i.test(el.getAttribute('autocomplete') || ''));
  const MODIFIERS = new Set(['Shift', 'Control', 'Alt', 'AltGraph', 'Meta', 'CapsLock', 'Fn']);
  let typed = [], typedSecret = false, typedTimer = null;
  const flush = () => {
    clearTimeout(typedTimer);
    if (typedSecret) send({ ev: 'typed', field: 'secret' });
    else if (typed.length) send({ ev: 'typed', chars: typed.length, first: new Date(typed[0]).toISOString(), at: typed.map(t => t - typed[0]) });
    typed = []; typedSecret = false;
  };
  const later = () => { clearTimeout(typedTimer); typedTimer = setTimeout(flush, 800); };
  addEventListener('keydown', ev => {
    const key = String(ev.key || '');
    const t = ev.target;
    if (secretField(t) && key !== 'Enter' && key !== 'Tab') {
      if (!typedSecret && typed.length) flush();
      typedSecret = true; later();
      return;
    }
    if (editable(t) && MODIFIERS.has(key)) return;
    const altGr = !!(ev.getModifierState && ev.getModifierState('AltGraph'));
    const shortcut = (ev.ctrlKey && !ev.altKey) || ev.metaKey;
    if ([...key].length === 1 && (altGr || !shortcut) && !(key === ' ' && !editable(t))) {
      if (typedSecret) flush();
      typed.push(Date.now()); later();
      return;
    }
    send({ ev: 'key', key: key === ' ' ? 'Space' : key, ctrl: ev.ctrlKey, meta: ev.metaKey, shift: ev.shiftKey });
  }, true);
  const lastY = new WeakMap();
  let timer = null;
  addEventListener('scroll', ev => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      const el = ev.target === document ? document.scrollingElement : ev.target;
      if (!el || !el.tagName) return;
      const y = Math.round(el.scrollTop || 0);
      send({ ev: 'scroll', y, dy: y - (lastY.get(el) || 0), height: el.scrollHeight, view: el.clientHeight,
             inner: el !== document.scrollingElement });
      lastY.set(el, y);
    }, 250);
  }, true);
  let ticks = 0, wheelTimer = null;
  addEventListener('wheel', () => {
    ticks++; clearTimeout(wheelTimer);
    wheelTimer = setTimeout(() => { send({ ev: 'wheel', ticks }); ticks = 0; }, 400);
  }, { capture: true, passive: true });
  // From where a video plays (a blob: source is the app's own player feeding
  // it pieces) and at what size, to set beside the pieces the CDN was asked
  // for.
  for (const what of ['loadedmetadata', 'resize']) {
    addEventListener(what, ev => {
      const v = ev.target;
      if (!v || v.tagName !== 'VIDEO') return;
      send({ ev: 'video', what, src: String(v.currentSrc || '').slice(0, 300), at: Math.round(v.currentTime * 10) / 10,
             duration: Number.isFinite(v.duration) ? Math.round(v.duration * 10) / 10 : null,
             width: v.videoWidth, height: v.videoHeight, muted: v.muted });
    }, true);
  }
  // The element's own state at each media event, a \`video\` event: which
  // element (a number in this document, never its address), where it is
  // played and how it is shown. A loop back to the start is \`looped\`.
  const vids = new WeakMap();
  let vn = 0;
  const idOf = v => { let id = vids.get(v); if (!id) { id = { n: ++vn, last: 0, looped: 0 }; vids.set(v, id); } return id; };
  const r2 = x => (Number.isFinite(x) ? Math.round(x * 100) / 100 : null);
  const tell = (v, what, extra) => {
    const r = v.getBoundingClientRect();
    send(Object.assign({ kind: 'video', ev: what, el: idOf(v).n, frame, at: r2(v.currentTime), duration: r2(v.duration),
      loop: v.loop, muted: v.muted, paused: v.paused, volume: r2(v.volume), rate: v.playbackRate,
      w: Math.round(r.width), h: Math.round(r.height), vw: v.videoWidth, vh: v.videoHeight }, extra || {}));
  };
  const looped = (v, id) => {
    if (Date.now() - id.looped < 1000) return;
    id.looped = Date.now();
    tell(v, 'looped', { from: r2(id.last) });
  };
  for (const what of ['play', 'playing', 'pause', 'seeking', 'seeked', 'ended', 'volumechange', 'ratechange']) {
    addEventListener(what, ev => {
      const v = ev.target;
      if (!v || v.tagName !== 'VIDEO') return;
      const id = idOf(v);
      if (what === 'seeking') {
        if (v.loop && Number.isFinite(v.duration) && id.last >= v.duration - 1 && v.currentTime < 1) looped(v, id);
        id.last = v.currentTime;
      }
      tell(v, what);
    }, true);
  }
  addEventListener('timeupdate', ev => {
    const v = ev.target;
    if (!v || v.tagName !== 'VIDEO') return;
    const id = idOf(v);
    if (v.loop && !v.seeking && Number.isFinite(v.duration) && v.currentTime + 0.5 < id.last && id.last >= v.duration - 1.5) looped(v, id);
    id.last = v.currentTime;
  }, true);
  document.addEventListener('visibilitychange', () => send({ ev: 'visibility', state: document.visibilityState }));
  addEventListener('focus', () => send({ ev: 'window-focus' }));
  addEventListener('blur', () => send({ ev: 'window-blur' }));
  addEventListener('popstate', () => send({ ev: 'popstate', url: location.href }));
})();`;

// Puts USER_SCRIPT into an isolated world of every document this tab (or
// this out-of-process frame) loads, in every frame of it, and of those it
// already shows (a tab the page opened is wired after its first document
// began).
async function watchPerson(cdp, heard) {
  cdp.on('Runtime.bindingCalled', ({ name, payload }) => {
    if (name !== BINDING) return;
    try { heard(JSON.parse(payload)); } catch { /* not ours to read */ }
  });
  await cdp.send('Page.enable');
  // The binding is only given to worlds created while Runtime is enabled.
  // Playwright's own session has it enabled already, so this shows the
  // page nothing new.
  await cdp.send('Runtime.enable');
  await cdp.send('Runtime.addBinding', { name: BINDING, executionContextName: WORLD });
  await cdp.send('Page.addScriptToEvaluateOnNewDocument', { source: USER_SCRIPT, worldName: WORLD });
  const { frameTree } = await cdp.send('Page.getFrameTree');
  const into = async frameId => {
    const { executionContextId } = await cdp.send('Page.createIsolatedWorld', { frameId, worldName: WORLD });
    await cdp.send('Runtime.evaluate', { expression: USER_SCRIPT, contextId: executionContextId });
  };
  await into(frameTree.frame.id);
  const children = tree => (tree.childFrames || []).flatMap(c => [c.frame.id, ...children(c)]);
  for (const id of children(frameTree)) await into(id).catch(() => { /* in another process, or going away */ });
}

// How long an answer's headers or body may take to be read before the
// answer is written without them.
const READ_WITHIN = 30000;

function inTime(promise, what) {
  let timer;
  const late = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(`${what} not read within ${READ_WITHIN / 1000} s`)), READ_WITHIN);
  });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}

async function bodyOf(response) {
  try {
    const buffer = await inTime(response.body(), 'the body');
    return buffer.length > MAX_BODY ? `<truncated:${buffer.length}>` : buffer.toString('utf8');
  } catch (e) {
    return `<unavailable:${e.message}>`;
  }
}

// Every string goes through the redaction, not only bodies and post data:
// a GET carries fb_dtsg in its query, and the referer header repeats it.
const redactAll = v =>
  typeof v === 'string' ? redactText(v)
    : Array.isArray(v) ? v.map(redactAll)
      : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, redactAll(x)]))
        : v;

// An event as it is written: by pattern, then by structure, then by value,
// the last pass seeing what the first two left in whatever place they did
// not look.
function clean(event) {
  return scrubKnown(scrubEvent(redactAll(event)));
}

// The first bytes of a websocket frame. A binary frame is read as bytes for
// the secrets learned so far before it is encoded, since no later pass can
// see into base64.
function frameHead(payload, bytes) {
  if (!bytes) return {};
  if (typeof payload === 'string') return { body: payload.slice(0, bytes) };
  const head = Buffer.from(payload).subarray(0, bytes).toString('latin1');
  return { b64: Buffer.from(scrubKnown(scrubText(head)), 'latin1').toString('base64') };
}

// `start` is the address opened first. `out`, `input` and `before` are for a
// harness: where to write, where marks are read from, and a hook given the
// browser context before any page exists (to answer instagram.com from
// fixtures, so that trying the recorder reaches nobody). The rest are the
// command line's options.
async function record({
  start, out, input = process.stdin, before, drive, letSeen = false, letLikes = 0, letShareSheet = false,
  devReload = false, wsPayloads = 0, testSite, noPace = false,
} = {}) {
  const site = siteOf(testSite);
  if (testSite) {
    const host = new URL(testSite).hostname.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    INSTAGRAM = new RegExp(`(^|\\.)instagram\\.com$|^${host}$`);
  }
  start = start || `${site.origin}/`;
  const stamp = new Date().toISOString().replace(/[:.]/g, '-');
  const dir = path.resolve(out || path.join(__dirname, 'out', stamp));
  const log = path.join(dir, 'events.jsonl');
  // The redaction's salt, in memory only (sanitize.js says why).
  newSalt();
  fs.mkdirSync(dir, { recursive: true });
  const stream = fs.createWriteStream(log, { flags: 'a' });
  let seq = 0;
  let closed = false;
  const emit = event => {
    // A tab still answering while the browser closes has nowhere to write.
    if (closed) return;
    event.seq = ++seq;
    event.t = new Date().toISOString();
    if (event.kind === 'req' || event.kind === 'api') Object.assign(event, signalOf(event));
    stream.write(jsonLine(clean(event)) + '\n');
  };

  // `launch` rather than a persistent context on purpose: the profile is a
  // temporary directory Playwright creates and removes in `browser.close()`,
  // so there is no profile of ours to delete afterwards -- and a persistent
  // one could not be, because Chrome kept running in the background after
  // its window closed and held the directory open.
  //
  // The signals are ours to handle: Playwright's own handlers kill the
  // browser and exit at once, which loses the lines not yet written and
  // skips the sweep.
  const { chromium } = playwright();
  const browser = await chromium.launch({
    channel: 'chrome',
    // A trial on loopback needs no window: it opens none unless asked to
    // show one. A recording of the real site is always a window, the owner's.
    headless: !!testSite && !process.env.SNOB_CAPTURE_SHOW,
    args: [testSite ? '--window-size=1600,1000' : '--start-maximized', '--disable-blink-features=AutomationControlled'],
    ignoreDefaultArgs: ['--enable-automation'],
    handleSIGINT: false, handleSIGTERM: false, handleSIGHUP: false,
  });
  const context = await browser.newContext({ viewport: null });
  // The first event says what the session was allowed to send.
  emit({
    kind: 'start', note: 'browser open; close its last tab, or type /quit, to stop recording', drive: !!drive,
    testSite: testSite || undefined,
    allowed: {
      beforeTakeover: drive ? 'everything: the window is the owner\'s' : undefined,
      playReports: describePlayReports(),
      letSeen: drive ? letSeen : undefined,
      letLikes: drive ? letLikes : undefined,
      letShareSheet: drive ? letShareSheet : undefined,
      devReload: drive ? devReload : undefined,
    },
  });

  const counts = { mark: 0, nav: 0, api: 0, doc: 0, media: 0, other: 0, user: 0, video: 0, console: 0, ws: 0, lost: 0 };
  if (drive) Object.assign(counts, { drive: 0, held: 0 });
  if (letLikes) counts.likes = 0;
  const status = () => Object.entries(counts).map(([k, n]) => `${k} ${n}`).join('  ');
  // The counts live in the terminal's title, not on its last line, which is
  // where marks are typed. At most four times a second: a page load is
  // hundreds of events.
  let titled = false;
  const tick = () => {
    if (!process.stderr.isTTY || titled) return;
    titled = true;
    setTimeout(() => {
      titled = false;
      process.stderr.write(`\x1b]0;recording  ${status()}\x07`);
    }, 250);
  };

  let stop;
  const stopped = new Promise(resolve => { stop = resolve; });

  // The same number on a request and on everything said about it later.
  const rids = new WeakMap();
  let lastRid = 0;
  const ridOf = request => {
    if (!rids.has(request)) rids.set(request, ++lastRid);
    return rids.get(request);
  };

  // The tab a request belongs to. A tab's first request leaves before the
  // tab is announced, and a navigation's before its frame exists, which is
  // why the network is listened to on the context and not tab by tab: the
  // document a link opens in a new tab would otherwise never be recorded.
  const pageOf = request => {
    try { return request.frame().page().url(); } catch { return null; }
  };

  const mark = (note, by) => {
    counts.mark++; tick();
    emit({ kind: 'mark', n: counts.mark, note, by, pages: context.pages().map(p => p.url()) });
    return counts.mark;
  };

  // A request the driver's interceptor paused, as written: its headers
  // (the Referer says the page it left from), the browser's id for it, and
  // its body when it goes to Instagram and is text, else only its size.
  const pausedEvent = (kind, request, extra) => {
    const event = { kind, method: request.method, url: request.url, type: request.type, from: request.from, ...extra };
    const friendly = Object.entries(request.headers || {}).find(([k]) => k.toLowerCase() === 'x-fb-friendly-name');
    if (friendly) event.friendly = friendly[1];
    if (request.networkId) event.networkId = request.networkId;
    learnHeaders(request.headers);
    event.requestHeaders = redactHeaders(request.headers);
    learnFields(request.url);
    if (request.buffer) {
      const post = request.buffer.length > MAX_BODY ? `<truncated:${request.buffer.length}>`
        : request.text !== null ? request.text : `<binary:${request.buffer.length}>`;
      learnFields(post);
      if (INSTAGRAM.test(hostOf(request.url))) event.postData = post;
      else event.postBytes = request.buffer.length;
    }
    return event;
  };

  let driver = null;
  if (drive) {
    const likes = letLikes ? new LikeGate(letLikes) : null;
    driver = new Driver({
      dir: drive, context, browserSession: await browser.newBrowserCDPSession(), site, letSeen, likes, letShareSheet,
      paced: !noPace, devReload, log,
      hooks: {
        emit: event => { counts.drive++; tick(); emit(event); },
        say: text => process.stderr.write(text),
        mark,
        stop: why => stop(why),
        // What the net stopped is recorded whole but for its secrets: its
        // shape is what the recording is for.
        held: (request, verdict) => {
          counts.held++; tick();
          emit(pausedEvent('held', request, { class: verdict.class, why: verdict.why, likeShaped: verdict.likeShaped || undefined }));
          if (verdict.likeShaped) {
            process.stderr.write(`  HELD a call that looks like a like but is not one the opening knows (${verdict.why}).\n` +
              '  If it was an unlike, that post or reel is still liked: take the like back by hand.\n');
          }
        },
        // Every like and unlike, let through or held, with its request.
        liked: (request, verdict) => {
          counts.likes++; tick();
          const l = verdict.like;
          emit(pausedEvent('like', request, {
            verdict: verdict.pass ? 'let' : 'held', dir: l.dir, via: l.via, name: l.name, doc: l.doc || undefined,
            media: l.media, liked: likes.liked, of: likes.most, why: verdict.why,
          }));
          process.stderr.write(`  ${verdict.pass ? 'let through' : 'HELD'}: ${verdict.why}\n`);
        },
        // A shared worker's request, which no other listener here hears.
        unseen: request => emit(pausedEvent('req', request, { via: 'browser' })),
      },
    });
    // Before the first page, so that every document and worker is made
    // under it.
    await driver.intercept();
  }
  if (before) await before(context);

  // A request with no answer, failure or end yet, and an answer whose
  // headers or body are still being read: what is left of either when the
  // recording ends is a `lost` event, so that nothing goes missing silently.
  const unanswered = new Map();
  const reading = new Map();
  const answered = request => unanswered.delete(ridOf(request));

  // When each request left, any host, so the real client's pacing can be
  // read back next to the answers. The post data is kept here as well as
  // on `api`: a beacon is never answered, so no `api` line follows it.
  context.on('request', request => {
    const method = request.method();
    const url = request.url();
    const event = { kind: 'req', rid: ridOf(request), method, url, type: request.resourceType(), page: pageOf(request) };
    // The headers the page set, which is all there is before the request
    // has left; the name is among them.
    const friendly = request.headers()['x-fb-friendly-name'];
    if (friendly) event.friendly = friendly;
    unanswered.set(event.rid, { method, url, type: event.type, page: event.page, friendly, left: Date.now() });
    learnFields(url);
    if (method !== 'GET') {
      const post = postOf(request);
      learnFields(post);
      if (INSTAGRAM.test(hostOf(url))) event.postData = post;
      else event.postBytes = (request.postDataBuffer() || []).length;
    }
    emit(event);
  });
  context.on('response', async response => {
    const request = response.request();
    const url = request.url();
    const type = request.resourceType();
    const method = request.method();
    const base = { rid: ridOf(request), method, url, status: response.status(), type, page: pageOf(request) };
    const left = (unanswered.get(base.rid) || {}).left || Date.now();
    answered(request);
    reading.set(base.rid, { method, url, type, page: base.page, status: base.status, left });
    // Known only once the answer has ended, so asked for after the body.
    const ms = () => {
      const timing = request.timing();
      return timing && timing.responseEnd > 0 ? Math.round(timing.responseEnd) : null;
    };
    try {
      const requestHeaders = await inTime(request.allHeaders(), 'the request\'s headers');
      const responseHeaders = await inTime(response.allHeaders(), 'the answer\'s headers');
      learnHeaders(requestHeaders);
      learnHeaders(responseHeaders);
      const headers = { requestHeaders: redactHeaders(requestHeaders), responseHeaders: redactHeaders(responseHeaders) };
      if (type === 'document' && INSTAGRAM.test(hostOf(url))) {
        counts.doc++; tick();
        const body = await bodyOf(response);
        emit({ kind: 'doc', ...base, ms: ms(), ...headers, postData: postOf(request), body });
      } else if (isApi(url, method, type)) {
        counts.api++; tick();
        const body = await bodyOf(response);
        emit({ kind: 'api', ...base, ms: ms(), ...headers, postData: postOf(request), body });
      } else if (isMedia(url, type)) {
        // Written as the answer begins, not when it ends: a video is
        // abandoned halfway more often than not, and its headers already
        // say what was asked for and how much of it there is.
        counts.media++; tick();
        emit({ kind: 'media', ...base, ...headers });
      } else {
        counts.other++; tick();
        let size = null;
        try { size = (await inTime(request.sizes(), 'its size')).responseBodySize; } catch { /* it did not finish */ }
        emit({ kind: 'other', ...base, ms: ms(), size });
      }
    } catch (e) {
      emit({ kind: 'error', rid: base.rid, url, message: String(e) });
    } finally {
      reading.delete(base.rid);
    }
  });
  context.on('requestfinished', answered);
  // A call that never got an answer -- blocked, aborted by the app, cut by
  // a navigation, held back by the net -- is as much a finding as one that
  // did.
  context.on('requestfailed', request => {
    answered(request);
    emit({
      kind: 'failed', rid: ridOf(request), method: request.method(), url: request.url(),
      type: request.resourceType(), page: pageOf(request),
      reason: (request.failure() || {}).errorText || '',
    });
  });

  async function wire(page) {
    page.on('console', msg => {
      counts.console++; tick();
      const loc = msg.location() || {};
      emit({ kind: 'console', level: msg.type(), text: msg.text().slice(0, 4000), source: loc.url || null, page: page.url() });
    });
    page.on('pageerror', err => {
      counts.console++; tick();
      emit({ kind: 'pageerror', message: String((err && err.stack) || err).slice(0, 4000), page: page.url() });
    });
    page.on('dialog', d => {
      emit({ kind: 'dialog', type: d.type(), message: d.message() });
      // Once the agent has the window, a page's alert or confirm is
      // answered no: the owner is not watching for it, and no is the answer
      // that changes nothing.
      if (driver && driver.armed) d.dismiss().catch(() => {});
    });
    page.on('websocket', ws => {
      counts.ws++; tick();
      emit({ kind: 'ws', ev: 'open', url: ws.url() });
      const s = { page, url: ws.url(), sent: 0, recv: 0 };
      sockets.set(ws, s);
      ws.on('framesent', f => { s.sent++; emit({ kind: 'ws', ev: 'sent', url: ws.url(), bytes: f.payload.length, ...frameHead(f.payload, wsPayloads) }); });
      ws.on('framereceived', f => { s.recv++; emit({ kind: 'ws', ev: 'recv', url: ws.url(), bytes: f.payload.length, ...frameHead(f.payload, wsPayloads) }); });
      ws.on('close', () => closeSocket(ws, 'closed'));
      ws.on('socketerror', e => emit({ kind: 'ws', ev: 'error', url: ws.url(), message: String(e) }));
    });
    page.on('close', () => endSockets(page, 'its tab closed'));
    page.on('framenavigated', frame => {
      if (frame !== page.mainFrame()) {
        wireFrame(frame);
        return;
      }
      counts.nav++; tick();
      emit({ kind: 'nav', url: frame.url() });
    });
    page.on('load', async () => {
      let title = '';
      try { title = await page.title(); } catch { /* the page went away */ }
      emit({ kind: 'load', url: page.url(), title });
    });
    const heard = e => {
      const during = driver && driver.during();
      if (e.kind === 'video') {
        counts.video++; tick();
        emit({ ...e, kind: 'video', page: page.url(), ...(during ? { during } : {}) });
        return;
      }
      counts.user++; tick();
      emit({ kind: 'user', page: page.url(), ...e, ...(during ? { during } : {}) });
    };
    // A frame in another process (an out-of-process iframe) is a target of
    // its own, which the tab's script does not reach; one in the tab's own
    // process is reached already and has no session of its own.
    const framed = new WeakMap();
    const wireFrame = async frame => {
      if (framed.has(frame)) return;
      framed.set(frame, null);
      let cdp;
      try { cdp = await context.newCDPSession(frame); } catch { return; }
      // Let go of it with its frame, or a page reloaded many times keeps a
      // session for every frame it ever had.
      if (frame.isDetached()) { cdp.detach().catch(() => {}); return; }
      framed.set(frame, cdp);
      try {
        await watchPerson(cdp, heard);
      } catch (e) {
        if (!frame.isDetached()) emit({ kind: 'error', message: `the person's actions are not recorded in a frame of this tab: ${e}` });
      }
    };
    page.on('framedetached', frame => {
      const cdp = framed.get(frame);
      if (cdp) cdp.detach().catch(() => {});
      framed.delete(frame);
    });
    try {
      const cdp = await context.newCDPSession(page);
      // The browser's own log: interventions, deprecations, blocked requests.
      cdp.on('Log.entryAdded', ({ entry }) => {
        counts.console++; tick();
        emit({ kind: 'log', source: entry.source, level: entry.level, text: (entry.text || '').slice(0, 4000), url: entry.url || null, page: page.url() });
      });
      // A new document ends the sockets of the one before it, and Playwright
      // says nothing of them.
      cdp.on('Page.frameNavigated', ({ frame }) => { if (!frame.parentId) endSockets(page, 'its page moved on to a new document'); });
      await cdp.send('Log.enable');
      await watchPerson(cdp, heard);
      for (const frame of page.frames()) if (frame !== page.mainFrame()) wireFrame(frame);
    } catch (e) {
      emit({ kind: 'error', message: `the browser log and the person's actions are not recorded on this tab: ${e}` });
    }
  }

  // Open websockets, each closed once: by its own close, or as its page
  // moves on, its tab closes or the recording ends.
  const sockets = new Map();
  const closeSocket = (ws, why) => {
    const s = sockets.get(ws);
    if (!s) return;
    sockets.delete(ws);
    emit({ kind: 'ws', ev: 'close', url: s.url, sent: s.sent, recv: s.recv, why });
  };
  const endSockets = (page, why) => {
    for (const [ws, s] of [...sockets]) if (!page || s.page === page) closeSocket(ws, why);
  };

  // The recording ends when the last tab is gone, whichever tab that is.
  const wired = new WeakMap();
  context.on('page', page => {
    // A tab the page opened has begun its first document by now, so its
    // first `nav` was never heard: this says a tab appeared, and where.
    emit({ kind: 'tab', url: page.url() });
    wired.set(page, wire(page));
    page.on('close', () => {
      if (context.pages().length === 0) stop('the last tab was closed');
    });
  });
  browser.on('disconnected', () => stop('the browser went away'));
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, () => stop(`stopped by ${signal}`));

  // Marks. Line by line and with no prompt of ours: the terminal's own line
  // editing is enough, and nothing is drawn over what is being typed.
  const typed = readline.createInterface({ input, terminal: false });
  typed.on('line', line => {
    const note = line.trim();
    if (note === '/quit') { stop('stopped from the terminal'); return; }
    const n = mark(note, driver ? 'owner' : undefined);
    process.stderr.write(`  mark ${n} written at event ${seq}  (${status()})\n`);
  });

  const page = await context.newPage();
  // The listeners first: a request that leaves before them is not recorded.
  await wired.get(page);
  process.stderr.write(
    `Recording to ${log}\n` +
    'The salt of its redaction hashes is kept in memory only and goes with this process.\n' +
    'Log in and browse in the window that opened. Here, type what you are about to do and press Enter\n' +
    'to mark it in the recording. Close the window, or type /quit, when done.\n');
  if (driver) {
    driver.start();
    process.stderr.write(
      `Drive mode: commands are read from ${path.resolve(drive)}. Until the agent sends takeover, the window\n` +
      'is yours and nothing is held back or paced; from then until the end, the read-only net is armed.\n' +
      (devReload ? `${DEV_RELOAD_BANNER}\n` : ''));
  }
  try {
    await page.goto(start);
  } catch (e) {
    emit({ kind: 'error', message: `could not open ${start}: ${e}` });
    process.stderr.write(`Could not open ${start}; type the address in the window.\n`);
  }

  const why = await stopped;
  typed.close();
  if (driver) driver.close();
  const now = Date.now();
  for (const [rid, s] of unanswered) {
    counts.lost++;
    emit({ kind: 'lost', rid, ...s, left: new Date(s.left).toISOString(), waited: now - s.left, stage: 'never answered' });
  }
  for (const [rid, s] of reading) {
    counts.lost++;
    emit({ kind: 'lost', rid, ...s, left: new Date(s.left).toISOString(), waited: now - s.left, stage: 'answered, but its answer was still being read' });
  }
  endSockets(null, 'still open when the recording ended');
  emit({ kind: 'end', why, counts });
  // Closing the browser is what removes its temporary profile, session and
  // all. Playwright kills the process tree if it does not go on its own.
  await browser.close().catch(() => {});
  closed = true;
  await new Promise(resolve => stream.end(resolve));
  const asWritten = late();
  const swept = sweep(log);
  process.stderr.write(
    `\nDone (${why}): ${status()} -> ${log}\n` +
    `Secrets taken out by value: ${asWritten} strings as they were written, ${swept} lines in the sweep afterwards.\n` +
    'The browser and its profile are gone. Delete out/ once the findings are written down.\n');
  return { log, counts };
}

const USAGE = `usage: node tools/capture/record.js [address] [options]
  --drive <dir>         also run the commands drive.js leaves in <dir>; the window is yours until the
                        agent sends takeover, and from then to the end the read-only net is armed
  --let-seen            with --drive: let a story be marked as seen after the takeover
  --let-likes <n>       with --drive: after the takeover, let at most <n> likes of a media (1 to 20) and
                        the unlike of each through, and let the agent press a heart and double-click a video
  --let-share-sheet     with --drive: let the agent open a share sheet (nothing in it is sent)
  --dev-reload          with --drive: from the takeover on, read clicks.js and the page side of driving.js
                        again before each drive command (never net.js); a version that does not load is not
                        taken. A guard against mistakes, not against an edit meant to get past the net
  --ws-payloads <n>     keep the first <n> bytes of each websocket frame
  --test-site <origin>  a page on loopback stands in for www.instagram.com (trying the tool)
  --no-pace             with --test-site only: the agent's acts are not paced
  --out <dir>           with --test-site only: write events.jsonl into <dir>
Type a line and Enter here to mark the recording; /quit, Ctrl+C or closing the window ends it.
How an agent drives: node tools/capture/drive.js --help`;

function loopback(origin) {
  try {
    const url = new URL(origin);
    return /^https?:$/.test(url.protocol) && ['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname) && url.pathname === '/';
  } catch {
    return false;
  }
}

// The options, refused when they do not hold together; null for help.
function parseArgs(argv) {
  const o = {};
  const value = (i, flag) => {
    if (i >= argv.length || argv[i].startsWith('--')) throw new Error(`${flag} takes a value`);
    return argv[i];
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '-h' || a === '--help') return null;
    if (a === '--drive') o.drive = value(++i, a);
    else if (a === '--let-seen') o.letSeen = true;
    else if (a === '--let-likes') o.letLikes = Number(value(++i, a));
    else if (a === '--let-share-sheet') o.letShareSheet = true;
    else if (a === '--dev-reload') o.devReload = true;
    else if (a === '--ws-payloads') o.wsPayloads = Number(value(++i, a));
    else if (a === '--test-site') o.testSite = value(++i, a);
    else if (a === '--no-pace') o.noPace = true;
    else if (a === '--out') o.out = value(++i, a);
    else if (a.startsWith('-')) throw new Error(`unknown option ${a}`);
    else if (o.start) throw new Error('one address at most');
    else o.start = a;
  }
  if (o.wsPayloads !== undefined && !(Number.isInteger(o.wsPayloads) && o.wsPayloads > 0 && o.wsPayloads <= 65536)) {
    throw new Error('--ws-payloads takes 1 to 65536 bytes');
  }
  if (o.letSeen && !o.drive) throw new Error('--let-seen goes with --drive');
  if (o.letLikes !== undefined && !(Number.isInteger(o.letLikes) && o.letLikes >= 1 && o.letLikes <= 20)) {
    throw new Error('--let-likes takes 1 to 20 likes');
  }
  if (o.letLikes && !o.drive) throw new Error('--let-likes goes with --drive');
  if (o.letShareSheet && !o.drive) throw new Error('--let-share-sheet goes with --drive');
  if (o.devReload && !o.drive) throw new Error('--dev-reload goes with --drive');
  if (o.testSite && !loopback(o.testSite)) throw new Error('--test-site takes a loopback origin, such as http://127.0.0.1:8765');
  if (o.noPace && !o.testSite) throw new Error('--no-pace goes with --test-site only');
  // A real recording stays under out/, which git ignores.
  if (o.out && !o.testSite) throw new Error('--out goes with --test-site only');
  if (o.testSite && o.start && new URL(o.start, o.testSite).origin !== new URL(o.testSite).origin) {
    throw new Error('under --test-site the first address is on the test site');
  }
  if (o.testSite) o.testSite = new URL(o.testSite).origin;
  return o;
}

module.exports = { record, isApi, isMedia, clean, learnFields, learnHeaders, parseArgs, redactHeaders, USER_SCRIPT };

if (require.main === module) {
  let options;
  try {
    options = parseArgs(process.argv.slice(2));
  } catch (e) {
    console.error(`${e.message}\n${USAGE}`);
    process.exit(2);
  }
  if (!options) {
    console.error(USAGE);
    process.exit(0);
  }
  record(options).then(() => process.exit(0), e => {
    console.error(e && e.stack || e);
    process.exit(1);
  });
}
