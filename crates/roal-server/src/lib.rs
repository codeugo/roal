//! ROAL's HTTP front-end: REST + WebSocket API over the engine, and the embedded web UI.
//!
//! | Route | Auth | |
//! |---|---|---|
//! | `GET /…` | no | web UI |
//! | `GET /api/v1/health` | no | `{"status":"ok"}` |
//! | `GET /api/v1/state` | bearer | `Snapshot` |
//! | `POST /api/v1/seeding/start`, `/seeding/stop` | bearer | 204 |
//! | `GET`, `PUT /api/v1/config` | bearer | `Config` |
//! | `GET /api/v1/clients` | bearer | profile names |
//! | `GET /api/v1/torrents` | bearer | `[Torrent]` |
//! | `POST /api/v1/torrents` | bearer | multipart `file` parts → 201 `[Torrent]` |
//! | `DELETE /api/v1/torrents/{infoHash}` | bearer | 204 |
//! | `POST /api/v1/torrents/{infoHash}/pause`, `/resume` | bearer | 204 |
//! | `GET /api/v1/torrents/{infoHash}/announces` | bearer | `[AnnounceRecord]` |
//! | `GET /api/v1/events` | in-band | WebSocket event stream |
//!
//! Event-stream close codes: 4401 bad or missing auth, 4429 throttled, 1013 no free slot or
//! auth timeout, 1001 shutdown or engine stopped, 1011 internal error.

mod auth;
mod config;
mod error;
mod router;
mod server;
mod ui;
mod ws;

pub use config::{AllowedHost, InvalidAllowedHost, InvalidToken, SecretToken, ServerConfig};
pub use error::ServerError;
pub use server::Server;

/// Whether this build embeds the real web UI rather than a placeholder.
pub const UI_EMBEDDED: bool = ui::EMBEDDED;

/// Event-stream close code for failed authentication.
pub const CLOSE_UNAUTHORIZED: u16 = ws::CLOSE_UNAUTHORIZED;

/// Event-stream close code while the client's wrong tokens are throttled.
pub const CLOSE_THROTTLED: u16 = ws::CLOSE_THROTTLED;
