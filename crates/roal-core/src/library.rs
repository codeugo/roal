use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::mpsc;

use crate::data_dir::{CONFIG_FILE, DataDir};
use crate::error::{Error, Result};
use crate::files;
use crate::metainfo::{MAX_TORRENT_FILE_SIZE, Metainfo, MetainfoError};

pub(crate) const ARCHIVE_DIR: &str = "archived";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
}

#[derive(Debug)]
struct CachedFile {
    stamp: FileStamp,
    parsed: Result<Metainfo, MetainfoError>,
    /// An invalid file settles from then on.
    seen_since: Instant,
}

#[derive(Debug, Default)]
pub(crate) struct ScanCache {
    files: HashMap<PathBuf, CachedFile>,
}

#[derive(Debug, Clone)]
pub(crate) struct FoundTorrent {
    pub(crate) path: PathBuf,
    pub(crate) metainfo: Metainfo,
}

#[derive(Debug, Default)]
pub(crate) struct ScanOutcome {
    /// One per info hash, the first path wins.
    pub(crate) torrents: Vec<FoundTorrent>,
    /// `(file name, reason)`.
    pub(crate) archived_invalid: Vec<(String, String)>,
}

/// A `.torrent` file of the torrents directory.
#[derive(Debug)]
pub struct LocalTorrent {
    /// Full path.
    pub path: PathBuf,
    /// Parsed metainfo, or why it is unreadable or invalid.
    pub metainfo: Result<Metainfo>,
}

fn is_torrent_file(name: &str) -> bool {
    !name.starts_with('.')
        && Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("torrent"))
}

fn torrent_paths(dir: &Path) -> Result<Vec<(PathBuf, FileStamp)>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Error::io(format!("cannot list {}", dir.display()), e)),
    };
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !is_torrent_file(&name) {
            continue;
        }
        // Follows symlinks, unlike `entry.metadata()`.
        let Ok(meta) = std::fs::metadata(entry.path()) else {
            continue;
        };
        if meta.is_file() {
            paths.push((
                entry.path(),
                FileStamp {
                    len: meta.len(),
                    modified: meta.modified().ok(),
                },
            ));
        }
    }
    paths.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(paths)
}

/// Only the inner error means invalid: an unreadable file may be locked for a moment on Windows.
fn parse_file(path: &Path, stamp: FileStamp) -> std::io::Result<Result<Metainfo, MetainfoError>> {
    if stamp.len > MAX_TORRENT_FILE_SIZE as u64 {
        return Ok(Err(MetainfoError::TooLarge));
    }
    Ok(Metainfo::from_bytes(&std::fs::read(path)?))
}

pub(crate) fn list_torrents(dir: &Path) -> Result<Vec<LocalTorrent>> {
    Ok(torrent_paths(dir)?
        .into_iter()
        .map(|(path, stamp)| {
            let metainfo = match parse_file(&path, stamp) {
                Ok(parsed) => parsed.map_err(Error::from),
                Err(e) => Err(Error::io("cannot read the file", e)),
            };
            LocalTorrent { path, metainfo }
        })
        .collect())
}

/// Blocking. Archives files invalid for `settle`, so a file being copied gets a second chance.
pub(crate) fn scan(
    dir: &Path,
    mut cache: ScanCache,
    settle: Duration,
) -> (ScanCache, Result<ScanOutcome>) {
    let paths = match torrent_paths(dir) {
        Ok(paths) => paths,
        Err(e) => return (cache, Err(e)),
    };
    let now = Instant::now();
    let mut next = HashMap::with_capacity(paths.len());
    let mut outcome = ScanOutcome::default();
    let mut seen = std::collections::HashSet::new();
    for (path, stamp) in paths {
        let cached = match cache.files.remove(&path) {
            Some(cached) if cached.stamp == stamp => cached,
            previous => match parse_file(&path, stamp) {
                Ok(parsed) => CachedFile {
                    stamp,
                    parsed,
                    seen_since: now,
                },
                // Keep the previous content; its old stamp makes the next scan read it again.
                Err(e) => {
                    tracing::warn!(path = %path.display(), error = %e, "cannot read torrent file");
                    let Some(previous) = previous else {
                        continue;
                    };
                    previous
                }
            },
        };
        match &cached.parsed {
            Ok(metainfo) => {
                if seen.insert(metainfo.info_hash()) {
                    outcome.torrents.push(FoundTorrent {
                        path: path.clone(),
                        metainfo: metainfo.clone(),
                    });
                } else {
                    tracing::debug!(path = %path.display(), "duplicate torrent ignored");
                }
            }
            Err(error) => {
                if now.duration_since(cached.seen_since) >= settle {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    match archive(dir, &path) {
                        Ok(_) => outcome.archived_invalid.push((name, error.to_string())),
                        Err(e) => tracing::warn!(error = %e, "cannot archive invalid torrent"),
                    }
                    continue;
                }
            }
        }
        next.insert(path, cached);
    }
    cache.files = next;
    (cache, Ok(outcome))
}

pub(crate) fn archive(dir: &Path, path: &Path) -> Result<PathBuf> {
    let archive_dir = dir.join(ARCHIVE_DIR);
    files::create_private_dir_all(&archive_dir)
        .map_err(|e| Error::io(format!("cannot create {}", archive_dir.display()), e))?;
    let name = path
        .file_name()
        .ok_or_else(|| Error::NotFound(path.display().to_string()))?;
    let target = archive_dir.join(name);
    match std::fs::rename(path, &target) {
        Ok(()) => Ok(target),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(Error::NotFound(path.display().to_string()))
        }
        Err(e) => Err(Error::io(
            format!("cannot move {} to {}", path.display(), target.display()),
            e,
        )),
    }
}

pub(crate) fn delete(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io(format!("cannot delete {}", path.display()), e)),
    }
}

pub(crate) fn sanitize_file_name(requested: &str, fallback: &str) -> String {
    let last = requested.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean = |s: &str| -> String {
        let mut kept: String = s
            .chars()
            .filter(|c| {
                !c.is_control()
                    && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            })
            .collect();
        // ASCII lowercasing keeps byte offsets, so the cut is on a char boundary.
        if kept.to_ascii_lowercase().ends_with(".torrent") {
            kept.truncate(kept.len() - ".torrent".len());
        }
        kept.trim()
            .trim_start_matches('.')
            .trim_end_matches(['.', ' '])
            .to_owned()
    };
    let mut stem = clean(last);
    if stem.is_empty() {
        stem = clean(fallback);
    }
    if stem.is_empty() {
        "torrent".clone_into(&mut stem);
    }
    let mut end = stem.len().min(200);
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    stem.truncate(end);
    format!("{stem}.torrent")
}

/// Safe against concurrent writers: a free name is claimed atomically, never replacing a file.
pub(crate) fn write_new(dir: &Path, file_name: &str, bytes: &[u8]) -> Result<PathBuf> {
    files::create_private_dir_all(dir)
        .map_err(|e| Error::io(format!("cannot create {}", dir.display()), e))?;
    let stem = file_name.strip_suffix(".torrent").unwrap_or(file_name);
    let tmp = files::write_private_temp(dir, ".torrent.part", bytes)
        .map_err(|e| Error::io(format!("cannot write into {}", dir.display()), e))?;
    let claimed = claim_free_name(dir, stem, &tmp, true);
    // Gone once claimed through a rename; still there after a hard link or a failure.
    let _ = std::fs::remove_file(&tmp);
    claimed
}

fn claim_free_name(dir: &Path, stem: &str, tmp: &Path, hard_links: bool) -> Result<PathBuf> {
    for n in 1..1000 {
        let name = if n == 1 {
            format!("{stem}.torrent")
        } else {
            format!("{stem} ({n}).torrent")
        };
        let path = dir.join(&name);
        match claim(tmp, &path, hard_links) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(Error::io(format!("cannot write {}", path.display()), e)),
        }
    }
    Err(Error::Conflict(format!("too many files named {stem}")))
}

/// A hard link never replaces a file; without them, an exclusive placeholder is renamed over.
fn claim(tmp: &Path, path: &Path, hard_links: bool) -> std::io::Result<()> {
    if hard_links {
        match std::fs::hard_link(tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(e),
            Err(e) => {
                tracing::debug!(error = %e, "hard links unavailable; claiming the name by creating it");
            }
        }
    }
    drop(files::create_private_file(path)?);
    std::fs::rename(tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(path);
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DirChange {
    Torrents,
    Clients,
    Config,
}

/// Matched as given and canonical: `FSEvents` reports canonical paths (`/var` → `/private/var`).
#[derive(Debug)]
struct WatchedPath {
    given: PathBuf,
    canonical: Option<PathBuf>,
}

impl WatchedPath {
    fn new(path: &Path) -> Self {
        Self {
            given: path.to_path_buf(),
            canonical: std::fs::canonicalize(path).ok().filter(|c| c != path),
        }
    }

    fn is(&self, path: &Path) -> bool {
        path == self.given || self.canonical.as_deref() == Some(path)
    }
}

#[derive(Debug)]
struct WatchTargets {
    torrents: WatchedPath,
    clients: WatchedPath,
    root: WatchedPath,
}

impl WatchTargets {
    fn new(data_dir: &DataDir) -> Self {
        Self {
            torrents: WatchedPath::new(&data_dir.torrents_dir()),
            clients: WatchedPath::new(&data_dir.clients_dir()),
            root: WatchedPath::new(data_dir.root()),
        }
    }

    fn classify(&self, path: &Path) -> Option<DirChange> {
        let parent = path.parent();
        let within = |dir: &WatchedPath| dir.is(path) || parent.is_some_and(|p| dir.is(p));
        if within(&self.torrents) {
            Some(DirChange::Torrents)
        } else if within(&self.clients) {
            Some(DirChange::Clients)
        } else if parent.is_some_and(|p| self.root.is(p))
            && path.file_name() == Some(OsStr::new(CONFIG_FILE))
        {
            Some(DirChange::Config)
        } else {
            None
        }
    }
}

pub(crate) struct Watcher {
    _inner: notify::RecommendedWatcher,
}

impl std::fmt::Debug for Watcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Watcher")
    }
}

impl Watcher {
    /// May send a change several times; the receiver coalesces them.
    pub(crate) fn start(
        data_dir: &DataDir,
        tx: mpsc::UnboundedSender<DirChange>,
    ) -> notify::Result<Self> {
        use notify::Watcher as _;
        let targets = WatchTargets::new(data_dir);
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                let event = match event {
                    Ok(event) if matches!(event.kind, notify::EventKind::Access(_)) => return,
                    Ok(event) if !event.paths.is_empty() => event,
                    // Errors and pathless events: reload everything, cheap and self-correcting.
                    _ => {
                        for change in [DirChange::Torrents, DirChange::Clients, DirChange::Config] {
                            let _ = tx.send(change);
                        }
                        return;
                    }
                };
                for change in event.paths.iter().filter_map(|path| targets.classify(path)) {
                    let _ = tx.send(change);
                }
            })?;
        watcher.watch(
            &data_dir.torrents_dir(),
            notify::RecursiveMode::NonRecursive,
        )?;
        let clients_dir = data_dir.clients_dir();
        if clients_dir.is_dir() {
            watcher.watch(&clients_dir, notify::RecursiveMode::NonRecursive)?;
        }
        // Not `config.json` itself: editors and `Config::save` replace it by renaming.
        if data_dir.root().is_dir() {
            watcher.watch(data_dir.root(), notify::RecursiveMode::NonRecursive)?;
        }
        Ok(Self { _inner: watcher })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metainfo::testing::torrent_bytes;

    #[test]
    fn watch_events_are_classified_under_given_and_canonical_paths() {
        let watched = |given: &str, canonical: &str| WatchedPath {
            given: PathBuf::from(given),
            canonical: Some(PathBuf::from(canonical)),
        };
        let targets = WatchTargets {
            torrents: watched("/var/data/torrents", "/private/var/data/torrents"),
            clients: watched("/var/data/clients", "/private/var/data/clients"),
            root: watched("/var/data", "/private/var/data"),
        };
        let classify = |path: &str| targets.classify(Path::new(path));
        assert_eq!(
            classify("/var/data/torrents/a.torrent"),
            Some(DirChange::Torrents)
        );
        assert_eq!(
            classify("/private/var/data/torrents/a.torrent"),
            Some(DirChange::Torrents)
        );
        assert_eq!(
            classify("/private/var/data/torrents"),
            Some(DirChange::Torrents)
        );
        assert_eq!(
            classify("/private/var/data/clients/x.client"),
            Some(DirChange::Clients)
        );
        assert_eq!(
            classify("/private/var/data/config.json"),
            Some(DirChange::Config)
        );
        assert_eq!(classify("/var/data/config.json"), Some(DirChange::Config));
        assert_eq!(classify("/var/data/state.json"), None);
        assert_eq!(classify("/elsewhere/config.json"), None);
        assert_eq!(classify("/var/data/torrents/archived/a.torrent"), None);
    }

    #[test]
    fn scans_valid_files_and_archives_settled_invalid_ones() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("b.torrent"),
            torrent_bytes("b", 100, &["http://t/announce"]),
        )
        .unwrap();
        std::fs::write(
            root.join("a.TORRENT"),
            torrent_bytes("a", 100, &["http://t/announce"]),
        )
        .unwrap();
        std::fs::write(
            root.join("a-copy.torrent"),
            torrent_bytes("a", 100, &["http://t/announce"]),
        )
        .unwrap();
        std::fs::write(root.join("broken.torrent"), b"d4:infoi1ee").unwrap();
        std::fs::write(root.join("notes.txt"), b"x").unwrap();
        std::fs::write(root.join(".hidden.torrent.part"), b"x").unwrap();

        let (cache, outcome) = scan(root, ScanCache::default(), Duration::from_secs(3600));
        let outcome = outcome.unwrap();
        let names: Vec<_> = outcome
            .torrents
            .iter()
            .map(|t| t.metainfo.name().to_owned())
            .collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(outcome.torrents[0].path, root.join("a-copy.torrent"));
        assert_eq!(outcome.archived_invalid.len(), 0);

        let (cache, outcome) = scan(root, cache, Duration::from_secs(3600));
        assert_eq!(outcome.unwrap().archived_invalid.len(), 0);
        assert!(root.join("broken.torrent").exists());

        let (_, outcome) = scan(root, cache, Duration::ZERO);
        let outcome = outcome.unwrap();
        assert_eq!(outcome.archived_invalid.len(), 1);
        assert_eq!(outcome.archived_invalid[0].0, "broken.torrent");
        assert!(!root.join("broken.torrent").exists());
        assert!(root.join(ARCHIVE_DIR).join("broken.torrent").exists());
    }

    #[cfg(windows)]
    #[test]
    fn unreadable_files_are_not_archived() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("locked.torrent");
        std::fs::write(&path, torrent_bytes("a", 100, &[])).unwrap();
        // No sharing: the file cannot be read meanwhile.
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let (cache, outcome) = scan(dir.path(), ScanCache::default(), Duration::ZERO);
        let outcome = outcome.unwrap();
        assert!(outcome.torrents.is_empty());
        assert_eq!(outcome.archived_invalid.len(), 0);
        assert!(path.exists());
        assert!(list_torrents(dir.path()).unwrap()[0].metainfo.is_err());

        drop(lock);
        let (_, outcome) = scan(dir.path(), cache, Duration::ZERO);
        assert_eq!(outcome.unwrap().torrents.len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn known_torrents_survive_a_moment_unreadable() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.torrent");
        std::fs::write(&path, torrent_bytes("a", 100, &[])).unwrap();
        let (cache, outcome) = scan(dir.path(), ScanCache::default(), Duration::ZERO);
        let before = outcome.unwrap().torrents[0].metainfo.info_hash();

        std::fs::write(&path, torrent_bytes("b", 2000, &[])).unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let (cache, outcome) = scan(dir.path(), cache, Duration::ZERO);
        let outcome = outcome.unwrap();
        assert_eq!(outcome.torrents.len(), 1);
        assert_eq!(outcome.torrents[0].metainfo.info_hash(), before);

        drop(lock);
        let (_, outcome) = scan(dir.path(), cache, Duration::ZERO);
        assert_ne!(outcome.unwrap().torrents[0].metainfo.info_hash(), before);
    }

    #[test]
    fn archive_replaces_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(ARCHIVE_DIR)).unwrap();
        std::fs::write(root.join(ARCHIVE_DIR).join("x.torrent"), b"old").unwrap();
        std::fs::write(root.join("x.torrent"), b"new").unwrap();
        let target = archive(root, &root.join("x.torrent")).unwrap();
        assert_eq!(std::fs::read(target).unwrap(), b"new");
        assert!(matches!(
            archive(root, &root.join("x.torrent")),
            Err(Error::NotFound(_))
        ));
    }

    #[test]
    fn delete_removes_the_file_and_accepts_a_missing_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.torrent");
        std::fs::write(&path, b"x").unwrap();
        delete(&path).unwrap();
        assert!(!path.exists());
        delete(&path).unwrap();
        assert!(!dir.path().join(ARCHIVE_DIR).exists());
    }

    #[test]
    fn writes_unique_names() {
        let dir = tempfile::tempdir().unwrap();
        let a = write_new(dir.path(), "x.torrent", b"1").unwrap();
        let b = write_new(dir.path(), "x.torrent", b"2").unwrap();
        assert_eq!(a.file_name().unwrap(), "x.torrent");
        assert_eq!(b.file_name().unwrap(), "x (2).torrent");
        assert_eq!(std::fs::read(b).unwrap(), b"2");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn concurrent_writers_never_lose_a_file() {
        for hard_links in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().to_path_buf();
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(16));
            let writers: Vec<_> = (0..16_u8)
                .map(|i| {
                    let (root, barrier) = (root.clone(), std::sync::Arc::clone(&barrier));
                    std::thread::spawn(move || {
                        let content = vec![i; 100 + usize::from(i)];
                        let tmp =
                            files::write_private_temp(&root, ".torrent.part", &content).unwrap();
                        barrier.wait();
                        let path = claim_free_name(&root, "same", &tmp, hard_links).unwrap();
                        let _ = std::fs::remove_file(&tmp);
                        (path, content)
                    })
                })
                .collect();
            let written: Vec<(PathBuf, Vec<u8>)> =
                writers.into_iter().map(|w| w.join().unwrap()).collect();
            let mut paths: Vec<&PathBuf> = written.iter().map(|(p, _)| p).collect();
            paths.sort();
            paths.dedup();
            assert_eq!(paths.len(), 16, "every writer got its own file");
            for (path, content) in &written {
                assert_eq!(&std::fs::read(path).unwrap(), content, "{}", path.display());
            }
            assert_eq!(
                std::fs::read_dir(&root).unwrap().count(),
                16,
                "no temporary file left"
            );
        }
    }

    #[test]
    fn existing_files_are_never_replaced() {
        for hard_links in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("x.torrent"), b"theirs").unwrap();
            let tmp = files::write_private_temp(dir.path(), ".part", b"ours").unwrap();
            let path = claim_free_name(dir.path(), "x", &tmp, hard_links).unwrap();
            assert_eq!(path.file_name().unwrap(), "x (2).torrent");
            assert_eq!(
                std::fs::read(dir.path().join("x.torrent")).unwrap(),
                b"theirs"
            );
            assert_eq!(std::fs::read(path).unwrap(), b"ours");
        }
    }

    #[test]
    fn sanitizes_file_names() {
        assert_eq!(sanitize_file_name("ubuntu.torrent", "x"), "ubuntu.torrent");
        assert_eq!(
            sanitize_file_name("../../etc/passwd", "x"),
            "passwd.torrent"
        );
        assert_eq!(sanitize_file_name("C:\\a\\b:c?.TORRENT", "x"), "bc.torrent");
        assert_eq!(sanitize_file_name("...", "My: Name"), "My Name.torrent");
        assert_eq!(sanitize_file_name("", ""), "torrent.torrent");
        assert_eq!(
            sanitize_file_name(".torrent", "fallback"),
            "fallback.torrent"
        );
        assert!(sanitize_file_name(&"é".repeat(300), "x").len() <= 210);
    }

    #[test]
    fn lists_torrents_offline() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ok.torrent"), torrent_bytes("ok", 5, &[])).unwrap();
        std::fs::write(dir.path().join("bad.torrent"), b"nope").unwrap();
        let list = list_torrents(dir.path()).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].metainfo.is_err());
        assert_eq!(list[1].metainfo.as_ref().unwrap().name(), "ok");
        assert!(
            list_torrents(&dir.path().join("missing"))
                .unwrap()
                .is_empty()
        );
    }
}
