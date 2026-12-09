//! Desktop-only preferences, stored in `<data-dir>/desktop.json` so that they follow the data
//! directory (a portable `--data-dir` keeps its own).
//!
//! "Launch at login" is deliberately not stored here: the OS registration (see
//! [`crate::autostart`]) is the source of truth, read back whenever the settings are shown.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Column, Sort};

/// File name of the desktop preferences inside the data directory.
pub(crate) const FILE_NAME: &str = "desktop.json";

/// Saved size and position of the main window (in logical pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WindowGeometry {
    /// Left edge.
    pub(crate) x: i32,
    /// Top edge.
    pub(crate) y: i32,
    /// Width of the restored (not maximised) window.
    pub(crate) width: i32,
    /// Height of the restored window.
    pub(crate) height: i32,
    /// Maximised.
    #[serde(default)]
    pub(crate) maximized: bool,
}

impl WindowGeometry {
    /// Smallest size restored (anything smaller was probably a glitch).
    pub(crate) const MIN_WIDTH: i32 = 480;
    /// See [`Self::MIN_WIDTH`].
    pub(crate) const MIN_HEIGHT: i32 = 300;

    /// Whether the saved rectangle is plausible and intersects one of `screens` (`x, y, w, h`)
    /// enough to be grabbed: a window saved on a monitor that is gone is not restored there.
    pub(crate) fn is_usable(&self, screens: &[(i32, i32, i32, i32)]) -> bool {
        if self.width < Self::MIN_WIDTH || self.height < Self::MIN_HEIGHT {
            return false;
        }
        screens.iter().any(|&(sx, sy, sw, sh)| {
            // The title bar (top 40 px) must be at least 100 px wide on that screen.
            let left = self.x.max(sx);
            let right = (self.x + self.width).min(sx + sw);
            let top = self.y.max(sy);
            let bottom = (self.y + 40).min(sy + sh);
            right - left >= 100 && bottom > top
        })
    }
}

/// Saved sort order of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredSort {
    /// [`Column::key`].
    pub(crate) column: String,
    /// Descending.
    pub(crate) descending: bool,
}

impl From<Sort> for StoredSort {
    fn from(sort: Sort) -> Self {
        Self {
            column: sort.column.key().to_owned(),
            descending: sort.descending,
        }
    }
}

impl StoredSort {
    /// Back to a [`Sort`]; an unknown column falls back to the name.
    pub(crate) fn to_sort(&self) -> Sort {
        match Column::from_key(&self.column) {
            Some(column) => Sort {
                column,
                descending: self.descending,
            },
            None => Sort::default(),
        }
    }
}

/// What `desktop.json` holds. Unknown or missing keys fall back to their defaults.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct StoredSettings {
    /// Start hidden in the tray instead of opening the window.
    pub(crate) start_minimized: bool,
    /// Start seeding as soon as the app is launched.
    pub(crate) seed_on_launch: bool,
    /// The "still running in the tray" hint was shown once already.
    pub(crate) close_hint_shown: bool,
    /// Main window geometry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) window: Option<WindowGeometry>,
    /// List sort order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sort: Option<StoredSort>,
}

/// The persisted settings and their file. Lives on the UI thread.
#[derive(Debug)]
pub(crate) struct SettingsStore {
    path: PathBuf,
    current: StoredSettings,
}

impl SettingsStore {
    /// Loads `<data_dir>/desktop.json`. A missing file yields the defaults; an unreadable or
    /// malformed one is logged and replaced by the defaults (preferences are not worth refusing
    /// to start over).
    pub(crate) fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE_NAME);
        let current = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(path = %path.display(), %error, "ignoring malformed desktop settings");
                StoredSettings::default()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => StoredSettings::default(),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "cannot read desktop settings");
                StoredSettings::default()
            }
        };
        Self { path, current }
    }

    /// The current settings.
    pub(crate) fn get(&self) -> &StoredSettings {
        &self.current
    }

    /// Applies `change` and writes the file when something changed. The in-memory value is
    /// updated even when writing fails, so the running app behaves as asked; the error is
    /// returned for reporting.
    pub(crate) fn update(&mut self, change: impl FnOnce(&mut StoredSettings)) -> io::Result<()> {
        let before = self.current.clone();
        change(&mut self.current);
        if before == self.current && self.path.exists() {
            return Ok(());
        }
        write_atomically(&self.path, &self.current)
    }
}

/// Writes `settings` next to `path` then renames it over `path` (owner-only on Unix), so a crash
/// never leaves a truncated file behind.
fn write_atomically(path: &Path, settings: &StoredSettings) -> io::Result<()> {
    let mut json = serde_json::to_vec_pretty(settings).map_err(io::Error::other)?;
    json.push(b'\n');
    mirage_core::files::write_private_atomically(path, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_yields_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::load(dir.path());
        assert_eq!(store.get(), &StoredSettings::default());
        assert!(!dir.path().join(FILE_NAME).exists());
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::load(dir.path());
        store
            .update(|s| {
                s.start_minimized = true;
                s.close_hint_shown = true;
                s.window = Some(WindowGeometry {
                    x: 10,
                    y: 20,
                    width: 900,
                    height: 600,
                    maximized: false,
                });
                s.sort = Some(StoredSort {
                    column: "speed".into(),
                    descending: true,
                });
            })
            .unwrap();
        let loaded = SettingsStore::load(dir.path());
        assert_eq!(loaded.get(), store.get());
        assert!(loaded.get().start_minimized);

        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "startMinimized": true, "seedOnLaunch": false, "closeHintShown": true,
                "window": { "x": 10, "y": 20, "width": 900, "height": 600, "maximized": false },
                "sort": { "column": "speed", "descending": true }
            })
        );
        assert!(!dir.path().join("desktop.json.tmp").exists());
    }

    #[test]
    fn files_of_the_previous_desktop_app_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(
            &path,
            r#"{"startMinimized": false, "seedOnLaunch": true, "closeHintShown": true}"#,
        )
        .unwrap();
        let loaded = SettingsStore::load(dir.path());
        assert!(loaded.get().seed_on_launch);
        assert_eq!(loaded.get().window, None);
    }

    #[test]
    fn partial_and_malformed_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);

        std::fs::write(&path, r#"{"seedOnLaunch": true, "futureKey": 1}"#).unwrap();
        let loaded = SettingsStore::load(dir.path());
        assert!(loaded.get().seed_on_launch);
        assert!(!loaded.get().start_minimized);

        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(
            SettingsStore::load(dir.path()).get(),
            &StoredSettings::default()
        );
    }

    #[test]
    fn failed_write_still_updates_memory() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SettingsStore::load(&dir.path().join("missing-subdir"));
        assert!(store.update(|s| s.seed_on_launch = true).is_err());
        assert!(store.get().seed_on_launch);
    }

    #[test]
    fn sorts_round_trip_and_unknown_columns_fall_back() {
        let sort = Sort {
            column: Column::Uploaded,
            descending: true,
        };
        assert_eq!(StoredSort::from(sort).to_sort(), sort);
        let unknown = StoredSort {
            column: "eta".into(),
            descending: true,
        };
        assert_eq!(unknown.to_sort(), Sort::default());
    }

    #[test]
    fn window_geometry_must_be_on_a_screen() {
        let screen = [(0, 0, 1920, 1080)];
        let ok = WindowGeometry {
            x: 100,
            y: 100,
            width: 900,
            height: 600,
            maximized: false,
        };
        assert!(ok.is_usable(&screen));
        assert!(!WindowGeometry { x: 2500, ..ok }.is_usable(&screen));
        assert!(!WindowGeometry { width: 100, ..ok }.is_usable(&screen));
        assert!(
            WindowGeometry { x: 2500, ..ok }
                .is_usable(&[(0, 0, 1920, 1080), (1920, 0, 2560, 1440)])
        );
        assert!(!ok.is_usable(&[]));
    }
}
