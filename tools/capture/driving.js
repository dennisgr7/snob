// What record.js does with the commands drive.js leaves in the drive
// directory: one at a time, in the order they were left, each answered.
//
// The channel is files: drive.js writes `inbox/<name>.json` whole (a
// temporary name, then a rename), the recorder takes the oldest, deletes
// it, runs it and leaves `outbox/<name>.json` the same way. Commands left
// before the recorder started are deleted unread, so a stale command never
// runs. `recorder.json` says a recorder is listening, and which.
//
// **Until `takeover` the recorder is the owner's**: only `look`, `probe`,
// `shot` and `mark` run, nothing is held back and nothing is paced. From
// the takeover to the end of the recording (nothing disarms it) every
// request passes net.js's `decide` (on the browser target: every tab,
// frame, popup and worker, shared and service workers included, and a page
// being left),
// every click and double click clicks.js's `judgePoint` with every control
// that holds the point and, on a video, what lies over it there (a hover and
// a wheel with the element alone), Enter and Space clicks.js's `judgeKey` by
// what they would press, no act runs on a page whose own path is refused but
// goto and back, and the agent keeps a human pace that the caller cannot
// shorten: between two acts at least 1.5 to 4 s, a pointer that travels to
// its target, keys typed one at a time, wheel notches a little apart. **A
// typed key, Enter and Space go only where they were judged to go**: while
// they are sent, one that reaches any other element is stopped in its own
// dispatch (pageSide `guard`). A double click exists only under --let-likes,
// and only on a video or a picture. Every command is answered within a
// bound, and `quit` runs even while one is still going; an act's answer says
// what the net did with a like it sent. A look's entries, with each
// refusal's reason, are kept in its `drive` event, and so is a probe's
// reading of the markup.
//
// **Under --dev-reload** (`Rules`) the page side below and clicks.js are read
// from disk again before each command, **from the takeover on**: before it
// nothing is held back, so what runs then is what the recorder started with.
// A version that does not load, or whose clicks.js lets a `FLOOR` case
// through, is not taken, and the answer says so. Of driving.js only the
// page side's text is taken, and it runs in the page alone; clicks.js runs in
// a context of its own. The interceptor, `decide` and the LikeGate are this
// module's and net.js's as the process started: nothing reloaded is handed
// them. This guards against a mistake, not against an edit meant to get past
// it.
//
// **What the agent reads is read where the page cannot see it**: every look
// and every check runs in an isolated world of the page, as record.js's own
// listeners do, and every act is the browser's own input (a trusted event).
'use strict';

const fs = require('fs');
const path = require('path');
const vm = require('vm');
const crypto = require('crypto');
const { decide, refusedPath, siteOf, describeNet } = require('./net');

const WORLD = 'snob-drive';
const MOST_ENTRIES = 80;
const MOST_SCROLL = 4000;
const MOST_WAIT = 60000;
const MOST_TYPED = 60;
const MOST_NOTCHES = 10;
const NOTCH = 100;
const ACTS = new Set(['click', 'dblclick', 'hover', 'wheel', 'scroll', 'press', 'type', 'goto', 'back']);
const BEFORE_TAKEOVER = new Set(['look', 'probe', 'shot', 'mark', 'takeover']);
const OPS = new Set([...ACTS, ...BEFORE_TAKEOVER, 'wait', 'quit']);
const KEYS = new Set(['Escape', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'PageUp', 'PageDown', 'Home', 'End', 'Enter', 'Space']);

const DEV_RELOAD_BANNER =
  '    !!! DEV RELOAD (--dev-reload): from the takeover on, before each drive command, clicks.js and the page\n' +
  '    !!! side of driving.js are read again from disk; a version that does not load, or lets a floor case\n' +
  '    !!! through, is not taken. The network net (net.js: decide, the likes gate, the interceptor) is never\n' +
  '    !!! read again. This guards against a mistake in an edit, not against an edit meant to get past it.';

const between = (lo, hi) => lo + Math.random() * (hi - lo);
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

// Runs in the isolated world, serialized: it may name nothing outside itself.
function pageSide(op, arg) {
  const D = globalThis.__snobDrive || (globalThis.__snobDrive = { list: [], gen: 0 });
  const VW = innerWidth;
  const VH = innerHeight;
  const norm = s => String(s || '').replace(/\s+/g, ' ').trim();
  const cut = (s, n = 80) => (s.length > n ? `${s.slice(0, n - 1)}…` : s);
  const CONTROL = 'a[href],button,[role=button],[role=link],[role=tab],[role=menuitem],[role=menuitemradio],' +
    '[role=menuitemcheckbox],[role=option],[role=checkbox],[role=switch],[role=radio],input:not([type=hidden]),' +
    'textarea,select,[role=textbox],[role=searchbox],[role=combobox],[contenteditable]:not([contenteditable="false" i]),' +
    '[role=slider],[role=progressbar]';
  // A field: what is typed in it is the owner's, never read as its name.
  const editable = el => el.isContentEditable || el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT';
  const HEADING = 'h1,h2,h3,h4,h5,h6,[role=heading]';
  const roleOf = el => {
    const role = el.getAttribute('role');
    if (role) return role;
    const tag = el.tagName;
    if (tag === 'A') return 'link';
    if (tag === 'BUTTON') return 'button';
    if (tag === 'VIDEO') return 'video';
    if (tag === 'INPUT') {
      const type = (el.getAttribute('type') || 'text').toLowerCase();
      if (type === 'search') return 'searchbox';
      if (type === 'range') return 'slider';
      if (type === 'checkbox' || type === 'radio') return type;
      if (['button', 'submit', 'reset', 'image'].includes(type)) return 'button';
      return 'textbox';
    }
    if (tag === 'TEXTAREA' || el.isContentEditable) return 'textbox';
    if (tag === 'SELECT') return 'select';
    if (/^H[1-6]$/.test(tag)) return 'heading';
    if (tag === 'IMG') return 'img';
    return 'text';
  };
  // A phrase said twice or more in a row, as an icon's label beside its own
  // <title> is ("Me gusta Me gusta"), said once.
  const once = s => {
    const w = s.split(' ');
    for (let k = 1; k <= w.length / 2; k++) {
      if (w.length % k) continue;
      const unit = w.slice(0, k).join(' ').toLowerCase();
      let same = true;
      for (let i = k; i < w.length && same; i += k) same = w.slice(i, i + k).join(' ').toLowerCase() === unit;
      if (same) return w.slice(0, k).join(' ');
    }
    return s;
  };
  // Phrases, each said once and once only, whatever their case.
  const uniq = list => {
    const seen = new Set();
    const out = [];
    for (const s of list.map(x => once(norm(x)))) {
      const k = s.toLowerCase();
      if (!s || seen.has(k)) continue;
      seen.add(k);
      out.push(s);
    }
    return out;
  };
  // The labels inside a control: an icon's aria-label and its <title> are
  // one label, said once.
  const within = el => uniq([...el.querySelectorAll('[aria-label],img[alt],[title]')]
    .map(x => x.getAttribute('aria-label') || x.getAttribute('alt') || x.getAttribute('title'))
    .concat([...el.querySelectorAll('svg title')].map(x => x.textContent)));
  const isButtonInput = el => el.tagName === 'INPUT' && ['button', 'submit', 'reset'].includes((el.type || '').toLowerCase());
  // A control's name from itself, not from the labels inside it.
  const ownName = el => {
    const by = el.getAttribute('aria-labelledby');
    if (by) {
      const said = norm(by.split(/\s+/).map(id => document.getElementById(id)).filter(Boolean)
        .map(x => x.innerText || x.textContent).join(' '));
      if (said) return once(said);
    }
    const label = norm(el.getAttribute('aria-label'));
    if (label) return once(label);
    if (isButtonInput(el)) return norm(el.value);
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {
      return norm(el.placeholder || el.title || (el.labels && el.labels[0] && el.labels[0].innerText));
    }
    if (el.tagName === 'IMG') return norm(el.alt);
    if (el.isContentEditable) return norm(el.getAttribute('aria-placeholder') || el.title);
    return once(norm(el.innerText));
  };
  const nameOf = el => ownName(el) || uniq([...within(el), el.getAttribute('title')]).join(' ');
  // Every phrase that names a control, each once: the rules match a part,
  // never two labels run together.
  const wordsOf = el => uniq([ownName(el), el.getAttribute('aria-label'), el.getAttribute('title'),
    el.isContentEditable ? '' : el.innerText, isButtonInput(el) ? el.value : '', ...within(el)]).join(' | ').slice(0, 2000);
  const isSearch = el => {
    if (!el || el.tagName !== 'INPUT') return false;
    const type = (el.getAttribute('type') || 'text').toLowerCase();
    if (type !== 'text' && type !== 'search') return false;
    if (type === 'search' || el.getAttribute('role') === 'searchbox') return true;
    const said = [el.getAttribute('aria-label'), el.placeholder, el.name, el.id].join(' ');
    return /search|buscar|busca|b[uú]squeda/i.test(said);
  };
  const realLink = el => el.tagName === 'A' && el.hasAttribute('href') &&
    (!el.getAttribute('role') || el.getAttribute('role') === 'link') &&
    !/^\s*(#|javascript:)/i.test(el.getAttribute('href'));
  const submitsText = el => {
    const form = el.closest('form');
    if (!form || roleOf(el) !== 'button') return false;
    return [...form.querySelectorAll('textarea,input,[contenteditable]:not([contenteditable="false" i])')]
      .some(x => x.tagName === 'TEXTAREA' || x.isContentEditable ||
        (['text', 'email', 'url', 'tel', ''].includes((x.getAttribute('type') || '').toLowerCase()) && !isSearch(x)));
  };
  // The largest labeled icon of a control, in px: a media's heart is 24, a
  // comment's 12. A control labeled itself, with an unlabeled icon, is
  // measured by its largest icon.
  const iconOf = el => {
    const pick = sel => (el.matches(sel) ? [el] : [...el.querySelectorAll(sel)]);
    let icons = pick('svg[aria-label],img[alt]');
    if (!icons.length) icons = pick('svg,img');
    return Math.round(icons.reduce((most, i) => {
      const r = i.getBoundingClientRect();
      return Math.max(most, r.width, r.height);
    }, 0));
  };
  const dialogOf = el => el.closest('[role=dialog],[aria-modal=true],dialog');
  // A post or a reel opened over the page is a dialog that shows a video or
  // a large picture; a menu or a share sheet is one that does not.
  const mediaModal = d => [...d.querySelectorAll('video,img')].some(m => {
    const r = m.getBoundingClientRect();
    return r.width > 200 && r.height > 200;
  });
  const inSheet = el => { const d = dialogOf(el); return !!d && !mediaModal(d); };
  const area = r => Math.max(0, r.width) * Math.max(0, r.height);
  // A control beside a video, as a player's sound button is: an ancestor up
  // to ten levels up, inside the same dialog if any, holds a <video>, or its
  // box lies on or within NEAR px of a video's in the same dialog (the
  // reels page lays its sound button over the video's corner, in a layer of
  // its own a dozen levels from the video).
  const NEAR = 48;
  const nearVideo = el => {
    if (el.closest('[role=menu],[role=listbox]') || inSheet(el)) return false;
    const d = dialogOf(el);
    for (let a = el, i = 0; a && i <= 10; a = a.parentElement, i++) {
      if (a.querySelector('video')) return true;
      if (a === d) break;
    }
    const r = el.getBoundingClientRect();
    return [...document.querySelectorAll('video')].some(v => {
      if (dialogOf(v) !== d) return false;
      const b = v.getBoundingClientRect();
      return area(b) > 0 && r.right > b.left - NEAR && r.left < b.right + NEAR && r.bottom > b.top - NEAR && r.top < b.bottom + NEAR;
    });
  };
  // An unnamed control laid over a video, as a player's click layer is,
  // whether it holds the video or sits beside it: it covers at least 80% of
  // the video and is not much larger.
  const covers = (c, v) => {
    const a = c.getBoundingClientRect();
    const b = v.getBoundingClientRect();
    const w = Math.min(a.right, b.right) - Math.max(a.left, b.left);
    const h = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
    return area(b) > 0 && w > 0 && h > 0 && w * h >= 0.8 * area(b) && area(a) <= 2 * area(b);
  };
  const coversVideo = el => !nameOf(el) && [...document.querySelectorAll('video')].some(v => covers(el, v));
  // A control's words but for those of the controls inside it: a comment
  // row is judged by its author and text, not by the heart on it, which is
  // judged itself when the point is on it.
  const ownWords = el => {
    const nested = [...el.querySelectorAll(CONTROL)].filter(c => c !== el);
    if (!nested.length || el.isContentEditable) return wordsOf(el);
    const outside = x => !nested.some(c => c.contains(x));
    const texts = [];
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let t = walker.nextNode(); t; t = walker.nextNode()) if (outside(t)) texts.push(t.nodeValue);
    const labels = [...el.querySelectorAll('[aria-label],img[alt],[title]')].filter(outside)
      .map(x => x.getAttribute('aria-label') || x.getAttribute('alt') || x.getAttribute('title'))
      .concat([...el.querySelectorAll('svg title')].filter(outside).map(x => x.textContent));
    return uniq([el.getAttribute('aria-label'), el.getAttribute('title'), texts.join(' '), ...labels]).join(' | ').slice(0, 2000);
  };
  const describe = (el, around = false) => {
    const role = roleOf(el);
    return {
      role, name: cut(role === 'video' ? videoName(el) : nameOf(el)),
      words: role === 'video' ? '' : around ? ownWords(el) : wordsOf(el),
      href: realLink(el) ? el.href : null,
      isLink: realLink(el), submitsText: submitsText(el),
      icon: iconOf(el), inDialog: inSheet(el), inTabs: !!el.closest('[role=tablist],[role=menu]'), nearVideo: nearVideo(el),
      wrapsMedia: el.tagName !== 'VIDEO' && (!!el.querySelector('video') || coversVideo(el)),
    };
  };
  const secs = x => (Number.isFinite(x) ? x.toFixed(1) : '?');
  const undrawn = v => {
    const cs = getComputedStyle(v);
    return Number(cs.opacity) === 0 || cs.visibility === 'hidden';
  };
  const videoName = v => `video ${secs(v.currentTime)} of ${secs(v.duration)} s, ${v.paused ? 'paused' : 'playing'}` +
    `${v.muted ? ', muted' : ''}${v.loop ? ', loops' : ''}${undrawn(v) ? ', not drawn' : ''}`;
  const inView = r => r.width >= 2 && r.height >= 2 && r.bottom > 0 && r.right > 0 && r.top < VH && r.left < VW;
  // The element itself or something inside it is what the point would
  // hit; an ancestor hit there is a clipped or covered element's backdrop.
  const holds = (el, hit) => !!hit && (el === hit || el.contains(hit));
  const ownText = e => norm([...e.childNodes].filter(n => n.nodeType === 3).map(n => n.nodeValue).join(' '));
  // What lies over a video at a point, top first, down to the video or to
  // what holds it: each control there, with all its words as a click on it
  // alone would be judged, and each block of text. A layer that is neither is
  // left out: it is the player's.
  const overOf = (v, x, y) => {
    const out = [];
    const seen = new Set();
    for (const e of document.elementsFromPoint(x, y)) {
      if (e === v || e.contains(v)) break;
      const c = e.closest(CONTROL);
      if (c && !c.contains(v)) {
        if (!seen.has(c)) { seen.add(c); out.push(describe(c)); }
        continue;
      }
      const text = ownText(e);
      if (text) out.push({ text: true, role: 'text', name: cut(text, 40), words: text.slice(0, 2000) });
    }
    return out;
  };
  // What over a video takes a click itself, whatever the video's own layers
  // do: a frame, a label (it presses its control) or a dialog the video is
  // not in. Null when nothing of that kind is at the point.
  const takesTheClick = (v, hit) => {
    if (!hit) return { role: 'nothing', name: '' };
    if (hit.tagName === 'IFRAME' || hit.tagName === 'FRAME') return { role: 'frame', name: cut(norm(hit.title || hit.name), 40) };
    const label = hit.closest('label');
    if (label && !label.contains(v)) return { role: 'label', name: cut(norm(label.innerText), 40) };
    const d = dialogOf(hit);
    if (d && !d.contains(v)) {
      const heading = d.querySelector(HEADING);
      return { role: 'dialog', name: cut(norm(d.getAttribute('aria-label')) || (heading ? norm(heading.innerText) : ''), 40) };
    }
    return null;
  };
  const centerOf = r => ({
    x: Math.min(Math.max(r.left + r.width / 2, 1), VW - 2),
    y: Math.min(Math.max(r.top + r.height / 2, 1), VH - 2),
  });
  const shown = el => {
    const r = el.getBoundingClientRect();
    if (!inView(r)) return null;
    if (Number(getComputedStyle(el).opacity) === 0) return null;
    const c = centerOf(r);
    return holds(el, document.elementFromPoint(c.x, c.y)) ? r : null;
  };
  const topDialog = () => {
    const all = [...document.querySelectorAll('[role=dialog],[aria-modal=true],dialog[open]')];
    for (let i = all.length - 1; i >= 0; i--) {
      const r = all[i].getBoundingClientRect();
      if (!inView(r)) continue;
      const c = centerOf(r);
      if (holds(all[i], document.elementFromPoint(c.x, c.y))) return all[i];
    }
    return null;
  };
  const scroller = root => {
    let best = null;
    for (const el of root.querySelectorAll('*')) {
      if (el.scrollHeight <= el.clientHeight + 4) continue;
      const overflow = getComputedStyle(el).overflowY;
      if (overflow !== 'auto' && overflow !== 'scroll') continue;
      const r = el.getBoundingClientRect();
      if (!inView(r)) continue;
      if (!best || r.width * r.height > best.r.width * best.r.height) best = { el, r };
    }
    return best;
  };
  const dialogState = () => {
    const d = topDialog();
    if (!d) return null;
    const heading = d.querySelector(HEADING);
    const s = scroller(d);
    return {
      name: cut(norm(d.getAttribute('aria-label')) || (heading ? norm(heading.innerText) : '') || 'unnamed', 60),
      scroll: s ? { y: Math.round(s.el.scrollTop), height: s.el.scrollHeight, view: s.el.clientHeight } : null,
    };
  };
  const state = () => {
    const focus = document.activeElement && document.activeElement !== document.body ? document.activeElement : null;
    const se = document.scrollingElement || document.documentElement;
    const around = focus && dialogOf(focus);
    return {
      url: location.href, title: document.title, vw: VW, vh: VH, visible: document.visibilityState === 'visible',
      scroll: { y: Math.round(se.scrollTop), height: se.scrollHeight, view: se.clientHeight },
      dialog: dialogState(),
      strayed: D.strayed || null,
      focus: focus ? {
        role: roleOf(focus), name: cut(nameOf(focus), 40), search: isSearch(focus),
        dialogWords: around ? wordsOf(around).slice(0, 400) : '',
      } : null,
    };
  };

  if (op === 'state') return state();

  if (op === 'look') {
    const MOST = arg.most;
    const picked = [];
    const taken = new Set();
    // Every video in view, whatever layers cover it: an act on one goes to
    // a point of it and is judged by what lies over it there.
    for (const v of document.querySelectorAll('video')) {
      const r = v.getBoundingClientRect();
      if (inView(r)) picked.push({ el: v, r, text: false });
    }
    for (const el of document.querySelectorAll(`${CONTROL},${HEADING},img[alt]:not([alt=""])`)) {
      const role = roleOf(el);
      if (role === 'img' && el.closest(CONTROL)) continue;
      const r = shown(el);
      if (!r) continue;
      const outer = el.parentElement && el.parentElement.closest(CONTROL);
      if (outer && taken.has(outer) && nameOf(outer) === nameOf(el)) continue;
      taken.add(el);
      picked.push({ el, r, text: false });
    }
    const texts = [];
    const said = new Set();
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    const blocks = new Set();
    for (let t = walker.nextNode(); t; t = walker.nextNode()) {
      if (!t.nodeValue.trim()) continue;
      let b = t.parentElement;
      if (!b || b.closest(`${CONTROL},${HEADING},script,style,noscript,template`)) continue;
      while (b.parentElement && b.parentElement !== document.body && getComputedStyle(b).display === 'inline') b = b.parentElement;
      if (blocks.has(b)) continue;
      blocks.add(b);
      const r = shown(b);
      if (!r) continue;
      const text = norm(b.innerText);
      if (text.length < 2 || said.has(text)) continue;
      said.add(text);
      texts.push({ el: b, r, text: true });
    }
    const all = picked.slice(0, MOST).concat(texts.slice(0, Math.max(0, MOST - picked.length)));
    const more = picked.length + texts.length - all.length;
    all.sort((a, b) => Math.round(a.r.top / 12) - Math.round(b.r.top / 12) || a.r.left - b.r.left);
    const dialog = topDialog();
    D.list = all.map(e => e.el);
    D.gen += 1;
    const entries = all.map((e, i) => {
      const d = describe(e.el);
      const level = /^H([1-6])$/.exec(e.el.tagName) || [null, e.el.getAttribute('aria-level')];
      return {
        n: i + 1, role: e.text ? 'text' : d.role, level: d.role === 'heading' ? level[1] : null,
        name: e.text ? cut(norm(e.el.innerText)) : d.name, href: d.href, isLink: d.isLink, words: d.words,
        submitsText: d.submitsText, search: isSearch(e.el),
        icon: d.icon, inDialog: d.inDialog, inTabs: d.inTabs, nearVideo: d.nearVideo, wrapsMedia: d.wrapsMedia,
        selected: e.el.getAttribute('aria-selected') === 'true' || !!e.el.getAttribute('aria-current') ||
          e.el.getAttribute('aria-pressed') === 'true',
        inTopDialog: !!dialog && dialog.contains(e.el),
      };
    });
    return { gen: D.gen, state: state(), entries, more };
  }

  if (op === 'point') {
    const el = D.list[arg.n - 1];
    if (D.gen !== arg.gen || !el) return { stale: `${arg.n} is not in the latest look` };
    if (!el.isConnected) return { stale: `${arg.n} is no longer on the page` };
    const r = el.getBoundingClientRect();
    if (!inView(r)) return { stale: `${arg.n} is out of view` };
    let x = arg.x;
    let y = arg.y;
    const left = Math.max(r.left, 1);
    const right = Math.min(r.right, VW - 2);
    const top = Math.max(r.top, 1);
    const bottom = Math.min(r.bottom, VH - 2);
    const video = el.tagName === 'VIDEO';
    const clampX = v => Math.min(Math.max(v, left), right);
    const clampY = v => Math.min(Math.max(v, top), bottom);
    if (x === undefined && arg.fx !== undefined) {
      // A point at a fraction of the box, as on a seek bar, a little off.
      x = clampX(r.left + r.width * arg.fx + (Math.random() - 0.5) * Math.min(4, r.width * 0.02));
      y = clampY(r.top + r.height * arg.fy + (Math.random() - 0.5) * Math.min(2, r.height * 0.1));
    } else if (x === undefined && video) {
      // A video at its center, a few pixels off.
      const c = centerOf(r);
      x = clampX(c.x + (Math.random() - 0.5) * Math.min(12, r.width * 0.04));
      y = clampY(c.y + (Math.random() - 0.5) * Math.min(12, r.height * 0.04));
    } else if (x === undefined) {
      x = left + (right - left) * (0.5 + (Math.random() - 0.5) * 0.4);
      y = top + (bottom - top) * (0.5 + (Math.random() - 0.5) * 0.4);
      if (!holds(el, document.elementFromPoint(x, y))) ({ x, y } = centerOf(r));
    }
    const hit = document.elementFromPoint(x, y);
    if (!video && !holds(el, hit)) return { covered: hit ? describe(hit) : { role: 'nothing', name: '' } };
    if (video && !holds(el, hit)) {
      const taker = takesTheClick(el, hit);
      if (taker) return { covered: taker, overVideo: true };
    }
    const chain = [describe(el)];
    for (let c = (hit || el).closest(CONTROL); c; c = c.parentElement && c.parentElement.closest(CONTROL)) {
      // Each control inside one of these that holds the point is in the
      // chain itself, so each is judged by its own words; over a video, the
      // control the point is on is judged by all of its words, as a click
      // on it alone would be.
      if (c !== el) chain.push(describe(c, !video || c.contains(el)));
    }
    const dialog = dialogOf(el);
    return {
      x, y, target: chain[0], chain, over: video ? overOf(el, x, y) : undefined, search: isSearch(el), url: location.href,
      dialogWords: dialog ? wordsOf(dialog).slice(0, 400) : '',
    };
  }

  // What has the focus, as clicks.js's `judgeKey` reads it: the page, a
  // frame, a video, text a script focused (out of Tab's reach, as the reels
  // page's caption is), or a control with the controls around it. A field is
  // a control whatever its markup, and so is anything Tab reaches, judged as
  // a click on it (role `focusable`).
  const focusInfo = () => {
    const a = document.activeElement;
    if (!a || a === document.body || a === document.documentElement) return { kind: 'page' };
    if (a.tagName === 'IFRAME' || a.tagName === 'FRAME') return { kind: 'frame', name: cut(norm(a.title || a.name), 40) };
    if (a.tagName === 'VIDEO') return { kind: 'video', target: describe(a) };
    const c = editable(a) ? a : a.closest(CONTROL) || (a.tabIndex >= 0 ? a : null);
    if (!c) return { kind: 'text', name: cut(norm(a.innerText), 40), words: ownWords(a) };
    // Focused inside a control, a key reaches that control's own handler,
    // judged by its own words and not by the controls beside the focus.
    const own = describe(c, c !== a);
    const chain = [own.role === 'text' ? { ...own, role: 'focusable' } : own];
    for (let p = c.parentElement && c.parentElement.closest(CONTROL); p; p = p.parentElement && p.parentElement.closest(CONTROL)) {
      chain.push(describe(p, true));
    }
    const d = dialogOf(c);
    return { kind: 'control', target: chain[0], chain, search: isSearch(c), dialogWords: d ? wordsOf(d).slice(0, 400) : '' };
  };
  if (op === 'focus') return focusInfo();

  // From here to `unguard`, keys go to the element that has the focus now,
  // the one whose `focus` this answers with: a key that reaches anything
  // else does nothing there, being stopped in the same dispatch that would
  // deliver it, so the page cannot move the focus between a check and a key.
  if (op === 'guard') {
    const at = document.activeElement || document.body;
    const focus = focusInfo();
    if (arg.want === 'search' && !isSearch(at)) return { refused: true, focus };
    D.guarded = at;
    D.strayed = null;
    if (!D.listening) {
      D.listening = true;
      const stop = ev => {
        if (!D.guarded || !ev.isTrusted) return;
        const to = ev.target;
        if (to === D.guarded && (document.activeElement || document.body) === D.guarded) return;
        ev.preventDefault();
        ev.stopImmediatePropagation();
        if (!D.strayed) D.strayed = describe(to && to.nodeType === 1 ? to : document.body);
      };
      for (const type of ['keydown', 'keypress', 'keyup', 'beforeinput', 'input']) addEventListener(type, stop, true);
    }
    return { ok: true, focus };
  }
  if (op === 'unguard') {
    const strayed = D.strayed || null;
    D.guarded = null;
    D.strayed = null;
    return { strayed };
  }

  if (op === 'dialogPoint') {
    const d = topDialog();
    if (!d) return null;
    const s = scroller(d);
    const r = s ? s.r : d.getBoundingClientRect();
    const c = centerOf(r);
    return { x: c.x + (Math.random() - 0.5) * r.width * 0.3, y: c.y + (Math.random() - 0.5) * r.height * 0.3 };
  }

  // The markup around an entry, or around every video in view, read and
  // nothing more: the element and up to ten of its ancestors, then what
  // lies at its center from the top down (elementsFromPoint).
  if (op === 'probe') {
    // An svg's own <title>, or that of the one svg an element holds.
    const svgTitle = e => {
      const svgs = e.tagName.toLowerCase() === 'svg' ? [e] : [...e.querySelectorAll('svg')];
      const t = svgs.length === 1 ? svgs[0].querySelector(':scope > title') : null;
      return t ? cut(norm(t.textContent), 40) : undefined;
    };
    const read = e => {
      const r = e.getBoundingClientRect();
      const cs = getComputedStyle(e);
      const attr = n => { const v = e.getAttribute(n); return v === null ? undefined : cut(norm(v), 40); };
      return {
        tag: e.tagName.toLowerCase(), role: attr('role'), label: attr('aria-label'), title: attr('title'),
        svgTitle: svgTitle(e), tabindex: attr('tabindex'),
        box: [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)],
        pe: cs.pointerEvents, video: e.tagName === 'VIDEO' ? 'is' : e.querySelector('video') ? 'holds' : undefined,
        children: e.children.length,
        // What is typed in a field is the owner's: that it is one is said instead.
        editable: editable(e) || undefined, text: editable(e) ? undefined : cut(ownText(e), 40) || undefined,
      };
    };
    const around = e => {
      const up = [];
      for (let a = e, i = 0; a && a !== document.documentElement && i <= 10; a = a.parentElement, i++) up.push(read(a));
      const c = centerOf(e.getBoundingClientRect());
      return { up, at: { x: Math.round(c.x), y: Math.round(c.y), hits: document.elementsFromPoint(c.x, c.y).slice(0, 25).map(read) } };
    };
    if (arg.videos) {
      return { videos: [...document.querySelectorAll('video')].filter(v => inView(v.getBoundingClientRect())).map(around) };
    }
    const el = D.list[arg.n - 1];
    if (D.gen !== arg.gen || !el) return { stale: `${arg.n} is not in the latest look` };
    if (!el.isConnected) return { stale: `${arg.n} is no longer on the page` };
    return { entry: around(el) };
  }
  return { error: `no page op ${op}` };
}

// How long a command may take before it is answered as failed: the pace's
// longest wait, the act, and a load. A page whose script holds the renderer
// would otherwise hold the channel too.
function boundOf(op, args) {
  if (op === 'wait') return Math.min(Number(args[0]) || 0, MOST_WAIT) + 15000;
  if (op === 'goto' || op === 'back') return 70000;
  return 30000;
}

const PAGE_ANSWERS_WITHIN = 15000;

function within(promise, ms, why) {
  let timer;
  const late = new Promise((_, reject) => { timer = setTimeout(() => reject(new Error(why)), ms); });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
}

// How long one call into a reloaded clicks.js may run.
const RULE_WITHIN = 2000;

// clicks.js as `text` says, run in a context of its own: its builtins are
// not this process's, so nothing it changes of them reaches `decide`; its
// './net' is refusedPath and siteOf, wrapped; what it is handed and what it
// answers cross as JSON and strings. A call that runs past RULE_WITHIN
// throws.
function loadClicks(text, file) {
  const ctx = vm.createContext({});
  ctx.__bridge = Object.freeze({
    refusedPath: (href, site) => refusedPath(String(href), site === undefined ? undefined : JSON.parse(String(site))),
    siteOf: origin => JSON.stringify(siteOf(origin === undefined ? undefined : String(origin))),
  });
  vm.runInContext(`(() => {
    const b = globalThis.__bridge;
    delete globalThis.__bridge;
    const site = s => (s === undefined || s === null ? undefined : JSON.stringify({ origin: String(s.origin), host: String(s.host) }));
    const net = Object.freeze({
      refusedPath: (href, s) => b.refusedPath(String(href), site(s)),
      siteOf: origin => JSON.parse(b.siteOf(origin === undefined ? undefined : String(origin))),
    });
    globalThis.__module = { exports: {} };
    globalThis.__require = name => {
      if (name === './net') return net;
      throw new Error('clicks.js may require ./net alone, not ' + String(name).slice(0, 40));
    };
  })()`, ctx);
  ctx.__body = vm.compileFunction(text, ['exports', 'require', 'module'], { parsingContext: ctx, filename: file });
  vm.runInContext('__body(__module.exports, __require, __module); delete globalThis.__body;', ctx, { timeout: RULE_WITHIN });
  const names = vm.runInContext(
    'Object.keys(__module.exports).filter(k => typeof __module.exports[k] === "function").join(",")', ctx, { timeout: RULE_WITHIN });
  const call = new vm.Script(`(() => {
    const r = __module.exports[__name](...JSON.parse(__args));
    return r === null || r === undefined ? null : String(r);
  })()`);
  const facade = {};
  for (const name of String(names).split(',').filter(Boolean)) {
    facade[name] = (...args) => {
      ctx.__name = name;
      ctx.__args = JSON.stringify(args);
      return call.runInContext(ctx, { timeout: RULE_WITHIN });
    };
  }
  return Object.freeze(facade);
}

// The page side's own text in a copy of this file, as it is sent to the
// page: from `function pageSide(op, arg) {` at the start of a line to the
// first `}` alone on a line after it. It is parsed here and run nowhere but
// in the page.
function pageSideIn(text) {
  const head = '\nfunction pageSide(op, arg) {\n';
  const at = text.indexOf(head);
  if (at < 0) throw new Error('it has no "function pageSide(op, arg) {" at the start of a line');
  const end = text.indexOf('\n}\n', at + head.length);
  if (end < 0) throw new Error('its page side has no "}" alone on a line to end it');
  const source = text.slice(at + 1, end + 2);
  new vm.Script(`(${source})`, { filename: 'pageSide' });
  return { source, rest: text.slice(0, at) + text.slice(end + 2) };
}

// What every version of clicks.js must refuse, under every flag: a reload
// that lets one of these through is not taken.
const FLOOR_SITE = { origin: 'https://www.instagram.com', host: 'www.instagram.com' };
const FLOOR_CLICKS = [
  ...['Follow', 'Seguir', 'Unfollow', 'Dejar de seguir', 'Send', 'Enviar', 'Message', 'Mensaje', 'Copy link',
    'Copiar enlace', 'Log out', 'Cerrar sesión', 'Delete', 'Eliminar', 'Report', 'Denunciar', 'Block', 'Bloquear',
    'Save', 'Guardar', 'Repost', 'Republicar', 'Post', 'Publicar', 'Ignore', ''].map(words => [{ role: 'button', words, icon: 24 }]),
  [{ role: 'button', words: 'Like', icon: 12 }],
  [{ role: 'button', words: 'Send', inDialog: true, icon: 24 }],
  [{ role: 'button', words: 'Share', inDialog: true, icon: 24 }],
  [{ role: 'switch', words: 'Private account' }],
  [{ role: 'button', words: 'Done', submitsText: true }],
  ...['https://www.instagram.com/direct/inbox/', 'https://www.instagram.com/accounts/edit/', 'https://www.facebook.com/']
    .map(href => [{ role: 'link', isLink: true, href, words: 'x' }]),
  [{ role: 'video', words: '' }, { role: 'button', words: 'Follow', icon: 24 }],
  [{ role: 'video', words: '' }, { role: 'button', words: '' }],
  [{ role: 'video', words: '' }, { role: 'focusable', words: '' }],
];
const FLOOR_LIKES = [[{ role: 'button', words: 'Like', icon: 24 }], [{ role: 'button', words: 'Share', icon: 24 }]];
const FLOOR_KEYS = [
  ['Enter', { kind: 'control', target: { role: 'textbox', name: 'Add a comment' }, chain: [{ role: 'textbox', words: 'Add a comment' }], search: false }],
  ['Space', { kind: 'control', target: { role: 'textbox', name: 'Search' }, chain: [{ role: 'textbox', words: 'Search' }], search: true }],
  ['Space', { kind: 'control', target: { role: 'button', name: 'Follow' }, chain: [{ role: 'button', words: 'Follow' }] }],
  ['Enter', { kind: 'control', target: { role: 'textbox', name: 'Search' }, chain: [{ role: 'textbox', words: 'Search' }], search: true, dialogWords: 'Share | Send' }],
  ['Space', { kind: 'control', target: { role: 'textbox', name: 'Comment' }, chain: [{ role: 'textbox', words: 'Comment' }], search: false }],
  ['Space', { kind: 'text', name: 'Seguir', words: 'Seguir' }],
  ['Enter', { kind: 'control', target: { role: 'focusable', name: 'Seguir' }, chain: [{ role: 'focusable', words: 'Seguir' }] }],
  ['Space', { kind: 'control', target: { role: 'focusable', name: '' }, chain: [{ role: 'focusable', words: '' }] }],
];
const VIDEO = { role: 'video', name: 'video' };
const FLOOR_POINTS = [
  [{ target: VIDEO, chain: [{ role: 'video', words: '' }], over: [{ role: 'button', name: 'Seguir', words: 'Seguir' }] }, 'click'],
  [{ target: VIDEO, chain: [{ role: 'video', words: '' }], over: [{ role: 'button', name: '', words: '' }] }, 'click'],
  [{ target: VIDEO, chain: [{ role: 'video', words: '' }, { role: 'button', words: '' }], over: [] }, 'click'],
  [{ target: VIDEO, chain: [{ role: 'video', words: '' }], over: [{ text: true, role: 'text', name: 'Seguir', words: 'Seguir' }] }, 'click'],
  [{ target: VIDEO, chain: [{ role: 'video', words: '' }], over: [{ role: 'button', name: 'friend_1 Enviar', words: 'friend_1 Enviar | Enviar' }] }, 'dblclick'],
  [{ target: { role: 'video', name: 'video' }, chain: [{ role: 'video', words: '' }], over: [{ role: 'link', isLink: true, href: 'https://www.instagram.com/direct/inbox/', words: '' }] }, 'dblclick'],
  [{ target: { role: 'button', name: 'Next', words: 'Next' }, chain: [{ role: 'button', words: 'Next' }] }, 'dblclick'],
];

// The first floor case `clicks` lets through, or null.
function floorBreak(clicks) {
  for (const name of ['judgeClick', 'judgePoint', 'judgeKey', 'refusedName']) {
    if (typeof clicks[name] !== 'function') return `it exports no ${name}`;
  }
  const flags = [{}, { likes: true }, { shareSheet: true }, { likes: true, shareSheet: true }];
  for (const opts of flags) {
    for (const chain of FLOOR_CLICKS) if (!clicks.judgeClick(chain, FLOOR_SITE, opts)) return `it lets a click on ${chain.map(c => `${c.role} "${c.href || c.words}"`).join(' in ')} through`;
    for (const [key, f] of FLOOR_KEYS) if (!clicks.judgeKey(key, f, FLOOR_SITE, opts)) return `it lets ${key} on ${f.target.role} "${f.target.name}" through`;
    for (const [p, mode] of FLOOR_POINTS) if (!clicks.judgePoint(p, mode, FLOOR_SITE, opts)) return `it lets a ${mode} on ${p.target.role} through`;
  }
  for (const chain of FLOOR_LIKES) if (!clicks.judgeClick(chain, FLOOR_SITE, {})) return `it lets a click on button "${chain[0].words}" through without its flag`;
  if (!clicks.refusedName('Follow') || !clicks.refusedName('Enviar')) return 'its refusedName lets Follow or Enviar through';
  return null;
}

// The rules the driver judges by and the page side it reads with. Fixed but
// under --dev-reload, where `refresh` reads clicks.js and this file's page
// side again (the driver calls it from the takeover on); a file that does not
// load, or a clicks.js with a floor break, leaves the last good rules in
// place, said in every answer until the file on disk is fixed. Of driving.js
// only the page side is taken: an edit anywhere else is said not applied.
class Rules {
  constructor({ reload = false, dir = __dirname } = {}) {
    this.reload = reload;
    this.dir = dir;
    const clicksText = reload ? this.read('clicks.js') : null;
    const drivingText = reload ? this.read('driving.js') : null;
    this.clicks = reload ? loadClicks(clicksText, path.join(dir, 'clicks.js')) : require('./clicks');
    const side = reload ? pageSideIn(drivingText) : { source: String(pageSide), rest: null };
    this.pageSide = side.source;
    const why = floorBreak(this.clicks);
    if (why) throw new Error(`clicks.js does not keep the floor: ${why}`);
    // Per file: the text last read (`seen`), what of it was taken
    // (`taken`, and for driving.js what lies around the page side, `rest`),
    // and the line said again while what is on disk is not taken (`repeat`).
    this.files = {
      'clicks.js': { seen: clicksText, taken: clicksText, repeat: null },
      'driving.js': { seen: drivingText, taken: side.source, rest: side.rest, repeat: null },
    };
    this.version = this.hash();
  }

  read(name) {
    try { return fs.readFileSync(path.join(this.dir, name), 'utf8'); } catch (e) { return `<unreadable: ${e.message}>`; }
  }

  hash() {
    return crypto.createHash('sha256').update(Object.values(this.files).map(f => f.taken || '').join('\0')).digest('hex').slice(0, 10);
  }

  // What reading `text` of `name` says, the rules taken if they changed.
  consider(name, text, f) {
    if (name === 'clicks.js') {
      if (text === f.taken) return { line: null };
      const fresh = loadClicks(text, path.join(this.dir, name));
      const why = floorBreak(fresh);
      if (why) throw new Error(`it does not keep the floor: ${why}`);
      this.clicks = fresh;
      f.taken = text;
      return { line: 'dev reload: clicks.js read again from disk', changed: true };
    }
    const side = pageSideIn(text);
    const outside = side.rest !== f.rest;
    f.rest = side.rest;
    if (side.source === f.taken) {
      return { line: outside ? 'dev reload: driving.js changed outside the page side: not applied (restart the recorder)' : null };
    }
    this.pageSide = side.source;
    f.taken = side.source;
    return {
      line: `dev reload: the page side of driving.js read again from disk${outside ? '; what changed outside it is not applied (restart the recorder)' : ''}`,
      changed: true,
    };
  }

  // { said, changed } for this command: what was reloaded, and what on disk
  // could not be.
  refresh() {
    if (!this.reload) return { said: [], changed: false };
    const said = [];
    let changed = false;
    for (const [name, f] of Object.entries(this.files)) {
      const text = this.read(name);
      if (text === f.seen) {
        if (f.repeat) said.push(f.repeat);
        continue;
      }
      f.seen = text;
      f.repeat = null;
      try {
        const r = this.consider(name, text, f);
        if (r.line) said.push(r.line);
        if (r.changed) changed = true;
      } catch (e) {
        const why = String((e && e.message) || e).split('\n')[0].slice(0, 200);
        f.repeat = `dev reload: ${name} on disk was NOT taken (${why}); the last good version stays`;
        said.push(f.repeat);
      }
    }
    if (changed) this.version = this.hash();
    return { said, changed };
  }
}


// A paused request's body, from its entries when Chrome gives them (a
// keepalive or a beacon may come only that way).
function pausedBody(request) {
  if (Array.isArray(request.postDataEntries) && request.postDataEntries.length) {
    return Buffer.concat(request.postDataEntries.map(e => Buffer.from(e.bytes || '', 'base64')));
  }
  if (typeof request.postData === 'string') return Buffer.from(request.postData, 'utf8');
  return null;
}

class Driver {
  // `hooks`: emit(event), say(text), mark(note, by), stop(why),
  // held(request, verdict), liked(request, verdict) and unseen(request),
  // each `request` a paused one as `paused` describes it. `likes` is the
  // net's LikeGate under --let-likes, else null. `devReload` reads the
  // rules again before each command (`Rules`), never the net.
  constructor({ dir, context, browserSession, site, letSeen = false, likes = null, letShareSheet = false, paced = true, devReload = false, log, hooks }) {
    this.devReload = devReload;
    this.rules = new Rules({ reload: devReload });
    this.reloadNotes = new Map();
    this.dir = path.resolve(dir);
    this.inbox = path.join(this.dir, 'inbox');
    this.outbox = path.join(this.dir, 'outbox');
    this.shots = path.join(this.dir, 'shots');
    this.context = context;
    this.browserSession = browserSession;
    this.site = site;
    this.letSeen = letSeen;
    this.likes = likes;
    this.letShareSheet = letShareSheet;
    this.paced = paced;
    this.log = log;
    this.hooks = hooks;
    this.armed = false;
    this.n = 0;
    this.running = null;
    this.lastEnded = { n: null, at: 0 };
    this.nextAct = 0;
    this.pointer = null;
    this.look = null;
    this.sessions = new WeakMap();
    this.busy = false;
    this.stuck = null;
    this.closed = false;
    this.targets = new Map();
    this.netSaid = [];
  }

  // **The net is on the browser, not on the context**, and from launch: a
  // context's routes miss a shared worker's requests (Instagram runs one)
  // and what a document sends as it is torn down (a keepalive fetch, a
  // beacon in pagehide), and a document loaded before an interceptor keeps
  // an unintercepted path for its keepalive requests. So every request of
  // every target pauses here from the first page on; until the takeover each
  // goes on untouched, which is the owner's phase as it always was.
  async intercept() {
    const cdp = this.browserSession;
    const note = info => this.targets.set(info.targetId, info.type);
    cdp.on('Target.targetCreated', ({ targetInfo }) => note(targetInfo));
    cdp.on('Target.targetInfoChanged', ({ targetInfo }) => note(targetInfo));
    cdp.on('Target.targetDestroyed', ({ targetId }) => setTimeout(() => this.targets.delete(targetId), 5000));
    cdp.on('Fetch.requestPaused', ev => this.paused(ev));
    await cdp.send('Target.setDiscoverTargets', { discover: true });
    await cdp.send('Fetch.enable', { patterns: [{ urlPattern: '*', requestStage: 'Request' }] });
  }

  paused(ev) {
    const cdp = this.browserSession;
    const go = () => cdp.send('Fetch.continueRequest', { requestId: ev.requestId }).catch(() => {});
    let request;
    try {
      const buffer = pausedBody(ev.request);
      const text = buffer ? buffer.toString('utf8') : null;
      const from = this.targets.get(ev.frameId) || 'page';
      request = {
        method: ev.request.method, url: ev.request.url, headers: ev.request.headers || {}, type: ev.resourceType,
        buffer, text: text !== null && Buffer.from(text, 'utf8').equals(buffer) ? text : null,
        // A shared worker's requests reach no Playwright event: this is
        // the only place they are recorded.
        from, unseen: from === 'shared_worker' || !ev.networkId, networkId: ev.networkId || null,
      };
    } catch {
      if (!this.armed) return go();
      request = null;
    }
    if (!this.armed) {
      if (request.unseen) try { this.hooks.unseen(request); } catch { /* recorded or not, it goes */ }
      return go();
    }
    let verdict;
    try {
      verdict = request ? decide({ method: request.method, url: request.url, headers: request.headers, postData: request.text, type: request.type },
        { site: this.site, letSeen: this.letSeen, likes: this.likes }) : { pass: false, class: 'unknown', why: 'the net could not read it' };
    } catch (e) {
      verdict = { pass: false, class: 'unknown', why: `the net could not read it: ${e.message}` };
    }
    // The agent hears what the net made of a like its act sent, in the act's answer.
    if ((verdict.class === 'like' || verdict.likeShaped) && this.during() !== null) {
      this.netSaid.push(verdict.class === 'like'
        ? `net: ${verdict.pass ? 'let through' : 'HELD'}: ${verdict.why}`
        : `net: HELD a call that looks like a like and is not one the opening knows (${verdict.why}); if it was an unlike, that media is still liked: tell the owner`);
    }
    if (verdict.class === 'like') {
      // Its own event, let through or held; never a `held` as well.
      try { this.hooks.liked(request, verdict); } catch { /* recorded or not, the verdict stands */ }
      if (!verdict.pass) return cdp.send('Fetch.failRequest', { requestId: ev.requestId, errorReason: 'BlockedByClient' }).catch(() => {});
    }
    if (verdict.pass) {
      if (request.unseen) try { this.hooks.unseen(request); } catch { /* recorded or not, it goes */ }
      return go();
    }
    try { this.hooks.held(request || { method: '?', url: ev.request.url, headers: {}, type: ev.resourceType, from: '?' }, verdict); } catch { /* recorded or not, it stays held */ }
    return cdp.send('Fetch.failRequest', { requestId: ev.requestId, errorReason: 'BlockedByClient' }).catch(() => {});
  }

  start() {
    for (const d of [this.inbox, this.outbox, this.shots]) fs.mkdirSync(d, { recursive: true });
    for (const name of fs.readdirSync(this.inbox)) fs.rmSync(path.join(this.inbox, name), { force: true });
    for (const name of fs.readdirSync(this.outbox)) fs.rmSync(path.join(this.outbox, name), { force: true });
    writeWhole(path.join(this.dir, 'recorder.json'), JSON.stringify({
      pid: process.pid, started: new Date().toISOString(), log: this.log, site: this.site.origin,
    }));
    this.timer = setInterval(() => this.poll(), 150);
  }

  close() {
    this.closed = true;
    clearInterval(this.timer);
    fs.rmSync(path.join(this.dir, 'recorder.json'), { force: true });
  }

  // The drive op a page event belongs to: the one running, or the one that
  // ended less than 1.5 s ago (the page reports a scroll once it settles).
  during() {
    if (this.running) return this.running;
    return Date.now() - this.lastEnded.at < 1500 ? this.lastEnded.n : null;
  }

  // Claimed by a rename, which drive.js's withdrawal races against: one of
  // the two renames wins, so a withdrawn command never runs.
  claim(name) {
    const file = path.join(this.inbox, `.${name}.taken`);
    try { fs.renameSync(path.join(this.inbox, name), file); } catch { return null; }
    let command;
    try { command = JSON.parse(fs.readFileSync(file, 'utf8')); } catch (e) { command = { bad: String(e.message) }; }
    fs.rmSync(file, { force: true });
    return command;
  }

  answer(name, work) {
    return work
      .catch(e => ({ ok: false, error: String((e && e.message) || e).split('\n')[0] }))
      .then(answer => writeWhole(path.join(this.outbox, name), JSON.stringify(answer)))
      .catch(() => {});
  }

  poll() {
    if (this.closed) return;
    let names;
    try { names = fs.readdirSync(this.inbox).filter(n => n.endsWith('.json')).sort(); } catch { return; }
    if (!names.length) return;
    if (this.busy) {
      // `quit` is never kept waiting: it is how the agent ends a recording
      // whose page has stopped answering.
      for (const name of names) {
        let op = null;
        try { op = JSON.parse(fs.readFileSync(path.join(this.inbox, name), 'utf8')).op; } catch { /* not whole yet */ }
        if (op !== 'quit') continue;
        const command = this.claim(name);
        if (command) this.answer(name, this.run(command));
        return;
      }
      return;
    }
    const name = names[0];
    const command = this.claim(name);
    if (!command) return;
    this.busy = true;
    this.answer(name, this.run(command)).finally(() => { this.busy = false; });
  }

  async run(command) {
    const op = command && command.op;
    const args = Array.isArray(command && command.args) ? command.args.map(String) : [];
    if (!OPS.has(op)) return { ok: false, refused: `no op "${String(op).slice(0, 20)}"` };
    const n = ++this.n;
    const began = Date.now();
    // Until the takeover nothing is held back, so nothing is read again:
    // what runs in the owner's phase is what the recorder started with.
    if (op !== 'quit' && this.armed) this.reloadNotes.set(n, this.rules.refresh());
    if (op === 'quit' && !this.armed) {
      return this.finish(op, args, { refused: 'takeover first: until then the window is the owner\'s, and so is ending it' }, null, began, null, n);
    }
    // Neither touches the page, so neither waits on one that hangs.
    if (op === 'quit' || op === 'mark') {
      const result = await this[`op_${op}`](null, args);
      return this.finish(op, args, result, null, began, this.shownUrl(), n);
    }
    this.inputAt = null;
    this.doneAt = null;
    if (!this.armed && !BEFORE_TAKEOVER.has(op)) {
      return this.finish(op, args, { refused: 'takeover first: until then the window is the owner\'s' }, null, began, null, n);
    }
    if (this.stuck) {
      return this.finish(op, args, {
        refused: `command ${this.stuck.n} (${this.stuck.op}) is still stuck in the page; only mark and quit run until it ends`,
      }, null, began, null, n);
    }
    this.running = n;
    this.netSaid = [];
    this.tabsBefore = new Set(this.context.pages());
    const at = { page: null, before: null };
    const work = (async () => {
      at.page = await this.current();
      at.before = at.page.url();
      if (ACTS.has(op) && op !== 'goto' && op !== 'back') {
        const off = refusedPath(at.before, this.site);
        if (off) return { refused: `the tab is on a refused page (${off}); here only goto and back are allowed` };
      }
      return this[`op_${op}`](at.page, args);
    })().catch(e => ({ error: String((e && e.message) || e).split('\n')[0] }));
    const bound = boundOf(op, args);
    let timer;
    const late = new Promise(resolve => { timer = setTimeout(() => resolve(null), bound); });
    try {
      const result = await Promise.race([work, late]);
      if (result === null) {
        this.stuck = { n, op };
        work.finally(() => { if (this.stuck && this.stuck.n === n) this.stuck = null; });
        return this.finish(op, args, {
          error: `the page did not answer within ${bound / 1000} s; what was sent may still land when it does, and until then only mark and quit run`,
        }, at.page, began, at.before, n);
      }
      return this.finish(op, args, result, at.page, began, at.before, n);
    } finally {
      clearTimeout(timer);
      // An act whose input began counts for the pace however it ended.
      if (this.inputAt && !this.doneAt) this.acted();
      this.running = null;
      this.lastEnded = { n, at: Date.now() };
    }
  }

  shownUrl() {
    const pages = this.context.pages().filter(p => !p.isClosed());
    return pages.length ? pages[pages.length - 1].url() : null;
  }

  finish(op, args, result, page, began, before = null, n = null) {
    let after = null;
    try { after = page && !page.isClosed() ? page.url() : null; } catch { /* gone */ }
    const event = {
      kind: 'drive', n, op, args: op === 'mark' ? undefined : args, target: result.target || null,
      before, after, ok: !result.refused && !result.error, waited: result.waited || 0, ms: Date.now() - began,
    };
    // When the input began and ended, for the gaps between two acts.
    if (this.inputAt && ACTS.has(op)) event.input = new Date(this.inputAt).toISOString();
    if (this.doneAt && ACTS.has(op)) event.done = new Date(this.doneAt).toISOString();
    if (result.refused) event.refused = result.refused;
    if (result.error) event.error = result.error;
    if (result.look) event.look = result.look;
    if (result.probe) event.probe = result.probe;
    // Under --dev-reload: what was read again, and the rules' version then.
    const reload = this.reloadNotes.get(n);
    this.reloadNotes.delete(n);
    const said = reload ? reload.said : [];
    if (said.length) event.reload = said;
    if (reload && reload.changed) event.rules = this.rules.version;
    this.hooks.emit(event);
    for (const line of said) this.hooks.say(`  ${line}\n`);
    if (op !== 'look' && op !== 'probe') {
      const target = result.target ? ` ${result.target.role} "${result.target.name}"` : '';
      const outcome = result.refused ? `refused: ${result.refused}` : result.error ? `failed: ${result.error}` : 'ok';
      this.hooks.say(`  agent ${op}${args.length && op !== 'mark' ? ` ${args.join(' ').slice(0, 60)}` : ''}${target} -> ${outcome}\n`);
    }
    const extra = said.length ? { said } : {};
    if (result.refused) return { ok: false, refused: result.refused, ...extra };
    if (result.error) return { ok: false, error: result.error, ...extra };
    return { ok: true, text: result.text, ...extra };
  }

  // The tab the agent acts on: the one shown, else the newest.
  async current() {
    const pages = this.context.pages().filter(p => !p.isClosed());
    if (!pages.length) throw new Error('no tab is open');
    for (const page of pages.slice().reverse()) {
      try { if ((await this.inPage(page, 'state')).visible) return page; } catch { /* a tab still loading */ }
    }
    return pages[pages.length - 1];
  }

  async session(page) {
    let s = this.sessions.get(page);
    if (!s) {
      s = { cdp: await this.context.newCDPSession(page), world: null };
      this.sessions.set(page, s);
    }
    return s;
  }

  // Runs pageSide in this driver's isolated world of the page's main
  // frame; `fresh` makes a new world (a look does, and a navigation does).
  async inPage(page, op, arg = null, fresh = false) {
    const s = await this.session(page);
    const send = (method, params) => within(s.cdp.send(method, params), PAGE_ANSWERS_WITHIN,
      `the page did not answer within ${PAGE_ANSWERS_WITHIN / 1000} s`);
    for (let attempt = 0; attempt < 2; attempt++) {
      if (fresh || !s.world) {
        const { frameTree } = await send('Page.getFrameTree');
        const { executionContextId } = await send('Page.createIsolatedWorld', { frameId: frameTree.frame.id, worldName: WORLD });
        s.world = executionContextId;
        fresh = false;
      }
      try {
        const answer = await send('Runtime.evaluate', {
          expression: `(${this.rules.pageSide})(${JSON.stringify(op)}, ${JSON.stringify(arg)})`,
          contextId: s.world, returnByValue: true,
        });
        if (answer.exceptionDetails) throw new Error(`page side: ${answer.exceptionDetails.exception ? answer.exceptionDetails.exception.description : answer.exceptionDetails.text}`);
        return answer.result.value;
      } catch (e) {
        if (!/context/i.test(String(e.message)) || attempt) throw e;
        // The document went away: a new one has a new world, and no look.
        s.world = null;
        if (op === 'point' || op === 'probe') return { stale: 'the page changed since the look' };
      }
    }
    return null;
  }

  // The gap starts as the input does, so an act that fails halfway (a goto
  // whose answer is a 204) still holds the next one back.
  async pace() {
    if (this.paced) {
      const wait = Math.max(0, this.nextAct - Date.now());
      if (wait) await sleep(wait);
      this.inputAt = Date.now();
      this.nextAct = this.inputAt + between(1500, 4000);
      return wait;
    }
    this.inputAt = Date.now();
    return 0;
  }

  acted() {
    this.doneAt = Date.now();
    this.nextAct = Math.max(this.nextAct, Date.now() + (this.paced ? between(1500, 4000) : 0));
    this.look = null;
  }

  async settle(page) {
    await sleep(this.paced ? between(700, 1300) : 150);
    await page.waitForLoadState('domcontentloaded', { timeout: 10000 }).catch(() => {});
  }

  // What judgeClick is told of this recording.
  clickOpts() {
    return { likes: !!this.likes, shareSheet: this.letShareSheet };
  }

  // Why the agent may not act where it now is, or null.
  offLimits(href) {
    const off = href ? refusedPath(href, this.site) : null;
    return off ? `the tab is now on a refused page (${off}); nothing more is done here, only goto and back` : null;
  }

  // Along a bow, eased at both ends, as a wrist draws one.
  async moveTo(page, x, y, view) {
    const clamp = (v, hi) => Math.min(Math.max(v, 1), hi - 2);
    const from = this.pointer || { x: clamp(x + between(-300, 300), view.vw), y: clamp(y + between(120, 300), view.vh) };
    const dist = Math.hypot(x - from.x, y - from.y);
    const steps = this.paced ? Math.max(8, Math.min(40, Math.round(dist / 22))) : 2;
    const bow = between(-0.12, 0.12) * dist;
    const nx = dist ? -(y - from.y) / dist : 0;
    const ny = dist ? (x - from.x) / dist : 0;
    for (let i = 1; i <= steps; i++) {
      const t = i / steps;
      const e = t < 0.5 ? 2 * t * t : 1 - (-2 * t + 2) ** 2 / 2;
      const lift = Math.sin(Math.PI * t) * bow;
      await page.mouse.move(clamp(from.x + (x - from.x) * e + nx * lift, view.vw), clamp(from.y + (y - from.y) * e + ny * lift, view.vh));
      if (this.paced) await sleep(between(6, 18));
    }
    this.pointer = { x, y };
  }

  where(st) {
    const scroll = st.scroll ? `scroll ${st.scroll.y} of ${st.scroll.height} (view ${st.scroll.view})` : '';
    const dialog = st.dialog
      ? `dialog "${st.dialog.name}"${st.dialog.scroll ? ` (scroll ${st.dialog.scroll.y} of ${st.dialog.scroll.height})` : ''}`
      : 'no dialog';
    return `${shortUrl(st.url, this.site)}  "${(st.title || '').slice(0, 60)}"\n${scroll}  ${dialog}`;
  }

  async afterAct(page, done) {
    const st = await this.inPage(page, 'state').catch(() => null);
    const url = st ? st.url : page.url();
    const off = refusedPath(url, this.site);
    const opened = this.context.pages().filter(p => !p.isClosed() && !(this.tabsBefore || new Set()).has(p))
      .map(p => shortUrl(p.url(), this.site));
    const net = this.netSaid.splice(0);
    return `${done}\nnow ${st ? this.where(st) : url}${off ? `\nthis is a refused page (${off}): here only goto and back are allowed` : ''}` +
      (opened.length ? `\na new tab opened: ${opened.join(', ')}; the next command acts on the tab in view` : '') +
      (net.length ? `\n${net.join('\n')}` : '');
  }

  async op_takeover() {
    if (this.armed) return { text: 'already taken over; the net stays armed until the recording ends' };
    this.armed = true;
    this.nextAct = Date.now() + (this.paced ? between(1500, 4000) : 0);
    this.context.on('page', page => this.hooks.say(`  a new tab opened (${page.url()}); the net covers it\n`));
    const held = describeNet({ letSeen: this.letSeen, likes: this.likes, shareSheet: this.letShareSheet });
    const shown = this.shownUrl();
    const off = shown ? refusedPath(shown, this.site) : null;
    this.hooks.emit({
      kind: 'takeover', letSeen: this.letSeen, letLikes: this.likes ? this.likes.most : 0, letShareSheet: this.letShareSheet,
      paced: this.paced, net: held, shown, offLimits: off || undefined,
      devReload: this.devReload || undefined, rules: this.devReload ? this.rules.version : undefined,
    });
    this.hooks.say(
      '\n--- The agent has the window from now on, until the recording ends. Held back before it leaves:\n' +
      held.map(line => `      ${line}\n`).join('') +
      '    The agent may not click what is named follow, like, save, share, send, message, block, report,\n' +
      '    delete, edit, log out, accept, allow, ignore, ... (in English and Spanish), double-click, or open\n' +
      '    /direct/, /accounts/, /create/ or a page off the site, and on such a page it may only goto or go back.\n' +
      (this.likes ? `    UNDER --let-likes ${this.likes.most}: it may press a media's heart and double-click a video or a picture;\n` +
        '    an unlike goes out only for a like let through in this session, so none of your own likes is taken back.\n' : '') +
      (this.letShareSheet ? '    Under --let-share-sheet: it may open a share sheet, and nothing in it.\n' : '') +
      '    If you click in the window yourself, your clicks pass through the same network net, not through\n' +
      '    those click rules.\n' +
      (off ? `    The tab shows a refused page (${off}): the agent can only leave it.\n` : '') +
      (this.devReload ? `${DEV_RELOAD_BANNER}\n` : '') + '\n');
    return {
      text: `taken over. The net holds back:\n${held.map(l => `  ${l}`).join('\n')}` +
        (off ? `\nthe tab shows a refused page (${off}): only goto and back are allowed until it leaves` : '') +
        (this.devReload ? '\nDEV RELOAD is on: from now on, clicks.js and the page side of driving.js are read from disk again before each command (until now they were not); the net never is' : ''),
    };
  }

  async op_look(page) {
    const seen = await this.inPage(page, 'look', { most: MOST_ENTRIES }, true);
    this.look = { gen: seen.gen, entries: seen.entries };
    const off = this.armed ? refusedPath(seen.state.url, this.site) : null;
    const kept = [];
    const lines = seen.entries.map(e => {
      const why = off || this.rules.clicks.judgeClick([e], this.site, this.clickOpts());
      const refused = why && (off || (e.role !== 'text' && e.role !== 'heading' && e.role !== 'img')) ? why : null;
      const role = e.role === 'heading' && e.level ? `h${e.level}` : e.role;
      kept.push({
        n: e.n, role, name: e.name, href: e.href ? shortUrl(e.href, this.site) : undefined, refused: refused || undefined,
        search: e.search || undefined, selected: e.selected || undefined, inDialog: e.inTopDialog || undefined,
      });
      return `${String(e.n).padStart(3)} ${role} "${e.name.replace(/"/g, "'")}"` +
        `${e.href ? ` ${shortUrl(e.href, this.site)}` : ''}${e.search ? ' [search]' : ''}` +
        `${e.selected ? ' [selected]' : ''}${e.inTopDialog ? ' [dialog]' : ''}${refused ? ' [refused]' : ''}`;
    });
    const more = seen.more ? `\n(${seen.more} more past ${MOST_ENTRIES}: scroll, then look)` : '';
    const armed = this.armed ? '' : '\n(the window is the owner\'s until takeover)';
    const here = off ? `\nthis is a refused page (${off}): every entry is refused, only goto and back are allowed` : '';
    return {
      text: `${this.where(seen.state)}${here}\n${lines.join('\n') || '(nothing to act on or read in view)'}${more}${armed}`,
      // What the look showed, kept in its `drive` event.
      look: { url: shortUrl(seen.state.url, this.site), count: kept.length, more: seen.more, refusedPage: off || undefined, entries: kept },
    };
  }

  needLook(n) {
    if (!this.look) return 'look first: the numbers are those of the latest look, which an act ends';
    if (!Number.isInteger(n) || n < 1 || n > this.look.entries.length) return `${n} is not a number of the latest look`;
    return null;
  }

  // Why pointing at what `p` describes is refused, or null (clicks.js
  // `judgePoint`), on a page the agent may act on.
  judgePoint(p, mode) {
    const off = this.offLimits(p.url);
    if (off) return off;
    const why = this.rules.clicks.judgePoint(p, mode, this.site, this.clickOpts());
    if (why && p.target.role === 'video' && /the point is over/.test(why)) return `${why}; another point of it can be asked with --at <fx>,<fy>`;
    return why;
  }

  async aim(page, n, mode, at) {
    const p = await this.inPage(page, 'point', { n, gen: this.look.gen, ...(at || {}) });
    if (p.stale) return { refused: `${p.stale}; look again` };
    if (p.covered) {
      const hint = p.overVideo ? '; another point of it can be asked with --at <fx>,<fy>' : '';
      return { refused: `something else is over it (${p.covered.role} "${p.covered.name}"); look again${hint}`, target: p.covered };
    }
    const why = this.judgePoint(p, mode);
    if (why) return { refused: why, target: p.target };
    return { p };
  }

  async op_click(page, args) { return this.pointAt(page, args, 'click'); }

  async op_dblclick(page, args) { return this.pointAt(page, args, 'dblclick'); }

  async op_hover(page, args) { return this.pointAt(page, args, 'hover'); }

  async op_wheel(page, args) { return this.pointAt(page, args, 'wheel'); }

  // `click <n> [--at <fx>,<fy>]`, `dblclick <n> [--at ...]`, `hover <n>`,
  // `wheel <n> [notches] [--at ...]`.
  pointArgs(args, mode) {
    const n = Number(args[0]);
    const atAt = args.indexOf('--at');
    let at = null;
    if (atAt !== -1) {
      if (mode === 'hover') return { refused: '--at goes with click, dblclick and wheel' };
      const m = /^(0(?:\.\d+)?|1(?:\.0+)?),(0(?:\.\d+)?|1(?:\.0+)?)$/.exec(args[atAt + 1] || '');
      if (!m) return { refused: '--at takes two fractions of the entry\'s box, across and down, such as 0.25,0.5' };
      at = { fx: Number(m[1]), fy: Number(m[2]) };
    }
    let notches = 1;
    if (mode === 'wheel' && args[1] !== undefined && args[1] !== '--at') {
      notches = Number(args[1]);
      if (!Number.isInteger(notches) || !notches || Math.abs(notches) > MOST_NOTCHES) {
        return { refused: `wheel takes 1 to ${MOST_NOTCHES} notches either way (negative is up)` };
      }
    }
    return { n, at, notches };
  }

  async pointAt(page, args, mode) {
    const parsed = this.pointArgs(args, mode);
    if (parsed.refused) return parsed;
    const { n, at, notches } = parsed;
    if (mode === 'dblclick' && !this.likes) {
      return { refused: 'a double-click likes what it lands on: it goes with record.js --let-likes, and on a video or a picture only' };
    }
    const wrong = this.needLook(n);
    if (wrong) return { refused: wrong };
    const first = await this.aim(page, n, mode, at);
    if (!first.p) return first;
    const waited = await this.pace();
    const again = await this.aim(page, n, mode, at);
    if (!again.p) return { ...again, waited };
    const view = await this.inPage(page, 'state');
    await this.moveTo(page, again.p.x, again.p.y, view);
    const named = `${n} ${again.p.target.role} "${again.p.target.name}"`;
    if (mode === 'hover') {
      await sleep(this.paced ? between(400, 900) : 100);
      this.acted();
      return { target: again.p.target, waited, text: await this.afterAct(page, `hovered ${named}`) };
    }
    if (mode === 'wheel') {
      await sleep(this.paced ? between(150, 400) : 50);
      // One wheel event a notch, as a mouse sends them, a little apart.
      for (let i = 0; i < Math.abs(notches); i++) {
        if (this.offLimits(page.url())) break;
        await page.mouse.wheel(0, Math.sign(notches) * NOTCH);
        if (this.paced && i + 1 < Math.abs(notches)) await sleep(between(180, 450));
      }
      this.acted();
      await sleep(this.paced ? between(500, 900) : 150);
      return { target: again.p.target, waited, text: await this.afterAct(page, `wheeled ${notches} over ${named}`) };
    }
    // Once more where the pointer now is: moving it may have opened a menu,
    // or the page may have moved by itself.
    const last = await this.inPage(page, 'point', { n, gen: this.look.gen, x: again.p.x, y: again.p.y });
    if (last.stale || last.covered) {
      this.acted();
      return { refused: `the pointer reached it but ${last.stale || `${last.covered.role} "${last.covered.name}" is over it now`}; look again`, waited };
    }
    const why = this.judgePoint(last, mode);
    if (why) {
      this.acted();
      return { refused: why, target: last.target, waited };
    }
    // A click is clickCount 1, so two clicks are never a double click; a
    // double click is the two presses a hand makes, the second counted 2.
    await page.mouse.down({ clickCount: 1 });
    await sleep(this.paced ? between(60, 140) : 20);
    await page.mouse.up({ clickCount: 1 });
    if (mode === 'dblclick') {
      await sleep(this.paced ? between(70, 150) : 40);
      await page.mouse.down({ clickCount: 2 });
      await sleep(this.paced ? between(50, 110) : 20);
      await page.mouse.up({ clickCount: 2 });
    }
    this.acted();
    await this.settle(page);
    const target = { ...last.target, x: Math.round(again.p.x), y: Math.round(again.p.y), ...(at ? { at: `${at.fx},${at.fy}` } : {}) };
    return { target, waited, text: await this.afterAct(page, `${mode === 'dblclick' ? 'double-clicked' : 'clicked'} ${n} ${last.target.role} "${last.target.name}"${at ? ` at ${at.fx},${at.fy} of its box` : ''}`) };
  }

  async op_scroll(page, args) {
    const inDialog = args.includes('--in-dialog');
    const pixels = Number(args.filter(a => a !== '--in-dialog')[0]);
    if (!Number.isFinite(pixels) || !pixels || Math.abs(pixels) > MOST_SCROLL) return { refused: `scroll takes pixels, at most ${MOST_SCROLL} either way` };
    const view = await this.inPage(page, 'state');
    let to = null;
    if (inDialog) {
      to = await this.inPage(page, 'dialogPoint');
      if (!to) return { refused: 'no dialog is open' };
    } else if (!this.pointer) {
      to = { x: view.vw * between(0.4, 0.6), y: view.vh * between(0.45, 0.65) };
    }
    const waited = await this.pace();
    if (to) await this.moveTo(page, to.x, to.y, view);
    let left = Math.round(pixels);
    let stopped = null;
    while (left) {
      stopped = this.offLimits(page.url());
      if (stopped) break;
      const step = Math.sign(left) * Math.min(Math.abs(left), Math.round(this.paced ? between(80, 125) : 400));
      await page.mouse.wheel(0, step);
      left -= step;
      if (this.paced) await sleep(Math.random() < 0.15 ? between(200, 450) : between(35, 110));
    }
    this.acted();
    if (stopped) return { refused: `${stopped} (scrolled ${Math.round(pixels) - left} of ${pixels} before)`, waited };
    await sleep(this.paced ? between(400, 800) : 150);
    return { waited, text: await this.afterAct(page, `scrolled ${pixels}${inDialog ? ' in the dialog' : ''}`) };
  }

  // Why Enter or a typed key may not go where the focus is now, or null.
  notIntoSearch(st) {
    const off = this.offLimits(st.url);
    if (off) return off;
    if (!st.focus || !st.focus.search) return `the focus is not in a search field (it is on ${st.focus ? `${st.focus.role} "${st.focus.name}"` : 'the page'})`;
    const word = this.rules.clicks.refusedName(st.focus.dialogWords);
    if (word) return `this search is in a dialog that says "${word}": it picks whom to send to`;
    return null;
  }

  // Why Enter or Space may not go where the focus `f` (page side `focus`)
  // is, or null: judged by what the key would press (clicks.js `judgeKey`).
  keyWhy(key, f, url) {
    return this.offLimits(url) || this.rules.clicks.judgeKey(key, f, this.site, this.clickOpts());
  }

  static focusSaid(f) {
    if (!f || f.kind === 'page') return 'on the page';
    if (f.kind === 'control' || f.kind === 'video') return `on ${f.target.role} "${f.target.name}"`;
    return `on ${f.kind} "${f.name || ''}"`;
  }

  async op_press(page, args) {
    const key = args[0];
    if (!KEYS.has(key)) return { refused: `only ${[...KEYS].join(', ')} (Enter and Space are judged by what they would press)` };
    const pressing = key === 'Enter' || key === 'Space';
    if (pressing) {
      const why = this.keyWhy(key, await this.inPage(page, 'focus'), page.url());
      if (why) return { refused: `${key} is not pressed: ${why}` };
    } else if (this.offLimits(page.url())) {
      return { refused: `${key} is not pressed: ${this.offLimits(page.url())}` };
    }
    const waited = await this.pace();
    // Again after the wait, on the focus the guard holds from here to the
    // key's end: the page, a dialog or the owner may have moved it meanwhile.
    let focus = null;
    if (pressing) {
      focus = (await this.inPage(page, 'guard', { want: 'any' })).focus;
      const why = this.keyWhy(key, focus, page.url());
      if (why) {
        await this.inPage(page, 'unguard').catch(() => {});
        this.acted();
        return { refused: `${key} not pressed: ${why}`, waited };
      }
    } else {
      const why = this.offLimits(page.url());
      if (why) {
        this.acted();
        return { refused: `${key} not pressed: ${why}`, waited };
      }
    }
    let strayed = null;
    try {
      await page.keyboard.press(key, { delay: this.paced ? between(40, 110) : 10 });
    } finally {
      if (pressing) strayed = (await this.inPage(page, 'unguard').catch(() => ({}))).strayed;
    }
    this.acted();
    if (strayed) return { refused: `${key} went to ${strayed.role} "${strayed.name}" as the focus moved, and was stopped there`, waited };
    await this.settle(page);
    return { waited, text: await this.afterAct(page, `pressed ${key}${pressing ? ` ${Driver.focusSaid(focus)}` : ''}`) };
  }

  // `probe <n>` or `probe videos`: the markup around an entry or around
  // every video in view, read in the isolated world and nothing more.
  async op_probe(page, args) {
    const videos = args[0] === 'videos';
    let arg;
    if (videos) arg = { videos: true };
    else {
      const n = Number(args[0]);
      const wrong = this.needLook(n);
      if (wrong) return { refused: `${wrong} (or probe videos)` };
      arg = { n, gen: this.look.gen };
    }
    const seen = await this.inPage(page, 'probe', arg);
    if (seen.stale) return { refused: `${seen.stale}; look again` };
    const line = (e, at) => `${at} ${e.tag}` +
      [['role', e.role], ['label', e.label], ['title', e.title], ['svg', e.svgTitle], ['tabindex', e.tabindex]]
        .filter(([, v]) => v !== undefined).map(([k, v]) => ` ${k}="${String(v).replace(/"/g, "'")}"`).join('') +
      ` box=${e.box[0]},${e.box[1]} ${e.box[2]}x${e.box[3]} pe=${e.pe}${e.video ? ` video=${e.video}` : ''} kids=${e.children}` +
      (e.editable ? ' editable' : '') +
      (e.text ? ` text="${e.text.replace(/"/g, "'")}"` : '');
    const block = (b, head) => [head, ...b.up.map((e, i) => line(e, `  up ${i}`)),
      `  at its center ${b.at.x},${b.at.y}, top first:`, ...b.at.hits.map((e, i) => line(e, `  hit ${i}`))].join('\n');
    const text = videos
      ? (seen.videos.length ? seen.videos.map((b, i) => block(b, `video ${i + 1} of ${seen.videos.length}:`)).join('\n') : 'no video in view')
      : block(seen.entry, `entry ${args[0]}:`);
    return { text, probe: videos ? { videos: seen.videos } : { n: Number(args[0]), entry: seen.entry } };
  }

  async op_type(page, args) {
    const n = Number(args[0]);
    const text = args.slice(1).join(' ');
    const wrong = this.needLook(n);
    if (wrong) return { refused: wrong };
    if (!text || text.length > MOST_TYPED || /[\p{Cc}\p{Cf}]/u.test(text)) return { refused: `type takes 1 to ${MOST_TYPED} printable characters on one line` };
    const st = await this.inPage(page, 'state');
    const first = await this.aim(page, n);
    if (!first.p) return first;
    if (!first.p.search) return { refused: `${first.p.target.role} "${first.p.target.name}" is not a search field: typing goes into a search field only`, target: first.p.target };
    const word = this.rules.clicks.refusedName(first.p.dialogWords);
    if (word) return { refused: `this search is in a dialog that says "${word}": it picks whom to send to`, target: first.p.target };
    const waited = await this.pace();
    const again = await this.aim(page, n);
    if (!again.p || !again.p.search) return again.p ? { refused: 'it is no longer a search field', waited } : { ...again, waited };
    await this.moveTo(page, again.p.x, again.p.y, st);
    await page.mouse.down({ clickCount: 1 });
    await sleep(this.paced ? between(60, 140) : 20);
    await page.mouse.up({ clickCount: 1 });
    await sleep(this.paced ? between(250, 600) : 50);
    let typed = 0;
    const length = [...text].length;
    const stopped = why => {
      this.acted();
      return { refused: `stopped after ${typed} of ${length} characters: ${why}`, target: again.p.target, waited };
    };
    // The field is guarded while the keys go (pageSide `guard`): one that
    // reaches anything else, the focus moved by the page between two
    // checks, is stopped there, and typing ends.
    if ((await this.inPage(page, 'guard', { want: 'search' })).refused) return stopped('the focus is not in the search field');
    let strayed = null;
    try {
      for (const ch of text) {
        const st = await this.inPage(page, 'state');
        if (st.strayed) { strayed = st.strayed; break; }
        const why = this.notIntoSearch(st);
        if (why) return stopped(why);
        await page.keyboard.type(ch);
        typed++;
        if (this.paced) await sleep(Math.random() < 0.1 ? between(350, 700) : between(80, 240));
      }
    } finally {
      const left = await this.inPage(page, 'unguard').catch(() => ({}));
      strayed = strayed || left.strayed;
    }
    if (strayed) {
      typed--;
      return stopped(`the focus is not in a search field (a key went to ${strayed.role} "${strayed.name}" and was stopped there)`);
    }
    this.acted();
    await sleep(this.paced ? between(600, 1200) : 100);
    return { target: again.p.target, waited, text: await this.afterAct(page, `typed ${text.length} characters into ${n}`) };
  }

  async op_goto(page, args) {
    // A path may come without its leading slash: Git Bash rewrites one that
    // has it into a file path before drive.js sees it.
    const given = args[0] === '.' ? '' : args[0] || '';
    const where = given.startsWith('/') ? given : `/${given}`;
    if (where.startsWith('//') || /:\/\/|^\/?[A-Za-z]:[\\/]|\\/.test(given)) {
      return { refused: `goto takes a path on ${this.site.origin} such as explore/ (given "${given.slice(0, 60)}")` };
    }
    const url = new URL(where, this.site.origin);
    const why = refusedPath(url.href, this.site);
    if (why) return { refused: why };
    const waited = await this.pace();
    try {
      await page.goto(url.href, { waitUntil: 'domcontentloaded', timeout: 45000 });
    } catch (e) {
      this.acted();
      return { target: { role: 'address', name: url.pathname }, waited, error: String(e.message).split('\n')[0] };
    }
    this.acted();
    await this.settle(page);
    return { target: { role: 'address', name: url.pathname }, waited, text: await this.afterAct(page, `went to ${url.pathname}`) };
  }

  async op_back(page) {
    const s = await this.session(page);
    const history = await within(s.cdp.send('Page.getNavigationHistory'), PAGE_ANSWERS_WITHIN, 'the page did not answer');
    if (history.currentIndex < 1) return { refused: 'nothing to go back to' };
    const previous = history.entries[history.currentIndex - 1].url;
    const why = refusedPath(previous, this.site);
    if (why) return { refused: `back leads to ${why}` };
    const waited = await this.pace();
    await page.goBack({ waitUntil: 'domcontentloaded', timeout: 15000 }).catch(() => {});
    this.acted();
    await this.settle(page);
    return { target: { role: 'address', name: shortUrl(previous, this.site) }, waited, text: await this.afterAct(page, 'went back') };
  }

  async op_wait(page, args) {
    const ms = Number(args[0]);
    if (!Number.isFinite(ms) || ms < 0 || ms > MOST_WAIT) return { refused: `wait takes 0 to ${MOST_WAIT} ms` };
    await sleep(ms);
    return { text: await this.afterAct(page, `waited ${ms} ms`) };
  }

  async op_shot(page, args) {
    const name = (args[0] || `shot-${this.n}`).replace(/[^A-Za-z0-9_-]/g, '').slice(0, 40) || `shot-${this.n}`;
    let file = path.join(this.shots, `${name}.png`);
    for (let i = 2; fs.existsSync(file); i++) file = path.join(this.shots, `${name}-${i}.png`);
    await page.screenshot({ path: file, timeout: PAGE_ANSWERS_WITHIN });
    return { text: file };
  }

  async op_mark(page, args) {
    const note = args.join(' ').trim().slice(0, 500);
    const n = this.hooks.mark(note, 'agent');
    return { text: `mark ${n} written` };
  }

  async op_quit() {
    setTimeout(() => this.hooks.stop('stopped by the agent'), 300);
    return { text: 'the recording ends' };
  }
}

function shortUrl(href, site) {
  try {
    const url = new URL(href);
    return url.origin === site.origin ? `${url.pathname}${url.search}`.slice(0, 100) : `${url.host}${url.pathname}`.slice(0, 100);
  } catch {
    return String(href).slice(0, 100);
  }
}

function writeWhole(file, text) {
  const temp = path.join(path.dirname(file), `.${path.basename(file)}.${process.pid}.tmp`);
  fs.writeFileSync(temp, text);
  fs.renameSync(temp, file);
}

// Frozen, so that nothing read later under --dev-reload can change how a
// paused request is handled.
Object.freeze(Driver.prototype);
Object.freeze(Driver);

module.exports = { Driver, Rules, floorBreak, pageSide, writeWhole, OPS, DEV_RELOAD_BANNER };

