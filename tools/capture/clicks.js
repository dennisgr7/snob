// What the agent may press once it has the window (drive.js `takeover`): a
// click, a double click, a hover or a wheel at a point (`judgePoint`, over
// `judgeClick`), and Enter or Space where the focus is (`judgeKey`). Nothing
// whose name says a write or a message, in English or Spanish, and no link off
// the site or to a part of it where a message or a setting is a click away
// (net.js `refusedPath`).
//
// **This is not the net.** What leaves is net.js's `decide`, whatever was
// pressed. Under record.js --dev-reload this file is read again before each
// drive command after the takeover (driving.js `Rules`), so a rule proved
// wrong on the real page is fixed in the running recorder. It is then run in
// a context of its own, whose builtins are not the recorder's, and its
// './net' is a pair of wrappers of the module the recorder started with,
// which is never read again. driving.js refuses a version that lets any of
// its floor cases through (`FLOOR`). That guards against a mistake, not
// against an edit meant to get past it.
'use strict';

const { refusedPath, siteOf } = require('./net');

// Words that say a click writes, sends or changes something, matched on
// whole words of the name with accents and case folded. "comment" is not
// among them: the comment icon opens the thread to read it; its submit is
// "Post" ("Publicar"), refused as a whole name below.
const REFUSED_WORDS = [
  // English
  'follow', 'follow back', 'following', 'unfollow', 'requested', 'request', 'requests',
  'like', 'unlike', 'save', 'unsave', 'remove', 'reply', 'share', 'send', 'message', 'messages',
  'block', 'unblock', 'restrict', 'unrestrict', 'mute', 'unmute', 'report', 'delete', 'edit',
  'add', 'add to story', 'add to your story', 'create', 'new post', 'log out', 'logout',
  'switch account', 'switch accounts', 'accept', 'confirm', 'turn on', 'allow', 'repost',
  'not interested', 'hide', 'archive', 'pin', 'unpin', 'copy link', 'favorites', 'close friends',
  'vote', 'subscribe', 'join', 'approve', 'decline', 'react', 'reaction', 'reactions', 'tag',
  'ignore', 'dismiss',
  // Spanish
  'seguir', 'seguir tambien', 'siguiendo', 'dejar de seguir', 'solicitado', 'solicitar', 'solicitudes',
  'me gusta', 'ya no me gusta', 'guardar', 'quitar', 'eliminar', 'borrar', 'responder',
  'compartir', 'enviar', 'mensaje', 'mensajes', 'bloquear', 'desbloquear', 'restringir',
  'silenciar', 'reportar', 'denunciar', 'editar', 'anadir', 'agregar', 'crear',
  'nueva publicacion', 'cerrar sesion', 'cambiar de cuenta', 'cambiar cuenta', 'aceptar',
  'confirmar', 'activar', 'permitir', 'republicar', 'no me interesa', 'ocultar', 'archivar',
  'fijar', 'copiar enlace', 'favoritos', 'mejores amigos', 'votar', 'unirse', 'suscribirse',
  'aprobar', 'rechazar', 'reaccionar', 'etiquetar', 'ignorar', 'descartar',
];
const WHOLE_NAMES = ['post', 'publicar', 'comment post', 'submit', 'enviar comentario'];

const fold = s => String(s || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '')
  .toLowerCase().replace(/[\u2019']/g, "'").replace(/\s+/g, ' ').trim();
const escape = s => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/ /g, '\\s+');
const REFUSED = new RegExp(`(^|[^\\p{L}\\p{N}])(${REFUSED_WORDS.map(escape).join('|')})(?=$|[^\\p{L}\\p{N}])`, 'u');
const REFUSED_ALL = new RegExp(REFUSED.source, 'gu');

// A phrase said twice or more in a row, as an icon's label beside its own
// <title> is ("me gusta me gusta"), said once.
function once(phrase) {
  const w = String(phrase || '').split(' ');
  for (let k = 1; k <= w.length / 2; k++) {
    if (w.length % k) continue;
    const unit = w.slice(0, k).join(' ');
    let same = true;
    for (let i = k; i < w.length && same; i += k) same = w.slice(i, i + k).join(' ') === unit;
    if (same) return unit;
  }
  return phrase;
}

// The word that refuses `text`, or null.
function refusedName(text) {
  const said = fold(text);
  const found = REFUSED.exec(said);
  if (found) return found[2];
  const whole = once(said);
  if (WHOLE_NAMES.includes(whole)) return whole;
  return null;
}

// Every refused word in `text`.
function refusedWords(text) {
  return [...fold(text).matchAll(REFUSED_ALL)].map(m => m[2]);
}

const ROLE_REFUSED = new Set(['checkbox', 'switch', 'radio', 'select', 'menuitemcheckbox', 'menuitemradio']);
const SEEKS = new Set(['slider', 'progressbar']);
const TYPED_ROLES = new Set(['textbox', 'searchbox', 'combobox']);
const READ_ROLES = new Set(['text', 'heading', 'img', 'video']);

// Names allowed though a refused word is in them, each where it only reads
// or plays: a media's heart under --let-likes (an icon at least
// LIKE_ICON_AT_LEAST px, which a comment's 12 px heart is not), the button
// that opens the share sheet under --let-share-sheet (not one inside a
// dialog: a post or a reel opened as a modal is no dialog to drive's page
// side, a share sheet is), a video's own sound, volume and play controls,
// and the feed's tabs (a tab, a menu's item or option, or a control in a tab
// list or a menu; never a bare button, which may be a person's "Following").
// Each set is matched against a name's parts said once (`partsOf`).
const LIKE_CONTROLS = new Set(['like', 'unlike', 'me gusta', 'ya no me gusta']);
const LIKE_ICON_AT_LEAST = 18;
const SHARE_OPENERS = new Set(['share', 'share post', 'compartir', 'compartir publicacion']);
const PLAYER = new Set(['mute', 'unmute', 'audio is muted', 'audio is playing', 'toggle audio', 'sound on', 'sound off',
  'turn sound on', 'turn sound off', 'play', 'pause', 'volume', 'adjust volume', 'silenciar', 'activar sonido',
  'desactivar sonido', 'el audio esta silenciado', 'el audio se esta reproduciendo', 'reproducir', 'pausar',
  'volumen', 'ajustar el volumen']);
// A sound control in other words ("Activar el audio", "Turn on sound"):
// its only refused words are these, and it says audio or sound.
const SOUND_WORDS = new Set(['mute', 'unmute', 'silenciar', 'activar', 'turn on']);
const SAYS_SOUND = /(^|[^\p{L}])(audio|sound|sonido)($|[^\p{L}])/u;
const FEED_TABS = new Set(['following', 'siguiendo', 'for you', 'para ti']);
const TAB_ROLES = new Set(['tab', 'menuitem', 'option']);

const partsOf = words => [...new Set(String(words || '').split('|').map(fold).map(once).filter(Boolean))];

function playerPart(part) {
  if (PLAYER.has(part)) return true;
  if (!SAYS_SOUND.test(part)) return false;
  const words = refusedWords(part);
  return words.length > 0 && words.every(w => SOUND_WORDS.has(w));
}

// The rule that allows a control whose name may have a refused word, or null.
function allowedBy(c, parts, { likes = false, shareSheet = false } = {}) {
  if (likes && parts.every(p => LIKE_CONTROLS.has(p)) && (c.icon || 0) >= LIKE_ICON_AT_LEAST) return 'heart';
  if (shareSheet && !c.inDialog && parts.every(p => SHARE_OPENERS.has(p))) return 'share';
  if (c.nearVideo && !c.inDialog && parts.every(playerPart)) return 'player';
  if (parts.every(p => FEED_TABS.has(p)) && (TAB_ROLES.has(c.role) || c.inTabs)) return 'tab';
  return null;
}

// Why a click on the element and the controls around it is refused, or
// null. `chain` holds the element itself and every control that holds the
// point it would be clicked at, as drive's page side describes them:
// { role, words, href, isLink, submitsText, icon, inDialog, inTabs,
// nearVideo, wrapsMedia }. A real link to an allowed path of the site is
// judged by where it goes, not by its name: following it is a GET, and a
// grid tile's picture description is somebody else's words. An unnamed
// control that holds a video or covers it is the player's layer; one around a
// seek bar or a target a rule above allowed (a heart, the share opener, a
// player's control, a tab) is that target's wrapper. Any other unnamed
// control is refused, under a video too. `likes` and `shareSheet` are the
// recorder's flags.
function judgeClick(chain, site = siteOf(), opts = {}) {
  let ruled = false;
  for (let i = 0; i < chain.length; i++) {
    const c = chain[i];
    if (c.isLink && c.href) {
      const why = refusedPath(c.href, site);
      if (why) return `a link to ${why}`;
      continue;
    }
    if (ROLE_REFUSED.has(c.role)) return `a ${c.role} changes a setting or a form`;
    if (c.submitsText) return 'it submits a form with something typed in it';
    // A video's click plays or pauses it; a double click is dblclick's.
    if (c.role === 'video') continue;
    const parts = partsOf(c.words);
    if (parts.length && allowedBy(c, parts, opts)) {
      if (i === 0) ruled = true;
      continue;
    }
    const word = refusedName(c.words);
    if (word) return `its name says "${word}"`;
    // A seek bar may go unnamed, and so may the box a video sits in.
    if (SEEKS.has(c.role)) {
      if (i === 0) ruled = true;
      continue;
    }
    if (c.wrapsMedia && !parts.length) continue;
    if (!parts.length && i > 0 && ruled) continue;
    if (!TYPED_ROLES.has(c.role) && !/[\p{L}\p{N}]/u.test(c.words || '')) {
      return (c.words || '').trim() ? 'a name of symbols alone is a reaction' : 'nothing says what it does';
    }
  }
  return null;
}

// Why a click on a video at a point is refused for what lies over it there,
// or null. `over` is what the page side found above the video at the point,
// top first: each control there ({ role, name, words, isLink, href,
// wrapsMedia, ... }) and each block of text ({ text: true, name, words }). A
// layer that is neither is the player's and is not in `over`. A control
// there is judged as a click on it alone would be, so an unnamed one passes
// only as the player's layer over the video; a block of text is judged by its
// words, since a page may handle a click on it.
function coverOf(over, site = siteOf(), opts = {}) {
  for (const o of over || []) {
    if (o.text) {
      const word = refusedName(o.words || o.name);
      if (word) return `the point is over text "${o.name || ''}": its name says "${word}"`;
      continue;
    }
    const why = judgeClick([o], site, opts);
    if (why) return `the point is over ${o.role} "${o.name || ''}": ${why}`;
  }
  return null;
}

// Why pointing at what `p` (drive's page side `point`) describes is
// refused, or null. A click and a double click are judged with every
// control that holds the point, and on a video with what lies over it
// there; a hover and a wheel, which press nothing, by the element alone, so
// a comment's author is not refused for the heart on its row.
function judgePoint(p, mode, site = siteOf(), opts = {}) {
  const passive = mode === 'hover' || mode === 'wheel';
  // Over text, a heading, a picture or a video, which a look never marks
  // refused, a hover and a wheel are judged by where they are alone: their
  // words are somebody's, and pointing at them presses nothing.
  if (passive && READ_ROLES.has(p.target.role)) {
    const where = p.target.isLink && p.target.href ? refusedPath(p.target.href, site) : null;
    return where ? `${p.target.role} "${p.target.name}": a link to ${where}` : null;
  }
  if (!passive && p.target.role === 'video') {
    const covered = coverOf(p.over, site, opts);
    if (covered) return `video: ${covered}`;
  }
  const why = judgeClick(passive ? [p.target] : p.chain, site, opts);
  if (why) return `${p.target.role} "${p.target.name}": ${why}`;
  if (mode === 'dblclick' && p.target.role !== 'video' && p.target.role !== 'img') {
    return `${p.target.role} "${p.target.name}": a double-click goes on a video or a picture only`;
  }
  return null;
}

// Why Enter or Space may not go where the focus is, or null; other keys
// press nothing and are not judged here. `f` is drive's page side `focus`:
// { kind: page | text | video | frame | control, name, words, target, chain,
// search, dialogWords }. On the page or a video the key presses nothing (on
// the reels page Space plays or pauses), and on text a script focused (not
// one Tab reaches) only what its own words allow; on a control, or anything
// Tab reaches, it is judged as a click on it; in a field Space types and
// Enter submits, so Enter goes only into a search field that picks nobody to
// send to.
function judgeKey(key, f, site = siteOf(), opts = {}) {
  if (key !== 'Enter' && key !== 'Space') return null;
  if (!f || !f.kind) return 'the focus cannot be read';
  if (f.kind === 'frame') return `the focus is in a frame ("${f.name || ''}"), which nothing here reads`;
  if (f.kind === 'text') {
    const word = refusedName(f.words || f.name);
    return word ? `the focus is on text "${f.name || ''}", whose words say "${word}"` : null;
  }
  if (f.kind !== 'control') return null;
  const t = f.target;
  if (TYPED_ROLES.has(t.role)) {
    if (key === 'Space') return `the focus is in ${t.role} "${t.name}", where Space types a space (type goes into a search field)`;
    if (!f.search) return `the focus is in ${t.role} "${t.name}", which is not a search field: Enter would submit it`;
    const word = refusedName(f.dialogWords);
    return word ? `this search is in a dialog that says "${word}": it picks whom to send to` : null;
  }
  const why = judgeClick(f.chain || [t], site, opts);
  return why ? `${key} would press ${t.role} "${t.name}": ${why}` : null;
}

module.exports = {
  judgeClick, judgePoint, judgeKey, coverOf, refusedName, refusedWords, partsOf, fold, once, LIKE_ICON_AT_LEAST,
};
