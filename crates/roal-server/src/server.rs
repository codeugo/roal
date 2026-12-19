use std::collections::HashMap;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, Response, StatusCode, header};
use hyper::body::Incoming;
use hyper_util::rt::{TokioIo, TokioTimer};
use roal_core::EngineHandle;
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::JoinHandle;
use tower::ServiceExt as _;

use crate::auth::{Authenticator, bearer, client_key};
use crate::config::{AllowedHost, ServerConfig, split_authority};
use crate::error::ServerError;
use crate::router;

/// A WebSocket counts as a connection until it has authenticated.
const MAX_CONNECTIONS: usize = 256;
/// Also the idle keep-alive timeout.
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// The running HTTP server; dropping it stops it without waiting.
#[derive(Debug)]
pub struct Server {
    local_addr: SocketAddr,
    shutdown: watch::Sender<bool>,
    task: JoinHandle<()>,
    drain: mpsc::Receiver<()>,
}

impl Server {
    /// Binds and starts serving in background tasks.
    pub async fn bind(config: ServerConfig, engine: EngineHandle) -> Result<Self, ServerError> {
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
                hosts: HostPolicy::new(config.bind, &config.allowed_hosts),
                auth,
            }),
            connections: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            per_client: Arc::new(PerClient::new(config.max_connections_per_ip)),
            shutdown: shutdown_rx,
            drain: drain_tx,
        };
        let task = tokio::spawn(accept.run());
        tracing::debug!(%local_addr, "HTTP server listening");
        Ok(Self {
            local_addr,
            shutdown: shutdown_tx,
            task,
            drain: drain_rx,
        })
    }

    /// The address actually bound.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// The UI root URL, with an unspecified bind address shown as loopback.
    pub fn local_url(&self) -> String {
        let mut addr = self.local_addr;
        if addr.ip().is_unspecified() {
            addr.set_ip(match addr {
                SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
                SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
            });
        }
        format!("http://{addr}/")
    }

    /// Stops gracefully, waiting a few seconds for open requests and sessions.
    pub async fn shutdown(mut self) {
        self.shutdown.send_replace(true);
        if let Err(error) = self.task.await {
            tracing::error!(%error, "HTTP accept loop failed");
        }
        if tokio::time::timeout(SHUTDOWN_GRACE, self.drain.recv())
            .await
            .is_err()
        {
            tracing::warn!("HTTP connections still open after the shutdown grace period");
        }
        tracing::debug!("HTTP server stopped");
    }
}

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
    shutdown: watch::Receiver<bool>,
    drain: mpsc::Sender<()>,
}

struct Routing {
    hosts: HostPolicy,
    auth: Arc<Authenticator>,
}

#[derive(Debug)]
enum HostPolicy {
    Any,
    /// Plus `localhost`, `*.localhost` and IP literals.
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

    /// DNS rebinding needs an attacker's host name, so localhost and IPs pass on any port.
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

/// Holds only clients with open connections, so bounded by `MAX_CONNECTIONS`.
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

struct ClientPermit {
    table: Arc<PerClient>,
    key: IpAddr,
}

impl Drop for ClientPermit {
    fn drop(&mut self) {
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

/// Carried by every request so a WebSocket keeps it after the upgrade until authenticated.
#[derive(Clone)]
pub(crate) struct ConnectionSlot(#[allow(dead_code)] Arc<(OwnedSemaphorePermit, ClientPermit)>);

impl Acceptor {
    async fn run(mut self) {
        let mut http = hyper::server::conn::http1::Builder::new();
        http.timer(TokioTimer::new())
            .header_read_timeout(HEADER_READ_TIMEOUT)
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

fn authority<B>(request: &Request<B>) -> Option<&str> {
    match request.uri().authority() {
        Some(authority) => Some(authority.as_str()),
        None => request.headers().get(header::HOST)?.to_str().ok(),
    }
}

fn bare_not_found() -> Response<Body> {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NOT_FOUND;
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_policy() {
        let loopback: SocketAddr = "127.0.0.1:8080".parse().unwrap();
        let lan: SocketAddr = "0.0.0.0:8080".parse().unwrap();
        let named = [AllowedHost::new("roal.lan").unwrap()];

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
        assert!(restricted.allows(Some("ROAL.LAN:8080")));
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
