//! The event stream: auth frame first, then a snapshot and one frame per engine event.

use std::net::SocketAddr;
use std::time::Duration;

use axum::Extension;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade, close_code};
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use roal_core::ErrorCode;
use roal_core::model::{Event, Snapshot};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, MissedTickBehavior};

use crate::auth::Rejection;
use crate::config::split_authority;
use crate::error::ApiError;
use crate::router::AppState;
use crate::server::ConnectionSlot;

pub(crate) const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const CLOSE_UNAUTHORIZED: u16 = 4401;
pub(crate) const CLOSE_THROTTLED: u16 = 4429;
const PING_INTERVAL: Duration = Duration::from_secs(20);
/// Any frame from the client counts as an answer.
const IDLE_LIMIT: Duration = Duration::from_secs(50);
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Clients only ever send the auth frame.
const MAX_CLIENT_MESSAGE: usize = 16 * 1024;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum ClientFrame {
    Auth { token: String },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum ServerFrame<'a> {
    Snapshot { snapshot: &'a Snapshot },
}

/// Takes a stream slot only after auth, so unauthenticated sockets cannot exhaust them.
pub(crate) async fn events(
    State(state): State<AppState>,
    ConnectInfo(client): ConnectInfo<SocketAddr>,
    connection: Option<Extension<ConnectionSlot>>,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => {
            return ApiError::new(rejection.status(), "bad_request", rejection.body_text())
                .into_response();
        }
    };
    if !same_origin(&headers) {
        tracing::debug!(%client, "event stream refused: cross-origin request");
        return ApiError::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "cross-origin WebSocket connections are not allowed",
        )
        .into_response();
    }
    if state.event_streams().available_permits() == 0 {
        // Checked again after authentication, when a slot is actually taken.
        return too_many_streams();
    }
    let connection = connection.map(|Extension(slot)| slot);
    upgrade
        .max_message_size(MAX_CLIENT_MESSAGE)
        .max_frame_size(MAX_CLIENT_MESSAGE)
        .on_upgrade(move |socket| async move {
            let _drain = state.drain_guard();
            Session { socket, state }.run(client, connection).await;
        })
}

fn too_many_streams() -> Response {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::Internal.as_str(),
        "too many event streams are open",
    )
    .into_response()
}

/// No `Origin` (non-browser) passes; `Host`'s port defaults to the scheme's (TLS proxies).
fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Some((scheme, origin_authority)) = origin
        .to_str()
        .ok()
        .and_then(|origin| origin.split_once("://"))
    else {
        return false;
    };
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return false,
    };
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else {
        return false;
    };
    let normalize = |authority| {
        split_authority(authority).map(|(name, port): (&str, Option<u16>)| {
            let name = name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase();
            (name, port.unwrap_or(default_port))
        })
    };
    // An origin is `scheme://host[:port]`, nothing more.
    if origin_authority.contains(['/', '@', '?', '#']) {
        return false;
    }
    match (normalize(origin_authority), normalize(host)) {
        (Some(origin), Some(host)) => origin == host,
        _ => false,
    }
}

enum End {
    Gone,
    Close(u16, &'static str),
}

struct Session {
    socket: WebSocket,
    state: AppState,
}

impl Session {
    async fn run(mut self, client: SocketAddr, connection: Option<ConnectionSlot>) {
        let mut shutdown = self.state.shutdown_signal();
        let end = tokio::select! {
            end = self.serve(client, connection) => end,
            () = crate::server::stopping(&mut shutdown) => End::Close(close_code::AWAY, "server shutting down"),
        };
        if let End::Close(code, reason) = end {
            self.close(code, reason).await;
        }
        tracing::debug!(%client, "event stream closed");
    }

    async fn serve(&mut self, client: SocketAddr, connection: Option<ConnectionSlot>) -> End {
        let token = match tokio::time::timeout(AUTH_TIMEOUT, self.read_auth()).await {
            Ok(Ok(token)) => token,
            Ok(Err(end)) => return end,
            Err(_) => return End::Close(CLOSE_UNAUTHORIZED, "authentication timed out"),
        };
        if let Err(rejection) = self.state.auth().verify(client.ip(), token.as_deref()) {
            rejection.delay().await;
            return match rejection {
                Rejection::Unauthorized => End::Close(CLOSE_UNAUTHORIZED, "unauthorized"),
                Rejection::Throttled { .. } => {
                    End::Close(CLOSE_THROTTLED, "too many failed attempts, retry later")
                }
            };
        }
        let Ok(_stream_slot) = self.state.event_streams().clone().try_acquire_owned() else {
            return End::Close(close_code::AGAIN, "too many event streams are open");
        };
        drop(connection);
        tracing::debug!(%client, "event stream opened");
        self.stream().await
    }

    /// `Ok(None)`: the first data frame is not a well-formed auth frame.
    async fn read_auth(&mut self) -> Result<Option<String>, End> {
        loop {
            match self.socket.recv().await {
                None | Some(Err(_) | Ok(Message::Close(_))) => return Err(End::Gone),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Text(text))) => {
                    return Ok(match serde_json::from_str(text.as_str()) {
                        Ok(ClientFrame::Auth { token }) => Some(token),
                        Err(_) => None,
                    });
                }
                Some(Ok(Message::Binary(_))) => return Ok(None),
            }
        }
    }

    async fn stream(&mut self) -> End {
        // Subscribe before taking the snapshot so that no event falls in between.
        let mut events = self.state.engine().subscribe();
        if let Err(end) = self.send_snapshot().await {
            return end;
        }
        let mut ping = tokio::time::interval_at(Instant::now() + PING_INTERVAL, PING_INTERVAL);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last_seen = Instant::now();
        loop {
            tokio::select! {
                incoming = self.socket.recv() => match incoming {
                    None | Some(Err(_)) => return End::Gone,
                    // Keep reading: the next `recv` sends the close reply, then yields `None`.
                    Some(Ok(_)) => last_seen = Instant::now(),
                },
                event = events.recv() => match event {
                    Ok(event) => {
                        if let Err(end) = self.send_event(&event).await {
                            return end;
                        }
                    }
                    Err(RecvError::Lagged(missed)) => {
                        tracing::debug!(missed, "event stream lagging, resending a snapshot");
                        // Resubscribe before the snapshot, as above.
                        events = events.resubscribe();
                        if let Err(end) = self.send_snapshot().await {
                            return end;
                        }
                    }
                    Err(RecvError::Closed) => return End::Close(close_code::AWAY, "engine stopped"),
                },
                _ = ping.tick() => {
                    if last_seen.elapsed() > IDLE_LIMIT {
                        tracing::debug!("event stream client stopped answering pings");
                        return End::Gone;
                    }
                    if let Err(end) = self.send(Message::Ping(axum::body::Bytes::new())).await {
                        return end;
                    }
                }
            }
        }
    }

    async fn send_snapshot(&mut self) -> Result<(), End> {
        let Ok(snapshot) = self.state.engine().snapshot().await else {
            return Err(End::Close(close_code::AWAY, "engine stopped"));
        };
        let frame = ServerFrame::Snapshot {
            snapshot: &snapshot,
        };
        self.send_json(&frame).await
    }

    async fn send_event(&mut self, event: &Event) -> Result<(), End> {
        self.send_json(event).await
    }

    async fn send_json(&mut self, value: &impl Serialize) -> Result<(), End> {
        match serde_json::to_string(value) {
            Ok(json) => self.send(Message::Text(Utf8Bytes::from(json))).await,
            Err(error) => {
                tracing::error!(%error, "cannot serialize an event frame");
                Err(End::Close(close_code::ERROR, "internal error"))
            }
        }
    }

    async fn send(&mut self, message: Message) -> Result<(), End> {
        match tokio::time::timeout(SEND_TIMEOUT, self.socket.send(message)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) | Err(_) => Err(End::Gone),
        }
    }

    /// Waits briefly for the client's reply so the code is delivered.
    async fn close(&mut self, code: u16, reason: &'static str) {
        let frame = CloseFrame {
            code,
            reason: Utf8Bytes::from_static(reason),
        };
        if self.send(Message::Close(Some(frame))).await.is_ok() {
            let _ = tokio::time::timeout(Duration::from_secs(1), async {
                while let Some(Ok(_)) = self.socket.recv().await {}
            })
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(origin: Option<&'static str>, host: &'static str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static(host));
        if let Some(origin) = origin {
            headers.insert(header::ORIGIN, HeaderValue::from_static(origin));
        }
        headers
    }

    #[test]
    fn origin_must_be_this_origin() {
        assert!(same_origin(&headers(None, "127.0.0.1:8080")));
        assert!(same_origin(&headers(
            Some("http://127.0.0.1:8080"),
            "127.0.0.1:8080"
        )));
        assert!(same_origin(&headers(
            Some("https://ROAL.example.org"),
            "roal.example.org"
        )));
        assert!(same_origin(&headers(
            Some("https://roal.example.org"),
            "roal.example.org:443"
        )));
        assert!(same_origin(&headers(
            Some("http://localhost"),
            "localhost:80"
        )));
        assert!(same_origin(&headers(
            Some("http://[::1]:8080"),
            "[::1]:8080"
        )));
        assert!(!same_origin(&headers(
            Some("https://evil.example"),
            "127.0.0.1:8080"
        )));
        assert!(!same_origin(&headers(Some("null"), "127.0.0.1:8080")));
        assert!(!same_origin(&headers(
            Some("http://127.0.0.1:3000"),
            "127.0.0.1:8080"
        )));
        assert!(!same_origin(&headers(
            Some("https://roal.example.org"),
            "roal.example.org:8080"
        )));
        assert!(!same_origin(&headers(
            Some("http://localhost"),
            "localhost:443"
        )));
        assert!(!same_origin(&headers(
            Some("ftp://127.0.0.1:8080"),
            "127.0.0.1:8080"
        )));
        assert!(!same_origin(&headers(
            Some("http://evil@127.0.0.1:8080"),
            "127.0.0.1:8080"
        )));
    }
}
