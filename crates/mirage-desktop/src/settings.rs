//! Desktop-only preferences, stored in `<data-dir>/desktop.json` so that they follow the data
//! directory (a portable `--data-dir` keeps its own).
//!
//! "Launch at login" is deliberately not stored here: the OS registration made by the autostart
//! plugin is the source of truth, read back on every [`DesktopSettings`] request.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

/// File name of the desktop preferences inside the data directory.
pub(crate) const FILE_NAME: &str = "desktop.json";

/// What `desktop.json` holds. Unknown or missing keys fall back to their defaults.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct StoredSettings {
    /// Start hidden in the tray instead of opening the window.
    pub(crate) start_minimized: bool,
    /// Start seeding as soon as the app is launched.
    pub(crate) seed_on_launch: bool,
    /// The "still running in the tray" hint was shown once already.
    pub(crate) close_hint_shown: bool,
}

/// The desktop settings exchanged with the web UI (`get_desktop_settings` /
/// `set_desktop_settings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopSettings {
    /// Registered to start with the user session.
    pub(crate) launch_at_login: bool,
    /// See [`StoredSettings::start_minimized`].
    pub(crate) start_minimized: bool,
    /// See [`StoredSettings::seed_on_launch`].
    pub(crate) seed_on_launch: bool,
}

/// The persisted settings and their file.
#[derive(Debug)]
pub(crate) struct SettingsStore {
    path: PathBuf,
    current: Mutex<StoredSettings>,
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
        Self {
            path,
            current: Mutex::new(current),
        }
    }

    /// The current settings.
    pub(crate) fn get(&self) -> StoredSettings {
        *self.lock()
    }

    /// Applies `change` and writes the file. The in-memory value is updated even when writing
    /// fails, so the running app behaves as asked; the error is returned for reporting.
    pub(crate) fn update(&self, change: impl FnOnce(&mut StoredSettings)) -> io::Result<()> {
        let snapshot = {
            let mut current = self.lock();
            change(&mut current);
            *current
        };
        write_atomically(&self.path, snapshot)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, StoredSettings> {
        // The guarded value is a plain `Copy` struct: a panic elsewhere cannot leave it torn.
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Writes `settings` next to `path` then renames it over `path`, so a crash never leaves a
/// truncated file behind.
fn write_atomically(path: &Path, settings: StoredSettings) -> io::Result<()> {
    let mut json = serde_json::to_vec_pretty(&settings).map_err(io::Error::other)?;
    json.push(b'\n');
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_yields_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::load(dir.path());
        assert_eq!(store.get(), StoredSettings::default());
        assert!(!dir.path().join(FILE_NAME).exists());
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::load(dir.path());
        store
            .update(|s| {
                s.start_minimized = true;
                s.close_hint_shown = true;
            })
            .unwrap();
        let expected = StoredSettings {
            start_minimized: true,
            seed_on_launch: false,
            close_hint_shown: true,
        };
        assert_eq!(store.get(), expected);
        assert_eq!(SettingsStore::load(dir.path()).get(), expected);

        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "startMinimized": true, "seedOnLaunch": false, "closeHintShown": true })
        );
        assert!(!dir.path().join("desktop.json.tmp").exists());
    }

    #[test]
    fn partial_and_malformed_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);

        std::fs::write(&path, r#"{"seedOnLaunch": true, "futureKey": 1}"#).unwrap();
        let loaded = SettingsStore::load(dir.path()).get();
        assert!(loaded.seed_on_launch);
        assert!(!loaded.start_minimized);

        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(
            SettingsStore::load(dir.path()).get(),
            StoredSettings::default()
        );
    }

    #[test]
    fn failed_write_still_updates_memory() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::load(&dir.path().join("missing-subdir"));
        assert!(store.update(|s| s.seed_on_launch = true).is_err());
        assert!(store.get().seed_on_launch);
    }

    #[test]
    fn dto_is_camel_case() {
        let dto = DesktopSettings {
            launch_at_login: true,
            start_minimized: false,
            seed_on_launch: true,
        };
        assert_eq!(
            serde_json::to_value(dto).unwrap(),
            serde_json::json!({ "launchAtLogin": true, "startMinimized": false, "seedOnLaunch": true })
        );
    }
}
