// Draws every icon from logo.svg: logo.png and app.ico for the PC, and the
// launcher pictures for older Android phones. Newer phones use the vector
// in phone-app/android/.../drawable/ic_launcher_foreground.xml.
//
//   node make-icon.mjs
//
// Needs Microsoft Edge, which draws the SVG at each size.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const edge = 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe';
const work = mkdtempSync(join(tmpdir(), 'saydesk-icon-'));
const svg = readFileSync(join(here, 'logo.svg'), 'utf8');

function draw(size) {
  const page = join(work, `${size}.html`);
  const out = join(work, `${size}.png`);
  // Edge does not open a window narrower than about 500 px, so the icon is
  // drawn in the corner and cut out by the page's own size.
  writeFileSync(page, `<style>*{margin:0}svg{display:block;width:${size}px;height:${size}px}</style>${svg}`);
  execFileSync(edge, [
    '--headless', '--disable-gpu', '--hide-scrollbars', '--force-device-scale-factor=1',
    '--default-background-color=00000000', `--user-data-dir=${join(work, 'profile')}`,
    `--window-size=${size},${size}`, `--screenshot=${out}`, pathToFileURL(page).href,
  ], { stdio: 'ignore' });
  const png = readFileSync(out);
  const width = png.readUInt32BE(16), height = png.readUInt32BE(20);
  if (width !== size || height !== size) throw new Error(`${size}: got ${width}x${height}`);
  return png;
}

const sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const pictures = sizes.map(draw);
const head = Buffer.alloc(6 + 16 * sizes.length);
head.writeUInt16LE(1, 2);
head.writeUInt16LE(sizes.length, 4);
let at = head.length;
pictures.forEach((png, i) => {
  const e = 6 + 16 * i;
  head[e] = head[e + 1] = sizes[i] % 256;
  head.writeUInt16LE(1, e + 4);
  head.writeUInt16LE(32, e + 6);
  head.writeUInt32LE(png.length, e + 8);
  head.writeUInt32LE(at, e + 12);
  at += png.length;
});
writeFileSync(join(here, 'app.ico'), Buffer.concat([head, ...pictures]));
writeFileSync(join(here, 'logo.png'), pictures.at(-1));

const res = join(here, '../../phone-app/android/app/src/main/res');
for (const [folder, size] of [['mdpi', 48], ['hdpi', 72], ['xhdpi', 96], ['xxhdpi', 144], ['xxxhdpi', 192]]) {
  writeFileSync(join(res, `mipmap-${folder}/ic_launcher.png`), draw(size));
}
rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
