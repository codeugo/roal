# Changelog

All notable changes to Mirage are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
