//! The notification-area (Windows, Linux) / menu bar (macOS) icon and its menu:
//! Show/Hide · Start/Stop seeding · Open data folder · Quit. A left click toggles the window
//! (Windows and Linux; on macOS a click opens the menu, as status items do).

use wxdragon::prelude::*;

use crate::i18n::tr;

use super::{icons, ids};

/// The tray icon. Its menu is a template that wxWidgets copies each time it pops up, so the
/// labels are kept current on the template.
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
        let icon = TaskBarIcon::builder()
            .with_icon_bundle(bundle.clone())
            .with_tooltip("Mirage")
            .build();
        let mut menu = Menu::builder()
            .append_item(ids::TOGGLE_WINDOW, s.tray_hide, "")
            .append_separator()
            .append_item(ids::TOGGLE_SEEDING, s.menu_start, "")
            .append_item(ids::OPEN_DATA_DIR, s.menu_open_data_dir, "")
            .append_separator()
            .append_item(ids::QUIT, strip_accelerator(s.menu_quit), "")
            .build();
        icon.set_popup_menu(&mut menu);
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
        if self.state != Some(state) {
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
        if self.tooltip != tooltip {
            tooltip.clone_into(&mut self.tooltip);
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
