use std::sync::Arc;

use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};

use super::TrackerError;
use super::connect::BoxIo;
use crate::url::Host;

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
    // ring is deprecated (no post-quantum key exchange) but builds everywhere without cmake/NASM.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| TrackerError::Tls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

/// TLS connector with the bundled Mozilla roots.
///
/// # Panics
///
/// Never.
pub fn tls_connector() -> TlsConnector {
    connector(&[]).expect("the ring provider supports the safe default protocol versions")
}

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
