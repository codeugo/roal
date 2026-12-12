//! End-to-end tests: the real server on port 0 over a real engine on a temporary data directory.
//! No tracker is ever contacted: seeding stays stopped, or the data directory has no torrent.

// Test code: a panic is the failure report.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use http_body_util::{BodyExt as _, Full};
use hyper::body::Bytes;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, Request, StatusCode};
use roal_core::{DataDir, Engine, EngineHandle, EngineOptions, Metainfo};
use roal_server::{PathPrefix, RunningServer, SecretToken, Server, ServerConfig};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

const TOKEN: &str = "test-token";

/// A tiny valid single-file torrent (its tracker is a closed local port).
fn torrent(name: &str, size: u64) -> Vec<u8> {
    let announce = "http://127.0.0.1:9/announce";
    let pieces = size.div_ceil(16384).max(1);
    let mut out = format!(
        "d8:announce{}:{announce}4:infod6:lengthi{size}e4:name{}:{name}12:piece lengthi16384e6:pieces{}:",
        announce.len(),
        name.len(),
        pieces * 20
    )
    .into_bytes();
    out.extend(std::iter::repeat_n(
        0_u8,
        usize::try_from(pieces * 20).unwrap(),
    ));
    out.extend_from_slice(b"ee");
    out
}

struct Harness {
    _dir: tempfile::TempDir,
    data: DataDir,
    engine: EngineHandle,
    server: RunningServer,
}

impl Harness {
    async fn start(configure: impl FnOnce(&mut ServerConfig)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = DataDir::new(dir.path());
        let mut options = EngineOptions::default();
        options.ip_discovery = false;
        options.listen_port = Some(0);
        options.stats_interval = Duration::from_millis(200);
        let engine = Engine::spawn(data.clone(), options).await.unwrap();
        let mut config = ServerConfig::new(
            "127.0.0.1:0".parse().unwrap(),
            SecretToken::new(TOKEN).unwrap(),
        );
        configure(&mut config);
        let server = Server::bind(config, engine.clone()).await.unwrap();
        Self {
            _dir: dir,
            data,
            engine,
            server,
        }
    }

    fn addr(&self) -> SocketAddr {
        self.server.local_addr()
    }

    async fn stop(self) {
        self.server.shutdown().await;
        self.engine.shutdown().await.unwrap();
    }
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {:?}", String::from_utf8_lossy(&self.body)))
    }

    fn error_code(&self) -> String {
        self.json()["error"]["code"].as_str().unwrap().to_owned()
    }
}

async fn send(addr: SocketAddr, request: Request<Full<Bytes>>) -> Reply {
    let stream = TcpStream::connect(addr).await.unwrap();
    let (mut sender, connection) = hyper::client::conn::http1::handshake(hyper_util_io(stream))
        .await
        .unwrap();
    tokio::spawn(connection);
    let response = sender.send_request(request).await.unwrap();
    let (parts, body) = response.into_parts();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body: body.collect().await.unwrap().to_bytes(),
    }
}

fn hyper_util_io(stream: TcpStream) -> hyper_util::rt::TokioIo<TcpStream> {
    hyper_util::rt::TokioIo::new(stream)
}

fn request(method: Method, path: &str, token: Option<&str>) -> hyper::http::request::Builder {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "127.0.0.1");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    builder
}

async fn get(addr: SocketAddr, path: &str, token: Option<&str>) -> Reply {
    send(
        addr,
        request(Method::GET, path, token)
            .body(Full::default())
            .unwrap(),
    )
    .await
}

async fn call(addr: SocketAddr, method: Method, path: &str) -> Reply {
    send(
        addr,
        request(method, path, Some(TOKEN))
            .body(Full::default())
            .unwrap(),
    )
    .await
}

async fn put_json(addr: SocketAddr, path: &str, body: &Value) -> Reply {
    let request = request(Method::PUT, path, Some(TOKEN))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap();
    send(addr, request).await
}

async fn upload(addr: SocketAddr, prefix: &str, files: &[(&str, &[u8])]) -> Reply {
    let boundary = "roal-test-boundary";
    let mut body = Vec::new();
    for (name, bytes) in files {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
                 Content-Type: application/x-bittorrent\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    let request = request(
        Method::POST,
        &format!("{prefix}/api/v1/torrents"),
        Some(TOKEN),
    )
    .header(
        header::CONTENT_TYPE,
        format!("multipart/form-data; boundary={boundary}"),
    )
    .body(Full::new(Bytes::from(body)))
    .unwrap();
    send(addr, request).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rest_api_contract() {
    let h = Harness::start(|_| {}).await;
    let addr = h.addr();

    // Health needs no token.
    let health = get(addr, "/api/v1/health", None).await;
    assert_eq!(health.status, StatusCode::OK);
    assert_eq!(health.json(), json!({ "status": "ok" }));
    assert_eq!(health.headers[header::CACHE_CONTROL], "no-store");

    // Every other route does. A wrong token goes through the same check, but it counts towards
    // the lockout of guessing clients (10 per address, see `failed_authentication_is_damped`):
    // it is tried on the first routes only.
    for (index, (method, path)) in [
        (Method::GET, "/api/v1/state"),
        (Method::POST, "/api/v1/seeding/start"),
        (Method::POST, "/api/v1/seeding/stop"),
        (Method::GET, "/api/v1/config"),
        (Method::PUT, "/api/v1/config"),
        (Method::GET, "/api/v1/clients"),
        (Method::GET, "/api/v1/torrents"),
        (Method::POST, "/api/v1/torrents"),
        (
            Method::DELETE,
            "/api/v1/torrents/c12fe1c06bba254a9dc9f519b335aa7c1367a88a",
        ),
        (
            Method::POST,
            "/api/v1/torrents/c12fe1c06bba254a9dc9f519b335aa7c1367a88a/pause",
        ),
        (
            Method::POST,
            "/api/v1/torrents/c12fe1c06bba254a9dc9f519b335aa7c1367a88a/resume",
        ),
        (
            Method::GET,
            "/api/v1/torrents/c12fe1c06bba254a9dc9f519b335aa7c1367a88a/announces",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let tokens: &[Option<&str>] = if index < 10 {
            &[None, Some("wrong")]
        } else {
            &[None]
        };
        for &token in tokens {
            let reply = send(
                addr,
                request(method.clone(), path, token)
                    .body(Full::default())
                    .unwrap(),
            )
            .await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{method} {path}");
            assert_eq!(reply.error_code(), "unauthorized");
            assert_eq!(reply.headers[header::CONTENT_TYPE], "application/json");
        }
    }

    // State.
    let state = get(addr, "/api/v1/state", Some(TOKEN)).await;
    assert_eq!(state.status, StatusCode::OK);
    let snapshot = state.json();
    assert_eq!(snapshot["seeding"], false);
    assert_eq!(snapshot["client"], Value::Null);
    assert_eq!(snapshot["torrents"], json!([]));
    assert!(snapshot["availableClients"].as_array().unwrap().len() >= 96);

    // Clients.
    let clients = get(addr, "/api/v1/clients", Some(TOKEN)).await.json();
    assert_eq!(clients, snapshot["availableClients"]);

    // Config: read, update, reject invalid values and malformed bodies.
    let mut config = get(addr, "/api/v1/config", Some(TOKEN)).await.json();
    assert_eq!(config, snapshot["config"]);
    config["simultaneousSeed"] = json!(7);
    let applied = put_json(addr, "/api/v1/config", &config).await;
    assert_eq!(applied.status, StatusCode::OK);
    assert_eq!(applied.json()["simultaneousSeed"], 7);
    assert_eq!(h.data.load_config().unwrap().simultaneous_seed, 7);
    config["maxUploadRate"] = json!(1);
    config["minUploadRate"] = json!(2);
    let invalid = put_json(addr, "/api/v1/config", &config).await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid.error_code(), "invalid_config");
    assert!(
        invalid.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains("maxUploadRate")
    );
    let unknown_client = put_json(
        addr,
        "/api/v1/config",
        &json!({ "minUploadRate": 1, "maxUploadRate": 2, "simultaneousSeed": 1,
                 "client": "nope-1.0.client", "keepTorrentWithZeroLeechers": true }),
    )
    .await;
    assert_eq!(unknown_client.error_code(), "invalid_config");
    let malformed = put_json(addr, "/api/v1/config", &json!("not a config")).await;
    assert_eq!(malformed.status, StatusCode::BAD_REQUEST);
    assert_eq!(malformed.error_code(), "invalid_config");

    // Torrents: upload, list, duplicates, invalid files, removal.
    let first = torrent("first", 100_000);
    let added = upload(addr, "", &[("first.torrent", &first)]).await;
    assert_eq!(added.status, StatusCode::CREATED);
    let added = added.json();
    let hash = Metainfo::from_bytes(&first)
        .unwrap()
        .info_hash()
        .to_string();
    assert_eq!(added[0]["infoHash"], hash);
    assert_eq!(added[0]["name"], "first");
    assert_eq!(added[0]["size"], 100_000);
    assert!(h.data.torrents_dir().join("first.torrent").is_file());

    let batch = upload(
        addr,
        "",
        &[
            ("a.torrent", &torrent("a", 10)),
            ("b.torrent", &torrent("b", 20)),
        ],
    )
    .await;
    assert_eq!(batch.status, StatusCode::CREATED);
    assert_eq!(batch.json().as_array().unwrap().len(), 2);

    let duplicate = upload(addr, "", &[("again.torrent", &first)]).await;
    assert_eq!(duplicate.status, StatusCode::CONFLICT);
    assert_eq!(duplicate.error_code(), "conflict");

    let garbage = upload(addr, "", &[("bad.torrent", b"not bencode")]).await;
    assert_eq!(garbage.status, StatusCode::BAD_REQUEST);
    assert_eq!(garbage.error_code(), "invalid_torrent");
    // A batch with one invalid file adds nothing.
    let mixed = upload(
        addr,
        "",
        &[
            ("c.torrent", &torrent("c", 1)),
            ("bad.torrent", b"d4:infoi1ee"),
        ],
    )
    .await;
    assert_eq!(mixed.error_code(), "invalid_torrent");
    let not_multipart = put_json(addr, "/api/v1/torrents", &json!({})).await;
    assert_eq!(not_multipart.status, StatusCode::METHOD_NOT_ALLOWED);

    let listed = get(addr, "/api/v1/torrents", Some(TOKEN)).await.json();
    let names: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["a", "b", "first"]);

    let removed = call(addr, Method::DELETE, &format!("/api/v1/torrents/{hash}")).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    assert!(removed.body.is_empty());
    assert!(!h.data.torrents_dir().join("first.torrent").exists());
    assert!(!h.data.archive_dir().join("first.torrent").exists());
    let again = call(addr, Method::DELETE, &format!("/api/v1/torrents/{hash}")).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    assert_eq!(again.error_code(), "not_found");
    let bogus = call(addr, Method::DELETE, "/api/v1/torrents/not-a-hash").await;
    assert_eq!(bogus.error_code(), "not_found");

    // Unknown API routes get the JSON envelope.
    let unknown = get(addr, "/api/v1/nope", Some(TOKEN)).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(unknown.error_code(), "not_found");

    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn seeding_start_and_stop() {
    // No torrent: starting a session contacts no tracker.
    let h = Harness::start(|_| {}).await;
    let addr = h.addr();
    let started = call(addr, Method::POST, "/api/v1/seeding/start").await;
    assert_eq!(started.status, StatusCode::NO_CONTENT);
    assert!(started.body.is_empty());
    let state = get(addr, "/api/v1/state", Some(TOKEN)).await.json();
    assert_eq!(state["seeding"], true);
    assert!(state["client"]["userAgent"].is_string());
    // Idempotent.
    assert_eq!(
        call(addr, Method::POST, "/api/v1/seeding/start")
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let stopped = call(addr, Method::POST, "/api/v1/seeding/stop").await;
    assert_eq!(stopped.status, StatusCode::NO_CONTENT);
    assert_eq!(
        get(addr, "/api/v1/state", Some(TOKEN)).await.json()["seeding"],
        false
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pausing_and_resuming_torrents() {
    // Seeding stays stopped: no tracker is contacted.
    let h = Harness::start(|_| {}).await;
    let addr = h.addr();
    let bytes = torrent("held", 1000);
    assert_eq!(
        upload(addr, "", &[("held.torrent", &bytes)]).await.status,
        StatusCode::CREATED
    );
    let hash = Metainfo::from_bytes(&bytes)
        .unwrap()
        .info_hash()
        .to_string();
    let listed = get(addr, "/api/v1/torrents", Some(TOKEN)).await.json();
    assert_eq!(listed[0]["paused"], false);
    let mut socket = open_socket(addr, "/api/v1/events", None).await.unwrap();
    auth(&mut socket, TOKEN).await;
    assert_eq!(next_json(&mut socket).await["type"], "snapshot");

    // Idempotent, any case; the change is broadcast and kept in state.json.
    for path in [
        format!("/api/v1/torrents/{hash}/pause"),
        format!("/api/v1/torrents/{}/pause", hash.to_uppercase()),
    ] {
        let paused = call(addr, Method::POST, &path).await;
        assert_eq!(paused.status, StatusCode::NO_CONTENT, "{path}");
        assert!(paused.body.is_empty());
    }
    let event = next_json(&mut socket).await;
    assert_eq!(event["type"], "torrentUpdated");
    assert_eq!(event["torrent"]["paused"], true);
    let state = get(addr, "/api/v1/state", Some(TOKEN)).await.json();
    assert_eq!(state["torrents"][0]["paused"], true);
    let saved: Value =
        serde_json::from_slice(&std::fs::read(h.data.state_file()).unwrap()).unwrap();
    assert_eq!(saved["paused"], json!([hash]));

    let resumed = call(
        addr,
        Method::POST,
        &format!("/api/v1/torrents/{hash}/resume"),
    )
    .await;
    assert_eq!(resumed.status, StatusCode::NO_CONTENT);
    let event = next_json(&mut socket).await;
    assert_eq!(event["torrent"]["paused"], false);
    assert_eq!(
        call(
            addr,
            Method::POST,
            &format!("/api/v1/torrents/{hash}/resume")
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );

    // Unknown and malformed torrents.
    for path in [
        "/api/v1/torrents/c12fe1c06bba254a9dc9f519b335aa7c1367a88a/pause",
        "/api/v1/torrents/not-a-hash/resume",
    ] {
        let reply = call(addr, Method::POST, path).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(reply.error_code(), "not_found");
    }
    let wrong_method = call(addr, Method::GET, &format!("/api/v1/torrents/{hash}/pause")).await;
    assert_eq!(wrong_method.status, StatusCode::METHOD_NOT_ALLOWED);
    drop(socket);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn announce_log_route() {
    // Seeding stays stopped: the log is empty (its content is tested in roal-core).
    let h = Harness::start(|_| {}).await;
    let addr = h.addr();
    let bytes = torrent("logged", 1000);
    assert_eq!(
        upload(addr, "", &[("logged.torrent", &bytes)]).await.status,
        StatusCode::CREATED
    );
    let hash = Metainfo::from_bytes(&bytes)
        .unwrap()
        .info_hash()
        .to_string();
    for path in [
        format!("/api/v1/torrents/{hash}/announces"),
        format!("/api/v1/torrents/{}/announces", hash.to_uppercase()),
    ] {
        let log = get(addr, &path, Some(TOKEN)).await;
        assert_eq!(log.status, StatusCode::OK, "{path}");
        assert_eq!(log.headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(log.json(), json!([]));
    }
    for path in [
        "/api/v1/torrents/c12fe1c06bba254a9dc9f519b335aa7c1367a88a/announces",
        "/api/v1/torrents/not-a-hash/announces",
    ] {
        let reply = get(addr, path, Some(TOKEN)).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(reply.error_code(), "not_found");
    }
    let wrong_method = call(
        addr,
        Method::POST,
        &format!("/api/v1/torrents/{hash}/announces"),
    )
    .await;
    assert_eq!(wrong_method.status, StatusCode::METHOD_NOT_ALLOWED);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn upload_size_limit() {
    let h = Harness::start(|config| config.max_upload_bytes = 4096).await;
    let big = torrent("big", 16384 * 400); // 8 KB of piece hashes
    let reply = upload(h.addr(), "", &[("big.torrent", &big)]).await;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.error_code(), "payload_too_large");
    // Other bodies have their own (small) limit.
    let huge_config = json!({ "padding": "x".repeat(100_000) });
    let reply = put_json(h.addr(), "/api/v1/config", &huge_config).await;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.error_code(), "payload_too_large");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ui_is_served_with_security_headers_and_caching() {
    let h = Harness::start(|_| {}).await;
    let addr = h.addr();
    let index = get(addr, "/", None).await;
    assert_eq!(index.status, StatusCode::OK);
    assert_eq!(
        index.headers[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    assert_eq!(index.headers[header::CACHE_CONTROL], "no-cache");
    assert_eq!(index.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(index.headers[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(index.headers[header::X_FRAME_OPTIONS], "DENY");
    let csp = index.headers[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(csp.contains("default-src 'self'"), "{csp}");
    assert!(csp.contains("style-src 'self';"), "{csp}");
    assert!(!csp.contains("unsafe-inline"), "{csp}");
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    let html = String::from_utf8(index.body.to_vec()).unwrap();
    assert!(html.contains("<title>ROAL</title>"), "{html}");

    // Conditional requests.
    let etag = index.headers[header::ETAG].clone();
    let revalidated = send(
        addr,
        request(Method::GET, "/", None)
            .header(header::IF_NONE_MATCH, etag)
            .body(Full::default())
            .unwrap(),
    )
    .await;
    assert_eq!(revalidated.status, StatusCode::NOT_MODIFIED);
    assert!(revalidated.body.is_empty());

    // Fingerprinted assets (present when the real UI is embedded) are immutable and gzipped.
    if roal_server::UI_EMBEDDED {
        let script = html
            .split("src=\"./")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .expect("a script tag");
        let gz = send(
            addr,
            request(Method::GET, &format!("/{script}"), None)
                .header(header::ACCEPT_ENCODING, "gzip, br")
                .body(Full::default())
                .unwrap(),
        )
        .await;
        assert_eq!(gz.status, StatusCode::OK);
        assert_eq!(gz.headers[header::CONTENT_ENCODING], "gzip");
        assert_eq!(
            gz.headers[header::CONTENT_TYPE],
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            gz.headers[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        let plain = get(addr, &format!("/{script}"), None).await;
        assert!(plain.headers.get(header::CONTENT_ENCODING).is_none());
        assert!(plain.body.len() > gz.body.len());
    }

    assert_eq!(
        get(addr, "/missing.js", None).await.status,
        StatusCode::NOT_FOUND
    );
    h.stop().await;

    // With iframes allowed, no frame restriction is sent.
    let h = Harness::start(|config| config.allow_iframe = true).await;
    let index = get(h.addr(), "/", None).await;
    assert!(index.headers.get(header::X_FRAME_OPTIONS).is_none());
    let csp = index.headers[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(!csp.contains("frame-ancestors"), "{csp}");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn api_only_mode() {
    let h = Harness::start(|config| config.serve_ui = false).await;
    let index = get(h.addr(), "/", None).await;
    assert_eq!(index.status, StatusCode::NOT_FOUND);
    assert!(index.body.is_empty());
    assert_eq!(
        get(h.addr(), "/api/v1/state", Some(TOKEN)).await.status,
        StatusCode::OK
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn path_prefix_obfuscation() {
    let h = Harness::start(|config| config.path_prefix = Some(PathPrefix::new("s3cret").unwrap()))
        .await;
    let addr = h.addr();
    assert_eq!(h.server.local_url(), format!("http://{addr}/s3cret/"));

    for outside in [
        "/",
        "/index.html",
        "/api/v1/health",
        "/s3cretx/",
        "/S3CRET/",
    ] {
        let reply = get(addr, outside, None).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{outside}");
        assert!(reply.body.is_empty(), "{outside}");
        assert!(
            reply.headers.get(header::CONTENT_TYPE).is_none(),
            "{outside}"
        );
        assert!(
            reply.headers.get(header::CONTENT_SECURITY_POLICY).is_none(),
            "{outside}"
        );
    }
    let redirect = get(addr, "/s3cret?x=1", None).await;
    assert_eq!(redirect.status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(redirect.headers[header::LOCATION], "s3cret/?x=1");

    let index = get(addr, "/s3cret/", None).await;
    assert_eq!(index.status, StatusCode::OK);
    assert!(
        index.headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    assert_eq!(
        get(addr, "/s3cret/api/v1/health", None).await.status,
        StatusCode::OK
    );
    assert_eq!(
        get(addr, "/s3cret/api/v1/state", None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(addr, "/s3cret/api/v1/state", Some(TOKEN)).await.status,
        StatusCode::OK
    );
    let added = upload(addr, "/s3cret", &[("p.torrent", &torrent("p", 5))]).await;
    assert_eq!(added.status, StatusCode::CREATED);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_authentication_is_damped() {
    let h = Harness::start(|_| {}).await;
    let addr = h.addr();
    for _ in 0..10 {
        assert_eq!(
            get(addr, "/api/v1/state", Some("guess")).await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    // Further guesses are throttled: slowed down, then refused with 429...
    let started = std::time::Instant::now();
    let locked = get(addr, "/api/v1/state", Some("guess")).await;
    assert!(started.elapsed() >= Duration::from_millis(900));
    assert_eq!(locked.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(locked.error_code(), "too_many_requests");
    assert!(locked.headers.contains_key(header::RETRY_AFTER));
    // ...but (regression) the right token is still accepted, at once, from the same address.
    let started = std::time::Instant::now();
    assert_eq!(
        get(addr, "/api/v1/state", Some(TOKEN)).await.status,
        StatusCode::OK
    );
    assert!(started.elapsed() < Duration::from_millis(900));
    // The event stream too; a wrong token there is told to retry later (4429), not signed out.
    let mut socket = open_socket(addr, "/api/v1/events", None).await.unwrap();
    auth(&mut socket, TOKEN).await;
    assert_eq!(next_json(&mut socket).await["type"], "snapshot");
    let mut throttled = open_socket(addr, "/api/v1/events", None).await.unwrap();
    auth(&mut throttled, "guess").await;
    assert_eq!(close_code(&mut throttled).await, CloseCode::from(4429));
    // Requests without a token are not guesses: plain 401.
    assert_eq!(
        get(addr, "/api/v1/state", None).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Health stays reachable.
    assert_eq!(
        get(addr, "/api/v1/health", None).await.status,
        StatusCode::OK
    );
    drop(socket);
    h.stop().await;
}

async fn get_with_host(addr: SocketAddr, path: &str, host: &str) -> Reply {
    send(
        addr,
        Request::builder()
            .uri(path)
            .header(header::HOST, host)
            .body(Full::default())
            .unwrap(),
    )
    .await
}

fn assert_bare_404(reply: &Reply, what: &str) {
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{what}");
    assert!(reply.body.is_empty(), "{what}");
    assert!(reply.headers.get(header::CONTENT_TYPE).is_none(), "{what}");
    assert!(
        reply.headers.get(header::CONTENT_SECURITY_POLICY).is_none(),
        "{what}"
    );
}

/// Regression: DNS rebinding. A page of `evil.example`, once that name resolves to 127.0.0.1,
/// was same-origin with the server and could drive it with the UI's own requests.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_for_other_hosts_are_refused() {
    let h = Harness::start(|_| {}).await;
    let addr = h.addr();
    let port = addr.port();
    for host in [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        "localhost".to_owned(),
        "[::1]:1234".to_owned(),
    ] {
        assert_eq!(
            get_with_host(addr, "/api/v1/health", &host).await.status,
            StatusCode::OK,
            "{host}"
        );
    }
    for host in [
        format!("evil.example:{port}"),
        "evil.example".to_owned(),
        format!("localhost.evil.example:{port}"),
    ] {
        assert_bare_404(&get_with_host(addr, "/", &host).await, &host);
        assert_bare_404(&get_with_host(addr, "/api/v1/health", &host).await, &host);
    }
    let mut socket = format!("ws://evil.example:{port}/api/v1/events")
        .into_client_request()
        .unwrap();
    socket.headers_mut().remove(header::ORIGIN);
    let stream = TcpStream::connect(addr).await.unwrap();
    assert!(
        tokio_tungstenite::client_async(socket, stream)
            .await
            .is_err()
    );
    h.stop().await;

    // Explicitly allowed names are served (on the given port only, when one is given).
    let h = Harness::start(|config| {
        config.allowed_hosts = vec![
            "roal.lan".parse().unwrap(),
            "other.lan:8443".parse().unwrap(),
        ];
    })
    .await;
    let addr = h.addr();
    for (host, status) in [
        ("roal.lan", StatusCode::OK),
        ("ROAL.lan:1", StatusCode::OK),
        ("other.lan:8443", StatusCode::OK),
        ("other.lan", StatusCode::NOT_FOUND),
        ("evil.example", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            get_with_host(addr, "/api/v1/health", host).await.status,
            status,
            "{host}"
        );
    }
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn any_host_is_served_when_bound_elsewhere_without_a_list() {
    let dir = tempfile::tempdir().unwrap();
    let mut options = EngineOptions::default();
    options.ip_discovery = false;
    options.listen_port = Some(0);
    let engine = Engine::spawn(DataDir::new(dir.path()), options)
        .await
        .unwrap();
    // Not a loopback address, yet only reachable from this machine.
    let config = ServerConfig::new(
        "0.0.0.0:0".parse().unwrap(),
        SecretToken::new(TOKEN).unwrap(),
    );
    let server = Server::bind(config, engine.clone()).await.unwrap();
    let addr = SocketAddr::from(([127, 0, 0, 1], server.local_addr().port()));
    assert_eq!(
        get_with_host(addr, "/api/v1/health", "roal.example.org")
            .await
            .status,
        StatusCode::OK
    );
    server.shutdown().await;
    engine.shutdown().await.unwrap();
}

/// Regression: a batch was validated file by file only, then added one by one, so a duplicate
/// (within the batch or of a listed torrent) failed half-way, leaving part of the batch added.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn batches_are_validated_as_a_whole() {
    let h = Harness::start(|_| {}).await;
    let addr = h.addr();
    let present = torrent("present", 10);
    assert_eq!(
        upload(addr, "", &[("present.torrent", &present)])
            .await
            .status,
        StatusCode::CREATED
    );
    let fresh = torrent("fresh", 10);
    let same_twice = upload(
        addr,
        "",
        &[("fresh.torrent", &fresh), ("copy.torrent", &fresh)],
    )
    .await;
    assert_eq!(same_twice.status, StatusCode::CONFLICT);
    assert_eq!(same_twice.error_code(), "conflict");
    let with_listed = upload(
        addr,
        "",
        &[("fresh.torrent", &fresh), ("present2.torrent", &present)],
    )
    .await;
    assert_eq!(with_listed.status, StatusCode::CONFLICT);
    let listed = get(addr, "/api/v1/torrents", Some(TOKEN)).await.json();
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    let files: Vec<_> = std::fs::read_dir(h.data.torrents_dir())
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_type().unwrap().is_file())
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(files, ["present.torrent"]);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn method_errors_reveal_routes_only_to_authenticated_clients() {
    let h = Harness::start(|_| {}).await;
    let anonymous = |method: Method, path: &'static str| {
        send(
            h.addr(),
            request(method, path, None).body(Full::default()).unwrap(),
        )
    };
    // Authenticated routes answer 401 first, whatever the method.
    assert_eq!(
        anonymous(Method::PATCH, "/api/v1/config").await.status,
        StatusCode::UNAUTHORIZED
    );
    for path in ["/api/v1/events", "/api/v1/health"] {
        let reply = anonymous(Method::POST, path).await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED, "{path}");
        assert!(reply.headers.get(header::ALLOW).is_none(), "{path}");
        let reply = call(h.addr(), Method::POST, path).await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED, "{path}");
        assert!(reply.headers.contains_key(header::ALLOW), "{path}");
    }
    let authenticated = call(h.addr(), Method::PATCH, "/api/v1/config").await;
    assert_eq!(authenticated.status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(authenticated.headers.contains_key(header::ALLOW));
    h.stop().await;
}

/// Regression: unauthenticated sockets took event-stream slots (and kept them for five seconds
/// each), so anyone could keep the owner's UI from connecting.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unauthenticated_sockets_do_not_take_event_stream_slots() {
    let h = Harness::start(|config| config.max_event_streams = 1).await;
    let addr = h.addr();
    let mut idle = Vec::new();
    for _ in 0..3 {
        idle.push(open_socket(addr, "/api/v1/events", None).await.unwrap());
    }
    let mut socket = open_socket(addr, "/api/v1/events", None).await.unwrap();
    auth(&mut socket, TOKEN).await;
    assert_eq!(next_json(&mut socket).await["type"], "snapshot");
    // The only slot is taken now: further clients are refused before the upgrade.
    assert!(open_socket(addr, "/api/v1/events", None).await.is_err());
    drop(idle);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connections_are_limited_per_client() {
    use tokio::io::AsyncReadExt as _;

    let h = Harness::start(|config| config.max_connections_per_ip = 2).await;
    let addr = h.addr();
    let first = TcpStream::connect(addr).await.unwrap();
    let second = TcpStream::connect(addr).await.unwrap();
    let mut third = TcpStream::connect(addr).await.unwrap();
    let mut buf = [0_u8; 1];
    let read = tokio::time::timeout(Duration::from_secs(5), third.read(&mut buf))
        .await
        .expect("the extra connection is closed at once");
    assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
    drop((first, second));
    // Freed slots are reusable.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        get(addr, "/api/v1/health", None).await.status,
        StatusCode::OK
    );
    h.stop().await;
}

// ---------------------------------------------------------------------------------------------
// WebSocket
// ---------------------------------------------------------------------------------------------

type Socket = tokio_tungstenite::WebSocketStream<TcpStream>;

async fn open_socket(
    addr: SocketAddr,
    path: &str,
    origin: Option<&str>,
) -> Result<Socket, tokio_tungstenite::tungstenite::Error> {
    let mut request = format!("ws://{addr}{path}").into_client_request().unwrap();
    if let Some(origin) = origin {
        request
            .headers_mut()
            .insert(header::ORIGIN, HeaderValue::from_str(origin).unwrap());
    }
    let stream = TcpStream::connect(addr).await.unwrap();
    tokio_tungstenite::client_async(request, stream)
        .await
        .map(|(socket, _)| socket)
}

/// The next text frame, as JSON (pings are answered by the library).
async fn next_json(socket: &mut Socket) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("timed out waiting for a frame")
            .expect("stream ended")
            .expect("socket error");
        match message {
            Message::Text(text) => return serde_json::from_str(text.as_str()).unwrap(),
            Message::Close(frame) => panic!("unexpected close: {frame:?}"),
            _ => {}
        }
    }
}

/// Reads until the close frame; returns its code.
async fn close_code(socket: &mut Socket) -> CloseCode {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("timed out waiting for the close frame");
        match message {
            Some(Ok(Message::Close(Some(frame)))) => return frame.code,
            Some(Ok(Message::Close(None))) | None => panic!("closed without a code"),
            Some(Ok(_)) => {}
            Some(Err(e)) => panic!("socket error before close: {e}"),
        }
    }
}

async fn auth(socket: &mut Socket, token: &str) {
    socket
        .send(Message::text(
            json!({ "type": "auth", "token": token }).to_string(),
        ))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn event_stream_protocol() {
    let h = Harness::start(|config| config.path_prefix = Some(PathPrefix::new("p").unwrap())).await;
    let addr = h.addr();

    // Snapshot first, then events.
    let mut socket = open_socket(addr, "/p/api/v1/events", Some(&format!("http://{addr}")))
        .await
        .unwrap();
    auth(&mut socket, TOKEN).await;
    let snapshot = next_json(&mut socket).await;
    assert_eq!(snapshot["type"], "snapshot");
    assert_eq!(snapshot["snapshot"]["seeding"], false);

    let mut config = snapshot["snapshot"]["config"].clone();
    config["simultaneousSeed"] = json!(3);
    assert_eq!(
        put_json(addr, "/p/api/v1/config", &config).await.status,
        StatusCode::OK
    );
    let event = next_json(&mut socket).await;
    assert_eq!(event["type"], "configChanged");
    assert_eq!(event["config"]["simultaneousSeed"], 3);

    let added = upload(addr, "/p", &[("ws.torrent", &torrent("ws", 1000))]).await;
    assert_eq!(added.status, StatusCode::CREATED);
    let event = next_json(&mut socket).await;
    assert_eq!(event["type"], "torrentAdded");
    assert_eq!(event["torrent"]["name"], "ws");

    // Wrong token, non-auth first frame: 4401.
    let mut bad = open_socket(addr, "/p/api/v1/events", None).await.unwrap();
    auth(&mut bad, "wrong").await;
    assert_eq!(close_code(&mut bad).await, CloseCode::from(4401));
    let mut bad = open_socket(addr, "/p/api/v1/events", None).await.unwrap();
    bad.send(Message::text("{\"type\":\"hello\"}"))
        .await
        .unwrap();
    assert_eq!(close_code(&mut bad).await, CloseCode::from(4401));

    // Cross-origin pages cannot open the stream; outside the prefix there is nothing.
    let refused = open_socket(addr, "/p/api/v1/events", Some("https://evil.example")).await;
    assert!(refused.is_err());
    // Not even from another port of the same host.
    let other_port = format!("http://127.0.0.1:{}", addr.port().wrapping_add(1).max(1));
    assert!(
        open_socket(addr, "/p/api/v1/events", Some(&other_port))
            .await
            .is_err()
    );
    assert!(open_socket(addr, "/api/v1/events", None).await.is_err());

    // Shutdown closes live sessions with 1001.
    let engine = h.engine.clone();
    h.server.shutdown().await;
    assert_eq!(close_code(&mut socket).await, CloseCode::Away);
    assert!(TcpStream::connect(addr).await.is_err());
    engine.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn event_stream_requires_auth_within_five_seconds() {
    let h = Harness::start(|_| {}).await;
    let mut socket = open_socket(h.addr(), "/api/v1/events", None).await.unwrap();
    let started = std::time::Instant::now();
    assert_eq!(close_code(&mut socket).await, CloseCode::from(4401));
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(4500), "{waited:?}");
    h.stop().await;
}
