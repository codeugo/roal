//! Tracker clients: HTTP(S) (byte-exact client emulation) and UDP (BEP 15), behind one
//! [`Announcer`] abstraction so the engine can be tested against an in-memory fake.

mod connect;
pub(crate) mod http;
mod response;
mod tls;
pub(crate) mod udp;

use std::future::Future;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio_rustls::rustls::pki_types::CertificateDer;

use crate::model::AnnounceEvent;
use crate::profile::{ClientProfile, Key, QueryValues};
use crate::types::{InfoHash, PeerId};
use crate::url::{ProxyUrl, Scheme, TrackerUrl};

#[cfg(test)]
pub(crate) use self::connect::basic_auth;

/// Everything needed to send one announce.
#[derive(Debug, Clone)]
pub(crate) struct AnnounceRequest {
    pub(crate) url: TrackerUrl,
    pub(crate) profile: Arc<ClientProfile>,
    pub(crate) info_hash: InfoHash,
    pub(crate) peer_id: PeerId,
    pub(crate) key: Option<Key>,
    pub(crate) event: AnnounceEvent,
    pub(crate) uploaded: u64,
    pub(crate) downloaded: u64,
    pub(crate) left: u64,
    pub(crate) port: u16,
    pub(crate) ipv4: Option<Ipv4Addr>,
    pub(crate) ipv6: Option<Ipv6Addr>,
}

impl AnnounceRequest {
    /// The announce query string, rendered from the profile template.
    pub(crate) fn query(&self) -> String {
        let profile = &self.profile;
        let values = QueryValues {
            info_hash: &self.info_hash,
            peer_id: &self.peer_id,
            encode_peer_id: profile.peer_id.url_encode,
            key: self.key.as_ref(),
            uploaded: self.uploaded,
            downloaded: self.downloaded,
            left: self.left,
            port: self.port,
            numwant: profile.numwant_for(self.event),
            event: self.event,
            ipv4: self.ipv4,
            ipv6: self.ipv6,
        };
        let mut query = String::with_capacity(256);
        profile
            .query
            .render_into(&values, &profile.encoder, &mut query);
        query
    }
}

/// A successful announce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnnounceResponse {
    /// Seconds until the next regular announce.
    pub(crate) interval: u32,
    /// Lower bound for announces, if the tracker gave one.
    pub(crate) min_interval: Option<u32>,
    /// Seeders, as reported (including us when we are registered).
    pub(crate) complete: u32,
    /// Leechers.
    pub(crate) incomplete: u32,
    /// Tracker warning message.
    pub(crate) warning: Option<String>,
}

/// Why an announce failed. Messages are shown to users.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum TrackerError {
    #[error("connection failed: {0}")]
    Connect(String),
    #[error("tracker did not answer in time")]
    Timeout,
    #[error("I/O error: {0}")]
    Io(String),
    #[error("TLS error: {0}")]
    Tls(String),
    #[error("proxy error: {0}")]
    Proxy(String),
    #[error("tracker answered HTTP {0}")]
    Status(u16),
    #[error("invalid tracker response: {0}")]
    InvalidResponse(String),
    #[error("tracker error: {0}")]
    Failure(String),
    #[error("tracker response too large")]
    TooLarge,
    #[error("too many redirects")]
    TooManyRedirects,
    #[error("UDP trackers cannot be used through a proxy")]
    UdpThroughProxy,
}

impl TrackerError {
    /// Whether the announce may have reached the tracker (and registered us) despite the error:
    /// `false` only when the request was certainly never delivered, or was refused.
    pub(crate) fn may_have_reached(&self) -> bool {
        !matches!(
            self,
            Self::Connect(_)
                | Self::Tls(_)
                | Self::Proxy(_)
                | Self::UdpThroughProxy
                | Self::Failure(_)
        )
    }
}

/// A local I/O failure. Errors that tell where the exchange failed (connecting, the proxy) are
/// mapped to their own variant explicitly: [`TrackerError::may_have_reached`] depends on it.
impl From<std::io::Error> for TrackerError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// A boxed, `'static` future.
pub(crate) type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Sends announces and plain HTTP requests. Implemented by [`TrackerClient`] and by test fakes.
pub(crate) trait Announcer: Send + Sync + 'static {
    /// Sends one announce.
    fn announce(
        &self,
        request: AnnounceRequest,
    ) -> BoxFuture<Result<AnnounceResponse, TrackerError>>;

    /// `GET`s a URL through the same transport (proxy included) and returns the body of a 2xx
    /// response. Used for external IP discovery.
    fn fetch(
        &self,
        url: String,
        headers: Vec<(String, String)>,
    ) -> BoxFuture<Result<Vec<u8>, TrackerError>>;
}

/// Network settings of a [`TrackerClient`].
#[derive(Debug, Clone)]
pub(crate) struct TransportSettings {
    pub(crate) proxy: Option<ProxyUrl>,
    pub(crate) connect_timeout: Duration,
    pub(crate) request_timeout: Duration,
    pub(crate) udp: udp::UdpSettings,
    /// The engine's UDP sockets on the peer port (`None`: one ephemeral socket per announce).
    pub(crate) udp_endpoint: Option<Arc<udp::Endpoint>>,
    pub(crate) extra_roots: Vec<CertificateDer<'static>>,
}

/// The real tracker client.
#[derive(Debug, Clone)]
pub(crate) struct TrackerClient {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    connector: connect::Connector,
    request_timeout: Duration,
    udp: udp::UdpSettings,
    udp_connections: udp::ConnectionCache,
    udp_endpoint: Option<Arc<udp::Endpoint>>,
}

impl TrackerClient {
    pub(crate) fn new(settings: TransportSettings) -> Result<Self, TrackerError> {
        let tls = tls::connector(&settings.extra_roots)?;
        Ok(Self {
            inner: Arc::new(Inner {
                connector: connect::Connector::new(settings.proxy, tls, settings.connect_timeout),
                request_timeout: settings.request_timeout,
                udp: settings.udp,
                udp_connections: udp::ConnectionCache::default(),
                udp_endpoint: settings.udp_endpoint,
            }),
        })
    }
}

impl Inner {
    async fn announce(&self, request: AnnounceRequest) -> Result<AnnounceResponse, TrackerError> {
        if request.url.scheme() == Scheme::Udp {
            if self.connector.proxy().is_some() {
                return Err(TrackerError::UdpThroughProxy);
            }
            return udp::announce(
                &request,
                self.udp,
                &self.udp_connections,
                self.udp_endpoint.as_deref(),
            )
            .await;
        }
        let query = request.query();
        let url = request
            .url
            .with_target(request.url.target_with_query(&query));
        let headers: Vec<(&str, &str)> = request.profile.headers().collect();
        tracing::debug!(tracker = %request.url, event = ?request.event, "announcing");
        let response = http::get(&self.connector, &url, &headers, self.request_timeout).await?;
        // Trackers sometimes send a bencoded failure with an error status: prefer the body.
        match response::parse(&response.body, request.event != AnnounceEvent::Stopped) {
            Err(TrackerError::InvalidResponse(_)) if !(200..300).contains(&response.status) => {
                Err(TrackerError::Status(response.status))
            }
            other => other,
        }
    }

    async fn fetch(
        &self,
        url: String,
        headers: Vec<(String, String)>,
    ) -> Result<Vec<u8>, TrackerError> {
        let url = TrackerUrl::parse(&url).map_err(|e| TrackerError::Connect(e.to_string()))?;
        if !url.is_http() {
            return Err(TrackerError::Connect("not an HTTP URL".into()));
        }
        let headers: Vec<(&str, &str)> = headers
            .iter()
            .map(|(n, v)| (n.as_str(), v.as_str()))
            .collect();
        let response = http::get(&self.connector, &url, &headers, self.request_timeout).await?;
        if (200..300).contains(&response.status) {
            Ok(response.body)
        } else {
            Err(TrackerError::Status(response.status))
        }
    }
}

impl Announcer for TrackerClient {
    fn announce(
        &self,
        request: AnnounceRequest,
    ) -> BoxFuture<Result<AnnounceResponse, TrackerError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.announce(request).await })
    }

    fn fetch(
        &self,
        url: String,
        headers: Vec<(String, String)>,
    ) -> BoxFuture<Result<Vec<u8>, TrackerError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move { inner.fetch(url, headers).await })
    }
}

#[cfg(test)]
mod tests;
