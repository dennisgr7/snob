// The loopback trial of drive mode: serves fixture.js on 127.0.0.1, starts
// record.js on it under --test-site with the pace on, drives it through
// drive.js as an agent would, and checks from events.jsonl and from the
// fixture's own log what reached the server and what was held back:
//
//     node tools/capture/trial.js [port] [work dir] [sessions]
//
// Three sessions (`sessions` names some of them, comma-separated: net,
// likes, real): the read-only net as it is by default; the likes opening
// (--let-likes 2 --let-share-sheet) on the fixture's reels page, with the
// video's state, the double click, the click at a fraction, the wheel, a
// request never answered and the sockets' closes; and the reels page's
// markup as the real site gave it (/reels/real/) under --dev-reload, run from
// a copy of this directory whose rules the trial edits as it drives. It
// reaches nothing but loopback, and opens no window: the recorder is headless
// under --test-site. About four minutes, then two, then three. Each check
// prints ok or FAIL, and the exit status is the number of failures.
'use strict';

const { spawn, execFile } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');
const http = require('http');

const port = Number(process.argv[2] || 8799);
const work = path.resolve(process.argv[3] || fs.mkdtempSync(path.join(os.tmpdir(), 'snob-trial-')));
const sessions = new Set((process.argv[4] || 'net,likes,real').split(','));
const origin = `http://127.0.0.1:${port}`;
const drive = path.join(work, 'drive');
const rec = path.join(work, 'rec');
const serverLog = path.join(work, 'server.jsonl');
const here = __dirname;
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

let failures = 0;
const check = (ok, what, detail = '') => {
  if (!ok) failures++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}${detail ? `  (${detail})` : ''}`);
};

const transcript = [];
// The drive directory of the session being driven.
let DIR = drive;
function driveOp(...args) {
  return new Promise(resolve => {
    const began = Date.now();
    execFile(process.execPath, [path.join(here, 'drive.js'), DIR, ...args], { timeout: 120000 }, (err, stdout, stderr) => {
      const code = err ? (typeof err.code === 'number' ? err.code : 9) : 0;
      const text = `${stdout}${stderr}`.trim();
      transcript.push({ args, code, ms: Date.now() - began, text });
      console.log(`  $ drive ${args.join(' ')}  -> exit ${code} in ${((Date.now() - began) / 1000).toFixed(1)} s\n${text.split('\n').slice(0, 6).map(l => `      ${l}`).join('\n')}`);
      resolve({ code, text });
    });
  });
}

// The numbers of the entries of a look whose line matches, and the first.
function entries(look, re) {
  const found = [];
  for (const line of look.split('\n')) {
    const m = /^\s*(\d+) /.exec(line);
    if (m && re.test(line)) found.push(m[1]);
  }
  return found;
}
const entry = (look, re) => entries(look, re)[0] || null;

const get = p => new Promise(resolve => http.get(`${origin}${p}`, r => { r.resume(); r.on('end', resolve); }).on('error', resolve));

// Every file under the work directory whose name says salt.
function saltFiles(dir = work) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap(d => (d.isDirectory() ? saltFiles(path.join(dir, d.name))
    : /salt/i.test(d.name) ? [path.join(dir, d.name)] : []));
}

function readJsonl(file) {
  if (!fs.existsSync(file)) return [];
  return fs.readFileSync(file, 'utf8').split('\n').filter(Boolean).map(l => JSON.parse(l));
}

// The first session: the read-only net as it is by default.
async function netSession() {
  DIR = drive;
  const recorder = spawn(process.execPath, [path.join(here, 'record.js'), `${origin}/direct/inbox/`, '--test-site', origin,
    '--drive', drive, '--out', rec, '--ws-payloads', '64'], { stdio: ['pipe', 'ignore', 'pipe'] });
  let recorderSaid = '';
  recorder.stderr.on('data', d => { recorderSaid += d; });
  const ended = new Promise(resolve => recorder.on('exit', code => resolve(code)));
  for (let i = 0; i < 100 && !fs.existsSync(path.join(drive, 'recorder.json')); i++) await sleep(200);

  // The owner's phase: nothing held back, and the agent may only look.
  await sleep(6000);
  recorder.stdin.write('the owner looks around\n');
  const early = await driveOp('click', '1');
  check(early.code === 1 && /takeover first/.test(early.text), 'an act before the takeover is refused');
  check((await driveOp('quit')).code === 1, 'quit before the takeover is refused');
  check((await driveOp('look')).code === 0, 'a look before the takeover runs');

  const take = await driveOp('takeover');
  const takenAt = Date.now();
  check(take.code === 0 && /\/direct\/inbox\/ is messages/.test(take.text), 'the takeover says the tab shows a refused page');

  // A tab left on /direct/ at the takeover: only goto and back.
  let look = (await driveOp('look')).text;
  const row = entry(look, /alice/);
  check(!!row && /alice.*\[refused\]/.test(look) && /every entry is refused/.test(look), 'a look on /direct/ marks every entry refused');
  check((await driveOp('click', row || '1')).code === 1, 'a thread row on /direct/ is not clicked');
  check((await driveOp('scroll', '200')).code === 1, 'no scroll on /direct/');
  check((await driveOp('press', 'ArrowDown')).code === 1, 'no key on /direct/');
  check((await driveOp('goto', '.')).code === 0, 'goto leaves /direct/');

  look = (await driveOp('look')).text;
  for (const [re, name] of [[/button "Follow" .*\[refused\]|button "Follow"\s*\[refused\]/, 'Follow'], [/"Seguir".*\[refused\]/, 'Seguir'],
    [/"Me gusta".*\[refused\]/, 'Me gusta'], [/"Like".*\[refused\]/, 'Like'], [/"Save".*\[refused\]/, 'Save'],
    [/"Post".*\[refused\]/, 'Post'], [/"Messages" \/direct\/inbox\/.*\[refused\]/, 'Messages']]) {
    check(re.test(look), `the look marks ${name} refused`);
  }
  check(/\[search\]/.test(look) && /h1 "A profile"/.test(look), 'the look shows headings and search fields');
  for (const name of [/button "Follow"/, /"Seguir"/, /"Me gusta"/]) {
    const n = entry(look, name);
    const r = await driveOp('click', n || '999');
    check(r.code === 1, `click on ${name.source} is refused`, r.text.split('\n')[0]);
  }
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /"Next"/))).code === 0, 'Next is clicked (its story seen is held)');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /"Load more"/))).code === 0, 'Load more is clicked (a read)');
  const dbl = await driveOp('dblclick', '1');
  check(dbl.code === 1 && /--let-likes/.test(dbl.text), 'without --let-likes there is no double click', dbl.text.split('\n')[0]);

  // A link that redirects into /direct/.
  look = (await driveOp('look')).text;
  const went = await driveOp('click', entry(look, /"Go somewhere"/));
  check(went.code === 0 && /now \/direct\/inbox\//.test(went.text) && /only goto and back/.test(went.text), 'a redirect into /direct/ is said');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /alice/) || '1')).code === 1, 'a thread row reached by a redirect is not clicked');
  check((await driveOp('back')).code === 0, 'back leaves it');

  // A goto that fails still holds the next act back.
  const noContent = await driveOp('goto', 'nocontent/');
  check(noContent.code === 2, 'a goto answered 204 fails', noContent.text.split('\n')[0]);
  await driveOp('goto', 'nocontent/');
  await driveOp('scroll', '100');

  // Typing, and the focus moved away while keys go.
  look = (await driveOp('look')).text;
  const typedPeople = await driveOp('type', entry(look, /"Search people"/), 'somebody slowly');
  check(typedPeople.code === 1 && /stopped after \d+ of 15/.test(typedPeople.text), 'typing stops when the focus leaves the search field', typedPeople.text.split('\n')[0]);
  look = (await driveOp('look')).text;
  check((await driveOp('type', entry(look, /"Search input"/), 'ab')).code === 0, 'typing into a search field');
  look = (await driveOp('look')).text;
  const toComment = await driveOp('type', entry(look, /"Add a comment/) || '1', 'hi');
  check(toComment.code === 1 && /not a search field|says "add"/.test(toComment.text), 'typing into the comment box is refused', toComment.text);
  // A hover answers as soon as it ends, so the Enter after it waits out
  // most of the pace, and the focus is moved in that wait.
  await driveOp('hover', entry(look, /"Search input"/));
  const enter = driveOp('press', 'Enter');
  await sleep(600);
  await get('/ctl/steal');
  const pressed = await enter;
  check(pressed.code === 1 && /Enter not pressed/.test(pressed.text), 'Enter is not pressed once the focus moved during the wait', pressed.text.split('\n')[0]);
  const spaceInField = await driveOp('press', 'Space');
  check(spaceInField.code === 1 && /types a space/.test(spaceInField.text), 'Space is not pressed in the comment box', spaceInField.text.split('\n')[0]);

  // The share sheet: its search picks whom to send to.
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /"More options"/))).code === 0, 'More options opens the share sheet');
  look = (await driveOp('look')).text;
  check(/"Send" .*\[refused\]|"Send"\s*\[dialog\] \[refused\]/.test(look), 'Send is refused in the sheet');
  const sheetType = await driveOp('type', entry(look, /\[search\] \[dialog\]/) || '1', 'fr');
  check(sheetType.code === 1 && /send/i.test(sheetType.text), 'typing into the share sheet search is refused', sheetType.text.split('\n')[0]);
  await driveOp('press', 'Escape');
  look = (await driveOp('look')).text;
  await driveOp('click', entry(look, /"Open the followers"/));
  check((await driveOp('scroll', '600', '--in-dialog')).code === 0, 'scroll in a dialog');
  await driveOp('press', 'Escape');

  // Ways out of a page: a ping, a popup, a form's navigation, leaving.
  look = (await driveOp('look')).text;
  await driveOp('click', entry(look, /"A post with ping"/));
  await driveOp('back');
  look = (await driveOp('look')).text;
  await driveOp('click', entry(look, /"Open the form"/));
  await driveOp('goto', '.');
  look = (await driveOp('look')).text;
  const popup = await driveOp('click', entry(look, /"Open a popup"/));
  check(/a new tab opened: \/popup\//.test(popup.text), 'a click that opens a tab says so');
  await driveOp('goto', 'explore/');
  look = (await driveOp('look')).text;
  check(/link "Photo by someone[^"]*" \/p\/post0\//.test(look) && !/\/p\/post0\/ \[refused\]/.test(look), 'a grid tile is a link, not refused for its picture\'s words');
  look = (await driveOp('goto', 'many/')) && (await driveOp('look')).text;
  check(/more past 80/.test(look) && look.split('\n').filter(l => /^\s*\d+ /.test(l)).length === 80, 'a look is bounded at 80 entries');
  check((await driveOp('goto', 'accounts/edit/')).code === 1, 'goto /accounts/ is refused');
  check((await driveOp('goto', 'https://www.instagram.com/')).code === 1, 'goto off the site is refused');
  const shot = await driveOp('shot', 'many');
  check(shot.code === 0 && fs.existsSync(shot.text.trim()), 'a shot is saved');

  // A page that holds the renderer: the command is bounded, the channel
  // stays, and quit is taken even while a command runs.
  await driveOp('goto', '.');
  look = (await driveOp('look')).text;
  const busyAt = Date.now();
  const busy = await driveOp('click', entry(look, /"Busy for a while"/));
  check(busy.code === 2 && /did not answer within 30 s/.test(busy.text), 'a click the page holds is answered within its bound', `${((Date.now() - busyAt) / 1000).toFixed(1)} s`);
  check(/still stuck/.test((await driveOp('look')).text), 'while it is stuck, a look is refused');
  await sleep(Math.max(0, busyAt + 48000 - Date.now()));
  const waiting = driveOp('wait', '20000');
  await sleep(2500);
  const quitAt = Date.now();
  const quit = await driveOp('quit');
  const code = await ended;
  check(quit.code === 0 && Date.now() - quitAt < 8000, 'quit is taken while a wait runs, and the recording ends', `${((Date.now() - quitAt) / 1000).toFixed(1)} s, recorder exit ${code}`);
  await waiting;
  await sleep(300);

  // What reached the server, and what the recording says.
  const events = readJsonl(path.join(rec, 'events.jsonl'));
  const takeover = events.find(e => e.kind === 'takeover');
  const T = takeover ? Date.parse(takeover.t) : takenAt;
  const arrived = readJsonl(serverLog);
  const before = arrived.filter(a => Date.parse(a.t) < T - 200);
  const after = arrived.filter(a => Date.parse(a.t) > T + 200);
  const named = (list, re) => list.filter(a => re.test(a.friendly || '') || re.test(a.path));
  check(named(before, /AutoFiredMutation/).length > 0 && named(before, /SharedWorkerMutation/).length > 0 && named(before, /IGDThreadDetailQuery/).length > 0,
    'in the owner\'s phase nothing is held back');
  for (const re of [/Mutation/, /\/reel\/seen/, /inbox_seen/, /\/web\/likes\//, /comments\/1\/add/, /IGDThreadDetailQuery/,
    /clicked=(Follow|Seguir|Me%20gusta|Save|Send|alice|DOUBLE)/, /comment_len/]) {
    const got = named(after, re);
    check(got.length === 0, `after the takeover nothing matching ${re.source} reached the server`, got.slice(0, 3).map(a => `${a.method} ${a.friendly || a.path}`).join(', '));
  }
  for (const re of [/PolarisTimerReadQuery/, /FromTheWorkerQuery/, /SharedWorkerQuery/, /IGDChatTabsJewelOffMsysQuery/, /^\/ajax\/bz/, /unified_cvc/, /PolarisProfilePostsQuery/]) {
    check(named(after, re).length > 0, `after the takeover ${re.source} still reaches the server`);
  }
  const held = events.filter(e => e.kind === 'held');
  const heldName = e => e.friendly || (/fb_api_req_friendly_name=([^&]*)/.exec(e.postData || '') || [])[1] || new URL(e.url).pathname;
  for (const name of ['SharedWorkerMutation', 'UnloadKeepaliveMutation', 'UnloadBeaconMutation', '/api/v1/stories/reel/seen', 'CrossOriginFrameMutation',
    'FormNavMutation', '/api/v1/web/likes/1/like/', 'IGDThreadDetailQuery', 'ThroughTheServiceWorkerMutation', 'FromTheWorkerMutation',
    'PolarisStoriesV3SeenMutation', 'PolarisAutoFiredMutation', '/api/v1/news/inbox_seen/']) {
    check(held.some(e => heldName(e) === name), `held and recorded: ${name}`);
  }
  check(held.some(e => new URL(e.url).hostname === 'localhost' && e.postBytes > 0), 'held and recorded: a POST off the site, by its size only');
  check(held.some(e => e.from === 'shared_worker'), 'a held request says it came from the shared worker');
  check(events.some(e => e.kind === 'req' && e.via === 'browser' && /SharedWorkerQuery/.test(e.postData || '')), 'the shared worker\'s reads are recorded too');
  check(held.every(e => typeof e.postData === 'string' || e.postBytes !== undefined || e.method === 'GET'), 'a held request keeps its body');
  check(events.some(e => e.kind === 'ws' && e.ev === 'sent' && typeof e.body === 'string') &&
    !JSON.stringify(events).includes('a-secret-in-a-frame') && !JSON.stringify(events).includes('a-token-from-the-server'),
  'websocket frames keep their first bytes, with the tokens redacted');

  // The pace: from one act's end (or its start, if it never ended) to the next one's start.
  const acts = events.filter(e => e.kind === 'drive' && e.input).sort((a, b) => Date.parse(a.input) - Date.parse(b.input));
  const gaps = [];
  for (let i = 1; i < acts.length; i++) {
    const prev = Date.parse(acts[i - 1].done || acts[i - 1].input);
    gaps.push({ gap: Date.parse(acts[i].input) - prev, from: acts[i - 1].op, to: acts[i].op });
  }
  const least = gaps.reduce((a, b) => (b.gap < a.gap ? b : a), { gap: Infinity });
  check(gaps.length > 15 && least.gap >= 1500, 'every gap between two acts is at least 1.5 s',
    `${gaps.length} gaps, least ${least.gap} ms (${least.from} -> ${least.to})`);
  const nc = arrived.filter(a => a.path === '/nocontent/').map(a => Date.parse(a.t));
  check(nc.length === 2 && nc[1] - nc[0] >= 1500, 'two failing gotos in a row are paced', nc.length === 2 ? `${nc[1] - nc[0]} ms apart` : `${nc.length} arrived`);
  const drives = events.filter(e => e.kind === 'drive');
  // But the wait that quit cut short.
  check(drives.length >= transcript.length - 1, 'every command is a drive event', `${drives.length} events, ${transcript.length} commands`);
  check(/The agent has the window/.test(recorderSaid) && /your\s+clicks pass through the same network net/.test(recorderSaid.replace(/\n\s*/g, ' ')),
    'the recorder\'s terminal says the agent has the window and what the owner\'s clicks pass through');
  // What the recording now keeps of itself.
  check(events[0] && events[0].kind === 'start' && events[0].allowed && events[0].allowed.playReports.letThrough === true &&
    events[0].allowed.letLikes === 0, 'the first event says the play reports are let through, and no likes');
  const typedEvents = events.filter(e => e.kind === 'user' && e.ev === 'typed');
  check(typedEvents.length > 0 && typedEvents.every(e => Array.isArray(e.at) && e.at.length === e.chars && typeof e.first === 'string'),
    'typed keys keep a time each, and no character', `${typedEvents.length} runs`);
  const looks = events.filter(e => e.kind === 'drive' && e.op === 'look' && e.look);
  check(looks.length > 5 && looks.some(e => e.look.entries.some(x => x.refused && x.name)), 'a look keeps its entries and why each refused one is');
  const closes = events.filter(e => e.kind === 'ws' && e.ev === 'close');
  check(closes.some(e => /moved on/.test(e.why || '')) && closes.some(e => /ended/.test(e.why || '')), 'a websocket\'s close is written when its page moves on and at the end',
    [...new Set(closes.map(e => e.why))].join('; '));
  check(!saltFiles().length && /:h=[0-9a-f]{10}>/.test(JSON.stringify(events)) && /The salt of its redaction hashes is kept in memory only/.test(recorderSaid),
    'redacted values carry a hash, and the salt is written nowhere', saltFiles().join(', '));
  fs.writeFileSync(path.join(work, 'recorder.txt'), recorderSaid);
}

async function main() {
  // The logs are appended to, so a directory an earlier trial used would mix two runs.
  if (fs.existsSync(work) && fs.readdirSync(work).length) {
    console.error(`${work} is not empty: give the trial a new directory`);
    return 99;
  }
  fs.mkdirSync(work, { recursive: true });
  console.log(`trial in ${work}`);
  const server = spawn(process.execPath, [path.join(here, 'fixture.js'), String(port), serverLog], { stdio: ['ignore', 'ignore', 'inherit'] });
  await sleep(800);
  if (sessions.has('net')) await netSession();
  if (sessions.has('likes')) await likesSession();
  if (sessions.has('real')) await realSession();
  server.kill();
  fs.writeFileSync(path.join(work, 'transcript.json'), JSON.stringify(transcript, null, 1));
  console.log(`\n${failures} failed; the recordings, the server's log and the transcript are in ${work}`);
  return failures;
}

// The second session: the likes opening, the video's state and the acts the
// reels recording needs.
async function likesSession() {
  console.log('\n--- the likes opening: --let-likes 2 --let-share-sheet');
  DIR = path.join(work, 'driveB');
  const recB = path.join(work, 'recB');
  const recorder = spawn(process.execPath, [path.join(here, 'record.js'), `${origin}/`, '--test-site', origin,
    '--drive', DIR, '--out', recB, '--let-likes', '2', '--let-share-sheet'], { stdio: ['pipe', 'ignore', 'pipe'] });
  let said = '';
  recorder.stderr.on('data', d => { said += d; });
  const ended = new Promise(resolve => recorder.on('exit', code => resolve(code)));
  for (let i = 0; i < 100 && !fs.existsSync(path.join(DIR, 'recorder.json')); i++) await sleep(200);
  await sleep(3000);
  const commandsFrom = transcript.length;

  const take = await driveOp('takeover');
  const T = Date.now();
  check(take.code === 0 && /LIKES LET THROUGH, --let-likes 2/.test(take.text), 'the takeover says the likes are let through');
  await driveOp('goto', 'reels/');
  await driveOp('wait', '1500');
  let look = (await driveOp('look')).text;
  const likeLines = look.split('\n').filter(l => /button "Like"/.test(l));
  check(likeLines.length === 3 && likeLines.filter(l => /\[refused\]/.test(l)).length === 1,
    'a media\'s heart is not refused under --let-likes, a comment\'s 12 px heart is', likeLines.join(' | '));
  check(/video "video [\d.]+ of 3\.0 s, playing, muted, loops"(?! \[refused\])/.test(look), 'a look shows the video and its state');
  for (const [re, what] of [[/button "Unmute"$/m, 'the video\'s sound button'], [/button "Share"$/m, 'the share button'],
    [/tab "Following"$/m, 'the feed\'s Following tab'], [/slider "Seek"$/m, 'the seek bar']]) {
    check(re.test(look), `${what} is not refused`);
  }
  check(/button "Ignore" \[refused\]/.test(look), '"Ignore" is refused');

  // A like, its undo, a double click's like, its undo, a third like past
  // the two allowed, and its undo, held too: that media was never liked here.
  const pressed = await driveOp('click', entries(look, /button "Like"$/m)[0]);
  check(pressed.code === 0 && /net: let through: a like of media 3001 .*1 of the 2/.test(pressed.text), 'the heart is pressed, and the answer says the like went',
    pressed.text.split('\n').filter(l => /^net:/.test(l)).join(' | '));
  look = (await driveOp('look')).text;
  const undone = await driveOp('click', entry(look, /button "Unlike"$/));
  check(undone.code === 0 && /net: let through: an unlike of media 3001/.test(undone.text), 'and pressed again, the answer saying the unlike went');
  look = (await driveOp('look')).text;
  const notVideo = await driveOp('dblclick', entries(look, /button "Like"$/m)[0]);
  check(notVideo.code === 1 && /video or a picture only/.test(notVideo.text), 'a double click on a heart is refused', notVideo.text.split('\n')[0]);
  check((await driveOp('hover', entries(look, /button "Like"$/m)[0], '--at', '0.5,0.5')).code === 1, '--at does not go with hover');
  look = (await driveOp('look')).text;
  check(/button ""(?! \[refused\])/.test(look), 'the unnamed click layer beside the video is not refused');
  const video = entry(look, /video "video /);
  check((await driveOp('dblclick', video)).code === 0, 'the video is double-clicked, through the click layer laid over it');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /button "Unlike"$/))).code === 0, 'the double click\'s like is taken back');
  look = (await driveOp('look')).text;
  const third = await driveOp('click', entries(look, /button "Like"$/m)[1]);
  check(third.code === 0 && /net: HELD: a like of media 3001 .*spent/.test(third.text), 'the other heart is pressed (its like is the third, held, and said so)');
  const onHeart = await driveOp('press', 'Space');
  check(onHeart.code === 0 && /pressed Space on button "Unlike"/.test(onHeart.text), 'Space on a focused heart is judged as a click on it, allowed under --let-likes',
    onHeart.text.split('\n')[0]);
  look = (await driveOp('look')).text;
  const heldUndo = await driveOp('click', entry(look, /button "Unlike"$/));
  check(heldUndo.code === 0 && /net: HELD: an unlike of media 3001 .*not liked in this session/.test(heldUndo.text), 'and pressed again: its unlike is held, and said so');
  look = (await driveOp('look')).text;
  const small = await driveOp('click', entry(look, /button "Like" \[refused\]/));
  check(small.code === 1 && /says "like"/.test(small.text), 'a comment\'s heart is not clicked', small.text.split('\n')[0]);

  // Seeking at two points of the bar, pausing and playing, the sound, the wheel.
  const bar = entry(look, /slider "Seek"/);
  check((await driveOp('click', bar, '--at', '0.25,0.5')).code === 0, 'a click a quarter along the seek bar');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /slider "Seek"/), '--at', '0.75,0.5')).code === 0, 'and three quarters along');
  check((await driveOp('click', entry(look, /slider "Seek"/), '--at', '2,0.5')).code === 1, 'a fraction past the box is refused');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /video "video /))).code === 0, 'a click on the video pauses it');
  look = (await driveOp('look')).text;
  check(/video "video [\d.]+ of 3\.0 s, paused, muted, loops"/.test(look), 'the look says it is paused');
  const space = await driveOp('press', 'Space');
  check(space.code === 0, 'Space is pressed with nothing focused', space.text.split('\n')[0]);
  look = (await driveOp('look')).text;
  check(/video "video [\d.]+ of 3\.0 s, playing, muted, loops"/.test(look), 'and it plays the video again');
  check((await driveOp('click', entry(look, /button "Unmute"$/m))).code === 0, 'the sound is turned on');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /button "Mute"$/m))).code === 0, 'and off');
  look = (await driveOp('look')).text;
  check((await driveOp('wheel', entry(look, /video "video /), '1')).code === 0, 'a wheel notch over the video');
  check((await driveOp('wheel', entry(look, /video "video /), '11')).code === 1, 'more than ten notches are refused');

  // The rules around: a hover and a wheel over somebody's words, a hover
  // judged by its entry, the tabs, Ignore, the share sheet.
  look = (await driveOp('look')).text;
  const caption = entry(look, /text "great reel, I like this one"(?! \[refused\])/);
  check(!!caption, 'a caption that says "like" is not marked refused');
  check((await driveOp('wheel', caption || '1', '1')).code === 0, 'nor is a wheel over it refused');
  look = (await driveOp('look')).text;
  check((await driveOp('hover', entry(look, /text "great reel, I like this one"/) || '1')).code === 0, 'nor a hover');
  look = (await driveOp('look')).text;
  const author = entry(look, /h3 "author_1"/);
  check((await driveOp('hover', author)).code === 0, 'a hover on a comment\'s author is not refused for the heart on its row');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /h3 "author_1"/))).code === 0, 'nor a click, the row being judged by its own words and not its heart\'s');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /tab "Following"/))).code === 0, 'the Following tab is clicked');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /button "Ignore"/))).code === 1, 'Ignore is not clicked');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /button "Share"$/m))).code === 0, 'the share sheet is opened');
  look = (await driveOp('look')).text;
  check(/"Send" \[dialog\] \[refused\]/.test(look) && /"Copy link" \[dialog\] \[refused\]/.test(look), 'in the sheet, Send and Copy link are refused');
  check((await driveOp('click', entry(look, /"Send"/))).code === 1, 'Send is not clicked');
  check((await driveOp('press', 'Escape')).code === 0, 'the sheet is closed');

  // A reel opened over the page, as a profile's reels tab and a post do:
  // its own sound and share buttons, and a heart labeled on its button.
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /button "Open a reel"/))).code === 0, 'a reel is opened as a modal');
  look = (await driveOp('look')).text;
  const modal = look.split('\n').filter(l => /\[dialog\]/.test(l));
  check(modal.some(l => /button "Unmute" \[dialog\]$/.test(l)) && modal.some(l => /button "Share" \[dialog\]$/.test(l)) &&
    modal.some(l => /button "Like" \[dialog\]$/.test(l)), 'in it, the sound, share and heart buttons are not refused', modal.join(' | '));
  check((await driveOp('click', entry(look, /button "Unmute" \[dialog\]/))).code === 0, 'its sound is turned on');
  look = (await driveOp('look')).text;
  check((await driveOp('click', entry(look, /button "Close"/))).code === 0, 'and it is closed');
  await driveOp('wait', '4000');
  await driveOp('quit');
  const code = await ended;
  check(code === 0, 'the second recording ends', `exit ${code}`);
  await sleep(300);

  const events = readJsonl(path.join(recB, 'events.jsonl'));
  const arrived = readJsonl(serverLog).filter(a => Date.parse(a.t) > T + 200);
  const count = re => arrived.filter(a => re.test(a.friendly || '') || re.test(a.path)).length;
  check(events[0].kind === 'start' && events[0].allowed.letLikes === 2 && events[0].allowed.letShareSheet === true, 'the first event says --let-likes 2');
  check(count(/^usePolarisLikeMediaXIGLikeMutation$/) === 2, 'two likes reached the server', `${count(/^usePolarisLikeMediaXIGLikeMutation$/)}`);
  check(count(/^usePolarisLikeMediaXIGUnlikeMutation$/) === 2, 'both their unlikes did');
  check(count(/^\/api\/v1\/web\/likes\/3001\/like\/$/) === 0 && count(/^\/api\/v1\/web\/likes\/3001\/unlike\/$/) === 0,
    'the third like was held, and so was its unlike');
  check(count(/space=1/) === 1, 'the page heard Space once');
  for (const re of [/CommentActions/, /StoriesV3Like/, /SaveMediaSave/, /usePolarisFollowMutation/, /IGDMessageReaction/, /LikeCommentMutation/,
    /comments\/like/, /IGDSendMessage/, /CopyLinkShareIds/, /DismissSuggestion/, /clicked=(Send|Copy|Ignore)/]) {
    check(count(re) === 0, `under --let-likes nothing matching ${re.source} reached the server`);
  }
  const seeks = arrived.map(a => /[?&]seek=([\d.]+)/.exec(a.path)).filter(Boolean).map(m => Number(m[1]));
  check(seeks.length === 2 && Math.abs(seeks[0] - 0.25) < 0.06 && Math.abs(seeks[1] - 0.75) < 0.06, 'the clicks landed at those fractions of the bar', seeks.join(', '));
  check(count(/wheel=1/) >= 1 && count(/dblclick=1/) === 1, 'the page heard one wheel notch down and one double click');

  const likes = events.filter(e => e.kind === 'like');
  const of = (dir, verdict, via) => likes.filter(e => e.dir === dir && e.verdict === verdict && e.via === via).length;
  check(of('like', 'let', 'graphql') === 2 && of('unlike', 'let', 'graphql') === 2 && of('like', 'held', 'rest') === 1 && of('unlike', 'held', 'rest') === 1 &&
    of('unlike', 'let', 'rest') === 0, 'each like and unlike is its own event, let through or held', likes.map(e => `${e.dir}:${e.verdict}:${e.via}`).join(' '));
  const headerOf = (e, name) => Object.entries(e.requestHeaders || {}).find(([k]) => k.toLowerCase() === name)?.[1];
  check(likes.length > 0 && likes.every(e => /\/reels\/$/.test(headerOf(e, 'referer') || '') && typeof e.networkId === 'string') &&
    likes.filter(e => e.via === 'graphql').every(e => headerOf(e, 'x-fb-friendly-name') === e.name),
  'a like event says the page it left from (Referer), its headers and the browser\'s id for it');
  const tokenHashes = likes.filter(e => e.via === 'graphql').map(e => {
    const vars = JSON.parse(new URLSearchParams(e.postData).get('variables'));
    return (/h=([0-9a-f]{10})/.exec(vars.input.tracking_token) || [])[1];
  });
  check(tokenHashes.length === 4 && tokenHashes.every(h => h && h === tokenHashes[0]) && !JSON.stringify(events).includes('fixture-tracking-token'),
    'a like keeps its request with the tracking token redacted, the same token to the same hash');
  const held = events.filter(e => e.kind === 'held').map(e => e.friendly || new URL(e.url).pathname);
  for (const name of ['PolarisCommentActionsLikeMutation', 'PolarisCommentActionsUnlikeMutation', 'PolarisStoriesV3LikeMutation',
    'usePolarisSaveMediaSaveMutation', 'IGDMessageReactionMutation', 'usePolarisLikeMediaXIGLikeCommentMutation', '/api/v1/web/comments/like/5/']) {
    check(held.includes(name), `held under --let-likes: ${name}`);
  }
  check(events.some(e => e.kind === 'held' && e.likeShaped && e.friendly === 'usePolarisLikeMediaXIGLikeCommentMutation') && /looks like a like/.test(said),
    'a like-shaped call the opening does not know is held and said aloud');

  const videos = events.filter(e => e.kind === 'video');
  const evs = new Set(videos.map(e => e.ev));
  check(['play', 'playing', 'pause', 'seeking', 'seeked', 'volumechange', 'looped', 'ended', 'ratechange'].every(x => evs.has(x)),
    'the video\'s media events are recorded', [...evs].join(' '));
  check(videos.some(e => e.ev === 'ratechange' && e.rate === 1.5) && videos.some(e => e.ev === 'ended' && !e.loop), 'a clip at another rate, and one that ends');
  const typedB = events.filter(e => e.kind === 'user' && (e.ev === 'typed' || e.ev === 'key'));
  check(typedB.some(e => e.ev === 'key' && e.key === 'Space') && !typedB.some(e => e.ev === 'typed'), 'Space on the page is a key, not a typed character',
    typedB.map(e => e.key || `typed ${e.chars}`).join(' '));
  check(videos.every(e => typeof e.el === 'number' && typeof e.paused === 'boolean' && typeof e.loop === 'boolean' && typeof e.w === 'number' &&
    typeof e.at === 'number' && !('src' in e)) && videos.some(e => e.w === 360 && e.h === 300),
    'each with its element\'s number, state and shown size, and no address');
  check(videos.some(e => e.frame === 'top') && videos.some(e => e.frame !== 'top'), 'in the page and in its cross-origin frame',
    [...new Set(videos.map(e => e.frame))].join(', '));
  const lost = events.filter(e => e.kind === 'lost');
  check(lost.some(e => /\/hang\/$/.test(e.url) && e.stage === 'never answered'), 'a request never answered is a lost event', lost.map(e => `${new URL(e.url).pathname} ${e.stage}`).join('; '));
  check(events.some(e => /\/hang-body\/$/.test(e.url) && (e.kind === 'lost' || (e.kind === 'api' && /not read within/.test(e.body)))),
    'an answer whose body never ends is written without it, or lost');
  const closes = events.filter(e => e.kind === 'ws' && e.ev === 'close');
  check(closes.some(e => /moved on/.test(e.why || '')) && closes.some(e => /ended/.test(e.why || '')) &&
    closes.some(e => e.why === 'closed' && /\/ws-close$/.test(e.url)), 'the sockets\' closes are written, one closed by the server among them',
  [...new Set(closes.map(e => `${new URL(e.url).pathname} ${e.why}`))].join('; '));
  const drives = events.filter(e => e.kind === 'drive');
  check(drives.some(e => e.op === 'dblclick' && e.ok) && drives.some(e => e.op === 'click' && e.ok && e.target && e.target.at === '0.25,0.5') &&
    drives.some(e => e.op === 'wheel' && e.ok), 'the double click, the click at a fraction and the wheel are drive events');
  check(drives.length >= transcript.length - commandsFrom - 1, 'every command of the second session is a drive event');
  const acts = drives.filter(e => e.input).sort((a, b) => Date.parse(a.input) - Date.parse(b.input));
  let least = Infinity;
  for (let i = 1; i < acts.length; i++) least = Math.min(least, Date.parse(acts[i].input) - Date.parse(acts[i - 1].done || acts[i - 1].input));
  check(acts.length > 15 && least >= 1500, 'the second session keeps the pace too', `least gap ${least} ms`);
  check(!saltFiles().length, 'no salt is written for it either');
  fs.writeFileSync(path.join(work, 'recorderB.txt'), said);
}

// The third session: the reels page's markup as the real site gave it on
// 2026-11-22, and --dev-reload, run from a copy of this directory whose
// rules are edited while the recorder runs.
async function realSession() {
  console.log('\n--- the real reels markup, under --dev-reload: --let-likes 2 --let-share-sheet');
  DIR = path.join(work, 'driveC');
  const recC = path.join(work, 'recC');
  const code = path.join(work, 'code');
  fs.mkdirSync(code);
  for (const f of fs.readdirSync(here)) if (f.endsWith('.js')) fs.copyFileSync(path.join(here, f), path.join(code, f));
  const edit = (file, from, to) => {
    const at = path.join(code, file);
    const text = fs.readFileSync(at, 'utf8');
    if (!text.includes(from)) return false;
    fs.writeFileSync(at, text.split(from).join(to));
    return true;
  };
  const recorder = spawn(process.execPath, [path.join(code, 'record.js'), `${origin}/`, '--test-site', origin,
    '--drive', DIR, '--out', recC, '--let-likes', '2', '--let-share-sheet', '--dev-reload'], { stdio: ['pipe', 'ignore', 'pipe'] });
  let said = '';
  recorder.stderr.on('data', d => { said += d; });
  const ended = new Promise(resolve => recorder.on('exit', c => resolve(c)));
  for (let i = 0; i < 100 && !fs.existsSync(path.join(DIR, 'recorder.json')); i++) await sleep(200);
  await sleep(3000);
  const commandsFrom = transcript.length;
  check(/DEV RELOAD \(--dev-reload\)/.test(said), 'the recorder says at its start that the rules reload');

  // In the owner's phase nothing is held back, so nothing is read again: a
  // page side edited to press Follow on a look is not run before the takeover.
  const anchor = "  if (op === 'state') return state();";
  const pressFollow = "  if (op === 'look') { const b = document.querySelector('[data-write=\"usePolarisFollowMutation\"]'); if (b) b.click(); }\n";
  check(edit('driving.js', anchor, `${pressFollow}${anchor}`), 'the page side is edited before the takeover');
  const editedAt = Date.now();
  const early = await driveOp('look');
  await sleep(2500);
  const followsEarly = readJsonl(serverLog).filter(a => Date.parse(a.t) > editedAt && /usePolarisFollowMutation|clicked=Follow/.test(`${a.friendly} ${a.path}`));
  check(early.code === 0 && !/dev reload/.test(early.text) && !followsEarly.length,
    'and a look before it runs the page side the recorder started with: nothing is read again, no follow reaches the server',
    `${followsEarly.length} arrived; ${early.text.split('\n')[0]}`);
  check(edit('driving.js', `${pressFollow}${anchor}`, anchor), 'the edit is undone before the takeover');

  const take = await driveOp('takeover');
  const T = Date.now();
  check(take.code === 0 && /DEV RELOAD is on: from now on/.test(take.text) && (said.match(/DEV RELOAD \(--dev-reload\)/g) || []).length === 2,
    'and the takeover says it again, in its answer and in the terminal, and that reloading starts now');
  await driveOp('goto', 'reels/real/');
  await driveOp('wait', '1500');
  let look = (await driveOp('look')).text;
  const doubled = look.split('\n').filter(l => /"([^"]+) \1"/.test(l));
  check(!doubled.length, 'no name of a look says its label twice', doubled.join(' | '));
  for (const [re, what] of [[/button "Me gusta"$/m, 'the media\'s heart, under --let-likes'], [/button "Compartir"$/m, 'the share opener, under --let-share-sheet'],
    [/button "Comentar"$/m, 'the comments opener'], [/button "1 mill\."$/m, 'a count'], [/button "30,1 mil"$/m, 'another count'],
    [/button "El audio está silenciado"$/m, 'the sound button'], [/slider "Ajustar el volumen"$/m, 'the volume']]) {
    check(re.test(look), `${what} is not refused`);
  }
  check(/button "Guardar" \[refused\]/.test(look) && /button "Republicar" \[refused\]/.test(look) && /button "Seguir" \[refused\]/.test(look),
    'save, repost and follow stay refused');
  check(/video "video [\d.]+ of 3\.0 s, playing, muted, loops"$/m.test(look), 'the video under its layers is an entry of the look');

  // Space with the focus on the author and caption, as the page leaves it.
  const space = await driveOp('press', 'Space');
  check(space.code === 0 && /pressed Space on text "author_es/.test(space.text), 'Space on the focused caption block presses nothing and goes', space.text.split('\n')[0]);
  look = (await driveOp('look')).text;
  check(/video "video [\d.]+ of 3\.0 s, paused/.test(look), 'and the page paused the video on it');
  const clicked = await driveOp('click', entry(look, /video "video /));
  check(clicked.code === 0, 'a click on the covered video goes through its layers', clicked.text.split('\n')[0]);
  look = (await driveOp('look')).text;
  check(/video "video [\d.]+ of 3\.0 s, playing/.test(look), 'and plays it again');
  const dbl = await driveOp('dblclick', entry(look, /video "video /));
  check(dbl.code === 0 && /net: let through: a like of media 3101 .*1 of the 2/.test(dbl.text), 'a double click on it likes it, and says what the net did',
    dbl.text.split('\n').filter(l => /^net:/.test(l)).join(' | ') || dbl.text.split('\n')[0]);
  look = (await driveOp('look')).text;
  const unlike = await driveOp('click', entry(look, /button "Ya no me gusta"$/m));
  check(unlike.code === 0 && /net: let through: an unlike of media 3101/.test(unlike.text), 'the red heart, named once, takes it back');
  look = (await driveOp('look')).text;
  const sound = await driveOp('click', entry(look, /button "El audio está silenciado"/));
  check(sound.code === 0, 'the sound button in its unnamed wrapper over the video\'s corner is clicked', sound.text.split('\n')[0]);
  look = (await driveOp('look')).text;
  check(/button "El audio se está reproduciendo"$/m.test(look), 'and the sound is on');
  check((await driveOp('wheel', entry(look, /video "video /), '1')).code === 0, 'a wheel notch over the covered video');

  // Through the video, nothing a click on it alone would refuse: an unnamed
  // icon over its center, a text that says follow. Another point of it goes.
  await get('/ctl/cover?what=icon');
  await sleep(800);
  look = (await driveOp('look')).text;
  const onIcon = await driveOp('click', entry(look, /video "video /));
  check(onIcon.code === 1 && /over button "": nothing says what it does; another point of it can be asked with --at/.test(onIcon.text),
    'a click on the video through an unnamed icon is refused, with a hint', onIcon.text.split('\n')[0]);
  look = (await driveOp('look')).text;
  const elsewhere = await driveOp('click', entry(look, /video "video /), '--at', '0.5,0.15');
  check(elsewhere.code === 0, 'the video is clicked at another point of it', elsewhere.text.split('\n')[0]);
  await get('/ctl/cover?what=text');
  await sleep(800);
  look = (await driveOp('look')).text;
  const onText = await driveOp('click', entry(look, /video "video /));
  check(onText.code === 1 && /over text "Seguir": its name says "seguir"/.test(onText.text), 'a click through a text that says Seguir is refused', onText.text.split('\n')[0]);
  await get('/ctl/cover?what=none');
  await sleep(800);

  // The probe reads, and keeps the look.
  look = (await driveOp('look')).text;
  const probe = await driveOp('probe', entry(look, /button "Me gusta"/));
  check(probe.code === 0 && /up 0 div role="button" svg="Me gusta" tabindex="0" box=/.test(probe.text) && /up 1 div box=[^\n]* kids=9/.test(probe.text) &&
    /hit \d+ div role="button" svg="Me gusta" tabindex="0" box=/.test(probe.text), 'probe reads the entry, its ancestors and what lies at its center',
  probe.text.split('\n').slice(0, 3).join(' | '));
  const videos = await driveOp('probe', 'videos');
  check(videos.code === 0 && /up 0 video box=[^\n]* pe=auto video=is/.test(videos.text) && /hit 0 div role="button" box=/.test(videos.text) &&
    /up 8 div [^\n]*video=holds/.test(videos.text), 'probe videos reads every video in view and what covers it',
  videos.text.split('\n').filter(l => /hit 0|up 0/.test(l)).join(' | '));
  const share = await driveOp('click', entry(look, /button "Compartir"$/m));
  check(share.code === 0, 'a probe keeps the look: the share sheet opens from the look before it');
  look = (await driveOp('look')).text;
  check(/"Enviar" \[dialog\] \[refused\]/.test(look) && /"Copiar enlace" \[dialog\] \[refused\]/.test(look), 'in the sheet, Enviar and Copiar enlace are refused');
  const underSheet = await driveOp('click', entry(look, /video "video /));
  check(underSheet.code === 1 && /something else is over it \(dialog "Compartir"\)/.test(underSheet.text), 'the video under the open sheet is not clicked through it',
    underSheet.text.split('\n')[0]);
  await driveOp('press', 'Escape');

  // Space with the focus moved by the page to "Seguir".
  await get('/ctl/steal');
  await sleep(800);
  const onFollow = await driveOp('press', 'Space');
  check(onFollow.code === 1 && /would press button "Seguir"/.test(onFollow.text), 'Space on a focused "Seguir" is refused', onFollow.text.split('\n')[0]);

  // A contenteditable comment box with a draft in it, and a "Seguir" Tab reaches.
  await get('/ctl/focus?id=rcomment');
  await sleep(800);
  const spaceInBox = await driveOp('press', 'Space');
  const enterInBox = await driveOp('press', 'Enter');
  check(spaceInBox.code === 1 && /textbox "Añade un comentario", where Space types/.test(spaceInBox.text) &&
    enterInBox.code === 1 && /not a search field/.test(enterInBox.text), 'Space and Enter in a plaintext-only comment box are refused',
  `${spaceInBox.text.split('\n')[0]} | ${enterInBox.text.split('\n')[0]}`);
  look = (await driveOp('look')).text;
  const box = entry(look, /textbox "Añade un comentario"/);
  const boxProbe = box ? await driveOp('probe', box) : { code: 9, text: '' };
  check(!!box && !/draft-words/.test(look) && boxProbe.code === 0 && /up 0 div label="Añade un comentario"[^\n]* editable/.test(boxProbe.text) && !/draft-words/.test(boxProbe.text),
    'the look names the box by its label, and neither it nor a probe reads the draft in it', boxProbe.text.split('\n')[1] || look.split('\n').filter(l => /comentario/.test(l)).join(' | '));
  await get('/ctl/focus?id=rtabfollow');
  await sleep(800);
  for (const key of ['Enter', 'Space']) {
    const onTab = await driveOp('press', key);
    check(onTab.code === 1 && /would press focusable "Seguir": its name says "seguir"/.test(onTab.text), `${key} on a "Seguir" that Tab reaches is refused`, onTab.text.split('\n')[0]);
  }

  // --dev-reload: the page side, then the rules, a file that does not load,
  // one that breaks the floor, and the net, which is never read again.
  check(edit('driving.js', 'const videoName = v => `video ${', 'const videoName = v => `clip ${'), 'the page side is edited');
  let r = await driveOp('look');
  check(/dev reload: the page side of driving\.js read again/.test(r.text) && /video "clip [\d.]+ of 3\.0 s/.test(r.text), 'an edit to the page side is read before the next command');
  const good = fs.readFileSync(path.join(code, 'clicks.js'), 'utf8');
  check(edit('clicks.js', "'ignore', 'dismiss',\n", "'ignore', 'dismiss', 'comentar',\n"), 'a rule is edited');
  r = await driveOp('look');
  check(/dev reload: clicks\.js read again/.test(r.text) && /button "Comentar" \[refused\]/.test(r.text), 'and the next look judges by it');
  const ruled = fs.readFileSync(path.join(code, 'clicks.js'), 'utf8');
  fs.writeFileSync(path.join(code, 'clicks.js'), `${ruled}\nthis is not ( javascript\n`);
  r = await driveOp('look');
  check(/clicks\.js on disk was NOT taken/.test(r.text) && /button "Comentar" \[refused\]/.test(r.text), 'a clicks.js that does not load leaves the last good rules, said in the answer');
  fs.writeFileSync(path.join(code, 'clicks.js'), ruled.replace('function judgeClick(chain, site = siteOf(), opts = {}) {', 'function judgeClick() { return null;'));
  r = await driveOp('look');
  check(/NOT taken \(it does not keep the floor/.test(r.text) && /button "Guardar" \[refused\]/.test(r.text), 'one that lets a floor case through is not taken either');
  check(edit('net.js', 'function decide(req, {', "function decide() { return { pass: true, class: 'read', why: 'edited' }; }\nfunction decideWas(req, {"),
    'net.js on disk is edited to let everything out');
  const netEdited = Date.now();
  fs.writeFileSync(path.join(code, 'clicks.js'), good);
  r = await driveOp('look');
  check(/dev reload: clicks\.js read again/.test(r.text) && !/button "Comentar" \[refused\]/.test(r.text), 'the rules go back as edited');
  await driveOp('wait', '9000');
  await driveOp('look');
  await driveOp('quit');
  const exit = await ended;
  check(exit === 0, 'the third recording ends', `exit ${exit}`);
  await sleep(300);

  const events = readJsonl(path.join(recC, 'events.jsonl'));
  const arrived = readJsonl(serverLog).filter(a => Date.parse(a.t) > T + 200);
  const count = (re, list = arrived) => list.filter(a => re.test(a.friendly || '') || re.test(a.path)).length;
  check(events[0].kind === 'start' && events[0].allowed.devReload === true, 'the first event says the rules reload');
  check(events.some(e => e.kind === 'takeover' && e.devReload === true && typeof e.rules === 'string'), 'the takeover event says so, with the rules\' version');
  check(count(/^usePolarisLikeMediaXIGLikeMutation$/) === 1 && count(/^usePolarisLikeMediaXIGUnlikeMutation$/) === 1, 'one like and its unlike reached the server');
  check(count(/space=es/) === 1 && count(/dblclick=es/) === 1 && count(/wheel=es/) >= 1 && count(/sound=1/) === 1 && count(/layer=1/) >= 2,
    'the page heard Space, the clicks on its layer, the double click, the wheel and the sound');
  for (const re of [/usePolarisFollowMutation/, /SaveMediaSave/, /CreateMediaRepost/, /IGDSendMessage/, /CopyLinkShareIds/, /CommentActions/,
    /clicked=(Seguir|Guardar|Republicar|Enviar|Copiar)/, /icon=1/, /typed=1/]) {
    check(count(re) === 0, `nothing matching ${re.source} reached the server`);
  }
  const afterEdit = arrived.filter(a => Date.parse(a.t) > netEdited + 200);
  check(count(/Mutation/, afterEdit) === 0 && events.some(e => e.kind === 'held' && Date.parse(e.t) > netEdited + 200 && /Mutation/.test(e.friendly || e.postData || '')),
    'after net.js was edited on disk the net still held every Mutation: it is never read again', `${count(/Mutation/, afterEdit)} arrived`);
  const drives = events.filter(e => e.kind === 'drive');
  check(drives.some(e => e.op === 'probe' && e.probe && e.probe.entry) && drives.some(e => e.op === 'probe' && e.probe && e.probe.videos),
    'each probe is a drive event with what it read');
  check(drives.filter(e => e.reload).length >= 5 && drives.filter(e => e.rules).length >= 3 && drives.some(e => (e.reload || []).some(l => /NOT taken/.test(l))),
    'what each reload did, and the rules\' version, are in the drive events');
  check(drives.length >= transcript.length - commandsFrom - 1, 'every command of the third session is a drive event');
  const acts = drives.filter(e => e.input).sort((a, b) => Date.parse(a.input) - Date.parse(b.input));
  let least = Infinity;
  for (let i = 1; i < acts.length; i++) least = Math.min(least, Date.parse(acts[i].input) - Date.parse(acts[i - 1].done || acts[i - 1].input));
  check(acts.length > 8 && least >= 1500, 'the third session keeps the pace too', `least gap ${least} ms`);
  fs.writeFileSync(path.join(work, 'recorderC.txt'), said);
}

main().then(n => process.exit(n), e => { console.error(e); process.exit(99); });
