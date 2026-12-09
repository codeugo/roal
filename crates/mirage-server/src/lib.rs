//! # mirage-server
//!
//! The HTTP front-end of Mirage: a REST + WebSocket API over a [`mirage_core::EngineHandle`],
//! and the embedded web UI.
//!
//! ```no_run
//! # async fn demo(engine: mirage_core::EngineHandle) -> Result<(), Box<dyn std::error::Error>> {
//! use mirage_server::{SecretToken, Server, ServerConfig};
//!
//! let config = ServerConfig::new("127.0.0.1:8080".parse()?, SecretToken::generate()?);
//! let server = Server::bind(config, engine).await?;
//! println!("listening on {}", server.local_url());
//! // ... later:
//! server.shutdown().await;
//! # Ok(()) }
//! ```
//!
//! ## Routes
//!
//! Everything lives under an optional [`PathPrefix`]; requests outside it get a bare 404 and the
//! prefix itself redirects to `{prefix}/`.
//!
//! | Route | Auth | |
//! |---|---|---|
//! | `GET {prefix}/…` | no | the web UI (unless [`ServerConfig::serve_ui`] is `false`) |
//! | `GET {prefix}/api/v1/health` | no | `{"status":"ok"}` |
//! | `GET {prefix}/api/v1/state` | bearer | `Snapshot` |
//! | `POST {prefix}/api/v1/seeding/start`, `/seeding/stop` | bearer | 204 |
//! | `GET`, `PUT {prefix}/api/v1/config` | bearer | `Config` |
//! | `GET {prefix}/api/v1/clients` | bearer | available profile names |
//! | `GET {prefix}/api/v1/torrents` | bearer | `[Torrent]` |
//! | `POST {prefix}/api/v1/torrents` | bearer | multipart `file` parts → 201 `[Torrent]` |
//! | `DELETE {prefix}/api/v1/torrents/{infoHash}` | bearer | 204 |
//! | `GET {prefix}/api/v1/events` | in-band | WebSocket event stream (see below) |
//!
//! Errors are `{"error":{"code":"...","message":"..."}}`; codes are those of
//! [`mirage_core::ErrorCode`] plus `unauthorized`, `too_many_requests` (429, after repeated
//! authentication failures), `bad_request` and `forbidden` (cross-origin WebSocket).
//!
//! ## Event stream
//!
//! The client sends `{"type":"auth","token":"..."}` within 5 seconds; the server replies with
//! `{"type":"snapshot","snapshot":{...}}`, then sends every engine `Event` as a JSON text frame.
//! A rejected or missing auth frame closes the socket with code 4401. A lagging client receives a
//! fresh snapshot frame. The server pings every 20 seconds and closes with 1001 on shutdown.

#![forbid(unsafe_code)]

mod auth;
mod config;
mod error;
mod router;
mod server;
mod ui;
mod ws;

pub use config::{InvalidPathPrefix, InvalidToken, PathPrefix, SecretToken, ServerConfig};
pub use error::ServerError;
pub use server::{RunningServer, Server, ShutdownHandle};

/// Whether this build embeds the real web UI (`false`: a placeholder page explains how to build
/// it, because `web/dist` was missing at compile time).
pub const UI_EMBEDDED: bool = ui::EMBEDDED;

/// Close code of the event stream when authentication fails.
pub const CLOSE_UNAUTHORIZED: u16 = ws::CLOSE_UNAUTHORIZED;
