// Re-render the PNG exports from the SVG sources in this folder.
//
// The SVGs are the source of truth; this only rasterises them with resvg.
// Nothing is installed in the repo, so install resvg in a temp folder first:
//
//   PowerShell:
//     npm i --prefix "$env:TEMP\mirage-export" @resvg/resvg-js@2
//     $env:RESVG_FROM = "$env:TEMP\mirage-export"; node assets/export.mjs
//
//   sh:
//     npm i --prefix /tmp/mirage-export @resvg/resvg-js@2
//     RESVG_FROM=/tmp/mirage-export node assets/export.mjs

import { createRequire } from 'node:module';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const require = createRequire(process.env.RESVG_FROM ? join(process.env.RESVG_FROM, 'noop.js') : import.meta.url);
const { Resvg } = require('@resvg/resvg-js');

// [source svg, output png, width in px]
const jobs = [
  ['app-icon.svg', 'app-icon.png', 1024],
  ['logo-mark.svg', 'tray-icon.png', 64],
  ['banner.svg', 'banner.png', 1280],
  ['banner-readme.svg', 'banner-readme.png', 1280],
];

for (const [src, out, width] of jobs) {
  const svg = readFileSync(join(here, src), 'utf8');
  const png = new Resvg(svg, { fitTo: { mode: 'width', value: width }, font: { loadSystemFonts: false } }).render().asPng();
  writeFileSync(join(here, out), png);
  console.log(`${out}  ${width}px`);
}
