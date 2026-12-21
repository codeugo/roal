# ROAL brand assets

**ROAL** ("JOAL in Rust"): *Reports simulated upload to BitTorrent trackers.*

The icon is a pure black rounded square holding a rust-coloured double chevron pointing up
(upload). No letter, no gradient. All files are hand-written SVG; the PNGs, the desktop icon set
and the favicon are generated from them by `export.mjs`.

## Files

| File | Size | Use |
| --- | --- | --- |
| `icon.svg` / `icon.png` | viewBox 64×64 / 1024×1024 | The icon. Source of the desktop app icons (`crates/roal-desktop/icons/`) and of the web favicon (`web/public/favicon.svg`). |
| `logo-light.svg` | viewBox 235×64 | Icon + "ROAL" lettering for **light** backgrounds (lettering `#111111`). |
| `logo-dark.svg` | viewBox 235×64 | Same lockup for **dark** backgrounds (lettering `#FFFFFF`). |
| `banner.svg` / `banner.png` | 1280×640 | GitHub social preview (Settings → Social preview). |
| `banner-readme.svg` / `banner-readme.png` | 1280×360 | Shorter banner for the top of the README. |
| `export.mjs` | — | Regenerates every derived file (instructions at the top of the file). |

## Colours

| Name | Hex | Role |
| --- | --- | --- |
| Black | `#000000` | Icon background |
| Rust | `#F4511E` | The chevrons, inside the icon only |
| Ink | `#111111` | Lettering on light backgrounds |
| White | `#FFFFFF` | Lettering and banner text on dark backgrounds |
| Banner | `#161616` | Banner background |

The rust colour belongs to the icon. The web UI and the desktop app use the system's own colours
(light and dark mode, accent) and never the rust colour as an accent.

## The icon

Drawn on a 64×64 grid:

```svg
<rect width="64" height="64" rx="12" fill="#000"/>
<path fill="none" stroke="#F4511E" stroke-width="7.5" stroke-linecap="butt" stroke-linejoin="miter" d="M15 34 32 17l17 17M15 50 32 33l17 17"/>
```

- Two identical chevrons, 34 units wide, 16 units apart, butt ends and mitred apexes.
- It stays legible down to 16 px (the two chevrons remain separate); from 24 px it is crisp.

## Lettering and text

- The "ROAL" lettering in the logos and banners is drawn with strokes (6 units wide, the same
  geometric construction for every letter), not set in a font: nothing has to be installed to
  render it.
- The banner line is live text in **Segoe UI** (falling back to Helvetica Neue, then Arial), white
  like the lettering: "Reports simulated upload to BitTorrent trackers." Because it is text,
  `export.mjs` rasterises the banners with a Chromium-based browser (through `playwright-core`),
  which uses the machine's installed fonts: export them on Windows for the reference rendering.
  The icon has no text and is rasterised with resvg.

## Usage notes

- **Clear space:** leave at least a quarter of the icon's height empty around the icon or the
  lockup.
- **Minimum size:** the icon down to 16 px; the lockup down to about 24 px tall. Below that, use
  the icon alone.
- **Backgrounds:** `logo-light.svg` on white or light grey, `logo-dark.svg` on dark backgrounds.
  The icon itself is the same everywhere. Don't recolour it, outline it, or put it on a busy photo.
- **Desktop app:** `export.mjs` writes `crates/roal-desktop/icons/`: `64x64.png` (window and About
  box) and `tray.png` (tray icon), both embedded in the binary by `src/ui/icons.rs`; `icon.ico`
  (16–256 px, embedded in the Windows executable by `build.rs` and used by the installers);
  `icon.icns` (macOS app bundle, with the icon on Apple's 824/1024 grid); `32x32.png`,
  `128x128.png`, `128x128@2x.png` and `icon.png` (cargo-packager, `.deb`, `.rpm`, AppImage).
- **Favicon:** `web/public/favicon.svg` is a copy of `icon.svg`
  (`<link rel="icon" href="./favicon.svg" type="image/svg+xml">`).
- **README header:** `<img src="assets/banner-readme.png" alt="ROAL: reports simulated upload to BitTorrent trackers" width="100%">`.
- **Regenerating:** edit the SVGs, then run `assets/export.mjs` as described at the top of that
  file, and commit the regenerated files.
