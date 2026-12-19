//! Reading `.torrent` files by path. Paths can come from other programs, so only small regular
//! `.torrent` files on a local drive are read: no general file reader, no NTLM leak.

use std::fmt;
use std::path::Path;

use roal_core::MAX_TORRENT_FILE_SIZE;

use crate::cli::is_torrent_file_name;
use crate::i18n::Strings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReadError {
    NotTorrent,
    /// A network or device path (Windows), or a relative path.
    NetworkPath,
    NotFound,
    NotAFile,
    TooLarge,
    Io(String),
}

impl ReadError {
    pub(crate) fn message(&self, s: &Strings) -> String {
        match self {
            Self::NotTorrent => s.err_not_torrent.to_owned(),
            Self::NetworkPath => s.err_network_path.to_owned(),
            Self::NotFound => s.err_not_found.to_owned(),
            Self::NotAFile => s.err_not_a_file.to_owned(),
            Self::TooLarge => s.err_too_large.to_owned(),
            Self::Io(error) => format!("{}: {error}", s.err_read),
        }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message(crate::i18n::strings(crate::i18n::Lang::En)))
    }
}

/// The file name and the content.
pub(crate) async fn read_torrent_file(path: &Path) -> Result<(String, Vec<u8>), ReadError> {
    if !is_torrent_file_name(path) {
        return Err(ReadError::NotTorrent);
    }
    if is_network_path(path) {
        return Err(ReadError::NetworkPath);
    }
    let metadata = tokio::fs::metadata(path)
        .await
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => ReadError::NotFound,
            _ => ReadError::Io(error.to_string()),
        })?;
    if !metadata.is_file() {
        return Err(ReadError::NotAFile);
    }
    let limit = u64::try_from(MAX_TORRENT_FILE_SIZE).unwrap_or(u64::MAX);
    if metadata.len() > limit {
        return Err(ReadError::TooLarge);
    }
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|error| ReadError::Io(error.to_string()))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok((name, bytes))
}

/// Anything but an absolute drive path: opening a network path on Windows sends NTLM credentials.
fn is_network_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let on_a_drive = matches!(
            path.components().next(),
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        );
        !(on_a_drive && path.is_absolute())
    }
    #[cfg(not(windows))]
    {
        // On Unix, opening a path never connects anywhere by itself.
        !path.is_absolute()
    }
}

pub(crate) fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_non_torrent_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.txt");
        std::fs::write(&path, "x").unwrap();
        assert_eq!(read_torrent_file(&path).await, Err(ReadError::NotTorrent));
    }

    #[tokio::test]
    async fn rejects_network_and_relative_paths() {
        #[cfg(windows)]
        let refused = [
            r"\\attacker.example\share\x.torrent",
            r"\\?\UNC\attacker.example\share\x.torrent",
            r"\\.\pipe\x.torrent",
            r"\\?\GLOBALROOT\Device\x.torrent",
            r"\x.torrent",
            r"C:x.torrent",
            "x.torrent",
        ];
        #[cfg(not(windows))]
        let refused = ["x.torrent", "../x.torrent"];
        for path in refused {
            assert_eq!(
                read_torrent_file(Path::new(path)).await,
                Err(ReadError::NetworkPath),
                "{path}"
            );
        }
        assert!(!is_network_path(&std::env::temp_dir().join("x.torrent")));
        #[cfg(windows)]
        assert!(!is_network_path(Path::new(r"\\?\C:\x.torrent")));
    }

    #[tokio::test]
    async fn missing_files_are_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let error = read_torrent_file(&dir.path().join("gone.torrent")).await;
        assert_eq!(error, Err(ReadError::NotFound));
    }

    #[tokio::test]
    async fn rejects_directories() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("folder.torrent");
        std::fs::create_dir(&path).unwrap();
        assert_eq!(read_torrent_file(&path).await, Err(ReadError::NotAFile));
    }

    #[tokio::test]
    async fn rejects_huge_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge.torrent");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(u64::try_from(MAX_TORRENT_FILE_SIZE).unwrap() + 1)
            .unwrap();
        assert_eq!(read_torrent_file(&path).await, Err(ReadError::TooLarge));
    }

    #[tokio::test]
    async fn reads_torrent_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Ubuntu.Torrent");
        std::fs::write(&path, b"d4:infod4:name1:aee").unwrap();
        let (name, bytes) = read_torrent_file(&path).await.unwrap();
        assert_eq!(name, "Ubuntu.Torrent");
        assert_eq!(bytes, b"d4:infod4:name1:aee");
    }

    #[test]
    fn messages_are_localised() {
        let fr = crate::i18n::strings(crate::i18n::Lang::Fr);
        assert!(ReadError::NotFound.message(fr).contains("n’existe pas"));
        assert!(
            ReadError::Io("denied".into())
                .message(fr)
                .ends_with(": denied")
        );
        assert_eq!(display_name(Path::new("dir/a.torrent")), "a.torrent");
    }
}
