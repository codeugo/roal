<p align="center">
  <img src="assets/banner-readme.png" alt="ROAL: simulated upload for BitTorrent trackers" width="100%">
</p>

<p align="center">
  <a href="https://github.com/codeugo/roal/releases">Download</a>
  ·
  <a href="https://github.com/codeugo/roal/wiki">Documentation</a>
  ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

ROAL talks to trackers as qBittorrent, Transmission, Deluge, µTorrent and other clients do, and
reports a believable upload that follows each swarm, **without ever transferring any data**. It is
a Rust rewrite of [JOAL](https://github.com/anthonyraymond/joal): one small binary, no JVM, the
same `joal-conf` data directory.

<p align="center">
  <img src="docs/screenshots/web-light.png" alt="The web UI: toolbar, torrent list and status bar" width="100%">
</p>

> [!WARNING]
> **ROAL is beta software, and its code has not been properly reviewed yet.** Expect bugs and
> breaking changes. Use it at your own risk, especially on trackers where your account matters.

## Install

**Desktop app.** Get the installer for Windows, macOS or Linux from the
[releases](https://github.com/codeugo/roal/releases). They are not code-signed: see
[Installation](https://github.com/codeugo/roal/wiki/Installation) for the system's warnings.

<p align="center">
  <img src="docs/screenshots/desktop-macos.png" alt="The desktop app on macOS" width="70%">
</p>

**Docker.** The link to the web UI is in the logs; from another machine, replace `127.0.0.1` with
the address of the Docker host.

```sh
docker run -d --name roal -p 8080:8080 -v roal-data:/data \
  --stop-timeout 30 --restart unless-stopped ghcr.io/codeugo/roal:latest
docker logs roal
```

**Command line.** Extract the archive for your platform from the same releases, then:

```sh
roal init                                  # creates the data directory
roal torrents add ~/Downloads/*.torrent
roal run                                   # or `roal serve`, with the web UI
```

## Compared with JOAL

| | ROAL 0.1.0 | JOAL 2.1.37 |
|---|---:|---:|
| Docker image | 9.7 MB | 449 MB |
| Memory, 5 torrents | 4 MiB | 372 MiB |
| Memory, 1000 torrents | 19 MiB | 531 MiB |
| Start to first announce | 0.2 s | 2.9 to 3.8 s |

JOAL's memory depends on the host: with a hand-tuned 128 MB heap, it used 220 to 331 MiB. Method and
all figures: [Benchmark](https://github.com/codeugo/roal/wiki/Benchmark).

## Disclaimer

ROAL is not designed to help or encourage you to download illegal material. You must respect the law
applicable in your country and the rules of the trackers you use. The authors cannot be held
responsible for illegal activities performed with ROAL.

## License

[Apache 2.0](LICENSE). ROAL is an independent reimplementation inspired by
[JOAL](https://github.com/anthonyraymond/joal), by Anthony Raymond and contributors. Its client
profiles and their generator script come from JOAL: see [NOTICE](NOTICE).
