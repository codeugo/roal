# Mirage brand assets

**Mirage** — *A faithful illusion for your trackers.*

The mark is a setting sun. Below the horizon it breaks into three bands that get thinner and shift left and right, like heat shimmer over a desert. All files are hand-written SVG with no fonts, rasters or external links. The PNGs are rendered from them.

## Files

| File | Size | Use |
| --- | --- | --- |
| `logo-mark.svg` | viewBox 64×64, transparent | The mark on its own. Works on dark and light backgrounds. |
| `logo.svg` | viewBox 200×59 | Horizontal lockup (mark + wordmark) for **dark** backgrounds (text `#ECEAF5`). |
| `logo-light.svg` | viewBox 200×59 | Same lockup for **light** backgrounds (text `#0F0E17`). |
| `app-icon.svg` / `app-icon.png` | 1024×1024 | Desktop app icon: the mark on a night rounded square. Source of the icons in `crates/mirage-desktop/icons/`. |
| `tray-icon.png` | 64×64, transparent | System-tray icon (the bare mark). |
| `favicon.svg` | viewBox 64×64 | Web UI favicon (the same artwork as `logo-mark.svg`). |
| `banner.svg` / `banner.png` | 1280×640 | GitHub social preview (Settings → Social preview). |
| `banner-readme.svg` / `banner-readme.png` | 1280×360 | Shorter banner for the top of the README. |
| `export.mjs` | — | Re-renders the PNGs from the SVGs (instructions are at the top of the file). |

## Palette

| Name | Hex | Role |
| --- | --- | --- |
| Sand | `#FFB347` | Gradient start (top of the sun) |
| Coral | `#FF6B5E` | Gradient middle, accents |
| Violet | `#7C5CFF` | Gradient end (lowest band), accents |
| Night | `#0F0E17` | Main background, text on light backgrounds |
| Surface | `#1A1826` | Raised surfaces, top of the app-icon background |
| Text | `#ECEAF5` | Text on dark backgrounds |
| Muted | `#9C98B5` | Secondary text |

Signature gradient (vertical, top to bottom). Inside the mark it is defined in the mark's own 64-unit coordinates:

```svg
<linearGradient id="mirage" x1="0" y1="4" x2="0" y2="60" gradientUnits="userSpaceOnUse">
  <stop offset="0" stop-color="#FFB347"/>
  <stop offset=".6" stop-color="#FF6B5E"/>
  <stop offset="1" stop-color="#7C5CFF"/>
</linearGradient>
```

CSS equivalent: `linear-gradient(180deg, #FFB347 0%, #FF6B5E 60%, #7C5CFF 100%)`.

## The mark

The mark is drawn on a 64×64 grid. Every horizontal edge falls on a multiple of 4 units, so the bands stay sharp at 16, 32 and 64 px. There is one path and one gradient:

```svg
<path fill="url(#mirage)" d="M4 32a28 28 0 0 1 56 0zM8 36h40a4 4 0 0 1 0 8H8a4 4 0 0 1 0-8zM18 48h36a2 2 0 0 1 0 4H18a2 2 0 0 1 0-4zM23.5 56h17a1.5 1.5 0 0 1 0 3h-17a1.5 1.5 0 0 1 0-3z"/>
```

- Sun: a half-disc of radius 28, centred at (32, 32) and cut flat at the horizon (y = 32).
- Band 1: y 36–44, x 4–52 (shifted left, flush with the sun's left edge).
- Band 2: y 48–52, x 16–56 (shifted right).
- Band 3: y 56–59, x 22–42 (centred).

## Typography

The wordmark and all banner text are converted to outlines, so no font has to be installed on the viewer's machine.

- **Outfit** by The Outfit Project Authors, licensed under the **SIL Open Font License 1.1** (https://github.com/Outfitio/Outfit-Fonts). The OFL allows using outlines in logos.
  - Wordmark: Outfit SemiBold (600), tracking −5/1000 em, the font's own kerning.
  - Tagline: Outfit Regular (400). Capability labels: Outfit Medium (500), tracking +40/1000 em.
- For UI text that has to be live (not outlines), use Outfit from Google Fonts or `@fontsource/outfit`.

In the lockup the wordmark sits **on the horizon**: its baseline is the sun's flat edge, and its cap height equals the sun's height. Keep that relationship if you rebuild the lockup.

## Usage notes

- **Clear space:** leave at least a quarter of the mark's height empty on every side of the mark or lockup.
- **Minimum size:** the mark down to 16 px (it is built for that size). The lockup down to about 24 px tall. Below that, use the mark alone.
- **Backgrounds:** dark first. Use `logo.svg` on night/surface backgrounds and `logo-light.svg` on white or light grey. The mark itself is the same everywhere. Don't recolour it, outline it, or put it on a busy photo.
- **Don't** re-space the bands, change the band order, flip the gradient, or set "Mirage" in another font.
- **Desktop app:** the `.ico`, `.icns` and PNG sizes in `crates/mirage-desktop/icons/` (used by the window, the About box and the installers) are rendered from `app-icon.png`; regenerate them with any icon tool after changing it. The night rounded square already has transparent margins (64 px at 1024) so it sits well among macOS icons. On Windows and Linux it stays clear down to 32 px.
- **System tray:** `crates/mirage-desktop/icons/tray.png` is a copy of `tray-icon.png`, used on every platform. macOS menu-bar icons are usually monochrome "template" images. If that is wanted, fill the same path with solid black and set it as a template icon.
- **Favicon:** `<link rel="icon" href="/favicon.svg" type="image/svg+xml">`.
- **README header:** `<img src="assets/banner-readme.png" alt="Mirage: a faithful illusion for your trackers" width="100%">`.
- **Regenerating PNGs:** edit the SVG, then run `assets/export.mjs` as described at the top of that file.
