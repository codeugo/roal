<p align="center">
  <img src="assets/banner-readme.png" alt="Mirage: a faithful illusion for your trackers" width="100%">
</p>

<p align="center">
  <a href="https://github.com/codeugo/mirage/actions/workflows/ci.yml"><img src="https://github.com/codeugo/mirage/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/codeugo/mirage/actions/workflows/release.yml"><img src="https://github.com/codeugo/mirage/actions/workflows/release.yml/badge.svg" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
</p>

<p align="center"><b>English</b> · <a href="README.fr.md">Français</a></p>

Mirage emulates real BitTorrent clients towards trackers. It announces your torrents exactly as
qBittorrent, Deluge, Transmission, µTorrent and others do, and reports a believable upload that
follows each swarm, **without ever transferring any data**. It is a ground-up Rust rewrite of
[JOAL](https://github.com/anthonyraymond/joal): one self-contained binary, no JVM, the same
`joal-conf` data directory, and three ways to run it: headless, with a web UI, or as a desktop
app.

> [!IMPORTANT]
> **Disclaimer.** Mirage is not designed to help or encourage you to download illegal material.
> You must respect the law applicable in your country and the rules of the trackers you use. The
> authors cannot be held responsible for illegal activities performed with Mirage.

## Contents

- [Features](#features)
- [Screenshots](#screenshots)
- [Install](#install)
- [Quick start](#quick-start)
- [Data directory](#data-directory)
- [Configuration](#configuration)
- [Command-line reference](#command-line-reference)
- [Exposing the web UI safely](#exposing-the-web-ui-safely)
- [Migrating from JOAL](#migrating-from-joal)
- [Supported clients](#supported-clients)
- [Building from source](#building-from-source)
- [Project layout](#project-layout)
- [License and credits](#license-and-credits)

More documentation: [HTTP and WebSocket API](docs/api.md) · [Architecture](docs/architecture.md) ·
[Changelog](CHANGELOG.md)

## Features

**Compared with JOAL**

- **One self-contained binary.** The engine, the web UI and the 96 bundled client profiles are
  compiled into a single `mirage` executable (statically linked on Linux). No Java runtime, no
  files to unpack.
- **Byte-exact announces.** HTTP requests are written verbatim: the request line, `Host`, then
  exactly the profile's headers, in the profile's order and case. Announce URLs are never
  normalised, so passkeys in the path or query reach the tracker byte for byte.
- **UDP trackers** ([BEP 15](https://www.bittorrent.org/beps/bep_0015.html), with BEP 41 URL
  data) in addition to HTTP and HTTPS. JOAL only uses HTTP(S) trackers.
- **Built-in proxy support.** A `proxy` key in `config.json` routes all tracker traffic and
  external IP discovery through an HTTP, HTTPS or SOCKS5 proxy, with optional credentials. UDP
  trackers are refused while a proxy is set, so they cannot leak your address.
- **Three front-ends.** A headless daemon (`mirage run`), the web UI (`mirage serve`) and a
  native desktop app (wxWidgets: menu bar, toolbar, torrent list, tray icon, notifications, drag
  and drop, `.torrent` file association, launch at login).
- **Full CLI control.** `status` (with a live `--watch` view), `start`, `stop`, `torrents`,
  `config` and `clients` work against the running instance, against a remote one (`--url`), or
  directly on the data directory when nothing runs. `--json` output for scripts.
- **Live configuration.** Rates, number of simultaneous seeds, ratio target and the zero-leecher
  rule apply immediately, whether changed from the UI, the CLI or by editing `config.json`; only a
  change of client or proxy waits for the next start.

**Also**

- JOAL-compatible data directory and `.client` profile format; your own profiles in `clients/`
  override the bundled ones.
- A real peer port: a listening TCP port (in 49152–65534, chosen once and kept across restarts in
  `state.json`, or fixed with `--peer-port`) that accepts and closes connections, like a live
  client.
- Graceful shutdown: `stopped` announces are sent when seeding stops or the program exits.
- Deliberately plain user interfaces that look like the system they run on: the desktop app uses
  native controls, the web UI the browser's own; both follow the system light or dark mode and
  are in English and French. The web UI updates live over a WebSocket and is usable on a phone.
- Security for the web UI: random 256-bit token by default, brute-force damper (which never locks
  out the right token), DNS rebinding protection, optional secret path prefix, strict Content
  Security Policy (no inline script or style), frames denied, owner-only data files on Unix.
- Multi-arch (amd64, arm64) container image on `scratch`, running as an unprivileged user.
- New qBittorrent releases get a profile automatically (scheduled workflow).

## Screenshots

**Desktop app** (Windows, dark mode, French system locale)

| Main window | Settings |
|---|---|
| ![Desktop app: menu bar, toolbar, torrent list and status bar](docs/screenshots/desktop-windows.png) | ![Desktop app: settings dialog](docs/screenshots/desktop-settings.png) |

**Web UI**

| Light | Dark |
|---|---|
| ![Web UI in light mode: toolbar, sortable torrent list, status bar](docs/screenshots/web-light.png) | ![Web UI in dark mode](docs/screenshots/web-dark.png) |

| Settings | Phone |
|---|---|
| ![Web UI: settings dialog](docs/screenshots/web-settings.png) | <img src="docs/screenshots/web-mobile.png" alt="Web UI on a phone" width="260"> |

## Install

Every [release](https://github.com/codeugo/mirage/releases) provides:

| What | Files |
|---|---|
| CLI, Linux x86_64 / arm64 (static) | `mirage-<version>-x86_64-unknown-linux-musl.tar.gz`, `mirage-<version>-aarch64-unknown-linux-musl.tar.gz` |
| CLI, macOS Apple Silicon / Intel | `mirage-<version>-aarch64-apple-darwin.tar.gz`, `mirage-<version>-x86_64-apple-darwin.tar.gz` |
| CLI, Windows x64 | `mirage-<version>-x86_64-pc-windows-msvc.zip` |
| Desktop app, Windows x64 | `mirage-desktop-<version>-windows-x64-setup.exe` (per-user installer, English and French), `mirage-desktop-<version>-windows-x64.msi` |
| Desktop app, macOS 11+ (universal) | `mirage-desktop-<version>-macos-universal.dmg` |
| Desktop app, Linux | `mirage-desktop-<version>-linux-amd64.deb`, `…-linux-x86_64.rpm`, `…-linux-amd64.AppImage` |
| Container image | `ghcr.io/codeugo/mirage:<version>` and `:latest` (linux/amd64, linux/arm64) |
| Checksums | `SHA256SUMS` |

> [!NOTE]
> Binaries and installers are **not code-signed**. Windows SmartScreen warns about an unknown
> publisher ("More info" › "Run anyway"). On macOS, after copying Mirage.app to Applications,
> clear the quarantine flag once: `xattr -dr com.apple.quarantine /Applications/Mirage.app`
> (do the same for the `mirage` CLI binary if Gatekeeper blocks it).

> [!WARNING]
> The desktop app has been tested by hand on Windows only. The macOS and Linux desktop packages
> are built by the release workflow but have not been tried on a real machine yet: please report
> any problem.

### CLI

Extract the archive and put `mirage` (or `mirage.exe`) somewhere on your `PATH`:

```sh
tar -xzf mirage-<version>-x86_64-unknown-linux-musl.tar.gz
sudo install mirage-<version>-x86_64-unknown-linux-musl/mirage /usr/local/bin/
mirage --version
```

Shell completions: `mirage completions <bash|zsh|fish|powershell|elvish>`, e.g.
`mirage completions bash | sudo tee /etc/bash_completion.d/mirage`.

### Desktop app

Run the installer for your platform: the Windows `setup.exe` installs for the current user
without administrator rights; on macOS, open the `.dmg` and copy Mirage.app to Applications; on
Linux,
install the `.deb` (`sudo apt install ./mirage-desktop-<version>-linux-amd64.deb`) or the `.rpm`,
or make the AppImage executable and run it. The installers and packages (not the AppImage)
declare Mirage as an application for `.torrent` files.

The desktop app is a single native executable (wxWidgets, linked statically) with the engine
built in: it needs no web browser, no web runtime and no other Mirage program. On Linux it uses
GTK 3, and its tray icon needs the AppIndicator library (`libayatana-appindicator3-1` on
Debian/Ubuntu, a dependency of the `.deb`). The Linux packages are built on Ubuntu 24.04 and
linked against its glibc (2.39), so older distributions may be unable to run them.

### Docker

While the repository is private, log in to the registry first with a personal access token that
has the `read:packages` scope: `docker login ghcr.io -u <user>`.

```sh
MIRAGE_TOKEN=$(openssl rand -hex 32); echo "token: $MIRAGE_TOKEN"   # keep it
docker run -d --name mirage \
  -p 127.0.0.1:8080:8080 \
  -p 51413:51413 -p 51413:51413/udp \
  -v mirage-data:/data \
  -e MIRAGE_TOKEN="$MIRAGE_TOKEN" \
  -e MIRAGE_PEER_PORT=51413 \
  --stop-timeout 30 --restart unless-stopped \
  ghcr.io/codeugo/mirage:latest
```

Then open `http://localhost:8080/` and sign in with the token (choose your own peer port rather
than 51413). With Compose, copy [`docker-compose.yml`](docker-compose.yml) and
[`.env.example`](.env.example) (as `.env`, filled in: Compose refuses to start without a token and
a peer port); the Compose file also shows a variant that sends all tracker traffic through a VPN
container (Gluetun), and how to pass the token as a Compose secret (`MIRAGE_TOKEN_FILE`).

About the image:

- `scratch` base: only the static `mirage` binary, `/etc/passwd` and `/data`. It runs as uid/gid
  **65532**, with `MIRAGE_DATA_DIR=/data` (a volume) and the web UI on port **8080**. The default
  command is `serve --bind 0.0.0.0:8080`; any `mirage` arguments can replace it. Since that
  address is not loopback, any `Host` is accepted unless `MIRAGE_ALLOWED_HOSTS` lists the names
  your reverse proxy uses (see [Exposing the web UI safely](#exposing-the-web-ui-safely)).
- A **named volume** is initialised with the right owner. A **bind mount** keeps the host's
  ownership: `sudo chown -R 65532:65532 /path/to/data`, or run the container with
  `--user <uid>:<gid>` of the directory's owner. An existing `joal-conf` folder can be mounted as
  is.
- `HEALTHCHECK` runs `mirage status`, which queries the running instance with the token stored in
  `/data/instance.json`.
- Manage it with the CLI inside the container: `docker exec mirage mirage status`,
  `docker exec mirage mirage config set max-upload-rate=200`.
- On `docker stop`, Mirage sends `stopped` announces before exiting; `--stop-timeout 30` (Compose:
  `stop_grace_period: 30s`) leaves it the time to do so.
- `docker build -t mirage .` builds the image from source for the host's architecture.

### From source

See [Building from source](#building-from-source).

## Quick start

### Headless (CLI)

```sh
mirage init                                  # creates the data directory and a default config.json
mirage torrents add ~/Downloads/*.torrent    # or drop .torrent files into <data-dir>/torrents/
mirage run                                   # seeds in the foreground until Ctrl-C / SIGTERM
```

`mirage run` starts seeding immediately (unless `--paused`) and opens a local control endpoint
(loopback, random port, random token, recorded in `<data-dir>/instance.json`). Speeds are shown in
kB/s and MB/s (1 kB = 1000 bytes, the unit of the configured rates). From another terminal:

```sh
mirage status --watch                        # live view
mirage config set max-upload-rate=200        # applied live
mirage torrents rm ubuntu                    # unique prefix of a name or info hash
mirage stop                                  # pause seeding (sends `stopped` announces)
mirage start
```

To run it as a service, start `mirage run` from systemd (or any supervisor) with
`--log-format json` if your log collector prefers structured logs. It exits non-zero if the engine
stops unexpectedly, so the supervisor can restart it.

### Web UI

```sh
mirage serve
```

The banner shows the URL to open, `http://127.0.0.1:8080/#token=…`: the fragment signs the
browser in and is removed from the address bar. Without `--token` (or `MIRAGE_TOKEN`), a new
random token is generated at every start.

The page is a plain list, styled by the browser and following the system light or dark mode: a
toolbar (**Start seeding** / **Stop seeding**, **Add…**, **Remove**, **Settings…**), the torrent
list (Name, Status, Speed, Uploaded, Peers; click a header to sort, Ctrl/Shift-click or the
keyboard to select, right-click or Delete to remove) and a status bar (upload speed, uploaded this
session, emulated client, number of torrents). `.torrent` files can also be dropped anywhere on
the page. **Settings…** opens a dialog with the configuration, the language (browser default,
English or French) and **Sign out**. The token, the language and the sort order are kept in the
browser's local storage. The upload speed in the status bar is the sum of the torrents' speeds:
the configured rate range is a global budget shared by the active torrents, not a per-torrent
rate.

`mirage serve` is `mirage run --web`: the same daemon, with the UI served on its endpoint
(127.0.0.1:8080 by default; `--bind` to change it). Read
[Exposing the web UI safely](#exposing-the-web-ui-safely) before listening on anything else than
loopback.

### Desktop

Launch Mirage from your applications menu. It is an ordinary native window, in English or French
according to the system language, light or dark like the system, with no token or port: the
engine runs inside the app.

- **Menu bar:** File (Add Torrents… Ctrl+O, Start Seeding, Stop Seeding, Open Data Folder, Close
  Window Ctrl+W, Quit Ctrl+Q), Edit (Remove Del, Select All Ctrl+A, Settings… Ctrl+,), Help
  (About Mirage). On macOS, Quit, Settings… and About Mirage are in the application menu, with
  the Cmd shortcuts.
- **Toolbar:** Start, Stop, Add…, Remove, Settings….
- **Torrent list:** Name, Status, Speed, Uploaded, Peers; click a header to sort (the order is
  remembered), right-click for Remove and Open Data Folder. Drop `.torrent` files on the list, or
  open them with Mirage from your file manager.
- **Status bar:** upload speed (or "Not seeding"), uploaded this session, emulated client, number
  of torrents.
- **Settings…:** a standard dialog with the configuration (upload rate range, simultaneous seeds,
  emulated client, ratio target, zero-leecher rule, proxy) and three desktop options: launch Mirage
  at sign-in, start minimised to the tray (notification area, or menu bar on macOS), start seeding
  when Mirage starts.
- **Tray icon:** its tooltip shows the seeding status and speed; its menu shows or hides the
  window, starts or stops seeding, opens the data folder and quits. On Windows and Linux a click
  on the icon shows or hides the window.

Closing the window keeps Mirage seeding in the tray (a notification says so the first time);
**Quit** sends the `stopped` announces, then exits. Engine warnings and errors appear as desktop
notifications. Only one copy runs per user session: opening Mirage again, or opening a `.torrent`
file with it, hands the files over to the running copy, which shows its window.

The desktop executable (`mirage-desktop`) accepts a few arguments, for scripts and shortcuts:

```text
mirage-desktop [--data-dir <DIR>] [--quit] [FILE.torrent | file:///…/FILE.torrent]...
```

`--data-dir` overrides `MIRAGE_DATA_DIR` and the default location (it is only honoured by the
first copy); `--quit` asks the running copy to quit gracefully.

The desktop app and the CLI share the same data directory by default (see
[Data directory](#data-directory)); the desktop preferences (window position and size, sort
order, startup options) are stored in it as `desktop.json`. The desktop app's own files live
elsewhere, named after its identifier `app.mirage.desktop`:

| | Windows | macOS | Linux |
|---|---|---|---|
| Logs (one file per day, 7 kept) | `%LOCALAPPDATA%\app.mirage.desktop\logs` | `~/Library/Logs/app.mirage.desktop` | `~/.local/share/app.mirage.desktop/logs` |
| Single-instance lock and endpoint | `%LOCALAPPDATA%\app.mirage.desktop` | `~/Library/Application Support/app.mirage.desktop` | `~/.local/share/app.mirage.desktop` |

(On Linux, `~/.local/share` is `$XDG_DATA_HOME` when that is set.) `MIRAGE_LOG` (or `RUST_LOG`)
sets the log filter, `info` by default. The uninstaller of the Windows `setup.exe` offers to
delete these files (unticked by default); no uninstaller deletes the data directory.

Only one engine can use a data directory at a time, which a lock enforces: while the desktop app
runs, `mirage run` exits with status 4, and the desktop app started on a directory that
`mirage run` uses shows an "already running" dialog and exits. While the desktop app owns the
directory, `mirage status`, `start` and `stop` exit with status 3 and say so (the desktop app has
no control endpoint), but `mirage torrents add/remove` and `mirage config set` still work on the
files, and the desktop app picks the changes up live.

## Data directory

Default location (shared by the CLI and the desktop app):

| OS | Path |
|---|---|
| Linux | `$XDG_CONFIG_HOME/mirage`, i.e. `~/.config/mirage` by default |
| macOS | `~/Library/Application Support/mirage` |
| Windows | `%APPDATA%\mirage`, e.g. `C:\Users\<you>\AppData\Roaming\mirage` |

Override it with `--data-dir <DIR>` or the `MIRAGE_DATA_DIR` environment variable (both the CLI
and the desktop app). The layout is JOAL's, plus a few files of Mirage's own:

```text
<data-dir>/
├─ config.json        configuration (see below)
├─ clients/           your own .client profiles; override bundled ones of the same name
├─ torrents/          watched: drop .torrent files here, they are picked up within seconds
│  └─ archived/       removed, finished or failing torrents are moved here
├─ state.json         engine state kept across restarts (the peer port)
├─ instance.lock      locked by the running engine (one engine per data directory)
├─ instance.json      written by `mirage run`/`serve`: control URL and token (removed on exit)
└─ desktop.json       desktop app preferences (window, sort order, startup options)
```

**Permissions.** `instance.json` contains the API token, and the torrent files contain your
passkeys. On Unix, Mirage creates the data directory with mode `0700` and writes `config.json`,
`state.json`, `instance.json`, `desktop.json` and added torrents with mode `0600`; it does not
change the mode of a directory that already exists (check yours with `ls -ld <data-dir>`, and
`chmod 700` it if needed).

On Windows, the default location (`%APPDATA%\mirage`, inside your profile) is only readable by
you, the administrators and the system. A data directory **outside your profile**, e.g.
`C:\joal-conf`, inherits the permissions of its parent, which usually let every local user read
it. Restrict it to your account (and the system and administrators) with:

```bat
icacls C:\joal-conf /inheritance:r /grant:r "%USERNAME%:(OI)(CI)F" "SYSTEM:(OI)(CI)F" "Administrators:(OI)(CI)F"
```

## Configuration

`config.json` uses JOAL's keys and semantics. Mirage writes it pretty-printed and keeps keys it
does not know. Change it from the web UI or the desktop app, with `mirage config set`, through the
API, or by hand:
a running engine notices the edited file and applies it like any other change (an invalid file is
reported and ignored, the current configuration stays in effect).

```json
{
  "minUploadRate": 30,
  "maxUploadRate": 160,
  "simultaneousSeed": 5,
  "client": "qbittorrent-5.3.0.client",
  "keepTorrentWithZeroLeechers": true,
  "uploadRatioTarget": -1.0,
  "proxy": null
}
```

| Key | Type | Default | Meaning | Validation |
|---|---|---|---|---|
| `minUploadRate` | integer, kB/s | `30` | Lower bound of the global upload rate. 1 kB = 1000 bytes. | ≥ 0 |
| `maxUploadRate` | integer, kB/s | `160` | Upper bound of the global upload rate. | ≥ `minUploadRate` |
| `simultaneousSeed` | integer | `5` | Number of torrents announced at the same time; the others wait their turn. | ≥ 1 |
| `client` | string | newest bundled qBittorrent profile | File name of the emulated client profile, looked up in `<data-dir>/clients/`, then in the bundled profiles. | a `.client` file name; must exist when seeding starts |
| `keepTorrentWithZeroLeechers` | boolean | `true` | Keep seeding (at 0 B/s) torrents whose swarm has no leecher or no other seeder. When `false`, such torrents are archived. | |
| `uploadRatioTarget` | number | `-1.0` | Archive a torrent once it has uploaded this many times its size in the current session. `-1` disables the limit. | ≥ 0, or `-1` |
| `proxy` | string or `null` | `null` | Outbound proxy for tracker traffic and IP discovery (Mirage addition, see below). | `http://`, `https://`, `socks5://` or `socks5h://` URL |

How the upload is simulated: at the start of a session, and every 20 minutes, Mirage draws a
global rate uniformly between `minUploadRate` and `maxUploadRate`. That rate is shared between
the active torrents in proportion to the demand of their swarm (many leechers relative to seeders
weighs more); a torrent whose swarm has no leecher, or no other seeder, gets nothing. The upload
reported to each tracker is the integral of that speed over time. The speeds shown by the UI and
`mirage status` are those per-torrent shares and their sum.

A torrent is also archived (moved to `torrents/archived/`) after 5 failed announces in a row.

**Applying changes.** Everything applies live to a running session, except `client` and `proxy`:
the running session keeps its client and transport until the next start, and the state reports
`restartRequired: true` until then (`mirage stop` then `mirage start`, or the buttons of the UI).

**Proxy.** Examples: `http://proxy.lan:3128`, `https://user:pass@proxy.example.org`,
`socks5://127.0.0.1:1080`. Credentials are percent-decoded. Default ports: 80, 443 and 1080.
With an HTTP proxy, `http://` trackers are requested through the proxy and `https://` trackers
through a `CONNECT` tunnel; with SOCKS5, host names are resolved by the proxy (`socks5` and
`socks5h` behave the same). UDP trackers cannot be used through a proxy: their announces fail
instead of bypassing it.

**Custom profiles.** `mirage clients export [NAME...]` writes bundled profiles to
`<data-dir>/clients/` (or `--dir`) for you to edit; a file there overrides the bundled profile
of the same name. `mirage clients show <name>` prints what a profile sends. The format is JOAL's.

## Command-line reference

```text
mirage [GLOBAL OPTIONS] <COMMAND>
```

| Command | Description |
|---|---|
| `init` | Create the data directory (default `config.json`, `torrents/`, `clients/`). Idempotent. |
| `run` | Run the engine in the foreground until Ctrl-C / SIGTERM. |
| `serve` | Run with the web UI (alias of `run --web`). |
| `status [--json] [-w, --watch]` | Show the state of the running instance; `--watch` refreshes on every change (`--json --watch`: one JSON event per line). |
| `start` / `stop` | Start (resume) or stop (pause) seeding on the running instance; stopping sends `stopped` announces. |
| `torrents list [--json]` (`ls`) | List the torrents. |
| `torrents add <FILE>...` | Add `.torrent` files. |
| `torrents remove <TORRENT>...` (`rm`) | Remove torrents (moved to `torrents/archived/`): info hash, or a unique prefix of a name or info hash. |
| `config show [--json]` | Show the configuration. |
| `config get <KEY>` | Print one value. |
| `config set <KEY=VALUE>...` | Change values; validated as a whole, applied live when an instance runs. |
| `config path` | Print the path of `config.json`. |
| `clients list [--json]` (`ls`) | List the available profiles (bundled and user). |
| `clients show <NAME> [--json]` | Show what a profile sends to trackers (`.client` may be omitted). |
| `clients export [NAME...] [--dir DIR] [--force]` | Write bundled profiles to a directory (default `<data-dir>/clients`). |
| `completions <SHELL>` | Print a completion script (bash, elvish, fish, powershell, zsh). |

Management commands (`status`, `start`, `stop`, `torrents`, `config`) talk to the instance running
on the data directory when there is one (found through `instance.json`, once the data
directory's lock confirms that its engine still runs: a stale file left by a crash is removed
without contacting the address it names), and otherwise work on the data directory directly
(`start`, `stop` and `status` need a running instance with a control endpoint). With
`--url <URL>` and `--token-file <PATH>` (or `--token <TOKEN>`, or `MIRAGE_TOKEN`) they control a
remote instance instead, e.g.
`mirage status --url https://seedbox.example.org/s3cret/ --token-file ~/.config/mirage-token`.
Over plain `http://` to another machine the token travels in clear: Mirage warns, use `https://`.

`config set` accepts the keys in any spelling (`maxUploadRate`, `max-upload-rate`,
`max_upload_rate`), booleans as `true/false/yes/no/on/off/1/0`, `none` for `proxy` and for
`uploadRatioTarget` (= `-1`), and profile names with or without `.client`:
`mirage config set client=deluge-2.1.1 proxy=none`.

**Global options**

| Option | Environment | Description |
|---|---|---|
| `--data-dir <DIR>` | `MIRAGE_DATA_DIR` | Data directory (default: see [Data directory](#data-directory)). |
| `-v`, `-vv` | | Debug, trace logs. |
| `-q`, `--quiet` | | Only log errors. |
| `--log-format <text\|json>` | `MIRAGE_LOG_FORMAT` | Log format (default `text`). Logs go to stderr. |
| `--color <auto\|always\|never>` | `NO_COLOR` (in `auto`) | Colours. |
| | `MIRAGE_LOG` | Log filter overriding `-v`/`-q`, e.g. `debug` or `mirage_core=trace,info`. |

**`run` / `serve` options**

| Option | Environment | Description |
|---|---|---|
| `--web` (`run` only) | | Serve the web UI too. |
| `--paused` | | Do not start seeding at startup. |
| `--bind <ADDR[:PORT]>` | | Listen address. Default `127.0.0.1:8080` with the UI, `127.0.0.1:<random>` otherwise. A bare address uses port 8080, e.g. `--bind 0.0.0.0`. |
| `--token <TOKEN>` | `MIRAGE_TOKEN` | API token: 1–512 printable ASCII characters without spaces. Default: a random 256-bit token, printed at startup. A token on the command line is visible to other local users: prefer the environment variable or `--token-file`. |
| `--token-file <PATH>` | `MIRAGE_TOKEN_FILE` | Read the token from this file (surrounding whitespace ignored). Excludes `--token` and `MIRAGE_TOKEN`. |
| `--path-prefix <PREFIX>` | `MIRAGE_PATH_PREFIX` | Serve everything under `/<PREFIX>/` (1–128 characters among `A-Z a-z 0-9 - _`); any other path gets a bare 404. |
| `--allowed-host <HOST>` | `MIRAGE_ALLOWED_HOSTS` (comma-separated) | Also answer to this host name, `name` or `name:port` (repeatable). `localhost` and IP addresses are always accepted; requests for other names get a bare 404. Without it: only those on a loopback `--bind`, any host otherwise. |
| `--allow-iframe` | | Allow the UI to be embedded in frames (denied by default). |
| `--peer-port <PORT>` | `MIRAGE_PEER_PORT` | Port announced to trackers (TCP, and the source port of UDP announces). Default: the port of the previous run, kept in `state.json`, else a random one. |
| `--no-control` (`run` only) | | No control endpoint at all: the instance cannot be managed. |

**Remote-control options** (`status`, `start`, `stop`, `torrents`, `config`)

| Option | Environment | Description |
|---|---|---|
| `--url <URL>` | `MIRAGE_URL` | Base URL of the instance (its UI root, prefix included). |
| `--token <TOKEN>` | `MIRAGE_TOKEN` | Its token. |
| `--token-file <PATH>` | `MIRAGE_TOKEN_FILE` | Read its token from this file. Excludes `--token` and `MIRAGE_TOKEN`. |

**Exit status:** `0` success, `1` failure, `2` invalid usage or input (bad arguments, invalid
configuration or torrent, unknown name), `3` no running instance or it cannot be reached, `4`
another instance is already running on this data directory.

## Exposing the web UI safely

By default the UI listens on loopback only. Before exposing it:

1. **Choose a strong token** (`--token-file`, `MIRAGE_TOKEN` or `--token`, 16+ random characters;
   Mirage warns about shorter ones on a non-loopback address), or keep the generated one. Every
   API call needs it as `Authorization: Bearer <token>`; the UI stores it in the browser's local
   storage. After 10 wrong tokens within a minute, a client (an IPv4 address or an IPv6 /64) has
   its further wrong tokens answered slowly, with `429`, for the rest of that minute; the right
   token is always accepted, so nobody can lock you out.
2. **Set a path prefix** (`--path-prefix`/`MIRAGE_PATH_PREFIX`). Everything is then served under
   `/<prefix>/`, and any other path gets an empty 404, so a port scan does not reveal Mirage.
3. **List your host names** (`--allowed-host`/`MIRAGE_ALLOWED_HOSTS`, e.g.
   `--allowed-host seedbox.example.org`). Requests naming another host get the same empty 404.
   This stops DNS rebinding, where a web page you visit points a name of its own at Mirage's
   address to talk to it from your browser. On a loopback `--bind` this protection is on by
   default (only `localhost` and IP addresses are accepted).
4. **Terminate TLS in a reverse proxy.** Mirage only speaks plain HTTP. Keep it on loopback (or a
   private network) and put Caddy, nginx, Traefik… in front. The proxy must pass the original
   `Host` header (allowed host names are checked against it, and the event stream WebSocket
   requires its `Origin` to be the same origin: scheme, host and port) and support WebSocket
   upgrades.

Caddy (passes `Host` and WebSockets by default):

```caddyfile
seedbox.example.org {
	reverse_proxy /s3cret/* 127.0.0.1:8080
}
```

nginx:

```nginx
location /s3cret/ {
    proxy_pass http://127.0.0.1:8080;          # no URI part: the path is forwarded as is
    proxy_http_version 1.1;
    proxy_set_header Host $http_host;          # as sent by the browser, port included
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_read_timeout 1h;                     # long-lived event stream
}
```

with `mirage serve --bind 127.0.0.1:8080 --path-prefix s3cret --allowed-host seedbox.example.org`.
Behind a proxy every request seems to come from the proxy, so the brute-force damper and the
per-client connection limit (64 connections) then apply to all clients together; the right token
still always passes.

Other protections are always on: a strict Content Security Policy, `X-Frame-Options: DENY` and
`frame-ancestors 'none'` (unless `--allow-iframe`), `Referrer-Policy: no-referrer`, `nosniff`,
same-origin COOP/CORP, `Cache-Control: no-store` on API responses, request size and time limits,
connection limits (256 in all, 64 per client; a WebSocket only takes one of the 64 event-stream
slots once authenticated, and must authenticate within 5 seconds), and no `Allow` header on 405
answers to clients without the token.

## Migrating from JOAL

Point Mirage at your existing `joal-conf` folder; nothing needs converting:

```sh
mirage --data-dir /path/to/joal-conf serve
```

- `config.json`, `torrents/` and `torrents/archived/` are used as they are. Mirage adds a `proxy`
  key when it rewrites `config.json` (JOAL ignores unknown keys, so you can go back) and creates
  `state.json`, `instance.lock` and `instance.json` next to it.
- The `clients/` folder of a JOAL release contains copies of the profiles that Mirage bundles. A
  file there overrides the bundled profile of the same name, so you may delete the copies you did
  not modify to benefit from bundled updates.
- JOAL's options map to Mirage's as follows:

| JOAL | Mirage |
|---|---|
| `--joal-conf=PATH` | `--data-dir PATH` or `MIRAGE_DATA_DIR` |
| `--spring.main.web-environment=true --server.port=PORT` | `serve --bind 0.0.0.0:PORT` |
| `--joal.ui.path.prefix=PREFIX` | `--path-prefix PREFIX` or `MIRAGE_PATH_PREFIX` |
| `--joal.ui.secret-token=TOKEN` | `--token-file PATH`, `MIRAGE_TOKEN` or `--token TOKEN` |
| `--joal.iframe.enabled=true` | `--allow-iframe` |
| `JAVA_TOOL_OPTIONS=-Dhttp.proxyHost=…` | `"proxy": "http://host:port"` in `config.json` |
| UI at `http://host:PORT/PREFIX/ui/` | UI at `http://host:PORT/PREFIX/` |

With Docker, replace the JOAL image and its arguments with the Mirage image and environment
variables, keeping the same volume on `/data` (and `chown` it to 65532 if it is a bind mount).
JOAL's desktop app is replaced by Mirage's own desktop app.

## Supported clients

96 profiles are bundled (`mirage clients list`), copied from JOAL:

| Client | Profiles | Versions |
|---|---|---|
| qBittorrent | 72 | 3.3.1 – 5.3.0 |
| µTorrent | 8 | 3.2.2 – 3.5.4 |
| Deluge | 5 | 1.3.13 – 2.1.1 |
| Transmission | 5 | 2.82 – 3.00 |
| BitTorrent | 3 | 7.10.1 – 7.10.3 |
| rTorrent | 1 | 0.9.6 (libtorrent 0.13.6) |
| Vuze | 1 | 5.7.5.0 |
| Vuze Leap | 1 | 2.6.0.1 |

A scheduled workflow opens a pull request when a new qBittorrent release has no profile yet.
BitComet cannot be emulated (as with JOAL). Any client can be added as a `.client` file in
`<data-dir>/clients/`.

## Building from source

### CLI and web UI

Prerequisites:

- [Rust](https://rustup.rs/) stable (`rust-toolchain.toml` selects it); the declared minimum
  (`rust-version`) is 1.89.
- [Node.js](https://nodejs.org/) 22.12 or newer (24 LTS recommended), for the web UI.

No OpenSSL or other system library is needed for the CLI: TLS is rustls with ring.

```sh
# 1. The web UI (embedded into the `mirage` binary at compile time)
npm ci --prefix web
npm --prefix web run build

# 2. The CLI: target/release/mirage
cargo build --release
```

A bare `cargo build` / `cargo test` covers the core, the server and the CLI: the desktop app is
not a default workspace member. If `web/dist` does not exist when `cargo build` runs, the binary
embeds a placeholder page explaining how to build the UI (the API works regardless).
`MIRAGE_WEB_DIST=<dir>` makes the build embed another directory.

### Desktop app

The desktop app does not use the web UI or Node.js. Its build compiles wxWidgets from source
(through the `wxdragon` crate): the first build downloads the wxWidgets 3.3.4 sources from GitHub
and takes several minutes. Prerequisites, besides Rust:

- **Windows:** Visual Studio or its Build Tools with "Desktop development with C++" and the
  "C++ CMake tools for Windows" component (CMake and Ninja; both must be on the `PATH`), and LLVM
  for libclang (`winget install LLVM.LLVM`; set `LIBCLANG_PATH` to the folder containing
  `libclang.dll` if it is not found). Build from a "Developer PowerShell" / "x64 Native Tools"
  prompt, so that the MSVC compiler is on the `PATH`.
- **macOS:** the Xcode Command Line Tools (`xcode-select --install`, which also provide libclang),
  CMake and Ninja (`brew install cmake ninja`).
- **Debian/Ubuntu:**
  `sudo apt install build-essential cmake ninja-build pkg-config clang libclang-dev libgtk-3-dev libayatana-appindicator3-dev libxtst-dev libsm-dev libxkbcommon-dev libwayland-dev libgl-dev libegl-dev libpng-dev libjpeg-dev libtiff-dev libexpat1-dev zlib1g-dev`

```sh
cargo run -p mirage-desktop                         # debug build, started at once
cargo build --release --locked -p mirage-desktop    # target/release/mirage-desktop
```

Installers are made from that release binary with
[cargo-packager](https://github.com/crabnebula-dev/cargo-packager) (0.11.8 in the release
workflow) and, for the RPM, [cargo-generate-rpm](https://github.com/cat-in-136/cargo-generate-rpm)
(0.21.1); they land in `target/packages/` (RPM: `target/[<triple>/]generate-rpm/`):

```sh
# Linux (after `cargo build --release --locked -p mirage-desktop`)
cargo packager --release -p mirage-desktop -f deb,appimage
cargo generate-rpm -p crates/mirage-desktop
```

```powershell
# Windows: setup.exe and .msi, without the Visual C++ runtime DLLs (as the release workflow does)
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --release --locked -p mirage-desktop --target x86_64-pc-windows-msvc
cargo packager --release -p mirage-desktop --target x86_64-pc-windows-msvc -f nsis,wix
```

On macOS the release workflow builds both architectures, joins them with `lipo` into
`target/universal-apple-darwin/release/mirage-desktop`, then runs
`cargo packager --release -p mirage-desktop --target universal-apple-darwin -f app,dmg`; see the
comments of [`crates/mirage-desktop/Cargo.toml`](crates/mirage-desktop/Cargo.toml) and
[`release.yml`](.github/workflows/release.yml).

### Development

`cargo test` (core, server, CLI), `cargo test -p mirage-desktop` (needs the desktop
prerequisites), `npm --prefix web run dev` (Vite dev server, proxied to a Mirage running on
127.0.0.1:8080, or `VITE_API_TARGET`; `npm --prefix web run dev:mock` runs the UI on mock data),
`npm --prefix web run check`, `npm --prefix web run lint`, `npm --prefix web test`.

## Project layout

```text
crates/
├─ mirage-core/       engine library: torrents, profiles, trackers (HTTP/UDP), proxy, actor
├─ mirage-server/     REST + WebSocket API (axum) and the embedded web UI
├─ mirage-cli/        the `mirage` binary
└─ mirage-desktop/    the native desktop app, wxWidgets via wxdragon (not a default workspace member)
web/                  Svelte 5 + TypeScript single-page app (the web UI), embedded by mirage-server
resources/clients/    bundled emulation profiles (embedded at compile time)
scripts/client-update-detector/   profile generators (from JOAL)
assets/               logo, icons, banners
docs/                 API reference, architecture notes, screenshots
.github/              CI, release and profile-update workflows
```

## License and credits

Mirage is licensed under the [Apache License 2.0](LICENSE).

Mirage is an independent reimplementation inspired by
[JOAL](https://github.com/anthonyraymond/joal) by Anthony Raymond and contributors, also under the
Apache License 2.0. The client profiles in `resources/clients/` and the generator scripts in
`scripts/client-update-detector/` come from JOAL; see [NOTICE](NOTICE). Thanks to the JOAL
project for years of work on client emulation.
