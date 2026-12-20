'use strict';

const { refusedPath, siteOf } = require('./net');

const REFUSED_WORDS = [
  'follow', 'follow back', 'following', 'unfollow', 'requested', 'request', 'requests',
  'like', 'unlike', 'save', 'unsave', 'remove', 'reply', 'share', 'send', 'message', 'messages',
  'block', 'unblock', 'restrict', 'unrestrict', 'mute', 'unmute', 'report', 'delete', 'edit',
  'add', 'add to story', 'add to your story', 'create', 'new post', 'log out', 'logout',
  'switch account', 'switch accounts', 'accept', 'confirm', 'turn on', 'allow', 'repost',
  'not interested', 'hide', 'archive', 'pin', 'unpin', 'copy link', 'favorites', 'close friends',
  'vote', 'subscribe', 'join', 'approve', 'decline', 'react', 'reaction', 'reactions', 'tag',
  'ignore', 'dismiss',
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

function refusedName(text) {
  const said = fold(text);
  const found = REFUSED.exec(said);
  if (found) return found[2];
  const whole = once(said);
  if (WHOLE_NAMES.includes(whole)) return whole;
  return null;
}

function refusedWords(text) {
  return [...fold(text).matchAll(REFUSED_ALL)].map(m => m[2]);
}

const ROLE_REFUSED = new Set(['checkbox', 'switch', 'radio', 'select', 'menuitemcheckbox', 'menuitemradio']);
const SEEKS = new Set(['slider', 'progressbar']);
const TYPED_ROLES = new Set(['textbox', 'searchbox', 'combobox']);
const READ_ROLES = new Set(['text', 'heading', 'img', 'video']);

const LIKE_CONTROLS = new Set(['like', 'unlike', 'me gusta', 'ya no me gusta']);
const LIKE_ICON_AT_LEAST = 18;
const SHARE_OPENERS = new Set(['share', 'share post', 'compartir', 'compartir publicacion']);
const PLAYER = new Set(['mute', 'unmute', 'audio is muted', 'audio is playing', 'toggle audio', 'sound on', 'sound off',
  'turn sound on', 'turn sound off', 'play', 'pause', 'volume', 'adjust volume', 'silenciar', 'activar sonido',
  'desactivar sonido', 'el audio esta silenciado', 'el audio se esta reproduciendo', 'reproducir', 'pausar',
  'volumen', 'ajustar el volumen']);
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

function allowedBy(c, parts, { likes = false, shareSheet = false } = {}) {
  if (likes && parts.every(p => LIKE_CONTROLS.has(p)) && (c.icon || 0) >= LIKE_ICON_AT_LEAST) return 'heart';
  if (shareSheet && !c.inDialog && parts.every(p => SHARE_OPENERS.has(p))) return 'share';
  if (c.nearVideo && !c.inDialog && parts.every(playerPart)) return 'player';
  if (parts.every(p => FEED_TABS.has(p)) && (TAB_ROLES.has(c.role) || c.inTabs)) return 'tab';
  return null;
}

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
    if (c.role === 'video') continue;
    const parts = partsOf(c.words);
    if (parts.length && allowedBy(c, parts, opts)) {
      if (i === 0) ruled = true;
      continue;
    }
    const word = refusedName(c.words);
    if (word) return `its name says "${word}"`;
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

function judgePoint(p, mode, site = siteOf(), opts = {}) {
  const passive = mode === 'hover' || mode === 'wheel';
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
