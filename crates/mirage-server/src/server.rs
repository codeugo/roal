//! Listening, connection handling, path-prefix filtering and graceful shutdown.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::uri::PathAndQuery;
use axum::http::{HeaderValue, Request, Response, StatusCode, Uri, header};
use hyper::body::Incoming;
use hyper_util::rt::{TokioIo, TokioTimer};
use mirage_core::EngineHandle;
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::JoinHandle;
use tower::ServiceExt as _;

use crate::config::{PathPrefix, ServerConfig};
use crate::error::ServerError;
use crate::router;

/// Entry point: binds and starts the HTTP server.
#[derive(Debug)]
pub struct Server;

impl Server {
    /// Binds `config.bind` and starts serving the API (and the UI unless disabled) for `engine`
    /// in background tasks. Must be called within a Tokio runtime.
    pub async fn bind(
        config: ServerConfig,
        engine: EngineHandle,
    ) -> Result<RunningServer, ServerError> {
        let listener =
            TcpListener::bind(config.bind)
                .await
                .map_err(|source| ServerError::Bind {
                    addr: config.bind,
                    source,
                })?;
        let local_addr = listener.local_addr().map_err(|source| ServerError::Bind {
            addr: config.bind,
            source,
        })?;
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (drain_tx, drain_rx) = mpsc::channel(1);
        let app = router::build(&config, engine, shutdown_rx.clone(), drain_tx.clone());
        let accept = Acceptor {
            listener,
            app,
            prefix: config.path_prefix.clone(),
            connections: Arc::new(Semaphore::new(config.max_connections.max(1))),
            header_read_timeout: config.header_read_timeout,
            shutdown: shutdown_rx,
            drain: drain_tx,
        };
        let task = tokio::spawn(accept.run());
        tracing::debug!(%local_addr, "HTTP server listening");
        Ok(RunningServer {
            local_addr,
            path_prefix: config.path_prefix,
            shutdown: ShutdownHandle(Arc::new(shutdown_tx)),
            task,
            drain: drain_rx,
            grace: config.shutdown_grace,
        })
    }
}

/// A server running in the background. Dropping it does not stop it: call
/// [`RunningServer::shutdown`].
#[derive(Debug)]
pub struct RunningServer {
    local_addr: SocketAddr,
    path_prefix: Option<PathPrefix>,
    shutdown: ShutdownHandle,
    task: JoinHandle<()>,
    drain: mpsc::Receiver<()>,
    grace: Duration,
}

impl RunningServer {
    /// The address actually bound (useful with port 0).
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// The configured path prefix.
    pub fn path_prefix(&self) -> Option<&PathPrefix> {
        self.path_prefix.as_ref()
    }

    /// The URL of the UI root, e.g. `http://127.0.0.1:8080/prefix/`, always ending with `/`.
    ///
    /// Unspecified bind addresses (`0.0.0.0`, `::`) are replaced by the matching loopback
    /// address, so the URL is usable from this machine.
    pub fn local_url(&self) -> String {
        let mut addr = self.local_addr;
        if addr.ip().is_unspecified() {
            addr.set_ip(match addr {
                SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
                SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
            });
        }
        let prefix = self.path_prefix.as_ref().map_or("", PathPrefix::as_str);
        format!("http://{addr}{prefix}/")
    }

    /// A handle that can trigger the shutdown from elsewhere.
    pub fn shutdown_handle(&self) -> ShutdownHandle {
        self.shutdown.clone()
    }

    /// Stops accepting connections, lets in-flight requests finish, closes WebSocket sessions
    /// (code 1001) and waits for all of it, at most for the configured grace period.
    pub async fn shutdown(mut self) {
        self.shutdown.shutdown();
        if let Err(error) = self.task.await {
            tracing::error!(%error, "HTTP accept loop failed");
        }
        // Every connection task and WebSocket session holds a sender: `recv` returns `None`
        // once they are all gone.
        if tokio::time::timeout(self.grace, self.drain.recv())
            .await
            .is_err()
        {
            tracing::warn!("HTTP connections still open after the shutdown grace period");
        }
        tracing::debug!("HTTP server stopped");
    }
}

/// Triggers the shutdown of a [`RunningServer`]; cheap to clone.
#[derive(Debug, Clone)]
pub struct ShutdownHandle(Arc<watch::Sender<bool>>);

impl ShutdownHandle {
    /// Asks the server to shut down (idempotent; does not wait).
    pub fn shutdown(&self) {
        self.0.send_replace(true);
    }
}

/// Resolves once the shutdown has been requested (or the server is gone).
pub(crate) async fn stopping(signal: &mut watch::Receiver<bool>) {
    // The guard returned by `wait_for` is not `Send`: drop it right away.
    let _ = signal.wait_for(|stopping| *stopping).await.map(|_| ());
}

struct Acceptor {
    listener: TcpListener,
    app: Router,
    prefix: Option<PathPrefix>,
    connections: Arc<Semaphore>,
    header_read_timeout: Duration,
    shutdown: watch::Receiver<bool>,
    drain: mpsc::Sender<()>,
}

impl Acceptor {
    async fn run(mut self) {
        let mut http = hyper::server::conn::http1::Builder::new();
        http.timer(TokioTimer::new())
            .header_read_timeout(self.header_read_timeout)
            .max_headers(64);
        loop {
            let permit = tokio::select! {
                permit = Arc::clone(&self.connections).acquire_owned() => match permit {
                    Ok(permit) => permit,
                    Err(_) => break,
                },
                () = stopping(&mut self.shutdown) => break,
            };
            let (stream, remote) = tokio::select! {
                accepted = self.listener.accept() => match accepted {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        // Typically EMFILE: back off instead of spinning.
                        tracing::warn!(%error, "cannot accept a connection");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                },
                () = stopping(&mut self.shutdown) => break,
            };
            let _ = stream.set_nodelay(true);

            let app = self.app.clone();
            let prefix = self.prefix.clone();
            let service = hyper::service::service_fn(move |request| {
                dispatch(app.clone(), prefix.clone(), remote, request)
            });
            let connection = http
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades();
            let mut shutdown = self.shutdown.clone();
            let drain = self.drain.clone();
            tokio::spawn(async move {
                let _permit = permit;
                let _drain = drain;
                tokio::pin!(connection);
                let result = tokio::select! {
                    result = connection.as_mut() => result,
                    () = stopping(&mut shutdown) => {
                        connection.as_mut().graceful_shutdown();
                        connection.await
                    }
                };
                if let Err(error) = result {
                    tracing::trace!(%remote, %error, "HTTP connection ended with an error");
                }
            });
        }
    }
}

/// Routes one request: enforces the path prefix, then hands it to the application.
async fn dispatch(
    app: Router,
    prefix: Option<PathPrefix>,
    remote: SocketAddr,
    request: Request<Incoming>,
) -> Result<Response<Body>, Infallible> {
    let mut request = request.map(Body::new);
    if let Some(prefix) = prefix {
        match strip_prefix(&prefix, request.uri()) {
            Prefixed::Inside(uri) => *request.uri_mut() = uri,
            Prefixed::Root(location) => return Ok(redirect(&location)),
            Prefixed::Outside => {
                tracing::debug!(%remote, "request outside the path prefix");
                return Ok(bare_not_found());
            }
        }
    }
    request.extensions_mut().insert(ConnectInfo(remote));
    app.oneshot(request).await
}

enum Prefixed {
    /// Under the prefix: the request URI with the prefix removed.
    Inside(Uri),
    /// Exactly the prefix: redirect to this (relative) location, which adds the trailing slash.
    Root(String),
    /// Anything else.
    Outside,
}

fn strip_prefix(prefix: &PathPrefix, uri: &Uri) -> Prefixed {
    let Some(rest) = uri.path().strip_prefix(prefix.as_str()) else {
        return Prefixed::Outside;
    };
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    if rest.is_empty() {
        // Relative to `/prefix`, `prefix/` resolves to `/prefix/` (and still works when a
        // reverse proxy mounts Mirage under a sub-path).
        return Prefixed::Root(format!("{}/{query}", prefix.name()));
    }
    if !rest.starts_with('/') {
        return Prefixed::Outside;
    }
    match PathAndQuery::try_from(format!("{rest}{query}")) {
        Ok(path_and_query) => Prefixed::Inside(Uri::from(path_and_query)),
        Err(_) => Prefixed::Outside,
    }
}

fn redirect(location: &str) -> Response<Body> {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::PERMANENT_REDIRECT;
    if let Ok(location) = HeaderValue::try_from(location) {
        response.headers_mut().insert(header::LOCATION, location);
    }
    response
}

/// A 404 without body nor any header revealing what is behind the prefix.
fn bare_not_found() -> Response<Body> {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(uri: &str) -> Result<String, Option<String>> {
        let prefix = PathPrefix::new("s3cret").unwrap();
        match strip_prefix(&prefix, &uri.parse().unwrap()) {
            Prefixed::Inside(uri) => Ok(uri.to_string()),
            Prefixed::Root(location) => Err(Some(location)),
            Prefixed::Outside => Err(None),
        }
    }

    #[test]
    fn prefix_filtering() {
        assert_eq!(strip("/s3cret/"), Ok("/".to_owned()));
        assert_eq!(
            strip("/s3cret/api/v1/state?x=1"),
            Ok("/api/v1/state?x=1".to_owned())
        );
        assert_eq!(strip("/s3cret"), Err(Some("s3cret/".to_owned())));
        assert_eq!(strip("/s3cret?a=b"), Err(Some("s3cret/?a=b".to_owned())));
        assert_eq!(strip("/s3cretx/"), Err(None));
        assert_eq!(strip("/"), Err(None));
        assert_eq!(strip("/api/v1/state"), Err(None));
        assert_eq!(strip("/S3CRET/"), Err(None));
    }
}
