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
    try { answer = JSON.parse(fs.readFileSync(answerFile, 'utf8')); } catch { }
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
  const left = path.join(inbox, name);
  let withdrawn = false;
  try {
    fs.renameSync(left, `${left}.withdrawn`);
    fs.rmSync(`${left}.withdrawn`, { force: true });
    withdrawn = true;
  } catch { }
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
