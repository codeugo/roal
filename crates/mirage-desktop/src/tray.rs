//! The tray icon (menu-bar extra on macOS) and its menu.
//!
//! ```text
//! Seeding at 1.2 MB/s          (status, disabled)
//! ─────────────
//! Hide window / Show window
//! Stop seeding / Start seeding
//! Open data folder
//! ─────────────
//! Quit Mirage
//! ```
//!
//! Left click toggles the window (Windows and macOS; Linux tray icons only have a menu). The
//! status line, the seeding item and the tooltip follow engine events.

use std::sync::{Mutex, PoisonError};

use mirage_core::model::{Event, Snapshot};
use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::state::AppState;
use crate::{commands, lifecycle, notify, window};

const TRAY_ID: &str = "main";
const ITEM_STATUS: &str = "status";
const ITEM_WINDOW: &str = "toggle-window";
const ITEM_SEEDING: &str = "toggle-seeding";
const ITEM_DATA_DIR: &str = "open-data-dir";
const ITEM_QUIT: &str = "quit";

const ICON: Image<'static> = tauri::include_image!("icons/tray.png");

/// What the tray displays.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct View {
    seeding: bool,
    /// Global upload speed, bytes per second.
    speed: u64,
    /// A start / stop requested from the tray is in flight.
    busy: bool,
    window_visible: bool,
}

/// The tray icon, its dynamic menu items and the state they render. Managed by Tauri.
pub(crate) struct Tray {
    icon: TrayIcon<Wry>,
    status: MenuItem<Wry>,
    window: MenuItem<Wry>,
    seeding: MenuItem<Wry>,
    view: Mutex<View>,
}

impl Tray {
    fn update(&self, change: impl FnOnce(&mut View)) {
        let (before, after) = {
            let mut view = self.view.lock().unwrap_or_else(PoisonError::into_inner);
            let before = *view;
            change(&mut view);
            (before, *view)
        };
        if before != after {
            self.render(&after);
        }
    }

    fn view(&self) -> View {
        *self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn render(&self, view: &View) {
        let status = status_line(view.seeding, view.speed);
        let seeding = match (view.busy, view.seeding) {
            (true, true) => "Stopping…",
            (true, false) => "Starting…",
            (false, true) => "Stop seeding",
            (false, false) => "Start seeding",
        };
        let window = if view.window_visible {
            "Hide window"
        } else {
            "Show window"
        };
        let results = [
            self.status.set_text(&status),
            self.seeding.set_text(seeding),
            self.seeding.set_enabled(!view.busy),
            self.window.set_text(window),
            self.icon
                .set_tooltip(Some(format!("Mirage — {}", status.to_lowercase()))),
        ];
        for error in results.into_iter().filter_map(Result::err) {
            tracing::warn!(%error, "cannot update the tray");
        }
    }
}

/// Creates the tray icon and manages its [`Tray`] state.
pub(crate) fn create(app: &AppHandle) -> tauri::Result<()> {
    let view = View::default();
    let status = MenuItem::with_id(app, ITEM_STATUS, status_line(false, 0), false, None::<&str>)?;
    let window = MenuItem::with_id(app, ITEM_WINDOW, "Show window", true, None::<&str>)?;
    let seeding = MenuItem::with_id(app, ITEM_SEEDING, "Start seeding", true, None::<&str>)?;
    let data_dir = MenuItem::with_id(app, ITEM_DATA_DIR, "Open data folder", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, ITEM_QUIT, "Quit Mirage", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &PredefinedMenuItem::separator(app)?,
            &window,
            &seeding,
            &data_dir,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;
    let icon = TrayIconBuilder::with_id(TRAY_ID)
        .icon(ICON)
        .tooltip("Mirage — not seeding")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu_event)
        .on_tray_icon_event(on_tray_icon_event)
        .build(app)?;
    app.manage(Tray {
        icon,
        status,
        window,
        seeding,
        view: Mutex::new(view),
    });
    Ok(())
}

/// Follows an engine event.
pub(crate) fn on_event(app: &AppHandle, event: &Event) {
    let Some(tray) = app.try_state::<Tray>() else {
        return;
    };
    match event {
        Event::SeedingStarted { .. } => tray.update(|v| v.seeding = true),
        Event::SeedingStopped => tray.update(|v| {
            v.seeding = false;
            v.speed = 0;
        }),
        Event::Stats { global_speed, .. } => tray.update(|v| v.speed = global_speed.0),
        _ => {}
    }
}

/// Follows a full snapshot (after a resynchronisation).
pub(crate) fn on_snapshot(app: &AppHandle, snapshot: &Snapshot) {
    if let Some(tray) = app.try_state::<Tray>() {
        tray.update(|v| {
            v.seeding = snapshot.seeding;
            v.speed = snapshot.global_speed.0;
        });
    }
}

/// Keeps the "Show / Hide window" item in sync with the window.
pub(crate) fn set_window_visible(app: &AppHandle, visible: bool) {
    if let Some(tray) = app.try_state::<Tray>() {
        tray.update(|v| v.window_visible = visible);
    }
}

/// Shows a shutdown status while the engine sends its `stopped` announces.
pub(crate) fn set_quitting(app: &AppHandle) {
    if let Some(tray) = app.try_state::<Tray>() {
        let _ = tray.status.set_text("Quitting…");
        let _ = tray.seeding.set_enabled(false);
    }
}

#[allow(clippy::needless_pass_by_value, reason = "signature imposed by Tauri")]
fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        ITEM_WINDOW => window::toggle(app),
        ITEM_SEEDING => toggle_seeding(app),
        ITEM_DATA_DIR => {
            if let Err(error) = commands::open_data_folder(app) {
                notify::show(app, "Could not open the data folder", error.message());
            }
        }
        ITEM_QUIT => lifecycle::quit(app),
        _ => {}
    }
}

#[allow(clippy::needless_pass_by_value, reason = "signature imposed by Tauri")]
fn on_tray_icon_event(icon: &TrayIcon<Wry>, event: TrayIconEvent) {
    if let TrayIconEvent::Click {
        button: MouseButton::Left,
        button_state: MouseButtonState::Up,
        ..
    } = event
    {
        window::toggle(icon.app_handle());
    }
}

fn toggle_seeding(app: &AppHandle) {
    let (Some(state), Some(tray)) = (app.try_state::<AppState>(), app.try_state::<Tray>()) else {
        return;
    };
    let view = tray.view();
    if view.busy {
        return;
    }
    tray.update(|v| v.busy = true);
    let engine = state.engine.clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (result, failure) = if view.seeding {
            (engine.stop().await, "Could not stop seeding")
        } else {
            (engine.start().await, "Could not start seeding")
        };
        if let Err(error) = result {
            tracing::warn!(%error, "{failure}");
            notify::show(&app, failure, &error.to_string());
        }
        if let Some(tray) = app.try_state::<Tray>() {
            tray.update(|v| v.busy = false);
        }
    });
}

/// `Seeding at 1.2 MB/s` or `Not seeding`.
fn status_line(seeding: bool, speed: u64) -> String {
    if seeding {
        format!("Seeding at {}", format_speed(speed))
    } else {
        "Not seeding".to_owned()
    }
}

/// SI speed (1 kB = 1000 B, as in the web UI): `850 B/s`, `51.2 kB/s`, `153 kB/s`, `1.2 MB/s`.
fn format_speed(bytes_per_second: u64) -> String {
    const UNITS: [&str; 4] = ["kB/s", "MB/s", "GB/s", "TB/s"];
    if bytes_per_second < 1000 {
        return format!("{bytes_per_second} B/s");
    }
    // Precision loss is irrelevant at display precision.
    #[allow(clippy::cast_precision_loss)]
    let mut value = bytes_per_second as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.95 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value >= 99.95 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds() {
        assert_eq!(format_speed(0), "0 B/s");
        assert_eq!(format_speed(999), "999 B/s");
        assert_eq!(format_speed(1000), "1.0 kB/s");
        assert_eq!(format_speed(51_200), "51.2 kB/s");
        assert_eq!(format_speed(153_600), "154 kB/s");
        assert_eq!(format_speed(999_960), "1.0 MB/s");
        assert_eq!(format_speed(1_234_567), "1.2 MB/s");
        assert_eq!(format_speed(5_000_000_000_000_000), "5000 TB/s");
    }

    #[test]
    fn status_lines() {
        assert_eq!(status_line(false, 123), "Not seeding");
        assert_eq!(status_line(true, 0), "Seeding at 0 B/s");
        assert_eq!(status_line(true, 2_500_000), "Seeding at 2.5 MB/s");
    }
}
