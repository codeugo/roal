//! The tray (or macOS menu bar) icon and its menu.

#[cfg(target_os = "linux")]
use std::time::Duration;

use wxdragon::prelude::*;

use crate::bridge::Runtime;
use crate::i18n::tr;

use super::{icons, ids};

#[cfg(target_os = "linux")]
const HOST_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Without a `StatusNotifierWatcher` (bare GNOME, WSL) a hidden window could not be brought back.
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

#[cfg(not(target_os = "linux"))]
pub(crate) fn host_available(_runtime: &Runtime) -> bool {
    true
}

/// The menu is a template that wxWidgets copies at each popup, on Linux when the icon is set.
pub(crate) struct Tray {
    icon: TaskBarIcon,
    bundle: BitmapBundle,
    menu: Menu,
    state: Option<(bool, bool, bool)>,
    tooltip: String,
}

impl Tray {
    pub(crate) fn install(
        on_command: impl Fn(Id) + 'static,
        on_click: impl Fn() + 'static,
    ) -> Self {
        let s = tr();
        let bundle = icons::tray_icon();
        // Menu before icon: on Linux wxWidgets 3.3 dereferences the indicator's menu unchecked.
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
        icon.set_icon_bundle(&bundle, "ROAL");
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
            tooltip: "ROAL".to_owned(),
        }
    }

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
        // On Linux setting the icon publishes the menu (no tooltip); elsewhere it sets the tooltip.
        let refresh = if cfg!(target_os = "linux") {
            state_changed
        } else {
            tooltip_changed
        };
        if refresh {
            self.icon.set_icon_bundle(&self.bundle, tooltip);
        }
    }

    pub(crate) fn icon(&self) -> &TaskBarIcon {
        &self.icon
    }

    /// Before exiting: the hidden window behind the icon would keep the app alive.
    pub(crate) fn remove(&self) {
        self.icon.remove_icon();
        self.icon.destroy();
    }

    /// Keeps the object.
    pub(crate) fn hide(&self) {
        self.icon.remove_icon();
    }

    fn set_label(&self, id: Id, label: &str) {
        if let Some(item) = self.menu.find_item(id) {
            item.set_label(strip_accelerator(label));
        }
    }
}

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
