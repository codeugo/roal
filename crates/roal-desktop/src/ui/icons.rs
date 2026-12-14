//! Images: the brand icons (window, tray, About box), decoded from the PNGs generated from
//! `assets/`, the monochrome toolbar glyphs, drawn from small SVGs in the system text
//! colour so that they follow light and dark mode like the rest of the native chrome (the
//! window draws them again when that colour changes), and the status dots of the torrent list.

use wxdragon::prelude::*;

use crate::model::Dot;

/// The application icon, 64×64 (generated from `assets/icon.svg` by `assets/export.mjs`).
const APP_ICON_PNG: &[u8] = include_bytes!("../../icons/64x64.png");
/// The tray icon, 64×64 (generated from `assets/icon.svg` by `assets/export.mjs`).
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../icons/tray.png");

/// Toolbar glyphs (16×16 view box; `currentColor` is replaced by the text colour).
pub(crate) mod glyph {
    /// Start seeding: a play triangle.
    pub(crate) const START: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M4.75 2.9v10.2l8.1-5.1z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/></svg>"#;
    /// Stop seeding: a square.
    pub(crate) const STOP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect x="3.4" y="3.4" width="9.2" height="9.2" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.3"/></svg>"#;
    /// Add: a plus.
    pub(crate) const ADD: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M8 2.75v10.5M2.75 8h10.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>"#;
    /// Remove: a minus.
    pub(crate) const REMOVE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M2.75 8h10.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>"#;
    /// Settings: two sliders.
    pub(crate) const SETTINGS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M2.5 4.75h11M2.5 11.25h11" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><circle cx="5.5" cy="4.75" r="2" fill="currentColor"/><circle cx="10.5" cy="11.25" r="2" fill="currentColor"/></svg>"#;
}

/// Size of the toolbar glyphs (device-independent pixels; the bundle scales with the DPI).
const GLYPH_SIZE: i32 = 20;

/// The colour of the toolbar glyphs, as `#rrggbb`: the system text colour, which changes with
/// the theme.
pub(crate) fn glyph_colour() -> String {
    let colour = SystemSettings::get_colour(SystemColour::WindowText);
    format!("#{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b)
}

/// A toolbar glyph in `colour` (see [`glyph_colour`]).
pub(crate) fn toolbar_glyph(svg: &str, colour: &str) -> BitmapBundle {
    BitmapBundle::from_svg_text(
        &svg.replace("currentColor", colour),
        Size::new(GLYPH_SIZE, GLYPH_SIZE),
    )
    .unwrap_or_default()
}

/// A status dot on a transparent `side`×`side` square (physical pixels): a disc half as wide
/// as the square, so that it stays a circle at every scale.
pub(crate) fn status_dot(dot: Dot, side: u32) -> Option<Bitmap> {
    let rgb = match dot {
        // Material green 500.
        Dot::Seeding => [0x4c, 0xaf, 0x50],
        // Material grey 500.
        Dot::Idle => [0x9e, 0x9e, 0x9e],
    };
    Bitmap::from_rgba(&disc_rgba(side, f64::from(side) / 2.0, rgb), side, side)
}

/// RGBA pixels of a `side`×`side` square holding a centred disc of `diameter` pixels, its edge
/// antialiased (each pixel's opacity is the part of it the disc covers, approximated from the
/// distance of its centre to the circle).
fn disc_rgba(side: u32, diameter: f64, [r, g, b]: [u8; 3]) -> Vec<u8> {
    let centre = f64::from(side) / 2.0;
    let radius = diameter / 2.0;
    let mut pixels = Vec::with_capacity(4 * usize::try_from(side * side).unwrap_or(0));
    for y in 0..side {
        for x in 0..side {
            let dx = f64::from(x) + 0.5 - centre;
            let dy = f64::from(y) + 0.5 - centre;
            let coverage = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "coverage is in 0..=1"
            )]
            let alpha = (coverage * 255.0).round() as u8;
            pixels.extend([r, g, b, alpha]);
        }
    }
    pixels
}

/// The application icon.
pub(crate) fn app_icon() -> Option<Bitmap> {
    decode_png(APP_ICON_PNG)
}

/// The tray icon.
pub(crate) fn tray_icon() -> BitmapBundle {
    decode_png(TRAY_ICON_PNG).map_or_else(BitmapBundle::default, |bitmap| {
        BitmapBundle::from_bitmap(&bitmap)
    })
}

/// Decodes an 8-bit RGB(A) PNG into a bitmap. The images are compiled in, so a failure is a
/// build problem: it is logged and the image left out rather than aborting.
fn decode_png(bytes: &[u8]) -> Option<Bitmap> {
    let decode = || -> Result<Bitmap, String> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| "image too large".to_owned())?;
        let mut buffer = vec![0; size];
        let info = reader.next_frame(&mut buffer).map_err(|e| e.to_string())?;
        buffer.truncate(info.buffer_size());
        let rgba = match info.color_type {
            png::ColorType::Rgba => buffer,
            png::ColorType::Rgb => buffer
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|&[r, g, b]| [r, g, b, u8::MAX])
                .collect(),
            other => return Err(format!("unsupported colour type {other:?}")),
        };
        Bitmap::from_rgba(&rgba, info.width, info.height)
            .ok_or_else(|| "bitmap creation failed".to_owned())
    };
    decode()
        .inspect_err(|error| tracing::error!(%error, "cannot decode a built-in icon"))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::disc_rgba;

    fn alpha(pixels: &[u8], side: u32, x: u32, y: u32) -> u8 {
        pixels[usize::try_from(4 * (y * side + x) + 3).unwrap_or(0)]
    }

    #[test]
    fn the_dot_is_a_round_antialiased_disc() {
        for side in [16_u32, 20, 24, 28, 32] {
            let pixels = disc_rgba(side, f64::from(side) / 2.0, [1, 2, 3]);
            assert_eq!(pixels.len(), usize::try_from(4 * side * side).unwrap_or(0));
            assert!(pixels.chunks(4).all(|p| p[..3] == [1, 2, 3]));
            let mid = side / 2;
            // Opaque centre, transparent corners and edges of the square.
            assert_eq!(alpha(&pixels, side, mid, mid), 255);
            for (x, y) in [(0, 0), (side - 1, 0), (0, side - 1), (side - 1, side - 1)] {
                assert_eq!(alpha(&pixels, side, x, y), 0);
            }
            assert_eq!(alpha(&pixels, side, 0, mid), 0);
            // Symmetric in both axes and across the diagonal: a circle, not an oval.
            for y in 0..side {
                for x in 0..side {
                    let a = alpha(&pixels, side, x, y);
                    assert_eq!(a, alpha(&pixels, side, side - 1 - x, y));
                    assert_eq!(a, alpha(&pixels, side, x, side - 1 - y));
                    assert_eq!(a, alpha(&pixels, side, y, x));
                }
            }
            // The edge is antialiased: some pixels are partly covered.
            assert!(pixels.chunks(4).any(|p| p[3] > 0 && p[3] < 255));
        }
    }
}
