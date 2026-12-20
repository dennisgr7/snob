// @ts-check
import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdir, rename, rm } from 'node:fs/promises';
import path from 'node:path';
import process from 'node:process';

const ROOT = process.cwd();
const SOURCE = path.join(ROOT, 'video', 'trailer', 'trailer.mp4');
const OUT = path.join(ROOT, 'public', 'video');

const WIDTH = 1600;
const FPS = 30;
const POSTER_AT = 52;
const POSTER_WIDTH = 1280;

if (!existsSync(SOURCE)) throw new Error(`No trailer at ${SOURCE}`);

/** @param {string[]} args */
function ffmpeg(args) {
  return new Promise((resolve, reject) => {
    const child = spawn('ffmpeg', ['-hide_banner', '-loglevel', 'error', '-y', ...args], { stdio: ['ignore', 'inherit', 'inherit'] });
    child.on('error', reject);
    child.on('exit', (code) => (code === 0 ? resolve(undefined) : reject(new Error(`ffmpeg exited ${code}`))));
  });
}

/** @param {string} file @param {(to: string) => Promise<unknown>} make */
async function publish(file, make) {
  const destination = path.join(OUT, file);
  const temporary = path.join(OUT, `.tmp-${process.pid}-${file}`);
  try {
    await make(temporary);
    await rename(temporary, destination);
  } catch (error) {
    await rm(temporary, { force: true });
    throw error;
  }
  console.log(`[trailer] public/video/${file}`);
}

const PICTURE = [
  '-vf', `fps=${FPS},scale=${WIDTH}:-2:flags=lanczos:out_color_matrix=bt709:out_range=tv,format=yuv420p`,
  '-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709', '-color_range', 'tv',
];

await mkdir(OUT, { recursive: true });
await Promise.all([
  publish('trailer.mp4', (to) =>
    ffmpeg(['-i', SOURCE, ...PICTURE, '-c:v', 'libx264', '-preset', 'slow', '-tune', 'animation', '-crf', '25',
      '-c:a', 'aac', '-b:a', '128k', '-movflags', '+faststart', '-f', 'mp4', to])),
  publish('trailer.webp', (to) =>
    ffmpeg(['-ss', String(POSTER_AT), '-i', SOURCE, '-frames:v', '1', '-vf', `scale=${POSTER_WIDTH}:-2:flags=lanczos`,
      '-c:v', 'libwebp', '-quality', '84', '-compression_level', '6', '-f', 'webp', to])),
]);
