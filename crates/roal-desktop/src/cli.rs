//! Launch arguments.
//!
//! The desktop app is started by the user, by the OS (file association, "Open with", launch at
//! login) or by a second launch that forwards its arguments to the running instance (see
//! [`crate::instance`]). All of them go through [`LaunchArgs::parse`]:
//!
//! ```text
//! roal-desktop [--data-dir <dir>] [--quit] [--] [<file.torrent> | file:///…/x.torrent]...
//! roal-desktop --help | --version
//! ```
//!
//! - `--help` (`-h`) and `--version` (`-V`): print the usage or the version and exit, without
//!   starting the app or reaching a running instance.
//! - `--data-dir <dir>` (or `--data-dir=<dir>`): data directory, overrides `ROAL_DATA_DIR`
//!   and the default location shared with the CLI (the `data` folder of a portable copy). Only
//!   honoured by the first instance.
//! - `--quit`: asks the running instance to quit gracefully (no-op when none is running).
//! - Positional arguments ending in `.torrent` (case-insensitive) are added to the library.
//!   Other unknown flags are ignored: launchers add their own (macOS `-psn_…`, for instance).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// What `--help` prints.
const USAGE: &str = "\
Usage: roal-desktop [--data-dir <dir>] [--quit] [--] [<file.torrent>]...

  --data-dir <dir>  Data directory (overrides ROAL_DATA_DIR and the default location)
  --quit            Ask the running instance to quit
  -h, --help        Print this help
  -V, --version     Print the version

.torrent files and file:// URLs are added to the library of the running instance.";

/// A text printed instead of starting the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    /// `--help`.
    Help,
    /// `--version`.
    Version,
}

impl Answer {
    /// The text to print.
    pub(crate) fn text(self) -> String {
        match self {
            Self::Help => USAGE.to_owned(),
            Self::Version => format!("roal-desktop {}", env!("CARGO_PKG_VERSION")),
        }
    }
}

/// Parsed launch arguments (program name excluded).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct LaunchArgs {
    /// `--help` or `--version` (the first one given).
    pub(crate) answer: Option<Answer>,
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
                    "--help" | "-h" => parsed.answer = parsed.answer.or(Some(Answer::Help)),
                    "--version" | "-V" => {
                        parsed.answer = parsed.answer.or(Some(Answer::Version));
                    }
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

/// Picks the data directory: `--data-dir`, else `default` — in production
/// [`roal_core::DataDir::default_location`] (`ROAL_DATA_DIR`, else the `data` folder of a
/// portable copy, else the platform location; the `roal` CLI follows the same rule, so both
/// front-ends share one library).
pub(crate) fn resolve_data_dir(
    from_args: Option<PathBuf>,
    default: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    from_args.or_else(default)
}

/// A `.torrent` path or `file://` URL as an absolute path; `None` for anything else.
pub(crate) fn torrent_path(arg: &OsStr, cwd: &Path) -> Option<PathBuf> {
    let text = arg.to_string_lossy();
    let path = if text.starts_with("file://") {
        url::Url::parse(&text).ok()?.to_file_path().ok()?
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

/// Arguments of the launch-at-login entry: `--data-dir <dir>` when this instance does not use
/// `builtin_default`, the data directory it picks by itself (because of `--data-dir` or
/// `ROAL_DATA_DIR`), so that the app started at login seeds the same library.
pub(crate) fn autostart_args(data_dir: &Path, builtin_default: Option<&Path>) -> Vec<String> {
    if Some(data_dir) == builtin_default {
        Vec::new()
    } else {
        vec![
            "--data-dir".to_owned(),
            data_dir.to_string_lossy().into_owned(),
        ]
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
    fn help_and_version_are_answered() {
        assert_eq!(parse(&["--help"]).answer, Some(Answer::Help));
        assert_eq!(parse(&["-h", "x.torrent"]).answer, Some(Answer::Help));
        assert_eq!(parse(&["--version"]).answer, Some(Answer::Version));
        assert_eq!(parse(&["-V", "--help"]).answer, Some(Answer::Version));
        assert_eq!(parse(&["--", "--help"]).answer, None);
        assert!(Answer::Help.text().starts_with("Usage: roal-desktop"));
        assert_eq!(
            Answer::Version.text(),
            concat!("roal-desktop ", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn double_dash_ends_options() {
        let args = parse(&["--", "--quit.torrent", "--quit"]);
        assert!(!args.quit);
        assert_eq!(args.torrents, vec![cwd().join("--quit.torrent")]);
    }

    #[test]
    fn data_dir_precedence() {
        let default = || Some(PathBuf::from("default"));
        assert_eq!(
            resolve_data_dir(Some(cwd().join("arg")), default),
            Some(cwd().join("arg"))
        );
        assert_eq!(
            resolve_data_dir(None, default),
            Some(PathBuf::from("default"))
        );
        assert_eq!(resolve_data_dir(None, || None), None);
    }

    /// Regression: the launch-at-login entry dropped `--data-dir`, so the app started at login
    /// seeded another (the default) library.
    #[test]
    fn autostart_keeps_a_custom_data_dir() {
        let default = Path::new("/home/me/.config/roal");
        let none: [&str; 0] = [];
        assert_eq!(autostart_args(default, Some(default)), none);
        assert_eq!(
            autostart_args(Path::new("/srv/joal conf"), Some(default)),
            ["--data-dir", "/srv/joal conf"]
        );
        assert_eq!(
            autostart_args(Path::new("/srv/conf"), None),
            ["--data-dir", "/srv/conf"]
        );
    }
}
