// Re-renders every raster derived from the brand SVGs in this folder, and copies the favicon.
//
// The SVGs are the source of truth. Outputs:
//   assets/icon.png                       1024 px, from icon.svg
//   assets/banner.png, banner-readme.png  from banner.svg / banner-readme.svg
//   crates/roal-desktop/icons/            window, tray and installer icons (PNG, .ico, .icns)
//   web/public/favicon.svg                a copy of icon.svg
//
// The icon has no text: it is rasterised with resvg. The banners contain live text (Segoe UI,
// falling back to Helvetica Neue / Arial), so they are rasterised by a Chromium-based browser
// through playwright-core, which uses the fonts installed on the machine: render them on
// Windows for the reference look. Nothing is installed in the repo; install both packages in a
// temp folder and point BROWSER at Chrome, Edge, Brave or Chromium:
//
//   PowerShell:
//     npm i --prefix "$env:TEMP\roal-export" @resvg/resvg-js@2 playwright-core
//     $env:EXPORT_DEPS = "$env:TEMP\roal-export"
//     $env:BROWSER = "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
//     node assets/export.mjs
//
//   sh:
//     npm i --prefix /tmp/roal-export @resvg/resvg-js@2 playwright-core
//     EXPORT_DEPS=/tmp/roal-export BROWSER=/usr/bin/chromium node assets/export.mjs
//
// Without BROWSER the banners are skipped (with a message) and everything else is exported.

import { createRequire } from 'node:module';
import { copyFileSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..');
const icons = join(root, 'crates/roal-desktop/icons');
const require = createRequire(
  process.env.EXPORT_DEPS ? join(process.env.EXPORT_DEPS, 'noop.js') : import.meta.url,
);
const { Resvg } = require('@resvg/resvg-js');

const iconSvg = readFileSync(join(here, 'icon.svg'), 'utf8');

/** Renders an SVG (no text) to a square PNG of `size` pixels. */
function render(svg, size) {
  return new Resvg(svg, {
    fitTo: { mode: 'width', value: size },
    font: { loadSystemFonts: false },
  })
    .render()
    .asPng();
}

/**
 * The icon on the macOS grid: the artwork at 824/1024 of the canvas, centred, so that it
 * sits at the same size as the other apps in the Dock and Finder.
 */
const macSvg = (() => {
  const pad = (64 * 1024) / 824 - 64; // 64-unit artwork in a 79.53-unit canvas
  return iconSvg.replace(
    'viewBox="0 0 64 64"',
    `viewBox="${(-pad / 2).toFixed(3)} ${(-pad / 2).toFixed(3)} ${(64 + pad).toFixed(3)} ${(64 + pad).toFixed(3)}"`,
  );
})();

/** A Windows .ico holding PNG images (Vista and later). */
function ico(sizes) {
  const images = sizes.map((size) => ({ size, png: render(iconSvg, size) }));
  const header = Buffer.alloc(6 + 16 * images.length);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2); // icon
  header.writeUInt16LE(images.length, 4);
  let offset = header.length;
  images.forEach(({ size, png }, i) => {
    const entry = 6 + 16 * i;
    header.writeUInt8(size >= 256 ? 0 : size, entry); // 0 means 256
    header.writeUInt8(size >= 256 ? 0 : size, entry + 1);
    header.writeUInt8(0, entry + 2); // no palette
    header.writeUInt8(0, entry + 3);
    header.writeUInt16LE(1, entry + 4); // colour planes
    header.writeUInt16LE(32, entry + 6); // bits per pixel
    header.writeUInt32LE(png.length, entry + 8);
    header.writeUInt32LE(offset, entry + 12);
    offset += png.length;
  });
  return Buffer.concat([header, ...images.map(({ png }) => png)]);
}

/** A macOS .icns holding PNG images (macOS 10.7 and later). */
function icns(entries) {
  const chunks = entries.map(([type, size]) => {
    const png = render(macSvg, size);
    const head = Buffer.alloc(8);
    head.write(type, 0, 'ascii');
    head.writeUInt32BE(8 + png.length, 4);
    return Buffer.concat([head, png]);
  });
  const head = Buffer.alloc(8);
  head.write('icns', 0, 'ascii');
  head.writeUInt32BE(8 + chunks.reduce((n, c) => n + c.length, 0), 4);
  return Buffer.concat([head, ...chunks]);
}

function write(path, bytes) {
  writeFileSync(join(root, path), bytes);
  console.log(path);
}

// Icon PNGs: [output, size in px].
for (const [out, size] of [
  ['assets/icon.png', 1024],
  // Desktop app: window and About box (64), tray (64), packaging (cargo-packager, deb, rpm,
  // AppImage: 32, 128, 256, 512).
  ['crates/roal-desktop/icons/32x32.png', 32],
  ['crates/roal-desktop/icons/64x64.png', 64],
  ['crates/roal-desktop/icons/128x128.png', 128],
  ['crates/roal-desktop/icons/128x128@2x.png', 256],
  ['crates/roal-desktop/icons/icon.png', 512],
  ['crates/roal-desktop/icons/tray.png', 64],
]) {
  write(out, render(iconSvg, size));
}

// Executable, installers and file association icon (Windows): 16 to 256 px.
write('crates/roal-desktop/icons/icon.ico', ico([16, 24, 32, 48, 64, 256]));

// App bundle and .dmg (macOS): every size of the iconset, @1x and @2x.
write(
  'crates/roal-desktop/icons/icon.icns',
  icns([
    ['icp4', 16],
    ['icp5', 32],
    ['ic11', 32], // 16@2x
    ['ic12', 64], // 32@2x
    ['ic07', 128],
    ['ic13', 256], // 128@2x
    ['ic08', 256],
    ['ic14', 512], // 256@2x
    ['ic09', 512],
    ['ic10', 1024], // 512@2x
  ]),
);

// Web UI favicon.
copyFileSync(join(here, 'icon.svg'), join(root, 'web/public/favicon.svg'));
console.log('web/public/favicon.svg');

// Banners (live text): rasterised by the browser.
if (!process.env.BROWSER) {
  console.log('BROWSER is not set: banners skipped');
} else {
  const { chromium } = require('playwright-core');
  const browser = await chromium.launch({ executablePath: process.env.BROWSER, headless: true });
  try {
    // [source, output, width, height, scale]: the README banner is twice its size, for HiDPI screens.
    for (const [src, out, width, height, deviceScaleFactor] of [
      ['banner.svg', 'assets/banner.png', 1280, 640, 1],
      ['banner-readme.svg', 'assets/banner-readme.png', 1280, 340, 2],
    ]) {
      const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor });
      const svg = readFileSync(join(here, src), 'utf8');
      await page.setContent(
        `<!doctype html><html><head><style>html,body{margin:0;overflow:hidden}svg{display:block}</style></head>` +
          `<body>${svg.replace('<svg ', `<svg width="${width}" height="${height}" `)}</body></html>`,
      );
      await page.evaluate(() => document.fonts.ready);
      await page.screenshot({
        path: join(root, out),
        clip: { x: 0, y: 0, width, height },
        omitBackground: true, // the rounded corners of the README banner
      });
      await page.close();
      console.log(out);
    }
  } finally {
    await browser.close();
  }
}
