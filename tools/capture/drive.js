// Hands one command to a recorder started with `--drive <dir>` and prints
// its answer. This is how an agent browses the recorder's window, one
// command at a time, and it can do nothing the recorder refuses.
//
//     node tools/capture/drive.js <dir> <op> [args] [--json] [--timeout <seconds>]
//
// **The owner goes first.** He starts the recorder in drive mode, signs in in
// its window and uses the site as he likes; marks typed in the recorder's
// terminal still work:
//
//     node tools/capture/record.js --drive tools/capture/out/drive
//
// When he hands over, the agent sends `takeover`. From then until the
// recording ends the read-only net is armed (net.js: no write, no story
// seen and no read that opens a conversation leaves, from any tab, frame or
// worker, whoever clicked) and every act keeps a human pace the
// recorder enforces: between two acts at least 1.5 to 4 s, so a command may
// take that long to answer. Before the takeover only look, probe, shot and
// mark run.
// Started with --let-likes <n>, the recorder also lets out at most n likes
// of a media, and an unlike only of a media whose like it let out in this
// session (one of the owner's own likes is never taken back: pressing a red
// heart that was red before is held). The agent may press a media's heart
// (an icon of 18 px or more, never a comment's) and double-click a video,
// and the act's answer says what the net did with the like (`net: let
// through` or `net: HELD`); with --let-share-sheet it may open a share
// sheet, and nothing in it. A video's own sound and play buttons, also in
// a post or a reel opened over the page, and the feed's tabs are allowed in
// every mode; "Ignore" and "Dismiss" on a suggestion are refused.
//
// **Not for the agent, in any mode**: "Copy link" in the share sheet, and
// opening a reel by its address and leaving before it plays (the pace makes
// that impossible). The owner does those himself before the takeover, with
// a mark typed for each.
//
// **How an agent drives: look, act, look.** `look` numbers what can be acted
// on or read in view; an act takes one of those numbers and ends the look,
// so look again before the next one.
//
//   look                 where the page is, and up to 80 numbered entries:
//                        role, name, a link's path, [search] where typing is
//                        allowed, [refused] where a click would be refused;
//                        every video in view is one, covered by layers or
//                        not, saying its time, whether it plays, is muted
//                        and loops
//   probe <n> | probe videos
//                        the markup around entry n, or around every video in
//                        view: the element and up to ten ancestors, then what
//                        lies at its center from the top down, each with its
//                        tag, role, aria-label, title, an svg's title,
//                        tabindex, box, pointer-events, whether it is or holds
//                        a video, its children's count and up to 40
//                        characters of its own text (of a field, only that it
//                        is one). It reads and nothing more, and keeps the
//                        look
//   click <n> [--at <fx>,<fy>]
//                        the pointer travels to entry n and clicks it once;
//                        with --at, at that fraction of its box across and
//                        down (0.25,0.5 is a quarter along a seek bar). A
//                        video is clicked at its center (it plays or pauses),
//                        judged by what lies over it there: the player's
//                        unnamed layers over the whole video pass; a control,
//                        a link or a text a click would refuse, an unnamed
//                        control of another size, a frame, a label or a
//                        dialog the video is not in does not
//   dblclick <n> [--at <fx>,<fy>]
//                        a double click on entry n, a video or a picture;
//                        only when the recorder runs with --let-likes, since
//                        a double click likes what it lands on, and the
//                        answer says what the net did with the like
//   hover <n>            the pointer travels to entry n and rests there
//                        (judged by the entry alone, not the row around it;
//                        over text, a heading, a picture or a video, by
//                        where it is alone)
//   wheel <n> [notches] [--at <fx>,<fy>]
//                        the pointer travels to entry n and turns the wheel
//                        one notch (or 1 to 10, negative is up), one wheel
//                        event a notch, as the reels feed is moved; judged
//                        as a hover is
//   scroll <px> [--in-dialog]
//                        wheel <px> (negative is up) where the pointer is, or
//                        over the open dialog's list
//   press <key>          Escape, ArrowUp, ArrowDown, ArrowLeft, ArrowRight,
//                        PageUp, PageDown, Home, End, Enter, Space. Enter and
//                        Space are judged by what they would press: on the
//                        page or a video nothing (on the reels page Space
//                        plays or pauses), on text a script focused what its
//                        words allow, on a control or anything Tab reaches
//                        what a click on it would be; in a field (any
//                        contenteditable too) Space is refused and Enter goes
//                        only into a search field
//   type <n> <text>      into entry n, a search field only, key by key; a key
//                        that would land elsewhere is stopped, and typing ends
//   goto <path>          a path on www.instagram.com, as if typed in the bar;
//                        write it without the leading slash (explore/,
//                        someone/followers/), which Git Bash would rewrite
//   back                 the browser's back
//   wait <ms>            up to 60000
//   shot [name]          a picture of the viewport, saved under <dir>/shots/
//   mark <text>          a mark in the recording, as one typed in its terminal
//   takeover             the agent has the window from now on; nothing undoes it
//   quit                 ends the recording (after the takeover)
//
// **Under record.js --dev-reload** the recorder reads its click rules
// (clicks.js) and the page side of driving.js again before each command from
// the takeover on (before it, never), so a rule this page proves wrong is
// fixed by editing those files while the owner stays signed in; an answer
// begins with a `dev reload:` line when they were read again, or when what is
// on disk did not load (the last good rules stay). Of driving.js only the
// page side is taken; any other edit to it needs a new recorder. The net is
// never read again. It guards against a mistake, not against an edit meant
// to get past the net.
//
// **On a page whose own path is refused** (/direct/, /accounts/, ...; a
// redirect or the owner may leave the tab there) every entry of a look is
// [refused] and only goto and back run. An act that lands there says so.
//
// A refusal says what was refused and why, and nothing was done; the exit
// status is 1 (2 for a failure, 3 when no recorder answers). Every command,
// refused or not, is a `drive` event in the recording. A command the page
// does not let finish (its script holding the renderer) is answered as
// failed after 30 s (70 s for goto and back); until it ends only mark and
// quit run. `quit` is taken even while another command is running.
//
// The channel is files in <dir> (driving.js); no port is opened.
'use strict';

const fs = require('fs');
const path = require('path');
const crypto = require('crypto');

const USAGE = 'usage: node tools/capture/drive.js <dir> <op> [args] [--json] [--timeout <seconds>]\n' +
  '  ops: look | probe <n> | probe videos | click <n> [--at <fx>,<fy>] | dblclick <n> [--at <fx>,<fy>] |\n' +
  '       hover <n> | wheel <n> [notches] [--at <fx>,<fy>] | scroll <px> [--in-dialog] | press <key> |\n' +
  '       type <n> <text> | goto <path> | back | wait <ms> | shot [name] | mark <text> | takeover | quit\n' +
  '  Start the recorder with: node tools/capture/record.js --drive <dir> [--dev-reload]';

const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

function alive(pid) {
  try { process.kill(pid, 0); return true; } catch (e) { return e.code === 'EPERM'; }
}

async function main(argv) {
  if (!argv.length || argv.includes('--help') || argv.includes('-h')) {
    // The usage at the top of this file, whole.
    const head = fs.readFileSync(__filename, 'utf8').split('\n');
    console.log(head.slice(0, head.findIndex(l => !l.startsWith('//'))).map(l => l.replace(/^\/\/ ?/, '')).join('\n'));
    console.log(USAGE);
    return 0;
  }
  let json = false;
  let timeout = null;
  const rest = [];
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--json') json = true;
    else if (argv[i] === '--timeout') timeout = Number(argv[++i]);
    else rest.push(argv[i]);
  }
  const [dir, op, ...args] = rest;
  if (!dir || !op) {
    console.error(USAGE);
    return 2;
  }
  let recorder;
  try {
    recorder = JSON.parse(fs.readFileSync(path.join(dir, 'recorder.json'), 'utf8'));
  } catch {
    console.error(`no recorder is listening on ${dir}: start record.js --drive ${dir}`);
    return 3;
  }
  if (!alive(recorder.pid)) {
    console.error(`the recorder that listened on ${dir} (pid ${recorder.pid}) is gone`);
    return 3;
  }
  // Past the recorder's own bound on the command (driving.js `boundOf`), so
  // that its answer, even a failure, arrives first.
  const seconds = timeout || (op === 'wait' ? Math.min(Number(args[0]) || 0, 60000) / 1000 + 50 : op === 'goto' || op === 'back' ? 95 : 50);
  const name = `${String(Date.now()).padStart(15, '0')}-${process.pid}-${crypto.randomBytes(3).toString('hex')}.json`;
  const inbox = path.join(dir, 'inbox');
  const answerFile = path.join(dir, 'outbox', name);
  const temp = path.join(inbox, `.${name}.tmp`);
  fs.writeFileSync(temp, JSON.stringify({ op, args, at: new Date().toISOString() }));
  fs.renameSync(temp, path.join(inbox, name));

  const until = Date.now() + seconds * 1000;
  while (Date.now() < until) {
    let answer = null;
    try { answer = JSON.parse(fs.readFileSync(answerFile, 'utf8')); } catch { /* not yet */ }
    if (answer) {
      fs.rmSync(answerFile, { force: true });
      if (json) {
        console.log(JSON.stringify(answer));
      } else {
        if (Array.isArray(answer.said)) for (const line of answer.said) console.log(line);
        if (answer.ok) console.log(answer.text || 'ok');
        else console.log(answer.refused ? `refused: ${answer.refused}` : `failed: ${answer.error}`);
      }
      return answer.ok ? 0 : answer.refused ? 1 : 2;
    }
    if (!alive(recorder.pid)) {
      console.error('the recorder ended before it answered');
      return 3;
    }
    await sleep(100);
  }
  // Not taken yet: take it back, so it never runs late.
  const left = path.join(inbox, name);
  let withdrawn = false;
  try {
    fs.renameSync(left, `${left}.withdrawn`);
    fs.rmSync(`${left}.withdrawn`, { force: true });
    withdrawn = true;
  } catch { /* the recorder took it first */ }
  if (withdrawn) {
    console.error(`no answer in ${seconds} s and the command was not taken; it is withdrawn`);
  } else {
    console.error(`no answer in ${seconds} s; the recorder took the command and its answer will be left in ${answerFile}`);
  }
  return 3;
}

main(process.argv.slice(2)).then(code => process.exit(code), e => {
  console.error(e && e.stack || e);
  process.exit(2);
});
