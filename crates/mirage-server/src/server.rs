//! Listening, connection handling, path-prefix filtering and graceful shutdown.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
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
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::JoinHandle;
use tower::ServiceExt as _;

use crate::auth::{Authenticator, bearer, client_key};
use crate::config::{AllowedHost, PathPrefix, ServerConfig, split_authority};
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
        let auth = Arc::new(Authenticator::new(config.token.clone()));
        let app = router::build(
            &config,
            engine,
            Arc::clone(&auth),
            shutdown_rx.clone(),
            drain_tx.clone(),
        );
        let accept = Acceptor {
            listener,
            app,
            routing: Arc::new(Routing {
                prefix: config.path_prefix.clone(),
                hosts: HostPolicy::new(config.bind, &config.allowed_hosts),
                auth,
            }),
            connections: Arc::new(Semaphore::new(config.max_connections.max(1))),
            per_client: Arc::new(PerClient::new(config.max_connections_per_ip.max(1))),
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
    routing: Arc<Routing>,
    connections: Arc<Semaphore>,
    per_client: Arc<PerClient>,
    header_read_timeout: Duration,
    shutdown: watch::Receiver<bool>,
    drain: mpsc::Sender<()>,
}

/// What a request must match before it reaches the application.
struct Routing {
    prefix: Option<PathPrefix>,
    hosts: HostPolicy,
    auth: Arc<Authenticator>,
}

/// Which `Host` values are served (see [`ServerConfig::allowed_hosts`]).
#[derive(Debug)]
enum HostPolicy {
    Any,
    /// `localhost`, `*.localhost`, IP literals and these names.
    Restricted(Vec<AllowedHost>),
}

impl HostPolicy {
    fn new(bind: SocketAddr, allowed: &[AllowedHost]) -> Self {
        if allowed.is_empty() && !bind.ip().is_loopback() {
            Self::Any
        } else {
            Self::Restricted(allowed.to_vec())
        }
    }

    /// Whether a request for `authority` (`host[:port]`, from the request target or `Host`) is
    /// served. A DNS rebinding attack needs a host name of the attacker's, never `localhost` nor
    /// an IP address: those always pass, whatever the port (a tunnel or a port mapping may change
    /// it).
    fn allows(&self, authority: Option<&str>) -> bool {
        let Self::Restricted(allowed) = self else {
            return true;
        };
        let Some((host, port)) = authority.and_then(split_authority) else {
            return false;
        };
        let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
        host == "localhost"
            || host.ends_with(".localhost")
            || host.parse::<IpAddr>().is_ok()
            || allowed.iter().any(|entry| entry.matches(&host, port))
    }
}

/// Connections per client (see [`client_key`]), bounded by `limit`. The map only holds clients
/// with open connections, so its size is bounded by the global connection limit.
struct PerClient {
    limit: usize,
    open: Mutex<HashMap<IpAddr, usize>>,
}

impl PerClient {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            open: Mutex::new(HashMap::new()),
        }
    }

    fn try_acquire(self: &Arc<Self>, ip: IpAddr) -> Option<ClientPermit> {
        let key = client_key(ip);
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let count = open.entry(key).or_insert(0);
        if *count >= self.limit {
            return None;
        }
        *count += 1;
        Some(ClientPermit {
            table: Arc::clone(self),
            key,
        })
    }
}

/// One open connection of a client; released when dropped.
struct ClientPermit {
    table: Arc<PerClient>,
    key: IpAddr,
}

impl Drop for ClientPermit {
    fn drop(&mut self) {
        // Tiny critical sections that cannot panic: a poisoned lock is still consistent.
        let mut open = self
            .table
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = open.get_mut(&self.key) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.key);
            }
        }
    }
}

/// The share of the connection limits held by one connection. Every request carries a clone (as
/// an extension), so that a WebSocket can keep holding it after the upgrade, until it has
/// authenticated (see `ws`).
#[derive(Clone)]
pub(crate) struct ConnectionSlot(#[allow(dead_code)] Arc<(OwnedSemaphorePermit, ClientPermit)>);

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
            let Some(client_permit) = self.per_client.try_acquire(remote.ip()) else {
                // Closing at once: a client cannot take every connection slot by itself.
                tracing::debug!(%remote, "too many connections from this client");
                drop(stream);
                continue;
            };
            let slot = ConnectionSlot(Arc::new((permit, client_permit)));
            let _ = stream.set_nodelay(true);

            let app = self.app.clone();
            let routing = Arc::clone(&self.routing);
            let request_slot = slot.clone();
            let service = hyper::service::service_fn(move |request| {
                dispatch(
                    app.clone(),
                    Arc::clone(&routing),
                    request_slot.clone(),
                    remote,
                    request,
                )
            });
            let connection = http
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades();
            let mut shutdown = self.shutdown.clone();
            let drain = self.drain.clone();
            tokio::spawn(async move {
                let _slot = slot;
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

/// Routes one request: enforces the allowed hosts and the path prefix, then hands it to the
/// application.
async fn dispatch(
    app: Router,
    routing: Arc<Routing>,
    slot: ConnectionSlot,
    remote: SocketAddr,
    request: Request<Incoming>,
) -> Result<Response<Body>, Infallible> {
    let mut request = request.map(Body::new);
    if !routing.hosts.allows(authority(&request)) {
        tracing::debug!(%remote, "request for a host that is not allowed");
        return Ok(bare_not_found());
    }
    if let Some(prefix) = &routing.prefix {
        match strip_prefix(prefix, request.uri()) {
            Prefixed::Inside(uri) => *request.uri_mut() = uri,
            Prefixed::Root(location) => return Ok(redirect(&location)),
            Prefixed::Outside => {
                tracing::debug!(%remote, "request outside the path prefix");
                return Ok(bare_not_found());
            }
        }
    }
    request.extensions_mut().insert(ConnectInfo(remote));
    request.extensions_mut().insert(slot);
    let authenticated = routing.auth.is_valid(bearer(request.headers()));
    let mut response = app.oneshot(request).await?;
    if response.status() == StatusCode::METHOD_NOT_ALLOWED && !authenticated {
        // Only authenticated clients learn the methods of a route.
        response.headers_mut().remove(header::ALLOW);
    }
    Ok(response)
}

/// The authority a request is for: from an absolute-form target, otherwise the `Host` header
/// (HTTP/1.1 requires one of them).
fn authority<B>(request: &Request<B>) -> Option<&str> {
    match request.uri().authority() {
        Some(authority) => Some(authority.as_str()),
        None => request.headers().get(header::HOST)?.to_str().ok(),
    }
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

    #[test]
    fn host_policy() {
        let loopback: SocketAddr = "127.0.0.1:8080".parse().unwrap();
        let lan: SocketAddr = "0.0.0.0:8080".parse().unwrap();
        let named = [AllowedHost::new("mirage.lan").unwrap()];

        let local = HostPolicy::new(loopback, &[]);
        for ok in [
            "127.0.0.1:8080",
            "127.0.0.1",
            "localhost:8080",
            "LOCALHOST.:9",
            "app.localhost",
            "[::1]:8080",
            "192.168.1.5:80",
        ] {
            assert!(local.allows(Some(ok)), "{ok}");
        }
        for refused in ["evil.example:8080", "localhost.evil.example", "", "a b"] {
            assert!(!local.allows(Some(refused)), "{refused}");
        }
        assert!(!local.allows(None));

        assert!(matches!(HostPolicy::new(lan, &[]), HostPolicy::Any));
        assert!(HostPolicy::new(lan, &[]).allows(Some("anything.example")));
        assert!(HostPolicy::new(lan, &[]).allows(None));

        let restricted = HostPolicy::new(lan, &named);
        assert!(restricted.allows(Some("Mirage.LAN:8080")));
        assert!(restricted.allows(Some("10.0.0.2:8080")));
        assert!(!restricted.allows(Some("other.lan")));
    }

    #[test]
    fn per_client_limits() {
        let table = Arc::new(PerClient::new(2));
        let a: IpAddr = "192.0.2.1".parse().unwrap();
        let b: IpAddr = "2001:db8::1".parse().unwrap();
        let b_same_net: IpAddr = "2001:db8::2".parse().unwrap();
        let first = table.try_acquire(a).unwrap();
        let second = table.try_acquire(a).unwrap();
        assert!(table.try_acquire(a).is_none());
        let b1 = table.try_acquire(b).unwrap();
        let b2 = table.try_acquire(b_same_net).unwrap();
        assert!(table.try_acquire(b).is_none());
        drop(first);
        assert!(table.try_acquire(a).is_some());
        drop((second, b1, b2));
        assert!(table.open.lock().unwrap().is_empty(), "no leftover entries");
    }
}
