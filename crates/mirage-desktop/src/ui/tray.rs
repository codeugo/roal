//! The notification-area (Windows, Linux) / menu bar (macOS) icon and its menu:
//! Show/Hide · Start/Stop seeding · Open data folder · Quit. A left click toggles the window
//! (Windows and Linux; on macOS a click opens the menu, as status items do).

#[cfg(target_os = "linux")]
use std::time::Duration;

use wxdragon::prelude::*;

use crate::bridge::Runtime;
use crate::i18n::tr;

use super::{icons, ids};

/// How long the start-up may wait for the session bus to say whether there is a tray (Linux).
#[cfg(target_os = "linux")]
const HOST_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Whether the desktop can show a tray icon. On Linux the icon is an application indicator
/// (status notifier item), shown only while an `org.kde.StatusNotifierWatcher` runs on the
/// session bus: GNOME without its app indicator extension, Windows' WSL GUI or a bare window
/// manager have none, and the icon would then be invisible, the window impossible to bring back
/// once hidden. Same test as `wxTaskBarIcon::IsAvailable()`, which wxdragon does not expose.
#[cfg(target_os = "linux")]
pub(crate) fn host_available(runtime: &Runtime) -> bool {
    const WATCHER: &str = "org.kde.StatusNotifierWatcher";
    let probe = async {
        let bus = zbus::Connection::session().await?;
        let reply = bus
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "NameHasOwner",
                &(WATCHER,),
            )
            .await?;
        reply.body().deserialize::<bool>()
    };
    match runtime.block_on(HOST_PROBE_TIMEOUT, probe) {
        Some(Ok(available)) => {
            if !available {
                tracing::info!("no {WATCHER} on the session bus: no tray icon");
            }
            available
        }
        Some(Err(error)) => {
            tracing::warn!(%error, "cannot ask the session bus for a tray: no tray icon");
            false
        }
        None => {
            tracing::warn!("the session bus did not answer: no tray icon");
            false
        }
    }
}

/// Whether the desktop can show a tray icon: the notification area (Windows) and the menu bar
/// (macOS) are always there.
#[cfg(not(target_os = "linux"))]
pub(crate) fn host_available(_runtime: &Runtime) -> bool {
    true
}

/// The tray icon. Its menu is a template that wxWidgets copies (at each popup; on Linux each
/// time the icon is set), so the labels are kept current on the template.
pub(crate) struct Tray {
    icon: TaskBarIcon,
    bundle: BitmapBundle,
    menu: Menu,
    state: Option<(bool, bool, bool)>,
    tooltip: String,
}

impl Tray {
    /// Installs the icon. `on_command` receives the menu commands (see [`ids`]); `on_click`
    /// the left clicks.
    pub(crate) fn install(
        on_command: impl Fn(Id) + 'static,
        on_click: impl Fn() + 'static,
    ) -> Self {
        let s = tr();
        let bundle = icons::tray_icon();
        // The menu must be in place before the icon is set: on Linux, setting the icon builds
        // the AppIndicator, which takes its menu from wxWidgets' `CreatePopupMenu()` there and
        // then, and wxWidgets (3.3, src/gtk/taskbar.cpp) dereferences that menu unchecked:
        // wxdragon returns no menu until `set_popup_menu`, hence a crash at startup.
        let icon = TaskBarIcon::builder().build();
        let mut menu = Menu::builder()
            .append_item(ids::TOGGLE_WINDOW, s.tray_hide, "")
            .append_separator()
            .append_item(ids::TOGGLE_SEEDING, s.menu_start, "")
            .append_item(ids::OPEN_DATA_DIR, s.menu_open_data_dir, "")
            .append_separator()
            .append_item(ids::QUIT, strip_accelerator(s.menu_quit), "")
            .build();
        icon.set_popup_menu(&mut menu);
        icon.set_icon_bundle(&bundle, "Mirage");
        icon.on_menu(move |event| {
            event.skip(false);
            on_command(event.get_id());
        });
        #[cfg(target_os = "windows")]
        icon.on_left_up(move |_| on_click());
        #[cfg(target_os = "linux")]
        icon.on_left_down(move |_| on_click());
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        drop(on_click);
        Self {
            icon,
            bundle,
            menu,
            state: None,
            tooltip: "Mirage".to_owned(),
        }
    }

    /// Updates the menu labels and the tooltip.
    pub(crate) fn update(
        &mut self,
        window_visible: bool,
        seeding: bool,
        quitting: bool,
        tooltip: &str,
    ) {
        let state = (window_visible, seeding, quitting);
        let state_changed = self.state != Some(state);
        if state_changed {
            self.state = Some(state);
            let s = tr();
            self.set_label(
                ids::TOGGLE_WINDOW,
                if window_visible {
                    s.tray_hide
                } else {
                    s.tray_show
                },
            );
            self.set_label(
                ids::TOGGLE_SEEDING,
                if seeding { s.menu_stop } else { s.menu_start },
            );
            for id in [ids::TOGGLE_WINDOW, ids::TOGGLE_SEEDING, ids::OPEN_DATA_DIR] {
                self.menu.enable_item(id, !quitting);
            }
        }
        let tooltip_changed = self.tooltip != tooltip;
        if tooltip_changed {
            tooltip.clone_into(&mut self.tooltip);
        }
        // Linux (AppIndicator): the menu shown is the copy taken when the icon was last set, and
        // there is no tooltip; setting the icon again publishes the new labels. Elsewhere the
        // template is copied at each popup, and setting the icon updates the tooltip.
        let refresh = if cfg!(target_os = "linux") {
            state_changed
        } else {
            tooltip_changed
        };
        if refresh {
            self.icon.set_icon_bundle(&self.bundle, tooltip);
        }
    }

    /// The icon, to attach notifications to it.
    pub(crate) fn icon(&self) -> &TaskBarIcon {
        &self.icon
    }

    /// Removes the icon (before exiting: the hidden window behind it would keep the app alive).
    pub(crate) fn remove(&self) {
        self.icon.remove_icon();
        self.icon.destroy();
    }

    /// Takes the icon out of the notification area, keeping the object.
    pub(crate) fn hide(&self) {
        self.icon.remove_icon();
    }

    fn set_label(&self, id: Id, label: &str) {
        if let Some(item) = self.menu.find_item(id) {
            item.set_label(strip_accelerator(label));
        }
    }
}

/// A menu label without its `\t…` accelerator (the tray menu has no keyboard shortcuts).
fn strip_accelerator(label: &str) -> &str {
    label.split_once('\t').map_or(label, |(text, _)| text)
}

#[cfg(test)]
mod tests {
    #[test]
    fn accelerators_are_stripped() {
        assert_eq!(super::strip_accelerator("&Quit\tCtrl+Q"), "&Quit");
        assert_eq!(super::strip_accelerator("Show"), "Show");
    }
}
