//! The data directory layout (JOAL-compatible) and offline helpers.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::error::{Error, Result};
use crate::library::{self, LocalTorrent};
use crate::profile::{self, ClientProfile, HeaderEnvironment};

/// A data directory:
///
/// ```text
/// <root>/
/// ├─ config.json
/// ├─ clients/            optional user profiles (override bundled ones by file name)
/// ├─ torrents/           watched
/// │  └─ archived/        removed / finished torrents
/// ├─ state.json          engine state kept across restarts (peer port)
/// ├─ instance.lock       locked by the running engine (see `InstanceLock`)
/// └─ instance.json       written by a running `mirage run`
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDir {
    root: PathBuf,
}

impl DataDir {
    /// A data directory rooted at `root` (nothing is touched on disk).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/config.json`.
    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.json")
    }

    /// `<root>/clients`.
    pub fn clients_dir(&self) -> PathBuf {
        self.root.join("clients")
    }

    /// `<root>/torrents`.
    pub fn torrents_dir(&self) -> PathBuf {
        self.root.join("torrents")
    }

    /// `<root>/torrents/archived`.
    pub fn archive_dir(&self) -> PathBuf {
        self.torrents_dir().join(library::ARCHIVE_DIR)
    }

    /// `<root>/instance.json`.
    pub fn instance_file(&self) -> PathBuf {
        self.root.join("instance.json")
    }

    /// `<root>/instance.lock`, the file locked by the running engine.
    pub fn lock_file(&self) -> PathBuf {
        self.root.join("instance.lock")
    }

    /// `<root>/state.json`, engine state kept across restarts (not configuration).
    pub fn state_file(&self) -> PathBuf {
        self.root.join("state.json")
    }

    /// Whether an engine (of this or another process) currently holds the lock of this data
    /// directory. `Ok(false)` when nobody does, including when the directory does not exist;
    /// an error when it cannot be told (e.g. a read-only directory).
    pub fn is_locked(&self) -> Result<bool> {
        crate::lock::is_locked(self)
    }

    /// Creates the directories, and a default `config.json` if there is none.
    pub fn ensure(&self) -> Result<()> {
        for dir in [
            self.root.clone(),
            self.torrents_dir(),
            self.archive_dir(),
            self.clients_dir(),
        ] {
            std::fs::create_dir_all(&dir)
                .map_err(|e| Error::io(format!("cannot create {}", dir.display()), e))?;
        }
        if !self.config_file().exists() {
            Self::default_config().save(&self.config_file())?;
        }
        Ok(())
    }

    /// The configuration written by [`DataDir::ensure`]: JOAL's defaults with the newest bundled
    /// qBittorrent profile.
    pub fn default_config() -> Config {
        Config::default_with_client(profile::default_client_name())
    }

    /// Loads and validates `config.json`.
    pub fn load_config(&self) -> Result<Config> {
        Config::load(&self.config_file())
    }

    /// Validates and writes `config.json` (unknown keys of the existing file are kept).
    pub fn save_config(&self, config: &Config) -> Result<()> {
        config.save(&self.config_file())
    }

    /// The `.torrent` files of the torrents directory, parsed, sorted by path.
    pub fn list_torrents(&self) -> Result<Vec<LocalTorrent>> {
        library::list_torrents(&self.torrents_dir())
    }

    /// Sorted union of bundled and user profile names.
    pub fn available_clients(&self) -> Vec<String> {
        profile::available_clients(&self.clients_dir())
    }

    /// Loads a profile (user directory first, then bundled).
    pub fn load_client(&self, name: &str, env: &HeaderEnvironment) -> Result<ClientProfile> {
        profile::load_profile(&self.clients_dir(), name, env)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_creates_layout_and_default_config() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path().join("joal-conf"));
        data.ensure().unwrap();
        assert!(data.torrents_dir().is_dir());
        assert!(data.archive_dir().is_dir());
        assert!(data.clients_dir().is_dir());
        let config = data.load_config().unwrap();
        assert_eq!(config, DataDir::default_config());
        assert!(
            data.load_client(&config.client, &crate::profile::test_env())
                .is_ok()
        );

        // An existing configuration is left alone.
        let custom = Config {
            simultaneous_seed: 9,
            ..config
        };
        data.save_config(&custom).unwrap();
        data.ensure().unwrap();
        assert_eq!(data.load_config().unwrap().simultaneous_seed, 9);
        assert!(data.list_torrents().unwrap().is_empty());
        assert!(data.available_clients().len() >= 96);
    }

    #[test]
    fn joal_configuration_loads_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        data.ensure().unwrap();
        std::fs::write(
            data.config_file(),
            r#"{"minUploadRate":30,"maxUploadRate":160,"simultaneousSeed":20,"client":"qbittorrent-4.1.5.client","keepTorrentWithZeroLeechers":true,"uploadRatioTarget":-1.0}"#,
        )
        .unwrap();
        let config = data.load_config().unwrap();
        assert_eq!(config.simultaneous_seed, 20);
        assert_eq!(config.proxy, None);
    }
}
