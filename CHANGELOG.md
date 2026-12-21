# Changelog

All notable changes to ROAL are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- New defaults, for data directories without a `config.json` (an existing one is left as it is):
  - `minUploadRate` and `maxUploadRate` are both 10000 kB/s, a constant 10 MB/s shared between
    the active torrents, instead of a random rate between 30 and 160 kB/s;
  - `keepTorrentWithZeroLeechers` is `false`: a torrent whose swarm has no leecher or no other
    seeder is moved to `archived/`, instead of being kept at 0 B/s;
  - `client` is `qbittorrent-4.6.0.client`, instead of the newest bundled qBittorrent profile. It
    no longer changes when profiles are added.

## [0.5.4] - 2026-12-19

A simplification pass over the whole code base: code nothing used is gone, logic written twice
is written once, and errors that were silently dropped are reported. The HTTP API, the files of
the data directory and the web UI are unchanged.

### Fixed

- A `.torrent` file that cannot be read for a moment (locked by another program or an
  antivirus, for instance) is no longer moved to `archived/` as invalid with a misleading
  "missing or invalid field" message, nor, when it changed, taken for removed (which announced
  `stopped` and forgot that it was paused): the error is logged and the file is read again at
  the next scan.
- A client profile in `<data-dir>/clients` that exists but cannot be read is now reported as an
  error, instead of being silently replaced by the bundled profile of the same name.
- When seeding stops, a torrent whose previous `stopped` announce is still on its way sends its
  new one after it, as a pause already did; the two could race before. The 10-second deadline
  is unchanged.
- Desktop app: the commands that depend on the selection (Remove, Pause, Resume) follow it at
  once, instead of up to a quarter of a second later.
- CLI: an error cause that its parent's message already contains is no longer printed twice.

### Changed

- CLI: an invalid `--token` or `ROAL_TOKEN` (spaces, control characters) is refused with exit
  status 2: by `roal run` and `roal serve` when they start, and by the other commands when they
  use it with `--url`. Before, the request went out without a token and came back as a 401.
- CLI: exit statuses follow the HTTP status of an API error: a 400, 404, 409 or 413 exits with
  2 even without an error body (from a reverse proxy, for instance), and a 401 or 429 without a
  body gets its hint.
- Successful announces are logged by the engine, so the desktop app's log now has them too.
- Desktop app: `ROAL_LOG` takes the same syntax as the CLI's; an invalid value is reported in the
  log, `RUST_LOG` is no longer read, and a log file that cannot be written says why.
- Desktop app on Windows, in dark mode: the toolbar keeps the toolkit's own colour (slightly
  lighter than the menu bar) instead of being repainted. On macOS and Linux the status bar takes
  the toolkit's standard style (size grip, shortened fields with the full text as tooltip).
- Saving the configuration over a `config.json` that cannot be read or parsed logs a warning
  that its unknown keys are lost (they were dropped without a word).
- Client profile messages: a negative or too large number reads as a malformed profile, and
  "must not be null or empty" reads "must not be empty".

## [0.5.3] - 2026-12-14

### Fixed

- Stopping or quitting no longer cuts short the `stopped` announce of a torrent paused or removed
  a moment before: ROAL waits for it like for the others, within the same deadline.
- A torrent whose file cannot be archived or deleted (a read-only torrents directory, for
  instance) no longer comes back at the next scan of the directory, where it announced `started`
  then `stopped` again each time. It stays out until its file is gone or ROAL restarts.
- Desktop app: a launch made while ROAL is quitting (a `.torrent` opened, or ROAL started again
  right after Quit) is no longer lost: it waits for the quit to finish, then starts.
- Web UI: adding several torrents at once no longer blanks the peers and the last announce of
  the first ones until their next announce.

## [0.5.2] - 2026-12-14

### Changed

- Desktop app: the theme is decided when ROAL starts and kept until it quits. The Theme setting
  applies the next time ROAL starts, like the language (0.5.1 applied it at once), and the system
  theme is the one in use at start-up: a change of the system theme while ROAL runs shows at the
  next start, where 0.5.1 followed it by making the toolbar again. The web UI still applies its
  Theme setting at once.

## [0.5.1] - 2026-12-14

### Added

- A Theme setting in Settings, in the desktop app (Application group) and the web UI: the
  system's theme (the browser's in the web UI), the default, or Light or Dark. It applies as soon
  as Settings is confirmed (on macOS, going back to the system theme applies the next time ROAL
  starts). The desktop app stores it in `desktop.json` as `"theme": "dark"` (absent for the
  system theme; an unknown value falls back to it); the web UI keeps it in the browser, like the
  language.

### Fixed

- Desktop app: the toolbar follows a change of theme while ROAL runs. Its icons kept the colour
  of the theme ROAL started in, and on Windows its background stayed dark after a change from
  dark to light.

## [0.5.0] - 2026-12-14

### Changed

- `roal run` and `roal serve` without `--token` no longer generate a new token at every start:
  the token is generated once and kept in `<data-dir>/token` (owner-only on Unix), so browsers
  stay signed in across restarts. Delete the file to get a new one.
- The example `docker-compose.yml` needs no `.env` file any more: a named volume for the data,
  the generated token, and every other setting optional. `.env.example` is gone.

### Removed

- The path prefix of the web server (`--path-prefix`, `ROAL_PATH_PREFIX`): the web UI is always at
  `/` and the API at `/api/v1`. The token is what protects them; the prefix only hid the login
  page. A reverse proxy can still mount ROAL under a sub-path.

## [0.4.1] - 2026-12-12

### Added

- Desktop app: a Language setting in Settings (Application group): the system language, the
  default, or English, Español, Français, Русский or 简体中文. It applies the next time ROAL
  starts, to every window and dialog, the start-up failures included. It is stored in
  `desktop.json` as `"language": "ru"` (absent for the system language; an unknown code falls
  back to it).

## [0.4.0] - 2026-12-12

### Added

- Pause and resume a single torrent: from the list's right-click menu (desktop app, web UI),
  `roal torrents pause|resume <TORRENT>...` and `POST /api/v1/torrents/{infoHash}/pause|resume`.
  A paused torrent sends its `stopped` announce and gives its seeding slot to a queued one; it
  stays in the list with the status "Paused", is never seeded and never removed by ROAL until it
  is resumed. Pauses survive restarts (kept in `state.json`); Start / Stop seeding keeps them.
  The torrent model of the API and the event stream gains `paused`.
- Announce log: the engine keeps the last 50 announces of each torrent in memory (time, event,
  tracker as scheme, host and port only, its answer or the error, the upload reported, the round
  trip). Shown by "Announce Log…" in the list's right-click menu (desktop app, refreshed while
  open; web UI), `roal torrents log <TORRENT> [--json]` and
  `GET /api/v1/torrents/{infoHash}/announces` (newest first).
- Spanish, Russian and Simplified Chinese, besides English and French, in the desktop app
  (following the OS locale; every `zh` locale gets Simplified Chinese) and the web UI (browser
  language, or chosen in Settings), with each language's plural forms, number formats and unit
  symbols. The CLI and the logs stay in English.

### Changed

- Announces report the upload in whole 16 KiB blocks (rounded down), as real clients do, over
  HTTP and UDP and for every event, `stopped` included. The upload shown in the desktop app, the
  web UI, the API and the CLI, and the one the ratio target is checked against, stay exact.
- Removing a torrent (desktop app, web UI, API, `roal torrents remove`) deletes its `.torrent`
  file from the data directory instead of moving it to `torrents/archived/`. ROAL still archives
  the torrents it removes itself: ratio target reached, no leechers, repeated announce failures,
  invalid files.
- Desktop app, Linux: notifications are sent through the desktop's notification service
  (libnotify) instead of a window drawn by the app, so the desktop decides their size, duration
  and history. The `.deb` now depends on `libnotify4`.

### Fixed

- Desktop app, Windows: notifications are sent through Windows instead of a window drawn by the
  app. An installed copy sends toasts, attributed to ROAL through the Start-menu shortcut of its
  installer; a portable copy, which writes nothing outside its folder, uses the balloon of its
  tray icon.
- Desktop app, Linux: the "ROAL is still running" notification shown at the first close of the
  window has the normal urgency, so that GNOME shows it instead of only filing it in its list.
- Desktop app: `roal-desktop --help` and `--version` print the usage or the version and exit
  instead of starting the app.
- Desktop app, macOS: the delete (backspace) key removes the selected torrents.
- Desktop app, French: every item of the File menu has its own keyboard mnemonic ("Arrê_ter le
  partage", "_Ouvrir le dossier de données").

## [0.3.0] - 2026-12-12

### Added

- Portable mode: a copy of ROAL with a file named `portable.txt` next to its executable keeps
  everything in a `data` folder beside it (configuration, torrents, and the desktop app's logs
  and single-instance state) instead of the user's profile. `--data-dir` and `ROAL_DATA_DIR`
  still take precedence for the data directory.
- Desktop app, Windows: a portable archive (`roal-desktop-<version>-windows-x64-portable.zip`)
  that runs without installation.

### Changed

- Desktop app, macOS: the toolbar shows the icons alone, on one line in the title bar, as the
  system's own applications do; the names of the tools remain as tooltips.

## [0.2.1] - 2026-12-11

### Changed

- Desktop app: Start and Stop are two toolbar buttons again, the one that does not apply being
  greyed out. As a single button, the toolbar had to be rebuilt at each change and disappeared
  for an instant.

### Fixed

- Desktop app: the commands of the torrent list's context menu (Remove, Open Data Folder) did
  nothing.

## [0.2.0] - 2026-12-10

### Changed

- **The project is renamed from Mirage to ROAL** ("JOAL in Rust"), with a new repository URL,
  https://github.com/codeugo/roal. Everything that carried the old name changes, with no
  compatibility alias:
  - binaries: `roal` (CLI) and `roal-desktop`; release files `roal-<version>-<target>.tar.gz` /
    `.zip` and `roal-desktop-<version>-…`; packages `roal-desktop` (`.deb`, `.rpm`);
  - environment variables: `ROAL_*` (`ROAL_DATA_DIR`, `ROAL_TOKEN`, `ROAL_PEER_PORT`, …);
  - default data directory: `roal` (`~/.config/roal`, `%APPDATA%\roal`,
    `~/Library/Application Support/roal`). An existing `mirage` data directory can simply be
    renamed to `roal`; its contents are unchanged;
  - container image: `ghcr.io/codeugo/roal`;
  - desktop app identifier `app.roal.desktop` (logs, single-instance lock), launch-at-login entry
    and `.torrent` association. The desktop app installs as a new application rather than
    upgrading Mirage: turn off Mirage's launch at login, uninstall it, then turn "Launch ROAL
    when I sign in" on in ROAL if wanted;
  - web UI: the token and preferences are stored under new keys, so the browser asks for the
    token once.
- New icon: a black rounded square with a double chevron. The web UI, the desktop app and the
  server's placeholder page keep the system's own colours.
- Desktop app: Start and Stop are one toolbar button showing the action available; a status dot
  before each torrent name (green while announcing, grey otherwise); flatter window chrome on
  Windows (no divider under the menu bar, borderless list, cleaner status bar, notably in dark
  mode); the torrent list is a plain (non-virtual) report list.

### Fixed

- Desktop app on Linux: crash at startup while creating the tray icon, and crash on exit after a
  desktop notification had been shown.
- Desktop app on Linux without a StatusNotifier host (GNOME without the AppIndicator extension,
  WSLg, bare window managers): it now runs without a tray icon, closing the window quits it and
  it never starts hidden, instead of leaving an invisible icon and no way back to the window.

## [0.1.0] - 2026-12-10

Released under the project's former name, Mirage.

First release: a ground-up Rust rewrite of [JOAL](https://github.com/anthonyraymond/joal),
compatible with its data directory, configuration and client profiles.

### Added

- **Engine** (`mirage-core`): emulation of real BitTorrent clients towards trackers with JOAL's
  `.client` profile format; 96 profiles bundled in the binary (qBittorrent, µTorrent, Deluge,
  Transmission, BitTorrent, rTorrent, Vuze, Vuze Leap), overridable from `<data-dir>/clients/`.
- HTTP and HTTPS announces written byte for byte (headers in the profile's order and case,
  announce URLs never normalised); an `https` tracker redirecting to `http` is refused. UDP
  trackers (BEP 15, BEP 41).
- `proxy` configuration key: HTTP, HTTPS or SOCKS5 proxy, with optional credentials, for tracker
  traffic and external IP discovery. UDP trackers are refused while a proxy is set.
- JOAL's bandwidth model (random global rate split by swarm demand) and removal rules (ratio
  target, zero leechers, repeated failures), with removed torrents moved to `torrents/archived/`.
- A real peer port kept across restarts (`state.json`) or fixed with `--peer-port`
  (`MIRAGE_PEER_PORT`), `stopped` announces on stop and exit (never ahead of the torrent's
  previous announce), and one engine per data directory (OS file lock).
- Live configuration changes, including edits of `config.json` by hand; a new client or proxy
  applies at the next start (`restartRequired`).
- Hardening: bounded torrent parsing (bencode value count, number and length of tracker URLs);
  tracker messages and torrent names cleaned before they reach logs and terminals; announce URLs
  (passkeys) redacted in logs, events and error messages; on Unix, the data directory created with
  mode `0700` and the files Mirage writes with `0600`.
- **CLI** (`mirage`): `init`, `run` (headless), `serve` (web UI), and `status [--watch]`, `start`,
  `stop`, `torrents`, `config`, `clients` that manage the local instance, a remote one (`--url`,
  `--token-file`), or the data directory directly; JSON output, shell completions, documented
  exit codes. A stale `instance.json` is never contacted, and sending a token over plain HTTP to
  another machine is warned about.
- **HTTP API** (`mirage-server`): REST API and WebSocket event stream, optional secret path
  prefix, bearer-token authentication (`--token`, `--token-file`, `MIRAGE_TOKEN`,
  `MIRAGE_TOKEN_FILE`) with a brute-force damper that never refuses the right token, allowed host
  names against DNS rebinding (`--allowed-host`, `MIRAGE_ALLOWED_HOSTS`), same-origin check of the
  event stream, all-or-nothing validation of `POST /torrents` batches, global and per-client
  connection limits, a strict Content Security Policy without inline scripts or styles, and other
  security headers.
- **Web UI** (`web/`, embedded in the `mirage` binary): one plain, system-styled page that
  follows the OS light or dark mode: a toolbar, a sortable torrent list (Name, Status, Speed,
  Uploaded, Peers) with multiple selection, keyboard navigation and a context menu, a status bar
  and a settings dialog; live updates, drag and drop, English and French, usable on a phone.
- **Desktop app** (`mirage-desktop`) for Windows, macOS and Linux: a native wxWidgets application
  with the engine in-process: menu bar, toolbar, torrent list, status bar, settings dialog, tray
  icon, notifications, drag and drop, `.torrent` file association, single instance, launch at
  login, start minimised, seed on launch; English and French following the OS locale, light and
  dark following the system. Installers: NSIS and MSI (Windows), universal app and `.dmg` (macOS),
  `.deb`, `.rpm` and AppImage (Linux).
- Multi-arch container image (`linux/amd64`, `linux/arm64`) on `scratch`, running as an
  unprivileged user, with a health check; a Compose file and `.env.example`.
- CI, release automation (static musl CLI for Linux x86_64/arm64, macOS arm64/x86_64, Windows x64;
  desktop installers; container image; `SHA256SUMS`), and a scheduled workflow proposing profiles
  for new qBittorrent releases.

### Notes

- Binaries and installers are not code-signed.
- The desktop app has been tested by hand on Windows only; its macOS and Linux packages are built
  by CI but not yet tried on real machines.

[0.5.4]: https://github.com/codeugo/roal/compare/v0.5.3...v0.5.4
[0.5.3]: https://github.com/codeugo/roal/compare/v0.5.2...v0.5.3
[0.5.2]: https://github.com/codeugo/roal/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/codeugo/roal/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/codeugo/roal/compare/v0.4.1...v0.5.0
[0.4.1]: https://github.com/codeugo/roal/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/codeugo/roal/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/codeugo/roal/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/codeugo/roal/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/codeugo/roal/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/codeugo/roal/releases/tag/v0.1.0
