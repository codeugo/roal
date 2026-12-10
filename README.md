<p align="center">
  <img src="assets/banner-readme.png" alt="Mirage: a faithful illusion for your trackers" width="100%">
</p>

<p align="center">
  <a href="https://github.com/codeugo/mirage/actions/workflows/ci.yml"><img src="https://github.com/codeugo/mirage/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/codeugo/mirage/actions/workflows/release.yml"><img src="https://github.com/codeugo/mirage/actions/workflows/release.yml/badge.svg" alt="Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0"></a>
</p>

Mirage emulates real BitTorrent clients towards trackers. It announces your torrents exactly as
qBittorrent, Deluge, Transmission, µTorrent and others do, and reports a believable upload that
follows each swarm, **without ever transferring any data**. It is a ground-up Rust rewrite of
[JOAL](https://github.com/anthonyraymond/joal): one self-contained binary, no JVM, the same
`joal-conf` data directory.

There are three ways to use it:

- **CLI**: `mirage run` seeds headless; `mirage status`, `config`, `torrents`… manage it.
- **Web UI**: `mirage serve` runs the same engine with a web page, also usable on a phone.
- **Desktop app**: a native window with a tray icon, the engine built in.

> [!IMPORTANT]
> **Disclaimer.** Mirage is not designed to help or encourage you to download illegal material.
> You must respect the law applicable in your country and the rules of the trackers you use. The
> authors cannot be held responsible for illegal activities performed with Mirage.

| Desktop app | Web UI |
|---|---|
| ![Desktop app: menu bar, toolbar, torrent list and status bar](docs/screenshots/desktop-windows.png) | ![Web UI in light mode: toolbar, sortable torrent list, status bar](docs/screenshots/web-light.png) |

## Mirage and JOAL compared

Both run as Docker containers with their web UI, on the same machine, with the same torrents and
settings, against a local mock tracker.

| | Mirage 0.1.0 | JOAL 2.1.37 |
|---|---:|---:|
| Image size | 9.7 MB | 449 MB |
| Memory, 5 torrents | 4 MiB | 372 MiB |
| Memory, 100 torrents | 6 MiB | 399 MiB |
| Memory, 1000 torrents | 19 MiB | 531 MiB |
| Start to first announce | 0.2 s | 2.9 to 3.8 s |
| CPU time in the first 2 minutes, 1000 torrents | 1.2 s | 21.5 s |

JOAL's memory depends on the host, because its Java runtime sizes itself from the available RAM
(15.6 GiB here); with a hand-tuned 128 MB heap it used 220 to 331 MiB. Method, all figures and
limits: [Benchmark](https://github.com/codeugo/mirage/wiki/Benchmark).

## Install and run

Download the files for your platform from the
[releases](https://github.com/codeugo/mirage/releases). Binaries and installers are not
code-signed: see [Installation](https://github.com/codeugo/mirage/wiki/Installation) for the
SmartScreen and Gatekeeper workarounds.

### CLI

```sh
tar -xzf mirage-<version>-x86_64-unknown-linux-musl.tar.gz
sudo install mirage-<version>-x86_64-unknown-linux-musl/mirage /usr/local/bin/

mirage init                                  # creates the data directory and a default config.json
mirage torrents add ~/Downloads/*.torrent    # or drop .torrent files into <data-dir>/torrents/
mirage run                                   # seeds in the foreground until Ctrl-C / SIGTERM
```

More: [Quick Start](https://github.com/codeugo/mirage/wiki/Quick-Start#headless-cli),
[Command-Line Reference](https://github.com/codeugo/mirage/wiki/Command-Line-Reference).

### Web UI

```sh
mirage serve
```

Open the URL printed at startup, `http://127.0.0.1:8080/#token=…`. It listens on loopback only;
read [Exposing the Web UI Safely](https://github.com/codeugo/mirage/wiki/Exposing-the-Web-UI-Safely)
before changing that. More: [Quick Start](https://github.com/codeugo/mirage/wiki/Quick-Start#web-ui).

### Desktop app

Run the installer for your platform (`setup.exe` or `.msi` on Windows, `.dmg` on macOS, `.deb`,
`.rpm` or AppImage on Linux), then launch Mirage from your applications menu. More:
[Desktop App](https://github.com/codeugo/mirage/wiki/Desktop-App).

### Docker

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

While the repository is private, `docker login ghcr.io` first (a token with `read:packages`).
Compose file, volumes, VPN variant, NAS: [Docker](https://github.com/codeugo/mirage/wiki/Docker).

## Documentation

The documentation is in the [wiki](https://github.com/codeugo/mirage/wiki):

- [Installation](https://github.com/codeugo/mirage/wiki/Installation) ·
  [Quick Start](https://github.com/codeugo/mirage/wiki/Quick-Start) ·
  [Docker](https://github.com/codeugo/mirage/wiki/Docker) ·
  [Migrating from JOAL](https://github.com/codeugo/mirage/wiki/Migrating-from-JOAL)
- [Configuration](https://github.com/codeugo/mirage/wiki/Configuration) ·
  [Data Directory](https://github.com/codeugo/mirage/wiki/Data-Directory) ·
  [Command-Line Reference](https://github.com/codeugo/mirage/wiki/Command-Line-Reference) ·
  [Exposing the Web UI Safely](https://github.com/codeugo/mirage/wiki/Exposing-the-Web-UI-Safely)
- [Desktop App](https://github.com/codeugo/mirage/wiki/Desktop-App) ·
  [Supported Clients](https://github.com/codeugo/mirage/wiki/Supported-Clients) ·
  [HTTP API](https://github.com/codeugo/mirage/wiki/HTTP-API) ·
  [Benchmark](https://github.com/codeugo/mirage/wiki/Benchmark)
- [Building from Source](https://github.com/codeugo/mirage/wiki/Building-from-Source) ·
  [Architecture](https://github.com/codeugo/mirage/wiki/Architecture) ·
  [Changelog](CHANGELOG.md)

## License and credits

Mirage is licensed under the [Apache License 2.0](LICENSE).

Mirage is an independent reimplementation inspired by
[JOAL](https://github.com/anthonyraymond/joal) by Anthony Raymond and contributors, also under the
Apache License 2.0. The client profiles in `resources/clients/` and the generator scripts in
`scripts/client-update-detector/` come from JOAL; see [NOTICE](NOTICE). Thanks to the JOAL
project for years of work on client emulation.
