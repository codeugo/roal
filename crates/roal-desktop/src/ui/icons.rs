//! Images: the brand icons (window, tray, About box), decoded from the PNGs generated from
//! `assets/`, the monochrome toolbar glyphs, drawn from small SVGs in the system text
//! colour so that they follow light and dark mode like the rest of the native chrome, and the
//! status dots of the torrent list.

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

/// A toolbar glyph in the current system text colour.
pub(crate) fn toolbar_glyph(svg: &str) -> BitmapBundle {
    let colour = SystemSettings::get_colour(SystemColour::WindowText);
    let hex = format!("#{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b);
    BitmapBundle::from_svg_text(
        &svg.replace("currentColor", &hex),
        Size::new(GLYPH_SIZE, GLYPH_SIZE),
    )
    .unwrap_or_default()
}

/// A status dot on a transparent `side`×`side` square (physical pixels): a disc half as wide
/// as the square, so that it stays a circle at every scale.
pub(crate) fn status_dot(dot: Dot, side: i32) -> Option<Bitmap> {
    let colour = match dot {
        // Material green 500.
        Dot::Seeding => "#4caf50",
        // Material grey 500.
        Dot::Idle => "#9e9e9e",
    };
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="4" fill="{colour}"/></svg>"#
    );
    let square = Size::new(side, side);
    BitmapBundle::from_svg_text(&svg, square)?.get_bitmap(square)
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
