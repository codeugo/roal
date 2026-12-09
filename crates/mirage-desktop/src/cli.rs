//! Launch arguments.
//!
//! The desktop app is started by the user, by the OS (file association, "Open with", launch at
//! login) or by a second launch that the single-instance plugin forwards to the running
//! instance. All of them go through [`LaunchArgs::parse`]:
//!
//! ```text
//! mirage-desktop [--data-dir <dir>] [--quit] [--] [<file.torrent> | file:///…/x.torrent]...
//! ```
//!
//! - `--data-dir <dir>` (or `--data-dir=<dir>`): data directory, overrides `MIRAGE_DATA_DIR`.
//!   Only honoured by the first instance.
//! - `--quit`: asks the running instance to quit gracefully (no-op when none is running).
//! - Positional arguments ending in `.torrent` (case-insensitive) are added to the library.
//!   Other unknown flags are ignored: launchers add their own (macOS `-psn_…`, for instance).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Environment variable naming the data directory (overridden by `--data-dir`).
pub(crate) const DATA_DIR_ENV: &str = "MIRAGE_DATA_DIR";

/// Parsed launch arguments (program name excluded).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct LaunchArgs {
    /// `--data-dir`, made absolute against the launch directory.
    pub(crate) data_dir: Option<PathBuf>,
    /// `--quit`.
    pub(crate) quit: bool,
    /// `.torrent` files to add, absolute.
    pub(crate) torrents: Vec<PathBuf>,
}

impl LaunchArgs {
    /// Parses the arguments of this process.
    pub(crate) fn from_env() -> Self {
        let cwd = std::env::current_dir().unwrap_or_default();
        Self::parse(std::env::args_os().skip(1), &cwd)
    }

    /// Parses `args` (without the program name); relative paths are resolved against `cwd`.
    pub(crate) fn parse<I, S>(args: I, cwd: &Path) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        let mut parsed = Self::default();
        let mut args = args.into_iter().map(Into::into);
        let mut options_done = false;
        while let Some(arg) = args.next() {
            let text = arg.to_string_lossy();
            if !options_done && text.starts_with('-') {
                match text.as_ref() {
                    "--" => options_done = true,
                    "--quit" => parsed.quit = true,
                    "--data-dir" => {
                        if let Some(dir) = args.next().filter(|d| !d.is_empty()) {
                            parsed.data_dir = Some(absolute(Path::new(&dir), cwd));
                        }
                    }
                    other => {
                        if let Some(dir) = other.strip_prefix("--data-dir=") {
                            if !dir.is_empty() {
                                parsed.data_dir = Some(absolute(Path::new(dir), cwd));
                            }
                        } else {
                            tracing::debug!(argument = other, "ignoring unknown launch flag");
                        }
                    }
                }
                continue;
            }
            if let Some(path) = torrent_path(&arg, cwd) {
                parsed.torrents.push(path);
            } else {
                tracing::debug!(argument = %text, "ignoring non-torrent launch argument");
            }
        }
        parsed
    }
}

/// Picks the data directory: `--data-dir`, then `MIRAGE_DATA_DIR` (made absolute against
/// `cwd`; ignored when empty), then `default` (the platform's app-data location).
pub(crate) fn resolve_data_dir<E>(
    from_args: Option<PathBuf>,
    from_env: Option<OsString>,
    cwd: &Path,
    default: impl FnOnce() -> Result<PathBuf, E>,
) -> Result<PathBuf, E> {
    if let Some(dir) = from_args {
        return Ok(dir);
    }
    match from_env.filter(|value| !value.is_empty()) {
        Some(dir) => Ok(absolute(Path::new(&dir), cwd)),
        None => default(),
    }
}

/// A `.torrent` path or `file://` URL as an absolute path; `None` for anything else.
pub(crate) fn torrent_path(arg: &OsStr, cwd: &Path) -> Option<PathBuf> {
    let text = arg.to_string_lossy();
    let path = if text.starts_with("file://") {
        tauri::Url::parse(&text).ok()?.to_file_path().ok()?
    } else {
        absolute(Path::new(arg), cwd)
    };
    is_torrent_file_name(&path).then_some(path)
}

/// Whether the file name ends in `.torrent` (case-insensitive).
pub(crate) fn is_torrent_file_name(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("torrent"))
}

fn absolute(path: &Path, cwd: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cwd() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\Users\me\Downloads")
        } else {
            PathBuf::from("/home/me/Downloads")
        }
    }

    fn parse(args: &[&str]) -> LaunchArgs {
        LaunchArgs::parse(args.iter().copied(), &cwd())
    }

    #[test]
    fn no_arguments() {
        assert_eq!(parse(&[]), LaunchArgs::default());
    }

    #[test]
    fn torrent_paths_are_kept_and_made_absolute() {
        let absolute = cwd().join("b.TORRENT");
        let absolute = absolute.to_str().unwrap();
        let args = parse(&["a.torrent", absolute, "notes.txt", "folder"]);
        assert_eq!(
            args.torrents,
            vec![cwd().join("a.torrent"), cwd().join("b.TORRENT")]
        );
        assert!(!args.quit);
        assert_eq!(args.data_dir, None);
    }

    #[test]
    fn file_urls_are_converted() {
        let url = if cfg!(windows) {
            "file:///C:/Users/me/My%20Files/x.torrent"
        } else {
            "file:///home/me/My%20Files/x.torrent"
        };
        let expected = if cfg!(windows) {
            PathBuf::from(r"C:\Users\me\My Files\x.torrent")
        } else {
            PathBuf::from("/home/me/My Files/x.torrent")
        };
        assert_eq!(parse(&[url]).torrents, vec![expected]);
        assert_eq!(
            parse(&["file:///tmp/readme.md"]).torrents,
            Vec::<PathBuf>::new()
        );
        assert_eq!(parse(&["file://not a url"]).torrents, Vec::<PathBuf>::new());
    }

    #[test]
    fn flags() {
        let args = parse(&["--quit", "-psn_0_12345", "--unknown", "x.torrent"]);
        assert!(args.quit);
        assert_eq!(args.torrents, vec![cwd().join("x.torrent")]);

        assert_eq!(
            parse(&["--data-dir", "conf"]).data_dir,
            Some(cwd().join("conf"))
        );
        assert_eq!(
            parse(&["--data-dir=conf"]).data_dir,
            Some(cwd().join("conf"))
        );
        assert_eq!(parse(&["--data-dir"]).data_dir, None);
        assert_eq!(parse(&["--data-dir="]).data_dir, None);
    }

    #[test]
    fn double_dash_ends_options() {
        let args = parse(&["--", "--quit.torrent", "--quit"]);
        assert!(!args.quit);
        assert_eq!(args.torrents, vec![cwd().join("--quit.torrent")]);
    }

    #[test]
    fn data_dir_precedence() {
        let default = || Ok::<_, ()>(PathBuf::from("default"));
        let arg = Some(cwd().join("arg"));
        let env = Some(OsString::from("env"));
        assert_eq!(
            resolve_data_dir(arg.clone(), env.clone(), &cwd(), default),
            Ok(cwd().join("arg"))
        );
        assert_eq!(
            resolve_data_dir(None, env, &cwd(), default),
            Ok(cwd().join("env"))
        );
        assert_eq!(
            resolve_data_dir(None, Some(OsString::new()), &cwd(), default),
            Ok(PathBuf::from("default"))
        );
        assert_eq!(
            resolve_data_dir(None, None, &cwd(), default),
            Ok(PathBuf::from("default"))
        );
        assert_eq!(
            resolve_data_dir(None, None, &cwd(), || Err("boom")),
            Err("boom")
        );
    }
}
