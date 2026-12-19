//! Command-line definitions (clap derive).

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand, ValueEnum};
use roal_server::{AllowedHost, SecretToken};

use crate::error::Failure;

/// Default address of `roal serve` / `roal run --web`.
pub(crate) const DEFAULT_WEB_PORT: u16 = 8080;

/// Heading of the options accepted by every command.
const GLOBAL: &str = "Global options";

const AFTER_HELP: &str = "\
Data directory:
  Defaults to the platform configuration directory (~/.config/roal, %APPDATA%\\roal,
  ~/Library/Application Support/roal), the same as the desktop app's. A portable copy (a file
  named portable.txt next to the executable) uses the `data` folder beside it instead.
  It is JOAL-compatible: `--data-dir /path/to/joal-conf` uses an existing JOAL setup as is.

Management commands (status, start, stop, torrents, config) talk to the instance running on the
data directory when there is one (found through <data-dir>/instance.json), and otherwise work on
the data directory directly. `--url` and `--token` (or `--token-file`) control a remote instance
instead; ROAL_URL, ROAL_TOKEN and ROAL_TOKEN_FILE set them from the environment.
While the desktop app runs on the data directory, `status`, `start`, `stop` and
`torrents pause|resume|log` are not available (it has no control endpoint); `torrents add|remove`
and `config` changes are picked up by it live.

Exit status:
  0  success
  1  failure
  2  invalid usage or input (bad arguments, invalid configuration or torrent, unknown name)
  3  no running instance, or it cannot be reached
  4  another instance is already running on this data directory";

/// ROAL: reports simulated upload to BitTorrent trackers.
///
/// Emulates real BitTorrent clients towards trackers and reports a believable upload, without
/// transferring any data. Run it headless, with its web UI, or control a running instance.
#[derive(Debug, Parser)]
#[command(name = "roal", bin_name = "roal", version, after_long_help = AFTER_HELP, propagate_version = true)]
pub(crate) struct Cli {
    /// Data directory [default: platform configuration directory]
    #[arg(long, global = true, env = "ROAL_DATA_DIR", value_name = "DIR", help_heading = GLOBAL)]
    pub(crate) data_dir: Option<PathBuf>,

    /// More logs: -v for debug, -vv for trace (`ROAL_LOG` overrides)
    #[arg(short, long, global = true, action = clap::ArgAction::Count, conflicts_with = "quiet", help_heading = GLOBAL)]
    pub(crate) verbose: u8,

    /// Only log errors
    #[arg(short, long, global = true, help_heading = GLOBAL)]
    pub(crate) quiet: bool,

    /// Log format
    #[arg(long, global = true, value_enum, default_value_t, env = "ROAL_LOG_FORMAT", help_heading = GLOBAL)]
    pub(crate) log_format: LogFormat,

    /// When to use colors (`NO_COLOR` is honoured in `auto` mode)
    #[arg(long, global = true, value_enum, default_value_t, value_name = "WHEN", help_heading = GLOBAL)]
    pub(crate) color: ColorMode,

    #[command(subcommand)]
    pub(crate) command: Command,
}

/// Log output format.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum LogFormat {
    // Human-readable lines.
    #[default]
    Text,
    // One JSON object per line.
    Json,
}

/// Color policy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum ColorMode {
    // Colors when writing to a terminal.
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Create the data directory (default config.json, torrents/ and clients/ folders)
    ///
    /// Idempotent: an existing configuration is left untouched.
    Init,

    /// Run the engine in the foreground until Ctrl-C / SIGTERM
    ///
    /// Seeding starts right away (unless --paused). On exit, `stopped` announces are sent to the
    /// trackers. A local control endpoint (API only, loopback, random port and token) lets the
    /// other commands manage the instance; --web serves the web UI as well.
    Run(RunArgs),

    /// Run with the web UI (alias of `run --web`)
    Serve(ServeArgs),

    /// Show the state of the running instance
    Status(StatusArgs),

    /// Start (resume) seeding on the running instance
    Start(ConnectArgs),

    /// Stop (pause) seeding on the running instance; `stopped` announces are sent
    Stop(ConnectArgs),

    /// List, add, remove, pause or resume torrents; show their announce log
    #[command(subcommand)]
    Torrents(TorrentsCommand),

    /// Show or change the configuration
    #[command(subcommand)]
    Config(ConfigCommand),

    /// Emulated client profiles (bundled and user-provided)
    #[command(subcommand)]
    Clients(ClientsCommand),

    /// Print a shell completion script
    ///
    /// Example: `roal completions bash > /etc/bash_completion.d/roal`
    Completions {
        /// Target shell
        shell: clap_complete::Shell,
    },
}

/// Options of the embedded HTTP server.
#[derive(Debug, Clone, Args)]
#[command(next_help_heading = "Server options")]
pub(crate) struct ServeArgs {
    /// Do not start seeding at startup (start it later from the UI or with `roal start`)
    #[arg(long)]
    pub(crate) paused: bool,

    /// Address to listen on [default: 127.0.0.1:8080 with the UI, 127.0.0.1:<random> otherwise]
    #[arg(long, value_name = "ADDR[:PORT]", value_parser = parse_bind)]
    pub(crate) bind: Option<SocketAddr>,

    /// API token [default: a random 256-bit token, generated once and kept in the data directory]
    ///
    /// Visible to other local users in the process list: prefer `ROAL_TOKEN` or --token-file.
    #[arg(long, env = "ROAL_TOKEN", hide_env_values = true, value_name = "TOKEN")]
    pub(crate) token: Option<SecretToken>,

    /// Read the API token from this file (surrounding whitespace ignored); excludes --token and
    /// `ROAL_TOKEN`
    #[arg(
        long,
        env = "ROAL_TOKEN_FILE",
        value_name = "PATH",
        conflicts_with = "token"
    )]
    pub(crate) token_file: Option<PathBuf>,

    /// Also answer to this host name (repeatable; `name` or `name:port`; comma-separated in the
    /// environment variable)
    ///
    /// Requests naming any other host get a bare 404, which defeats DNS rebinding. `localhost`
    /// and IP addresses are always accepted. Without this option, only those are accepted when
    /// listening on a loopback address, and any host otherwise.
    #[arg(
        long = "allowed-host",
        env = "ROAL_ALLOWED_HOSTS",
        value_delimiter = ',',
        value_name = "HOST"
    )]
    pub(crate) allowed_hosts: Vec<AllowedHost>,

    /// Allow the UI to be embedded in frames (e.g. dashboards); denied by default
    #[arg(long)]
    pub(crate) allow_iframe: bool,

    /// Port announced to trackers, and of the UDP tracker socket [default: the port of the
    /// previous run (state.json), else a random one]
    #[arg(
        long,
        env = "ROAL_PEER_PORT",
        value_name = "PORT",
        help_heading = "Engine options",
        value_parser = clap::value_parser!(u16).range(1..)
    )]
    pub(crate) peer_port: Option<u16>,
}

#[derive(Debug, Clone, Args)]
pub(crate) struct RunArgs {
    /// Serve the web UI too (on 127.0.0.1:8080 unless --bind is given)
    #[arg(long)]
    pub(crate) web: bool,

    /// Do not start the control endpoint (the instance then cannot be managed)
    #[arg(long, conflicts_with_all = ["web", "bind", "allow_iframe", "allowed_hosts"])]
    pub(crate) no_control: bool,

    #[command(flatten)]
    pub(crate) serve: ServeArgs,
}

/// How to reach a running instance.
#[derive(Debug, Clone, Default, Args)]
pub(crate) struct ConnectArgs {
    /// Control the instance at this URL instead of the local one (e.g. `https://seedbox.example.org/`)
    #[arg(long, env = "ROAL_URL", value_name = "URL")]
    pub(crate) url: Option<String>,

    /// API token of the instance given by --url
    ///
    /// Checked only with --url: a `ROAL_TOKEN` meant for something else must not break the
    /// commands that work on the local data directory.
    #[arg(long, env = "ROAL_TOKEN", hide_env_values = true, value_name = "TOKEN")]
    pub(crate) token: Option<String>,

    /// Read the token of the instance given by --url from this file; excludes --token and
    /// `ROAL_TOKEN`
    #[arg(
        long,
        env = "ROAL_TOKEN_FILE",
        value_name = "PATH",
        conflicts_with = "token"
    )]
    pub(crate) token_file: Option<PathBuf>,
}

/// Largest token file read (a token is at most a few hundred bytes).
const MAX_TOKEN_FILE: u64 = 64 * 1024;

/// The token given by `--token` (or `ROAL_TOKEN`), else the one read from `--token-file`, if
/// any; an unreadable file or an invalid token in it is a usage error.
pub(crate) fn resolve_token(
    token: Option<&SecretToken>,
    file: Option<&Path>,
) -> Result<Option<SecretToken>, Failure> {
    if let Some(token) = token {
        return Ok(Some(token.clone()));
    }
    let Some(path) = file else {
        return Ok(None);
    };
    let text = read_token_file(path).map_err(|error| Failure::usage(format!("{error:#}")))?;
    SecretToken::new(&text)
        .map(Some)
        .map_err(|error| Failure::usage(format!("invalid token in {}: {error}", path.display())))
}

/// Reads a token file: its content without surrounding whitespace.
pub(crate) fn read_token_file(path: &Path) -> anyhow::Result<String> {
    use anyhow::Context as _;
    use std::io::Read as _;

    let file = std::fs::File::open(path)
        .with_context(|| format!("cannot read the token file {}", path.display()))?;
    let mut text = String::new();
    file.take(MAX_TOKEN_FILE + 1)
        .read_to_string(&mut text)
        .with_context(|| format!("cannot read the token file {}", path.display()))?;
    if text.len() as u64 > MAX_TOKEN_FILE {
        anyhow::bail!("the token file {} is too large", path.display());
    }
    let token = text.trim();
    if token.is_empty() {
        anyhow::bail!("the token file {} is empty", path.display());
    }
    Ok(token.to_owned())
}

#[derive(Debug, Clone, Args)]
pub(crate) struct StatusArgs {
    /// Print the full state as JSON (with --watch: every event as one JSON line)
    #[arg(long)]
    pub(crate) json: bool,

    /// Keep running and refresh on every change
    #[arg(short, long)]
    pub(crate) watch: bool,

    #[command(flatten)]
    pub(crate) connect: ConnectArgs,
}

#[derive(Debug, Subcommand)]
pub(crate) enum TorrentsCommand {
    /// List the torrents
    #[command(visible_alias = "ls")]
    List {
        /// Print JSON
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        connect: ConnectArgs,
    },
    /// Add .torrent files
    Add {
        /// Files to add
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
        #[command(flatten)]
        connect: ConnectArgs,
    },
    /// Remove torrents (their .torrent files are deleted)
    #[command(visible_alias = "rm")]
    Remove {
        /// Info hash, or a unique prefix of a name or info hash
        #[arg(required = true, value_name = "TORRENT")]
        torrents: Vec<String>,
        #[command(flatten)]
        connect: ConnectArgs,
    },
    /// Pause torrents: they leave their swarms and are not seeded until resumed
    ///
    /// A seeding torrent sends its `stopped` announce and gives its slot to another one. Pauses
    /// last across restarts (kept in <data-dir>/state.json). Without a running instance, the
    /// pause applies when the next one starts; while the desktop app runs on the data directory,
    /// pause torrents from its window.
    Pause {
        /// Info hash, or a unique prefix of a name or info hash
        #[arg(required = true, value_name = "TORRENT")]
        torrents: Vec<String>,
        #[command(flatten)]
        connect: ConnectArgs,
    },
    /// Resume paused torrents
    ///
    /// A resumed torrent seeds again as soon as a slot is free. Same rules as `pause` without a
    /// running instance.
    Resume {
        /// Info hash, or a unique prefix of a name or info hash
        #[arg(required = true, value_name = "TORRENT")]
        torrents: Vec<String>,
        #[command(flatten)]
        connect: ConnectArgs,
    },
    /// Show the last announces of a torrent, newest first
    ///
    /// The running instance keeps the last 50 announces of each torrent, in memory only: when it
    /// was sent, the event, the tracker (scheme, host and port: never the path or query, where
    /// private trackers put the passkey), its answer or the error, the upload reported and the
    /// round trip.
    Log {
        /// Info hash, or a unique prefix of a name or info hash
        #[arg(value_name = "TORRENT")]
        torrent: String,
        /// Print JSON
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        connect: ConnectArgs,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum ConfigCommand {
    /// Show the configuration
    Show {
        /// Print JSON
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        connect: ConnectArgs,
    },
    /// Print one value
    Get {
        /// Key (e.g. maxUploadRate, max-upload-rate)
        key: String,
        #[command(flatten)]
        connect: ConnectArgs,
    },
    /// Change values (validated as a whole, then applied live when an instance runs)
    ///
    /// Example: `roal config set min-upload-rate=50 max-upload-rate=200 proxy=none`
    Set {
        /// Assignments
        #[arg(required = true, value_name = "KEY=VALUE")]
        assignments: Vec<String>,
        #[command(flatten)]
        connect: ConnectArgs,
    },
    /// Print the path of config.json
    Path,
}

#[derive(Debug, Subcommand)]
pub(crate) enum ClientsCommand {
    /// List the available client profiles
    #[command(visible_alias = "ls")]
    List {
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Show what a profile sends to trackers
    Show {
        /// Profile file name (the `.client` suffix may be omitted)
        name: String,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Write bundled profiles to a directory, to customise them
    ///
    /// Profiles in <data-dir>/clients override bundled ones of the same name.
    Export {
        /// Profiles to export [default: all bundled profiles]
        #[arg(value_name = "NAME")]
        names: Vec<String>,
        /// Target directory [default: <data-dir>/clients]
        #[arg(long, value_name = "DIR")]
        dir: Option<PathBuf>,
        /// Overwrite existing files
        #[arg(long)]
        force: bool,
    },
}

/// `ADDR:PORT`, or a bare `ADDR` (port 8080).
fn parse_bind(value: &str) -> Result<SocketAddr, String> {
    if let Ok(addr) = value.parse::<SocketAddr>() {
        return Ok(addr);
    }
    let ip = value.trim_start_matches('[').trim_end_matches(']');
    ip.parse::<IpAddr>()
        .map(|ip| SocketAddr::new(ip, DEFAULT_WEB_PORT))
        .map_err(|_| format!("`{value}` is not an address like 127.0.0.1:8080 or [::]:8080"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory as _;

    #[test]
    fn cli_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_bind_addresses() {
        assert_eq!(
            parse_bind("0.0.0.0:9000").unwrap().to_string(),
            "0.0.0.0:9000"
        );
        assert_eq!(parse_bind("0.0.0.0").unwrap().to_string(), "0.0.0.0:8080");
        assert_eq!(parse_bind("[::]").unwrap().to_string(), "[::]:8080");
        assert_eq!(parse_bind("::1").unwrap().to_string(), "[::1]:8080");
        assert!(parse_bind("localhost:80").is_err());
    }

    #[test]
    fn reads_token_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        std::fs::write(&path, "  s3cret-token\r\n").unwrap();
        assert_eq!(read_token_file(&path).unwrap(), "s3cret-token");
        std::fs::write(&path, "\n").unwrap();
        assert!(read_token_file(&path).is_err());
        std::fs::write(&path, vec![b'a'; 70_000]).unwrap();
        assert!(read_token_file(&path).is_err());
        assert!(read_token_file(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn server_options() {
        let cli = Cli::try_parse_from([
            "roal",
            "serve",
            "--allowed-host",
            "roal.lan",
            "--allowed-host",
            "other.lan:8443",
            "--peer-port",
            "51413",
        ])
        .unwrap();
        let Command::Serve(serve) = cli.command else {
            panic!("expected serve");
        };
        assert_eq!(serve.allowed_hosts.len(), 2);
        assert_eq!(serve.peer_port, Some(51413));
        assert!(Cli::try_parse_from(["roal", "serve", "--peer-port", "0"]).is_err());
        assert!(Cli::try_parse_from(["roal", "serve", "--allowed-host", "a b"]).is_err());
        assert!(
            Cli::try_parse_from(["roal", "status", "--token", "x", "--token-file", "f"]).is_err()
        );
        // A token that cannot travel in an HTTP header is refused up front by a server; a
        // management command checks it only when it reaches an instance with it (--url).
        assert!(Cli::try_parse_from(["roal", "serve", "--token", "a\rb"]).is_err());
        assert!(Cli::try_parse_from(["roal", "status", "--token", "a\rb"]).is_ok());
    }
}
