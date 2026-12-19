//! The data directory layout (JOAL-compatible) and offline helpers.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::error::{Error, Result};
use crate::library::{self, LocalTorrent};
use crate::lock::InstanceLock;
use crate::metainfo::Metainfo;
use crate::profile::{self, ClientProfile, HeaderEnvironment};
use crate::state::State;
use crate::types::InfoHash;

/// Environment variable naming the data directory; it overrides the platform default (see
/// [`DataDir::default_location`]). Front-ends let an explicit `--data-dir` override it in turn.
pub const DATA_DIR_ENV: &str = "ROAL_DATA_DIR";

/// Name of the file that makes a copy of ROAL portable when it sits next to the executable (see
/// [`DataDir::portable_root`]). Only its presence matters, not its content.
pub const PORTABLE_MARKER: &str = "portable.txt";

/// Name of the configuration file, at the root of the data directory.
pub(crate) const CONFIG_FILE: &str = "config.json";

/// Name of the data directory of a portable copy, next to its executable.
const PORTABLE_DATA_DIR: &str = "data";

/// Name of the ROAL folder inside the platform configuration directory.
const APP_DIR_NAME: &str = "roal";

/// A data directory:
///
/// ```text
/// <root>/
/// ├─ config.json
/// ├─ clients/            optional user profiles (override bundled ones by file name)
/// ├─ torrents/           watched
/// │  └─ archived/        torrents the engine removed (ratio reached, failures, invalid)
/// ├─ state.json          engine state kept across restarts (peer port, paused torrents)
/// ├─ instance.lock       locked by the running engine (see `InstanceLock`)
/// └─ instance.json       written by a running `roal run`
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

    /// The data directory used when none is given explicitly, the same for every front-end (the
    /// `roal` CLI and the desktop app share one library):
    ///
    /// 1. `ROAL_DATA_DIR` ([`DATA_DIR_ENV`]) when set and not empty, made absolute against the
    ///    current directory;
    /// 2. otherwise [`DataDir::builtin_default`].
    ///
    /// `None` only when neither is available (no home directory).
    pub fn default_location() -> Option<PathBuf> {
        resolve_default_location(
            std::env::var_os(DATA_DIR_ENV),
            std::env::current_dir().ok().as_deref(),
            Self::builtin_default,
        )
    }

    /// The data directory of this copy of ROAL when nothing names one:
    /// [`DataDir::portable_default`] for a portable copy, [`DataDir::platform_default`] otherwise.
    pub fn builtin_default() -> Option<PathBuf> {
        Self::portable_default().or_else(Self::platform_default)
    }

    /// The folder of a portable copy: the directory of the running executable when it holds a
    /// file named [`PORTABLE_MARKER`], `None` otherwise. A portable copy keeps everything it
    /// writes in that folder instead of the user's profile, so that the folder can be moved or
    /// carried on a removable drive.
    pub fn portable_root() -> Option<PathBuf> {
        portable_root_of(&std::env::current_exe().ok()?)
    }

    /// `<portable folder>/data`, the data directory of a portable copy (see
    /// [`DataDir::portable_root`]); `None` for a copy that is not portable.
    pub fn portable_default() -> Option<PathBuf> {
        Self::portable_root().map(|root| root.join(PORTABLE_DATA_DIR))
    }

    /// `<platform configuration directory>/roal`: `%APPDATA%\roal` on Windows,
    /// `$XDG_CONFIG_HOME/roal` (`~/.config/roal`) on Linux,
    /// `~/Library/Application Support/roal` on macOS. `None` without a home directory.
    pub fn platform_default() -> Option<PathBuf> {
        directories::BaseDirs::new().map(|dirs| dirs.config_dir().join(APP_DIR_NAME))
    }

    /// The root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/config.json`.
    pub fn config_file(&self) -> PathBuf {
        self.root.join(CONFIG_FILE)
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

    /// `<root>/token`, the API token `roal run` generates when it is not given one.
    pub fn token_file(&self) -> PathBuf {
        self.root.join("token")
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
            crate::files::create_private_dir_all(&dir)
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

    /// Writes a validated `.torrent` into the torrents directory without an engine, the way
    /// [`EngineHandle::add_torrent`](crate::EngineHandle::add_torrent) does: `file_name` is
    /// sanitized, a unique name is chosen on collision, and the file only appears under its final
    /// name once complete, so an engine watching the directory (in another process) never reads
    /// it half-written. Returns the path written.
    ///
    /// Duplicates (same info hash) are not checked here: see [`DataDir::list_torrents`].
    pub fn add_torrent_file(
        &self,
        file_name: &str,
        metainfo: &Metainfo,
        bytes: &[u8],
    ) -> Result<PathBuf> {
        let name = library::sanitize_file_name(file_name, metainfo.name());
        library::write_new(&self.torrents_dir(), &name, bytes)
    }

    /// The torrents paused by the user, as kept in `state.json` (see
    /// [`EngineHandle::pause_torrent`](crate::EngineHandle::pause_torrent)).
    pub fn paused_torrents(&self) -> BTreeSet<InfoHash> {
        State::load(&self.state_file()).paused
    }

    /// Pauses (or resumes) torrents without an engine, as
    /// [`EngineHandle::pause_torrent`](crate::EngineHandle::pause_torrent) and
    /// [`EngineHandle::resume_torrent`](crate::EngineHandle::resume_torrent) do, for the next
    /// engine to start on this data directory.
    ///
    /// An engine reads `state.json` when it starts and rewrites it afterwards: the file is
    /// therefore only changed while holding the data directory's lock, and this fails with
    /// [`Error::Conflict`] when an engine runs (change its state through it instead).
    pub fn set_paused(&self, torrents: &[InfoHash], paused: bool) -> Result<()> {
        let _lock = InstanceLock::try_acquire(self)?;
        let path = self.state_file();
        let mut state = State::load(&path);
        let before = state.paused.clone();
        for hash in torrents {
            if paused {
                state.paused.insert(*hash);
            } else {
                state.paused.remove(hash);
            }
        }
        if state.paused == before {
            return Ok(());
        }
        state.save(&path)
    }
}

/// [`DataDir::portable_root`] for the executable at `exe`.
fn portable_root_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    dir.join(PORTABLE_MARKER)
        .is_file()
        .then(|| dir.to_path_buf())
}

/// [`DataDir::default_location`] with its inputs made explicit (for tests); `builtin` is the
/// location used without `ROAL_DATA_DIR`.
fn resolve_default_location(
    from_env: Option<OsString>,
    cwd: Option<&Path>,
    builtin: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    match from_env.filter(|value| !value.is_empty()) {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            Some(match cwd {
                Some(cwd) if dir.is_relative() => cwd.join(dir),
                _ => dir,
            })
        }
        None => builtin(),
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
    fn default_location_prefers_the_environment() {
        let cwd = std::env::temp_dir();
        let platform = || Some(PathBuf::from("platform"));
        assert_eq!(
            resolve_default_location(None, Some(&cwd), platform),
            Some(PathBuf::from("platform"))
        );
        assert_eq!(
            resolve_default_location(Some(OsString::new()), Some(&cwd), platform),
            Some(PathBuf::from("platform")),
            "an empty variable is ignored"
        );
        assert_eq!(
            resolve_default_location(Some("conf".into()), Some(&cwd), platform),
            Some(cwd.join("conf"))
        );
        assert_eq!(
            resolve_default_location(Some(cwd.clone().into_os_string()), None, || None),
            Some(cwd.clone())
        );
        assert_eq!(resolve_default_location(None, Some(&cwd), || None), None);

        let platform = DataDir::platform_default();
        if let Some(platform) = platform {
            assert!(platform.is_absolute());
            assert!(platform.ends_with(APP_DIR_NAME));
        }
    }

    #[test]
    fn a_marker_next_to_the_executable_makes_the_copy_portable() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("roal-desktop.exe");
        assert_eq!(portable_root_of(&exe), None, "no marker");

        // A folder of that name is not a marker.
        std::fs::create_dir(dir.path().join(PORTABLE_MARKER)).unwrap();
        assert_eq!(portable_root_of(&exe), None);
        std::fs::remove_dir(dir.path().join(PORTABLE_MARKER)).unwrap();

        std::fs::write(dir.path().join(PORTABLE_MARKER), "").unwrap();
        assert_eq!(portable_root_of(&exe), Some(dir.path().to_path_buf()));
        assert_eq!(portable_root_of(Path::new("")), None, "no parent");

        // The test executable has no marker next to it: the platform location applies.
        assert_eq!(DataDir::portable_root(), None);
        assert_eq!(DataDir::builtin_default(), DataDir::platform_default());
    }

    #[test]
    fn torrent_files_are_added_atomically_under_a_safe_unique_name() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let bytes = crate::metainfo::testing::torrent_bytes("demo", 1000, &["http://127.0.0.1/a"]);
        let metainfo = Metainfo::from_bytes(&bytes).unwrap();
        let first = data
            .add_torrent_file("../evil:name.torrent", &metainfo, &bytes)
            .unwrap();
        assert_eq!(first, data.torrents_dir().join("evilname.torrent"));
        let second = data
            .add_torrent_file("evilname.torrent", &metainfo, &bytes)
            .unwrap();
        assert_eq!(second, data.torrents_dir().join("evilname (2).torrent"));
        assert_eq!(std::fs::read(&first).unwrap(), bytes);
        let names: Vec<_> = std::fs::read_dir(data.torrents_dir())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 2, "no temporary file left: {names:?}");
    }

    #[test]
    fn torrents_are_paused_offline_only_without_an_engine() {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let (a, b) = (InfoHash::new([0xaa; 20]), InfoHash::new([0xbb; 20]));
        assert_eq!(data.paused_torrents(), BTreeSet::new());
        data.set_paused(&[a, b], true).unwrap();
        assert_eq!(data.paused_torrents(), BTreeSet::from([a, b]));
        data.set_paused(&[a], false).unwrap();
        assert_eq!(data.paused_torrents(), BTreeSet::from([b]));
        assert!(!data.is_locked().unwrap(), "the lock is released");

        let engine = InstanceLock::try_acquire(&data).unwrap();
        let busy = data.set_paused(&[a], true).unwrap_err();
        assert_eq!(busy.code(), crate::ErrorCode::Conflict);
        drop(engine);
        assert_eq!(data.paused_torrents(), BTreeSet::from([b]), "unchanged");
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
