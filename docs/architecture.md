# Mirage architecture

Mirage is a Cargo workspace of four crates plus a web front-end. One engine library does all the
work; three front-ends drive it: the CLI and the web UI through the HTTP/WebSocket API, the
native desktop app directly, in-process, through the same `EngineHandle` and JSON model.

```mermaid
flowchart LR
    subgraph core["mirage-core (library)"]
        engine["Engine actor"]
        model["JSON model<br/>Snapshot · Torrent · Config · Event"]
    end
    server["mirage-server<br/>axum REST + WebSocket<br/>embedded web/dist"]
    cli["mirage-cli<br/>binary `mirage`"]
    desktop["mirage-desktop<br/>native wxWidgets app"]
    web["web/<br/>Svelte 5 SPA (browser)"]

    cli -->|"run / serve: in-process"| engine
    cli -->|"run / serve: hosts"| server
    server -->|EngineHandle| engine
    cli -. "status, start, stop, torrents, config:<br/>HTTP + WebSocket client" .-> server
    web -->|"HTTP + WebSocket"| server
    desktop -->|"EngineHandle, in-process"| engine
    engine -->|"HTTP(S) / UDP announces"| trackers[(Trackers)]
```

## Crates

| Crate | Kind | Responsibility |
|---|---|---|
| [`mirage-core`](../crates/mirage-core) | library | Everything that is not a user interface: the data directory, `config.json`, `.torrent` parsing (bencode, info hash, trackers), client profiles (bundled at compile time by `build.rs`, plus user files), peer id/key generation, the announce query encoder, the tracker transports (HTTP/1.1 written by hand, TLS with rustls, HTTP/HTTPS/SOCKS5 proxies, UDP), the bandwidth model, and the engine actor. No HTTP server, no UI. |
| [`mirage-server`](../crates/mirage-server) | library | The HTTP front-end over an `EngineHandle`: REST routes, the WebSocket event stream, token authentication with a brute-force damper, the allowed hosts and the path prefix, security headers, limits and graceful shutdown. Its `build.rs` embeds `web/dist` (gzip-compressed, with ETags) or a placeholder page when the UI was not built. |
| [`mirage-cli`](../crates/mirage-cli) | binary `mirage` | `run`/`serve` host an engine and a server in one process; the other commands are clients of a running instance (discovered through `instance.json`) or work offline on the data directory. |
| [`mirage-desktop`](../crates/mirage-desktop) | binary `mirage-desktop` | The native desktop app: wxWidgets (statically linked, through the `wxdragon` binding) for the window, menu bar, toolbar, virtual report list, status bar, stock dialogs, tray icon and notifications; the engine in-process; single instance, `.torrent` association, launch at login (`auto-launch`), English/French from the OS locale. Not a default workspace member (building wxWidgets needs a C++ toolchain, CMake, Ninja, libclang and, on Linux, the GTK 3 development packages). |
| [`web`](../web) | Svelte 5 + TypeScript | The browser UI served by `mirage-server`: one plain, system-styled page (toolbar, sortable virtualised table, status bar, `<dialog>` settings) over the HTTP API and the event stream. |

Dependency rules: front-ends depend on `mirage-core`; only the CLI depends on `mirage-server`;
nothing depends on the CLI or the desktop crate. TLS is rustls with the ring provider everywhere
(no OpenSSL), so the CLI cross-compiles to static musl binaries.

## The engine: one actor

`Engine::spawn` starts a single Tokio task, the actor, which owns every piece of mutable state:
the configuration, the torrent table, the seeding session, per-torrent announce schedules and
statistics. Nothing is shared behind locks; the rest of the program talks to it through an
`EngineHandle`.

```mermaid
flowchart TB
    handles["EngineHandle (cloneable)<br/>snapshot · start · stop · update_config<br/>add_torrent · remove_torrent · shutdown"]
    actor(("Actor loop<br/>tokio::select!"))
    subscribers["Subscribers<br/>(WebSocket sessions, CLI log,<br/>desktop event forwarder)"]
    tasks["Spawned tasks<br/>announces · stopped jobs · directory scans · IP discovery"]
    fs["File system watcher<br/>torrents/ and clients/"]

    handles -->|"Command + oneshot reply (mpsc)"| actor
    tasks -->|"Internal messages (mpsc)"| actor
    fs -->|"DirChange (debounced)"| actor
    actor -->|"Event (broadcast)"| subscribers
    actor -->|spawns| tasks
```

The loop waits on, in priority order: results from its own tasks, commands from handles, file
system notifications, and the next timer (announce due, speed refresh, statistics tick, periodic
rescan, IP refresh). Slow work never runs in the loop itself: announces run in spawned tasks
(bounded by a semaphore of 16 concurrent announces), directory scans and file writes run on the
blocking pool, and results come back as messages tagged with a session generation and an
activation number so stale results are ignored.

Observers subscribe to a broadcast channel of `Event`s, then call `snapshot()`; a subscriber that
lags and loses events takes a new snapshot. This is exactly what the WebSocket stream and the
desktop event forwarder do for the UI.

Startup (`Engine::spawn`): take the exclusive lock on `<data-dir>/instance.lock` (one engine per
data directory, across processes) and delete any `instance.json` left by a crashed engine, create
the directory layout (mode `0700` on Unix; files Mirage writes are `0600`) and a default
`config.json` if needed, load the configuration and `state.json`, scan `torrents/`, bind the peer
port (the one requested, else the one in `state.json`, else a random one; TCP, plus UDP sockets
for UDP trackers), start the directory watcher, then spawn the actor. Seeding only begins with
`start()`. The watcher also covers `config.json`: an edited file is applied like a configuration
change from a front-end.

## From a torrent file to an announce

```mermaid
sequenceDiagram
    participant FS as torrents/
    participant A as Engine actor
    participant T as Announce task
    participant TR as Tracker

    FS->>A: new file (watcher, or 30 s rescan)
    A->>A: parse metainfo (blocking pool), insert as inactive
    Note over A: start(): load profile, build transport,<br/>draw global speed, fill simultaneousSeed slots
    A->>T: spawn announce(started)
    T->>TR: GET /announce?info_hash=…&event=started (verbatim headers) or UDP connect + announce
    TR-->>T: interval, seeders, leechers
    T-->>A: Announced {result}
    A->>A: update swarm figures, reschedule, recompute speeds
    loop every interval
        A->>T: spawn announce (no event), uploaded = accumulated bytes
    end
    Note over A: stop(), removal, ratio reached…
    A->>T: stopped job (after the previous announce of the torrent)
    T->>TR: event=stopped
```

1. **Library.** `torrents/` is watched (debounced notifications) and rescanned every 30 seconds.
   Files are parsed on the blocking pool; a file that stays invalid for 2 seconds is moved to
   `archived/` (a file still being copied gets a second chance). Torrents added through a
   front-end are validated, written into `torrents/` under a sanitised unique name (claimed
   atomically with a hard link, so concurrent writers never replace each other's files), and
   registered directly. Parsing is bounded: at most 3 million bencode values per file, 200
   trackers of at most 2048 bytes each per torrent.
2. **Session start.** `start()` re-reads `config.json`, loads the profile (user directory first,
   then bundled) and builds the tracker transport (with the proxy, if any). Up to
   `simultaneousSeed` torrents are activated; the others wait and take the place of torrents that
   leave.
3. **Identity.** The profile's generators produce the peer id and `key` with JOAL's refresh
   policies (`NEVER`, `ALWAYS`, `TIMED`, `TORRENT_PERSISTENT`…). If the query template uses `{ip}`, the
   external IPv4 address is discovered through public echo services (through the proxy), and
   refreshed every 90 minutes; `{ipv6}` uses the machine's global IPv6 address.
4. **Request.** The query template is rendered with JOAL's semantics and the profile's URL encoder.
   - HTTP(S): one connection per request; the request head is written verbatim (request line,
     `Host`, then exactly the profile's headers in order and case); responses are parsed with
     strict limits, chunked and gzip/deflate bodies included, redirects followed (but never from
     `https` to `http`, which would send the passkey in clear).
   - UDP (BEP 15, with BEP 41 URL data): exchanges leave from the peer port, connection ids are
     cached for a minute, retransmissions back off from 15 s. Refused when a proxy is set.
5. **Response.** Seeders (minus ourselves) and leechers update the torrent and its weight; the
   next announce is scheduled after the tracker's interval (at least 60 s). On failure the next
   tracker of the torrent is tried after the known interval, or after an exponential backoff when
   none is known; 5 failures in a row archive the torrent. Text from trackers (failure reasons,
   warnings) is stripped of control and bidirectional characters and cut to 300 bytes before it
   reaches logs, events or terminals, and announce URLs are only ever displayed redacted (query
   dropped, secret-looking path segments masked), so passkeys stay out of logs and error
   messages.
6. **Bandwidth.** A global speed drawn in `[minUploadRate, maxUploadRate)` (redrawn every 20
   minutes or when the bounds change) is split between active torrents in proportion to JOAL's
   weight, `100 × r² × leechers` with `r = leechers / (seeders + leechers)`. Upload is integrated
   over wall-clock time without drift; the value sent to the tracker is the accumulated total of
   the tracker session.
7. **Leaving.** Removal, ratio reached, no leechers (when `keepTorrentWithZeroLeechers` is
   false), too many failures, or the end of the session send `stopped`. Announces of one torrent
   are serialised in a "lane": a `stopped` always waits for the previous announce of that torrent,
   so it can never land before a `started` and leave the tracker believing we are still there.
   Session stop and shutdown bound the `stopped` announces to 10 seconds.

## Front-ends and transports

| | CLI headless | Web UI | Desktop app |
|---|---|---|---|
| Process | `mirage run` | `mirage serve` (`run --web`) | `mirage-desktop` |
| Engine | in-process | in-process | in-process |
| Transport to the engine | control endpoint: the same HTTP API, loopback, random port and token | HTTP REST + WebSocket (`/api/v1`) | none: direct `EngineHandle` calls and event subscription, in the same process |
| Discovery | `<data-dir>/instance.json` | URL + token printed at startup (and in `instance.json`) | none needed |
| Auth | bearer token | bearer token (HTTP), auth frame (WebSocket) | none needed (nothing is exposed; second launches use a token-protected loopback socket, see below) |

**HTTP.** The server is axum on hyper, behind a hand-written accept loop that enforces global and
per-client connection limits and header timeouts, checks the request's host against the allowed
hosts (DNS rebinding) and the path prefix before routing, and drains connections and WebSocket
sessions on shutdown. The API and the event stream are documented in [api.md](api.md).

**CLI management commands.** `status`, `start`, `stop`, `torrents` and `config` first check the
data directory's lock. If it is free, no instance runs: a stale `instance.json` is removed without
being contacted, and the commands work on the files directly (`config set` validates and writes
`config.json`, `torrents add` copies into `torrents/`, `torrents rm` moves to `archived/`). If it
is held, they read `instance.json`, probe `/health` without the token, and use the API with the
stored token; `status --watch` follows the event stream. A lock held without `instance.json`
means the desktop app (or `run --no-control`) owns the directory: `status`, `start` and `stop`
exit with status 3, while the file-based commands still work and the running engine picks their
changes up through its watcher. `--url` with `--token-file`/`--token` targets a remote instance
over HTTP(S), with a warning when the token would travel in clear to another machine.

**Desktop app.** Two threads, and no HTTP:

```text
 UI thread (wxWidgets)            Tokio runtime (background thread)
   ── Command ─────────────────►  command loop ──► EngineHandle
   ◄── call_after ◄── Message ◄── event forwarder ◄──┘ subscribe()
```

A Tokio runtime on a background thread owns the engine. The UI thread sends it `Command`s (start,
stop, add files, remove, shutdown); the settings dialog calls `EngineHandle::update_config`, the
same operation as `PUT /config`, and waits for it with a timeout. An event forwarder subscribes
to the engine's broadcast channel before taking its first snapshot and passes snapshots, events
and command
failures back as `Message`s, queued on a channel and drained on the UI thread through wxWidgets'
`call_after`; when it lags behind the broadcast channel, it sends a fresh snapshot. The UI keeps
its own model (sorted rows, global figures) and redraws only the rows that changed (the list is
a virtual report list).

Files given to the app (launch arguments, drag and drop, the file picker, macOS "open file") are
read in the engine runtime, limited to regular local `.torrent` files (network paths are refused)
and added through `EngineHandle`. Single instance: the first instance of a user session takes an
OS lock on `desktop.lock` in its per-user state directory and listens on a loopback port with a
random token, both recorded in `desktop-endpoint.json` (written as a private file); a second
launch sends it `{token, cwd, args}` and exits, which is how file associations, "Open with" and
`mirage-desktop --quit` reach the running app. Preferences (window geometry, sort order, start
minimised, seed on launch) are in `<data-dir>/desktop.json`; launch at login is read back from
the OS registration (a `HKCU\…\Run` value, a `LaunchAgent` or an XDG autostart entry) rather
than stored. Quitting, and the end of the OS session, stop the engine with a bounded wait so the
`stopped` announces go out.

## Deliberate differences from JOAL

| Topic | JOAL | Mirage |
|---|---|---|
| Runtime | Java, Spring Boot | One native binary; the profiles and the UI are compiled in |
| Tracker protocols | HTTP(S) only | HTTP(S) and UDP (BEP 15/41) |
| HTTP requests | Generic HTTP client | Hand-written HTTP/1.1: headers verbatim, announce URL never normalised |
| Proxy | JVM system properties | `proxy` key in `config.json` (HTTP, HTTPS, SOCKS5, credentials); UDP refused rather than leaked |
| Peer port | Reported to trackers | Also really listened on, and kept across restarts (`state.json`) |
| Profiles | Unknown query placeholders fail at announce time | Profiles fully validated when loaded |
| UI protocol | STOMP over WebSocket | REST API + one-way JSON event stream; the desktop app uses the engine in-process |
| UI location | `/<prefix>/ui/` | `/<prefix>/` |
| Management | Web UI | Web UI, desktop app, and CLI commands (local or remote) |
| Desktop app | Separate Electron project | Native wxWidgets app in the same repository, sharing the engine |

Mirage also adds guarantees of its own: per-torrent announce lanes (a `stopped` never races a
`started`), one engine per data directory (an OS file lock shared by the CLI and the desktop
app), and live configuration changes where only a new client or proxy waits for the next start
(`restartRequired`).

Compatibility is kept where it matters to users: the data directory layout, `config.json` keys,
units and validation, the `.client` format and the bundled profiles, the bandwidth model, and the
removal rules.

## Build and release

- `crates/mirage-core/build.rs` embeds `resources/clients/*.client`;
  `crates/mirage-server/build.rs` embeds `web/dist` (override with `MIRAGE_WEB_DIST`). Build the
  UI before the Rust crates.
- CI ([`.github/workflows/ci.yml`](../.github/workflows/ci.yml)): web checks, rustfmt, clippy with
  `-D warnings`, tests on Linux and Windows (macOS on `main`), the desktop crate on Linux, a smoke
  test of the built binary, and the container build when its files change.
- Release ([`.github/workflows/release.yml`](../.github/workflows/release.yml)), on a `v*` tag:
  the SPA once, then one job per OS building the CLI (Linux musl x86_64/arm64 with
  `cargo-zigbuild`, macOS arm64/x86_64, Windows x64) and the desktop app (wxWidgets built from
  source by `wxdragon-sys`, with its C++ build cached; packaged by `cargo-packager` as NSIS and MSI
  installers, a universal macOS app and `.dmg`, a `.deb` and an AppImage, plus `cargo-generate-rpm`
  for the `.rpm`), then a final job that publishes the container image (from the musl binaries),
  `SHA256SUMS` and the GitHub Release only if everything succeeded. Nothing is code-signed.
