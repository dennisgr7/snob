'use strict';
const fs = require('fs');
const crypto = require('crypto');

let salt = null;

function useSalt(bytes) {
  salt = Buffer.from(bytes);
}

function newSalt() {
  useSalt(crypto.randomBytes(32));
}

function canonical(value) {
  let v = String(value);
  for (let i = 0; i < 3 && /%[0-9A-Fa-f]{2}/.test(v); i++) {
    try {
      const decoded = decodeURIComponent(v);
      if (decoded === v) break;
      v = decoded;
    } catch { break; }
  }
  if (v.includes('\\')) {
    try { v = JSON.parse(`"${v.replace(/"/g, '\\"')}"`); } catch { /* not escaped JSON */ }
  }
  return v;
}

function hashOf(value) {
  if (!salt) salt = crypto.randomBytes(32);
  return crypto.createHmac('sha256', salt).update(canonical(value)).digest('hex').slice(0, 10);
}

// What stands in place of a redacted value: its length (or a name) and its hash.
function redacted(value, label) {
  return `<redacted:${label === undefined ? String(value).length : label}:h=${hashOf(value)}>`;
}

// One record, one line, whatever reads it: JSON.stringify leaves U+2028,
// U+2029 and U+0085 raw, and some readers end a line at each.
const BREAKS = new RegExp(`[${String.fromCharCode(0x85, 0x2028, 0x2029)}]`, 'g');
function jsonLine(value) {
  return JSON.stringify(value).replace(BREAKS, c => `\\u${c.charCodeAt(0).toString(16).padStart(4, '0')}`);
}

// Operations whose every value is authentication material: keep keys, drop values.
const AUTH = /Login|TwoStep|TwoFactor|2FA|one_tap|onetap|Cookie(Mutation|Query)|GetFrCookie|fxcal|ig_sso_users|accounts\/login|two_factor/i;
// Keys whose values are secret wherever they appear. `secret` and `encrypted`
// are the page config's `MRequestConfig.ajaxResponseToken`.
const SECRET_KEY = /^(claim|nonce|[a-z_]*_nonce|nonce_[a-z_]*|password|enc_password|[a-z_]*password[a-z_]*|verification_?code|verificationCode|code_?input|two_factor_identifier|identifier|login_nonce|trusted_device_nonce|fr|datr|mid|ig_did|csrftoken|sessionid|rur|shbid|shbts|ds_user_id_token|token|access_token|auth_token|fb_dtsg|fb_dtsg_ag|lsd|async_get_token|machine_id|session_key|cookie|encrypted_context|encryptedContext|tracking_token|organic_tracking_token|logging_info_token|secret|encrypted|logoutToken)$/i;

// Keys whose values are never compared, and so leave no hash.
const NEVER_COMPARED = /^(password|enc_password|[a-z_]*password[a-z_]*|verification_?code|verificationCode|code_?input|two_factor_identifier|identifier|login_nonce|trusted_device_nonce)$/i;

let redactions = 0;
// `bare`: no hash, the length alone.
function red(value, bare = false) {
  if (typeof value === 'string' && value.startsWith('<redacted')) return value;
  redactions++;
  if (bare) return `<redacted:${String(value).length}>`;
  return typeof value === 'string' ? redacted(value) : `<redacted:h=${hashOf(String(value))}>`;
}

const plain = x => typeof x === 'string' || typeof x === 'number';

function walk(v, all) {
  if (Array.isArray(v)) return v.map(x => walk(x, all));
  if (v && typeof v === 'object') {
    const out = {};
    for (const [k, x] of Object.entries(v)) {
      if (SECRET_KEY.test(k) && plain(x)) out[k] = red(String(x), all || NEVER_COMPARED.test(k));
      // The realtime socket's hello carries the session's claim in a list.
      else if (/^claims?$/i.test(k) && Array.isArray(x)) out[k] = x.map(c => (plain(c) ? red(String(c), all) : walk(c, all)));
      else out[k] = walk(x, all);
    }
    return out;
  }
  if (all && typeof v === 'string' && v.length > 0) return red(v, true);
  if (typeof v === 'string') return scrubText(v);
  return v;
}

// A JSON document that may carry a for(;;); guard, or several documents one
// to a line: a query with deferred parts is answered that way, and read as
// free text it would be scrubbed by the short key list only.
function scrubJsonText(text, all) {
  if (typeof text !== 'string') return text;
  const guard = text.startsWith('for (;;);') ? 'for (;;);' : '';
  const rest = text.slice(guard.length);
  try {
    return guard + JSON.stringify(walk(JSON.parse(rest), all));
  } catch { /* not one document */ }
  try {
    const each = rest.split('\n');
    if (each.length > 1) {
      return guard + each.map(line => (line.trim() ? JSON.stringify(walk(JSON.parse(line), all)) : line)).join('\n');
    }
  } catch { /* nor a document a line */ }
  return scrubText(text);
}

// Free text (HTML, JS, anything): key-based redaction that tolerates escaped quotes.
function scrubText(s) {
  if (typeof s !== 'string') return s;
  const keys = 'claim|[a-z_]*nonce[a-z_]*|enc_password|password|verification_code|verificationCode|two_factor_identifier|trusted_device_nonce|access_token|fr|csrf_token|csrftoken|sessionid|fb_dtsg|async_get_token|machine_id|token|encrypted_context|encryptedContext|(?:organic_)?tracking_token|logging_info_token|lsd|secret|encrypted|logoutToken';
  const re = new RegExp(`((?:\\\\*")(?:${keys})(?:\\\\*")\\s*:\\s*(?:\\\\*"))((?!<redacted)[^"\\\\]{6,})((?:\\\\*"))`, 'g');
  // A password's envelope first, whole and with no hash: in its version 0 it
  // is the password itself (`#PWD_INSTAGRAM_BROWSER:0:<time>:<password>`).
  let out = s.replace(/#PWD_[A-Z_]*BROWSER:\d+:\d+:[^"&\s\\]+/g, () => { redactions++; return '<redacted:pwd>'; });
  out = out.replace(re, (_, a, v, b) => {
    redactions++;
    const key = (/([A-Za-z_]+)\\*"\s*:\s*\\*"$/.exec(a) || [])[1] || '';
    return `${a}${NEVER_COMPARED.test(key) ? `<redacted:${v.length}>` : redacted(v)}${b}`;
  });
  out = out.replace(/((?:\\*")claims(?:\\*")\s*:\s*\[\s*(?:\\*"))((?!<redacted)[^"\\]{6,})/g, (_, a, v) => { redactions++; return `${a}${redacted(v)}`; });
  // The session's claim (`X-IG-WWW-Claim`) by its shape, wherever it sits: the
  // realtime socket's hello carries it in a `claims` array, which no key names.
  out = out.replace(/hmac_ttl\.\d+\.[A-Za-z0-9_-]{20,}/g, m => { redactions++; return `hmac_ttl.${redacted(m, 'claim')}`; });
  return scrubQuery(out);
}

// The same keys where JSON is not parsed and quotes are not quotes: the
// two-factor login's `encrypted_context` in an address (a query, a route
// sent in a form, a Referer), percent-encoded once or twice, and the tracking
// tokens inside percent-encoded JSON. A tracking token is a signed digest of
// the viewer's id and a post's.
const ENCODED = 'encrypted_context|encryptedContext|(?:organic_)?tracking_token|logging_info_token';
const QUOTE = '(?:%2522|%22|%255C%2522|%5C%22|\\\\*")';
const NOT_YET = '(?!%3Credacted|%253Credacted|<redacted)';
const IN_QUERY = new RegExp(
  `((?:^|[?&#;\\s"']|%26|%3F|%2526|%253F)(?:${ENCODED})(?:=|%3D|%253D))${NOT_YET}((?:(?!%26|%2526|%22|%2522|%5C|%255C)[^&#"'\\\\\\s<])+)`, 'g');
const IN_ENCODED_JSON = new RegExp(
  `(${QUOTE}(?:${ENCODED})${QUOTE}(?:%3A|%253A|:)${QUOTE})${NOT_YET}((?:(?!%22|%2522|%5C|%255C)[^"&\\\\\\s<])+)`, 'g');

function scrubQuery(s) {
  if (typeof s !== 'string' || !/encrypted_?context|tracking_token|logging_info_token/i.test(s)) return s;
  const hide = (_, key, value) => { redactions++; return `${key}${redacted(value)}`; };
  return s.replace(IN_QUERY, hide).replace(IN_ENCODED_JSON, hide);
}

// Every string of a value, at any depth.
function deep(v, f) {
  if (typeof v === 'string') return f(v);
  if (Array.isArray(v)) return v.map(x => deep(x, f));
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, deep(x, f)]));
  return v;
}

function scrubPost(post, all) {
  if (typeof post !== 'string' || !post) return post;
  // What record.js writes in place of a body it did not keep.
  if (/^<(binary|truncated|unavailable):/.test(post)) return post;
  const start = post.trim()[0];
  if (start === '{' || start === '[') return scrubJsonText(post, all);
  // Anything that is not a form (a multipart body, plain text) would come
  // out of URLSearchParams as one mangled key.
  if (!/^[^=&\s]+=/.test(post)) return all ? red(post, true) : scrubText(post);
  const params = new URLSearchParams(post);
  const out = new URLSearchParams();
  for (const [k, v] of params) {
    if (SECRET_KEY.test(k)) out.append(k, red(v, all || NEVER_COMPARED.test(k)));
    else if (k === 'variables' || k === 'params' || k === 'signed_body') out.append(k, scrubJsonText(v, all));
    else if (all && !/^(__[a-z]+|doc_id|fb_api_[a-z_]+|server_timestamps|av|dpr|jazoest|variables)$/.test(k)) out.append(k, red(v, true));
    else out.append(k, scrubText(v));
  }
  return out.toString();
}

// The operation's name wherever a request states it: the header, the copy
function namedIn(e) {
  const header = Object.entries(e.requestHeaders || {}).find(([k]) => k.toLowerCase() === 'x-fb-friendly-name');
  const field = typeof e.postData === 'string' ? /(?:^|&)fb_api_req_friendly_name=([^&]*)/.exec(e.postData) : null;
  return `${(header && header[1]) || ''} ${e.friendly || ''} ${field ? field[1] : ''}`;
}

function scrubEvent(e) {
  const all = AUTH.test(namedIn(e)) || AUTH.test(e.url || '');
  if ('postData' in e) e.postData = scrubPost(e.postData, all);
  if ('body' in e) e.body = e.kind === 'doc' ? scrubText(e.body) : scrubJsonText(e.body, all);
  if (e.url) e.url = scrubText(e.url);
  for (const key of Object.keys(e)) e[key] = deep(e[key], scrubQuery);
  return e;
}

const known = new Map();
let ordered = null;
let found = 0;

function learn(name, value) {
  if (typeof value !== 'string') return;
  const bare = value.trim().replace(/^"(.*)"$/, '$1');
  const label = String(name).replace(/[^A-Za-z0-9_-]/g, '_');
  const forms = new Set([bare]);
  try { forms.add(decodeURIComponent(bare)); } catch { }
  forms.add(encodeURIComponent(bare));
  for (const form of [...forms]) forms.add(JSON.stringify(form).slice(1, -1));
  const h = hashOf(bare);
  for (const form of forms) {
    if (form.length < 8 || /^\d+$/.test(form) || form.startsWith('<redacted') || known.has(form)) continue;
    known.set(form, `<redacted:${label}:h=${h}>`);
    ordered = null;
  }
}

function scrubKnown(v) {
  if (typeof v === 'string') {
    if (!known.size) return v;
    ordered = ordered || [...known].sort((a, b) => b[0].length - a[0].length);
    let out = v;
    for (const [value, marker] of ordered) {
      if (!out.includes(value)) continue;
      found++;
      out = out.split(value).join(marker);
    }
    return out;
  }
  if (Array.isArray(v)) return v.map(scrubKnown);
  if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, scrubKnown(x)]));
  return v;
}

function* lines(file) {
  const fd = fs.openSync(file, 'r');
  try {
    const chunk = Buffer.alloc(1 << 20);
    let held = [];
    for (;;) {
      const read = fs.readSync(fd, chunk, 0, chunk.length, null);
      if (!read) break;
      const data = chunk.subarray(0, read);
      let from = 0;
      for (let at = data.indexOf(10); at !== -1; at = data.indexOf(10, from)) {
        held.push(Buffer.from(data.subarray(from, at)));
        const line = Buffer.concat(held).toString('utf8');
        held = [];
        from = at + 1;
        if (line) yield line;
      }
      if (from < read) held.push(Buffer.from(data.subarray(from)));
    }
    const last = Buffer.concat(held).toString('utf8');
    if (last) yield last;
  } finally {
    fs.closeSync(fd);
  }
}

function sweep(file) {
  if (!known.size) return 0;
  const temp = `${file}.sweep`;
  const out = fs.openSync(temp, 'w');
  let changed = 0;
  try {
    for (const line of lines(file)) {
      const clean = jsonLine(scrubKnown(JSON.parse(line)));
      if (clean !== line) changed++;
      fs.writeSync(out, clean + '\n');
    }
  } finally {
    fs.closeSync(out);
  }
  if (changed) fs.renameSync(temp, file);
  else fs.unlinkSync(temp);
  return changed;
}

module.exports = {
  scrubEvent, scrubText, scrubQuery, learn, scrubKnown, sweep, lines, late: () => found,
  useSalt, newSalt, hashOf, redacted, jsonLine,
};

if (require.main === module) {
  const [input, output] = process.argv.slice(2);
  if (!input || !output) {
    console.error('usage: sanitize.js <in.jsonl> <out.jsonl>');
    process.exit(2);
  }
  newSalt();
  const out = fs.openSync(output, 'w');
  let count = 0;
  let broken = 0;
  for (const line of lines(input)) {
    let event;
    try { event = JSON.parse(line); } catch { broken++; continue; }
    fs.writeSync(out, jsonLine(scrubEvent(event)) + '\n');
    count++;
  }
  fs.closeSync(out);
  console.error(`events ${count}, redactions ${redactions}${broken ? `, ${broken} broken lines left out` : ''}; the salt was kept in memory only`);
}
