# Mirage HTTP and WebSocket API

This is the API served by `mirage serve` / `mirage run --web` (and, without the UI, by the control
endpoint of `mirage run`). The web UI and the CLI's management commands use nothing else. It is
implemented in [`crates/mirage-server`](../crates/mirage-server/src); the JSON model is defined in
[`crates/mirage-core/src/model.rs`](../crates/mirage-core/src/model.rs).

The desktop app does not use HTTP: its UI calls the same operations through Tauri IPC commands
with the same JSON payloads (see [architecture.md](architecture.md#front-ends-and-transports)).

## Contents

- [Base URL and path prefix](#base-url-and-path-prefix)
- [Authentication](#authentication)
- [Conventions](#conventions)
- [Errors](#errors)
- [Endpoints](#endpoints)
- [Event stream (WebSocket)](#event-stream-websocket)
- [Data model](#data-model)
- [Limits](#limits)

## Base URL and path prefix

```text
http://<host>:<port>{prefix}/api/v1
```

`{prefix}` is empty by default, or `/<name>` when the server runs with `--path-prefix <name>`
(`MIRAGE_PATH_PREFIX`; 1 to 128 characters among `A-Z a-z 0-9 - _`). With a prefix:

- `{prefix}/` serves the web UI and `{prefix}/api/v1/...` the API;
- `{prefix}` (no trailing slash) answers `308 Permanent Redirect` to `{prefix}/`;
- every other path answers `404` with an empty body and no revealing header.

The UI uses relative URLs only, so it works under any prefix and behind a reverse proxy that
mounts it under a sub-path.

The running `mirage run` writes its base URL (UI root, ending with `/`) and token to
`<data-dir>/instance.json`:

```json
{
  "pid": 4242,
  "url": "http://127.0.0.1:8080/s3cret/",
  "token": "…",
  "startedAt": "2026-12-09T10:00:00Z",
  "version": "0.1.0",
  "webUi": true
}
```

## Authentication

Every endpoint except `GET /health` requires the token:

```http
Authorization: Bearer <token>
```

The scheme is case-insensitive; the token is compared in constant time. A missing or wrong token
gives `401 unauthorized`. The event stream authenticates in-band instead (see
[below](#event-stream-websocket)).

**Brute-force damper.** A client (an IPv4 address, or an IPv6 /64 network) that presents a wrong
token 10 times within 60 seconds is refused with `429 too_many_requests` and a `Retry-After`
header (seconds) until that window ends, whatever token it presents. Requests without any token
are refused but not counted. Behind a reverse proxy all clients share the proxy's address, and
therefore one counter.

The static UI files are served without authentication; the UI asks for the token (or reads it
from a `#token=<token>` URL fragment) and keeps it in the browser's local storage.

## Conventions

- JSON bodies, `camelCase` keys, UTF-8.
- Timestamps: RFC 3339 UTC strings (`"2026-12-09T10:00:00Z"`).
- Sizes and counters: bytes (integers). Speeds: bytes per second (integers).
- `infoHash`: the v1 info hash, 40 lowercase hexadecimal characters.
- Configuration rates (`minUploadRate`, `maxUploadRate`) are in kB/s with 1 kB = 1000 bytes, as in
  JOAL.
- `204` responses have an empty body.
- API responses carry `Cache-Control: no-store`.

## Errors

Errors have a JSON body:

```json
{ "error": { "code": "invalid_config", "message": "invalid configuration: maxUploadRate must be greater or equal to minUploadRate" } }
```

| Status | `code` | When |
|---|---|---|
| 400 | `bad_request` | Malformed request: unreadable body, a non-WebSocket request to `/events`. |
| 400 | `invalid_config` | `PUT /config` with malformed JSON, a rule violation, or an unknown or invalid client profile. |
| 400 | `invalid_torrent` | `POST /torrents` with a body that is not `multipart/form-data`, no `file` part, or a file that is not a valid `.torrent`. |
| 401 | `unauthorized` | Missing or wrong token. |
| 403 | `forbidden` | WebSocket upgrade whose `Origin` does not name the same host as `Host`. |
| 404 | `not_found` | Unknown torrent, or unknown endpoint under `/api/v1`. |
| 409 | `conflict` | The torrent is already present (same info hash). |
| 413 | `payload_too_large` | Body over the [limits](#limits). |
| 429 | `too_many_requests` | Locked out by the brute-force damper (see `Retry-After`). |
| 500 | `internal` | I/O failure, engine not running. |
| 503 | `internal` | The request took longer than 60 s, or too many event streams are open. |

`unauthorized`, `too_many_requests`, `bad_request` and `forbidden` come from the HTTP layer; the
other codes are the engine's error codes, shared with the desktop IPC and the CLI. Clients should
treat unknown codes as generic failures of the given HTTP status.

Paths outside `/api/v1` that are not UI files get an empty `404`; UI files only accept `GET` and
`HEAD` (`405` otherwise).

## Endpoints

Examples use these shell variables:

```sh
BASE=http://127.0.0.1:8080/api/v1      # add the prefix if any: http://127.0.0.1:8080/s3cret/api/v1
AUTH="Authorization: Bearer $MIRAGE_TOKEN"
```

### `GET /health`

No authentication. Liveness probe.

```sh
curl -s "$BASE/health"
# {"status":"ok"}
```

### `GET /state`

The full [snapshot](#snapshot): seeding state, configuration, available profiles, global figures
and every torrent.

```sh
curl -s -H "$AUTH" "$BASE/state"
```

### `POST /seeding/start`, `POST /seeding/stop`

Start or stop the seeding session; `204`. Both are idempotent. Starting re-reads `config.json`
and fails with `400 invalid_config` if it is invalid or names an unknown profile. Stopping sends
`stopped` announces (bounded to about 10 s) before answering.

```sh
curl -s -X POST -H "$AUTH" "$BASE/seeding/stop" -o /dev/null -w '%{http_code}\n'
# 204
```

### `GET /config`

The current [configuration](#config).

### `PUT /config`

Replace the configuration. The body is a complete `Config` object: `minUploadRate`,
`maxUploadRate`, `simultaneousSeed`, `client` and `keepTorrentWithZeroLeechers` are required,
`uploadRatioTarget` defaults to `-1` and `proxy` to `null`; unknown keys are ignored. The
configuration is validated (including that the profile exists and loads), saved to `config.json`
and applied; the response is the configuration as applied.

Changes apply live, except `client` and `proxy`, which take effect at the next start: until then
the snapshot has `restartRequired: true`. A `configChanged` event is broadcast.

```sh
curl -s -X PUT -H "$AUTH" -H 'Content-Type: application/json' "$BASE/config" -d '{
  "minUploadRate": 50, "maxUploadRate": 200, "simultaneousSeed": 5,
  "client": "qbittorrent-5.3.0.client", "keepTorrentWithZeroLeechers": true,
  "uploadRatioTarget": -1, "proxy": null
}'
```

Validation rules: `maxUploadRate >= minUploadRate`; `simultaneousSeed >= 1`; `client` is a
`.client` file name that exists in `<data-dir>/clients/` or among the bundled profiles;
`uploadRatioTarget >= 0` or exactly `-1`; `proxy` is `null` or an `http://`, `https://`,
`socks5://` or `socks5h://` URL (optional `user:pass@`, no path).

### `GET /clients`

The sorted names of the available profiles (bundled and user-provided).

```sh
curl -s -H "$AUTH" "$BASE/clients"
# ["bittorrent-7.10.1_43917.client", "bittorrent-7.10.3_44359.client", ...]
```

### `GET /torrents`

Every torrent of `<data-dir>/torrents/`, active or not, as an array of [`Torrent`](#torrent)
sorted by name.

### `POST /torrents`

Add `.torrent` files: a `multipart/form-data` body with one or more parts named `file` (other
parts are ignored). Every part is parsed first; if any is not a valid torrent, nothing is added
(`400 invalid_torrent`). The files are then written into `torrents/` (the part's file name is
sanitised and made unique) and registered one by one; `201` with the added torrents.

A torrent whose info hash is already present gives `409 conflict`; files of the same request
registered before it stay added.

```sh
curl -s -H "$AUTH" -F file=@ubuntu-24.04.iso.torrent -F file=@debian-13.torrent "$BASE/torrents"
```

### `DELETE /torrents/{infoHash}`

Remove a torrent: `stopped` is announced if it was active, and its file is moved to
`torrents/archived/`; `204`. The info hash is case-insensitive; an unknown or malformed one gives
`404 not_found`.

```sh
curl -s -X DELETE -H "$AUTH" "$BASE/torrents/c12fe1c06bba254a9dc9f519b335aa7c1367a88a"
```

## Event stream (WebSocket)

`GET /events` upgrades to a WebSocket (no `Authorization` header needed for the upgrade).

1. The `Origin` header, when present, must name the same host as the `Host` header (ports and
   schemes are ignored), otherwise the upgrade is refused with `403 forbidden`. Browsers always
   send `Origin`; other clients usually do not and are accepted. A reverse proxy must therefore
   forward the original `Host`.
2. Within 5 seconds the client sends its first text frame:

   ```json
   { "type": "auth", "token": "<token>" }
   ```

   A wrong token, a malformed frame or no frame in time closes the socket with code **4401**
   (wrong tokens count towards the brute-force damper).
3. The server answers with the current state:

   ```json
   { "type": "snapshot", "snapshot": { "version": "0.1.0", "seeding": true, "...": "..." } }
   ```

4. Then every engine [event](#event) is sent as one JSON text frame. The client never needs to
   send anything else; client frames after the auth frame are ignored (at most 16 KiB each).

If the client falls behind and events are dropped, the server sends a fresh `snapshot` frame and
continues from there: replace the local state with it. The server pings every 20 seconds and drops
a client that has not answered (any frame, including pongs) for 50 seconds. On shutdown it closes
with code `1001`. At most 64 streams can be open at once (`503` beyond).

Example with [websocat](https://github.com/vi/websocat):

```sh
(echo "{\"type\":\"auth\",\"token\":\"$MIRAGE_TOKEN\"}"; cat) | websocat ws://127.0.0.1:8080/api/v1/events
```

Or with the CLI: `mirage status --watch --json` prints every frame as one line.

## Data model

### Snapshot

```jsonc
{
  "version": "0.1.0",               // mirage-core version
  "seeding": true,                  // a seeding session is running
  "restartRequired": false,         // client or proxy changed since the session started
  "client": {                       // the running session's client; null when not seeding
    "file": "qbittorrent-5.3.0.client",
    "userAgent": "qBittorrent/5.3.0"
  },
  "config": { /* Config */ },
  "availableClients": ["bittorrent-7.10.1_43917.client", "..."],
  "globalSpeed": 153600,            // current global upload budget, bytes/s (0 when stopped)
  "totalUploaded": 1048576,         // bytes uploaded this session over all torrents (monotonic)
  "torrents": [ /* Torrent, sorted by name */ ]
}
```

### Config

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

See the [configuration reference](../README.md#configuration) for the meaning of each key.

### Torrent

```jsonc
{
  "infoHash": "c12fe1c06bba254a9dc9f519b335aa7c1367a88a",
  "name": "ubuntu-24.04.iso",
  "size": 6114656256,               // bytes
  "active": true,                   // held by the session (announcing)
  "speed": 51200,                   // bytes/s; 0 when inactive
  "uploaded": 1048576,              // bytes reported for the current (or last) tracker session
  "seeders": 120,                   // other seeders at the last successful announce; null before
  "leechers": 14,                   // null before the first successful announce
  "tracker": "tracker.example.org", // host of the tracker in use; null if none is usable
  "interval": 1800,                 // seconds, last interval given by the tracker; null if unknown
  "lastAnnounce": {                 // null if never announced this session
    "at": "2026-12-09T10:00:00Z",
    "event": "started",             // "started" | "none" | "stopped" | "completed"
    "ok": true,
    "error": null                   // message when ok is false
  },
  "nextAnnounceAt": "2026-12-09T10:30:00Z", // null when inactive or while announcing
  "consecutiveFailures": 0
}
```

### Event

Events are tagged with `type`:

| `type` | Fields | Meaning |
|---|---|---|
| `seedingStarted` | `client: {file, userAgent}` | A seeding session started. |
| `seedingStopped` | | The session stopped (after the `stopped` announces). |
| `configChanged` | `config`, `restartRequired` | The configuration changed. |
| `clientsChanged` | `availableClients` | The list of profiles changed (files added to or removed from `clients/`). |
| `torrentAdded` | `torrent` | A torrent appeared (API, CLI, desktop, or a file dropped into `torrents/`). |
| `torrentUpdated` | `torrent` | Any change of a torrent other than pure speed/upload ticks (announce result, activation, schedule). |
| `torrentRemoved` | `infoHash`, `name`, `reason` | A torrent left the list. `reason`: `deleted`, `ratioReached`, `noLeechers`, `tooManyFailures`, `fileRemoved`. All but `fileRemoved` moved the file to `torrents/archived/`. |
| `stats` | `globalSpeed`, `totalUploaded`, `torrents: [{infoHash, speed, uploaded}]` | Speeds were recomputed, or the periodic tick (every 5 s while seeding). Only active torrents are listed. |
| `notice` | `level` (`info`, `warning`, `error`), `message` | A user-facing, non-fatal message. |

```json
{ "type": "torrentRemoved", "infoHash": "c12fe1c06bba254a9dc9f519b335aa7c1367a88a", "name": "ubuntu-24.04.iso", "reason": "ratioReached" }
```

A client keeps an exact copy of the state by applying events to the last snapshot, as the web UI
does: replace a torrent on `torrentAdded`/`torrentUpdated`, drop it on `torrentRemoved`, update
`speed`/`uploaded` of the listed torrents and the global figures on `stats`, and so on. Unknown
event types should be ignored.

## Limits

| Limit | Value |
|---|---|
| `POST /torrents` body | 10 MiB (`413` beyond) |
| Any other request body | 64 KiB (`413` beyond) |
| Request handling time | 60 s (`503` beyond; not applied to `/events`) |
| Time to send the request headers | 15 s |
| Simultaneous HTTP connections | 256 (further clients wait) |
| Simultaneous event streams | 64 (`503` beyond) |
| WebSocket auth frame deadline | 5 s |
| Token | 1 to 512 printable ASCII characters, no spaces |
