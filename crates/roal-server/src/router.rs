//! The axum application: REST routes, the event stream route, the UI and the common layers.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::multipart::{Multipart, MultipartRejection};
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{delete, get, post};
use roal_core::Config;
use roal_core::Escaped;
use roal_core::model::{AnnounceRecord, Snapshot, Torrent};
use roal_core::{EngineHandle, ErrorCode, InfoHash, ParsedTorrent};
use serde::Serialize;
use tokio::sync::{Semaphore, mpsc, watch};

use crate::auth::{self, Authenticator};
use crate::config::ServerConfig;
use crate::error::ApiError;
use crate::{ui, ws};

/// Largest accepted body of a request other than `POST /torrents`, in bytes.
const MAX_BODY_BYTES: usize = 64 * 1024;
/// Deadline for handling one API request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// State shared by every handler (cheap to clone).
#[derive(Clone)]
pub(crate) struct AppState(Arc<Shared>);

struct Shared {
    engine: EngineHandle,
    auth: Arc<Authenticator>,
    shutdown: watch::Receiver<bool>,
    /// Held by every WebSocket session: the server waits for all clones to be dropped.
    drain: mpsc::Sender<()>,
    event_streams: Arc<Semaphore>,
    upload_limit: usize,
}

impl AppState {
    pub(crate) fn engine(&self) -> &EngineHandle {
        &self.0.engine
    }

    pub(crate) fn auth(&self) -> &Authenticator {
        &self.0.auth
    }

    pub(crate) fn shutdown_signal(&self) -> watch::Receiver<bool> {
        self.0.shutdown.clone()
    }

    pub(crate) fn drain_guard(&self) -> mpsc::Sender<()> {
        self.0.drain.clone()
    }

    pub(crate) fn event_streams(&self) -> &Arc<Semaphore> {
        &self.0.event_streams
    }
}

/// Builds the application.
pub(crate) fn build(
    config: &ServerConfig,
    engine: EngineHandle,
    auth: Arc<Authenticator>,
    shutdown: watch::Receiver<bool>,
    drain: mpsc::Sender<()>,
) -> Router {
    let state = AppState(Arc::new(Shared {
        engine,
        auth,
        shutdown,
        drain,
        event_streams: Arc::new(Semaphore::new(config.max_event_streams)),
        upload_limit: config.max_upload_bytes,
    }));
    let upload_limit = config.max_upload_bytes;

    let api = Router::new()
        .route("/state", get(get_state))
        .route("/seeding/start", post(start_seeding))
        .route("/seeding/stop", post(stop_seeding))
        .route("/config", get(get_config).put(put_config))
        .route("/clients", get(get_clients))
        .route(
            "/torrents",
            get(get_torrents)
                .post(add_torrents)
                .layer(DefaultBodyLimit::max(upload_limit)),
        )
        .route("/torrents/{info_hash}", delete(remove_torrent))
        .route("/torrents/{info_hash}/pause", post(pause_torrent))
        .route("/torrents/{info_hash}/resume", post(resume_torrent))
        .route("/torrents/{info_hash}/announces", get(get_announces))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_token,
        ))
        .route("/health", get(health))
        .fallback(api_not_found)
        .layer(middleware::from_fn(api_layer))
        // The event stream is authenticated in-band and long-lived: no timeout layer.
        .route("/events", get(ws::events))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES));

    let serve_ui = config.serve_ui;
    let headers = Arc::new(SecurityHeaders::new(config.allow_iframe));
    Router::new()
        .nest("/api/v1", api)
        .fallback(
            move |method: Method, uri: Uri, headers: HeaderMap| async move {
                if serve_ui {
                    ui::serve(&method, &uri, &headers)
                } else {
                    StatusCode::NOT_FOUND.into_response()
                }
            },
        )
        .layer(middleware::map_response(move |response: Response| {
            let headers = Arc::clone(&headers);
            async move { headers.apply(response) }
        }))
        .with_state(state)
}

// ---------------------------------------------------------------------------------------------
// Layers
// ---------------------------------------------------------------------------------------------

/// API responses: request deadline, never cached.
async fn api_layer(request: Request, next: Next) -> Response {
    let mut response = match tokio::time::timeout(REQUEST_TIMEOUT, next.run(request)).await {
        Ok(response) => response,
        Err(_) => ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::Internal.as_str(),
            "the request timed out",
        )
        .into_response(),
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// The content security policy. No inline scripts or styles anywhere: the UI's CSS is in files,
/// and the few positions it sets from JavaScript go through the CSSOM (`element.style`), which
/// CSP does not block.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
                   img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'self'; \
                   form-action 'self'";
/// [`CSP`] when the UI may not be embedded in frames.
const CSP_NO_FRAMES: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
                             img-src 'self' data:; connect-src 'self'; object-src 'none'; \
                             base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

/// Headers added to every response of the application.
struct SecurityHeaders(Vec<(HeaderName, HeaderValue)>);

impl SecurityHeaders {
    fn new(allow_iframe: bool) -> Self {
        let csp = if allow_iframe { CSP } else { CSP_NO_FRAMES };
        let mut headers = vec![
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(csp),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            ),
            (
                HeaderName::from_static("cross-origin-opener-policy"),
                HeaderValue::from_static("same-origin"),
            ),
            (
                HeaderName::from_static("cross-origin-resource-policy"),
                HeaderValue::from_static("same-origin"),
            ),
        ];
        if !allow_iframe {
            headers.push((header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")));
        }
        Self(headers)
    }

    fn apply(&self, mut response: Response) -> Response {
        let headers = response.headers_mut();
        for (name, value) in &self.0 {
            headers.insert(name.clone(), value.clone());
        }
        response
    }
}

// ---------------------------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------------------------

#[derive(Serialize)]
struct Health {
    status: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health { status: "ok" })
}

async fn api_not_found() -> ApiError {
    ApiError::not_found("no such API endpoint")
}

async fn get_state(State(state): State<AppState>) -> Result<Json<Snapshot>, ApiError> {
    Ok(Json(state.engine().snapshot().await?))
}

async fn start_seeding(State(state): State<AppState>) -> Result<StatusCode, ApiError> {
    state.engine().start().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stop_seeding(State(state): State<AppState>) -> Result<StatusCode, ApiError> {
    state.engine().stop().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_config(State(state): State<AppState>) -> Result<Json<Config>, ApiError> {
    Ok(Json(state.engine().snapshot().await?.config))
}

async fn put_config(
    State(state): State<AppState>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Config>, ApiError> {
    let body = body.map_err(|rejection| match rejection.status() {
        StatusCode::PAYLOAD_TOO_LARGE => ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::PayloadTooLarge.as_str(),
            rejection.body_text(),
        ),
        _ => ApiError::bad_request(rejection.body_text()),
    })?;
    let text = std::str::from_utf8(&body).map_err(|_| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidConfig.as_str(),
            "the body is not UTF-8 JSON",
        )
    })?;
    let config = Config::from_json(text)?;
    Ok(Json(state.engine().update_config(config).await?))
}

async fn get_clients(State(state): State<AppState>) -> Result<Json<Vec<String>>, ApiError> {
    Ok(Json(state.engine().snapshot().await?.available_clients))
}

async fn get_torrents(State(state): State<AppState>) -> Result<Json<Vec<Torrent>>, ApiError> {
    Ok(Json(state.engine().snapshot().await?.torrents))
}

/// `POST /torrents`: every `file` part is a `.torrent`. The whole batch is validated before any
/// torrent is added: every part must parse, no two parts may be the same torrent, and none may be
/// in the list already; otherwise nothing is added (400 or 409).
///
/// Remaining race: a torrent added by someone else (another request, a file dropped into the
/// torrents directory) between this validation and the addition still makes the batch fail
/// half-way with 409; the torrents added before it stay.
async fn add_torrents(
    State(state): State<AppState>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<(StatusCode, Json<Vec<Torrent>>), ApiError> {
    let limit = state.0.upload_limit;
    let mut multipart = multipart.map_err(|rejection| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidTorrent.as_str(),
            format!(
                "expected a multipart/form-data body: {}",
                rejection.body_text()
            ),
        )
    })?;
    let multipart_error = |error: axum::extract::multipart::MultipartError| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::payload_too_large(limit)
        } else {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidTorrent.as_str(),
                format!("malformed multipart body: {}", error.body_text()),
            )
        }
    };

    let mut files = Vec::new();
    while let Some(field) = multipart.next_field().await.map_err(multipart_error)? {
        if field.name() != Some("file") {
            continue;
        }
        let name = field
            .file_name()
            .filter(|name| !name.is_empty())
            .unwrap_or("upload.torrent")
            .to_owned();
        let bytes = field.bytes().await.map_err(multipart_error)?;
        files.push((name, bytes.to_vec()));
    }
    if files.is_empty() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::InvalidTorrent.as_str(),
            "no `file` part in the request",
        ));
    }

    // Parsing is CPU-bound: once per file, all of them on one blocking thread.
    let parsed = tokio::task::spawn_blocking(move || parse_batch(files))
        .await
        .map_err(|error| {
            tracing::error!(%error, "torrent parsing task failed");
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorCode::Internal.as_str(),
                "internal error",
            )
        })??;
    for (name, torrent) in &parsed {
        let info_hash = torrent.metainfo().info_hash();
        if state.engine().contains(info_hash).await? {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                ErrorCode::Conflict.as_str(),
                format!("{name}: torrent {info_hash} is already present"),
            ));
        }
    }

    let mut added = Vec::with_capacity(parsed.len());
    for (name, torrent) in parsed {
        added.push(state.engine().add_parsed_torrent(&name, torrent).await?);
    }
    Ok((StatusCode::CREATED, Json(added)))
}

/// Parses every file of a batch; fails on the first invalid one, or on the second copy of a
/// torrent (same info hash).
fn parse_batch(files: Vec<(String, Vec<u8>)>) -> Result<Vec<(String, ParsedTorrent)>, ApiError> {
    let mut seen = HashMap::with_capacity(files.len());
    let mut parsed = Vec::with_capacity(files.len());
    for (name, bytes) in files {
        let torrent = ParsedTorrent::parse(bytes).map_err(|error| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidTorrent.as_str(),
                format!("{}: {error}", Escaped(&name)),
            )
        })?;
        let info_hash = torrent.metainfo().info_hash();
        if let Some(first) = seen.insert(info_hash, name.clone()) {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                ErrorCode::Conflict.as_str(),
                format!(
                    "{} and {} are the same torrent ({info_hash})",
                    Escaped(&first),
                    Escaped(&name)
                ),
            ));
        }
        parsed.push((name, torrent));
    }
    Ok(parsed)
}

/// The torrent named by a path segment (any case); a malformed info hash is an unknown torrent.
fn torrent_hash(text: &str) -> Result<InfoHash, ApiError> {
    text.to_ascii_lowercase()
        .parse()
        .map_err(|_| ApiError::not_found(format!("unknown torrent {text}")))
}

async fn remove_torrent(
    State(state): State<AppState>,
    Path(info_hash): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .engine()
        .remove_torrent(torrent_hash(&info_hash)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn pause_torrent(
    State(state): State<AppState>,
    Path(info_hash): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .engine()
        .pause_torrent(torrent_hash(&info_hash)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn resume_torrent(
    State(state): State<AppState>,
    Path(info_hash): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .engine()
        .resume_torrent(torrent_hash(&info_hash)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_announces(
    State(state): State<AppState>,
    Path(info_hash): Path<String>,
) -> Result<Json<Vec<AnnounceRecord>>, ApiError> {
    let log = state
        .engine()
        .announce_log(torrent_hash(&info_hash)?)
        .await?;
    Ok(Json(log))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_policies_are_the_same_but_for_frames() {
        assert_eq!(CSP_NO_FRAMES, format!("{CSP}; frame-ancestors 'none'"));
    }
}
