# Changelog

All notable changes to Mirage are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `--token-file <PATH>` (`MIRAGE_TOKEN_FILE`) for `run`/`serve` and the remote-control options,
  so the token need not appear on a command line; Compose secrets are supported.
- `--allowed-host <HOST>` (`MIRAGE_ALLOWED_HOSTS`, comma-separated): host names the web UI and API
  answer to. Requests for other hosts get a bare `404` (DNS rebinding protection), by default on
  a loopback bind; `localhost` and IP addresses are always accepted. `ServerConfig::allowed_hosts`
  for embedders.
- `--peer-port <PORT>` (`MIRAGE_PEER_PORT`) to fix the port announced to trackers, e.g. for a
  published container port.
- Per-client connection limit (64 per IPv4 address or IPv6 /64, `ServerConfig::max_connections_per_ip`).
- WebSocket close code `4429` (wrong token from a throttled client: retry later, the UI waits at
  least 30 s and keeps the token) and `1013` (no event-stream slot left after authentication).
- `.env.example` for Compose; the Compose file now requires `MIRAGE_TOKEN` and `MIRAGE_PEER_PORT`.

### Changed

- The brute-force damper never refuses the right token: only further wrong tokens get a delayed
  `429`. A full table evicts its oldest entries instead of being cleared.
- The event stream `Origin` check compares scheme, host and port, not just the host.
- An unauthenticated WebSocket no longer takes an event-stream slot; it only takes one once
  authenticated.
- `POST /torrents` validates the whole batch (including duplicates within it and torrents already
  present) before adding anything.
- `405` responses carry `Allow` only for authenticated clients; `500` messages no longer include
  file paths. The header read timeout is 10 s (was 15 s).
- On Unix, the data directory is created with mode `0700` and the files Mirage writes with `0600`.

### Fixed

- Security: the CLI no longer sends the token to the URL of a stale `instance.json` (the lock is
  checked first, and `/health` is probed without the token); it warns before sending a token over
  plain HTTP to another machine.
- Security: announce URLs (passkeys) are redacted in logs, events and error messages, and an
  `https` tracker redirecting to `http` is refused.
- Security: tracker messages and torrent names are cleaned or escaped before they reach logs and
  terminals (no terminal escape injection).
- Security: concurrent uploads of files with the same name can no longer replace each other's
  files.
- Bounded parsing of torrents (bencode value count, number and length of tracker URLs); tracker
  deduplication is no longer quadratic.
- Relative redirects with an empty reference or a query only are resolved correctly, and URLs in
  a redirect's query no longer confuse the absolute/relative test.
- Desktop: UNC and other network paths are refused when opening torrent files; launch at login
  passes the data directory the app was started with.

## [0.1.0] - 2026-12-09

First release: a ground-up Rust rewrite of [JOAL](https://github.com/anthonyraymond/joal),
compatible with its data directory, configuration and client profiles.

### Added

- **Engine** (`mirage-core`): emulation of real BitTorrent clients towards trackers with JOAL's
  `.client` profile format; 96 profiles bundled in the binary (qBittorrent, µTorrent, Deluge,
  Transmission, BitTorrent, rTorrent, Vuze, Vuze Leap), overridable from `<data-dir>/clients/`.
- HTTP and HTTPS announces written byte for byte (headers in the profile's order and case,
  announce URLs never normalised); UDP trackers (BEP 15, BEP 41).
- `proxy` configuration key: HTTP, HTTPS or SOCKS5 proxy, with optional credentials, for tracker
  traffic and external IP discovery. UDP trackers are refused while a proxy is set.
- JOAL's bandwidth model (random global rate split by swarm demand) and removal rules (ratio
  target, zero leechers, repeated failures), with removed torrents moved to `torrents/archived/`.
- A real peer port kept across restarts (`state.json`), `stopped` announces on stop and exit, and
  one engine per data directory (OS file lock).
- Live configuration changes; a new client or proxy applies at the next start
  (`restartRequired`).
- **CLI** (`mirage`): `init`, `run` (headless), `serve` (web UI), and `status [--watch]`, `start`,
  `stop`, `torrents`, `config`, `clients` that manage the local instance, a remote one (`--url`),
  or the data directory directly; JSON output, shell completions, documented exit codes.
- **HTTP API and web UI** (`mirage-server`, `web/`): REST API and WebSocket event stream under an
  optional secret path prefix, bearer-token authentication with a brute-force damper, strict
  security headers; Svelte 5 single-page UI embedded in the binary, with live updates, drag and
  drop, English and French, dark and light themes, and a phone layout.
- **Desktop app** (`mirage-desktop`, Tauri v2) for Windows, macOS and Linux: in-process engine,
  tray menu, notifications, `.torrent` file association, drag and drop, launch at login, start
  minimised, seed on launch.
- Multi-arch container image (`linux/amd64`, `linux/arm64`) on `scratch`, running as an
  unprivileged user, with a health check.
- CI, release automation (static musl CLI for Linux x86_64/arm64, macOS arm64/x86_64, Windows x64;
  desktop installers; container image; `SHA256SUMS`), and a scheduled workflow proposing profiles
  for new qBittorrent releases.

### Notes

- Binaries and installers are not code-signed yet.

[Unreleased]: https://github.com/codeugo/mirage/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/codeugo/mirage/releases/tag/v0.1.0
