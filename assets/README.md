# ROAL brand assets

**ROAL** ("JOAL in Rust"): *Simulated upload for BitTorrent trackers.*

The icon is two chevrons pointing up (upload), one rust and one grey, on a transparent background.
No tile, no letter, no gradient. All files are SVG; the PNGs, the desktop icon set and the favicon
are generated from them by `export.mjs`.

## Files

| File | Size | Use |
| --- | --- | --- |
| `icon.svg` / `icon.png` | viewBox 64×64 / 1024×1024 | The icon. Source of the desktop app icons (`crates/roal-desktop/icons/`) and of the web favicon (`web/public/favicon.svg`). |
| `logo-light.svg` | viewBox 236×64 | Icon + "ROAL" lettering for **light** backgrounds (lettering `#17181C`). |
| `logo-dark.svg` | viewBox 236×64 | Same lockup for **dark** backgrounds (lettering `#FFFFFF`). |
| `banner.svg` / `banner.png` | 1280×640 | GitHub social preview (Settings → Social preview). |
| `banner-readme.svg` / `banner-readme.png` | 1280×340 (PNG at 2×) | Shorter banner for the top of the README, with transparent rounded corners. |
| `export.mjs` | — | Regenerates every derived file (instructions at the top of the file). |

## Colours

| Name | Hex | Role |
| --- | --- | --- |
| Rust | `#F4511E` | Top chevron |
| Grey | `#8B93A1` | Bottom chevron |
| Ink | `#17181C` | Lettering on light backgrounds |
| Slate | `#5B6270` | Banner line |
| White | `#FFFFFF` | Lettering on dark backgrounds, banner background |

The rust colour belongs to the brand files. The web UI and the desktop app use the system's own
colours (light and dark mode, accent) and never the rust colour as an accent.

## The icon

Drawn on a 64×64 grid:

```svg
<g fill="none" stroke-width="9" stroke-linecap="round" stroke-linejoin="round">
  <path stroke="#F4511E" d="M12 31.5l20-20 20 20"/>
  <path stroke="#8B93A1" d="M12 52.5l20-20 20 20"/>
</g>
```

- Two identical chevrons, 21 units apart, with round ends and apexes.
- It stays legible down to 16 px: the two chevrons remain separate.

## Banners, lettering and text

- The banners show an upload curve made of the icon's chevrons, the top of each column in rust.
- The "ROAL" lettering in the logos and banners is drawn with round-ended strokes (7 units wide),
  not set in a font: nothing has to be installed to render it.
- The banner line is live text in **Segoe UI** (falling back to Helvetica Neue, then Arial):
  "Simulated upload for BitTorrent trackers". Because it is text, `export.mjs` rasterises the
  banners with a Chromium-based browser (through `playwright-core`), which uses the machine's
  installed fonts: export them on Windows for the reference rendering. The icon has no text and is
  rasterised with resvg.

## Usage notes

- **Clear space:** leave at least a quarter of the icon's height empty around the icon or the
  lockup.
- **Minimum size:** the icon down to 16 px; the lockup down to about 24 px tall. Below that, use
  the icon alone.
- **Backgrounds:** `logo-light.svg` on white or light grey, `logo-dark.svg` on dark backgrounds.
  The icon itself is the same everywhere: both colours read on white and on near-black. Don't
  recolour it, outline it, or put it on a busy photo.
- **Desktop app:** `export.mjs` writes `crates/roal-desktop/icons/`: `64x64.png` (window and About
  box) and `tray.png` (tray icon), both embedded in the binary by `src/ui/icons.rs`; `icon.ico`
  (16–256 px, embedded in the Windows executable by `build.rs` and used by the installers);
  `icon.icns` (macOS app bundle, with the icon on Apple's 824/1024 grid); `32x32.png`,
  `128x128.png`, `128x128@2x.png` and `icon.png` (cargo-packager, `.deb`, `.rpm`, AppImage).
- **Favicon:** `web/public/favicon.svg` is a copy of `icon.svg`
  (`<link rel="icon" href="./favicon.svg" type="image/svg+xml">`).
- **README header:** `<img src="assets/banner-readme.png" alt="ROAL: simulated upload for BitTorrent trackers" width="100%">`.
- **Regenerating:** edit the SVGs, then run `assets/export.mjs` as described at the top of that
  file, and commit the regenerated files.
