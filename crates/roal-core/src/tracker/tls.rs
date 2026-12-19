//! TLS client configuration (rustls with the `ring` provider and the bundled Mozilla roots),
//! for the trackers and for the CLI's connections to a ROAL instance.

use std::sync::Arc;

use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};

use super::TrackerError;
use super::connect::BoxIo;
use crate::url::Host;

/// Builds the TLS client configuration. `extra_roots` are trusted in addition to the bundled
/// Mozilla root store (tests use it for self-signed mock trackers).
pub(crate) fn connector(
    extra_roots: &[CertificateDer<'static>],
) -> Result<TlsConnector, TrackerError> {
    let mut roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    for cert in extra_roots {
        roots
            .add(cert.clone())
            .map_err(|e| TrackerError::Tls(e.to_string()))?;
    }
    // rustls 0.23.48 deprecates the ring provider because it lacks post-quantum key exchange.
    // ring is kept on purpose: it builds everywhere without cmake/NASM (musl, cross, Windows) and
    // tracker announces are short-lived, low-value traffic. Revisit when switching to aws-lc-rs.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| TrackerError::Tls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

/// The TLS connector of ROAL's HTTPS clients: [`connector`] with the bundled roots only.
///
/// # Panics
///
/// Never: the `ring` provider supports the safe default protocol versions.
pub fn tls_connector() -> TlsConnector {
    connector(&[]).expect("the ring provider supports the safe default protocol versions")
}

/// Performs a TLS handshake over `io` for `host`.
pub(crate) async fn handshake(
    connector: &TlsConnector,
    host: &Host,
    io: BoxIo,
) -> Result<TlsStream<BoxIo>, TrackerError> {
    let name = match host {
        Host::Domain(domain) => ServerName::try_from(domain.clone())
            .map_err(|_| TrackerError::Tls(format!("invalid TLS server name {domain}")))?,
        Host::V4(ip) => ServerName::IpAddress(std::net::IpAddr::V4(*ip).into()),
        Host::V6(ip) => ServerName::IpAddress(std::net::IpAddr::V6(*ip).into()),
    };
    connector
        .connect(name, io)
        .await
        .map_err(|e| TrackerError::Tls(e.to_string()))
}
