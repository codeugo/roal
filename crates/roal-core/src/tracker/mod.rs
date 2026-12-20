mod connect;
mod http;
mod response;
mod tls;

pub use tls::tls_connector;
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
        profile.query.render(&values, &profile.encoder)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnnounceResponse {
    /// Seconds.
    pub(crate) interval: u32,
    pub(crate) min_interval: Option<u32>,
    /// Seeders, including us when registered; `None` when the tracker does not say.
    pub(crate) complete: Option<u32>,
    pub(crate) incomplete: Option<u32>,
    pub(crate) warning: Option<String>,
}

/// Messages are shown to users.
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

/// Connect and proxy failures must map to their own variant: `may_have_reached` depends on it.
impl From<std::io::Error> for TrackerError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

pub(crate) type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Faked in tests.
pub(crate) trait Announcer: Send + Sync + 'static {
    fn announce(
        &self,
        request: AnnounceRequest,
    ) -> BoxFuture<'_, Result<AnnounceResponse, TrackerError>>;

    /// `GET` through the same transport, proxy included; the body of a 2xx response.
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(&str, &str)],
    ) -> BoxFuture<'a, Result<Vec<u8>, TrackerError>>;
}

#[derive(Debug, Clone)]
pub(crate) struct TransportSettings {
    pub(crate) proxy: Option<ProxyUrl>,
    pub(crate) connect_timeout: Duration,
    pub(crate) request_timeout: Duration,
    pub(crate) udp: udp::UdpSettings,
    /// `None`: one ephemeral socket per announce.
    pub(crate) udp_endpoint: Option<Arc<udp::Endpoint>>,
    pub(crate) extra_roots: Vec<CertificateDer<'static>>,
}

#[derive(Debug)]
pub(crate) struct TrackerClient {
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
            connector: connect::Connector::new(settings.proxy, tls, settings.connect_timeout),
            request_timeout: settings.request_timeout,
            udp: settings.udp,
            udp_connections: udp::ConnectionCache::default(),
            udp_endpoint: settings.udp_endpoint,
        })
    }
}

impl Announcer for TrackerClient {
    fn announce(
        &self,
        request: AnnounceRequest,
    ) -> BoxFuture<'_, Result<AnnounceResponse, TrackerError>> {
        Box::pin(async move {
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
        })
    }

    fn fetch<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(&str, &str)],
    ) -> BoxFuture<'a, Result<Vec<u8>, TrackerError>> {
        Box::pin(async move {
            let url = TrackerUrl::parse(url).map_err(|e| TrackerError::Connect(e.to_string()))?;
            if !url.is_http() {
                return Err(TrackerError::Connect("not an HTTP URL".into()));
            }
            let response = http::get(&self.connector, &url, headers, self.request_timeout).await?;
            if (200..300).contains(&response.status) {
                Ok(response.body)
            } else {
                Err(TrackerError::Status(response.status))
            }
        })
    }
}

#[cfg(test)]
mod tests;
