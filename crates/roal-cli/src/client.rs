//! A small client for the ROAL HTTP API (one connection per request, HTTP/1.1, optional TLS)
//! and its WebSocket event stream.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::SinkExt as _;
use http_body_util::{BodyExt as _, Full, Limited};
use hyper::body::Bytes;
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use roal_server::SecretToken;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{self, ClientConfig, RootCertStore};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Generous: `seeding/stop` waits for the `stopped` announces.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_RESPONSE: usize = 64 * 1024 * 1024;

/// Errors of API calls.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ClientError {
    /// The URL cannot be used.
    #[error("invalid URL `{url}`: {reason}")]
    InvalidUrl { url: String, reason: &'static str },
    /// Connection refused, timed out, TLS failure...
    #[error("cannot reach {url}: {source}")]
    Unreachable {
        url: String,
        #[source]
        source: io::Error,
    },
    /// The server answered with an error envelope (or an unexpected status).
    #[error("{message}")]
    Api {
        status: StatusCode,
        code: String,
        message: String,
    },
    /// The server's answer could not be understood.
    #[error("unexpected response from the server: {0}")]
    Protocol(String),
}

impl ClientError {
    /// Whether the server could not be reached at all.
    pub(crate) fn is_unreachable(&self) -> bool {
        matches!(self, Self::Unreachable { .. })
    }
}

/// A ROAL API endpoint.
#[derive(Clone)]
pub(crate) struct ApiClient {
    /// The base URL as given (for messages).
    url: String,
    /// Host to connect to (IPv6 without brackets).
    host: String,
    port: u16,
    /// `Host` header value.
    authority: String,
    /// Path of the UI root, ending with `/`.
    base_path: String,
    tls: Option<TlsConnector>,
    token: SecretToken,
}

impl std::fmt::Debug for ApiClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApiClient")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl ApiClient {
    /// A client for the instance whose UI root (or API root) is `url`.
    pub(crate) fn new(url: &str, token: SecretToken) -> Result<Self, ClientError> {
        let invalid = |reason| ClientError::InvalidUrl {
            url: url.to_owned(),
            reason,
        };
        let uri: Uri = url.parse().map_err(|_| invalid("not a URL"))?;
        let tls = match uri.scheme_str() {
            Some("http") => false,
            Some("https") => true,
            _ => return Err(invalid("the scheme must be http or https")),
        };
        let authority = uri.authority().ok_or_else(|| invalid("no host"))?;
        let host = authority
            .host()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let port = authority.port_u16().unwrap_or(if tls { 443 } else { 80 });
        // Accept the UI root as well as a URL pointing at the API root; the path is the
        // sub-path a reverse proxy may mount ROAL under.
        let mut base_path = uri.path().to_owned();
        for suffix in ["/api/v1/", "/api/v1"] {
            if let Some(stripped) = base_path.strip_suffix(suffix) {
                base_path.truncate(stripped.len());
                break;
            }
        }
        if !base_path.ends_with('/') {
            base_path.push('/');
        }
        Ok(Self {
            url: url.to_owned(),
            host,
            port,
            authority: authority.as_str().to_owned(),
            base_path,
            tls: if tls { Some(tls_connector()?) } else { None },
            token,
        })
    }

    async fn connect(&self) -> Result<Stream, ClientError> {
        let unreachable = |source| ClientError::Unreachable {
            url: self.url.clone(),
            source,
        };
        let tcp = tokio::time::timeout(
            CONNECT_TIMEOUT,
            TcpStream::connect((self.host.as_str(), self.port)),
        )
        .await
        .map_err(|_| {
            unreachable(io::Error::new(
                io::ErrorKind::TimedOut,
                "connection timed out",
            ))
        })?
        .map_err(unreachable)?;
        let _ = tcp.set_nodelay(true);
        let Some(connector) = &self.tls else {
            return Ok(Stream::Plain(tcp));
        };
        let name = ServerName::try_from(self.host.clone())
            .map_err(|e| unreachable(io::Error::new(io::ErrorKind::InvalidInput, e)))?;
        let tls = tokio::time::timeout(CONNECT_TIMEOUT, connector.connect(name, tcp))
            .await
            .map_err(|_| {
                unreachable(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "TLS handshake timed out",
                ))
            })?
            .map_err(unreachable)?;
        Ok(Stream::Tls(Box::new(tls)))
    }

    /// The URL as given.
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    /// Whether the token would travel unencrypted beyond this machine: plain `http://` to a host
    /// other than a loopback address or `localhost`.
    pub(crate) fn sends_token_in_clear(&self) -> bool {
        let loopback = self.host.eq_ignore_ascii_case("localhost")
            || self
                .host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback());
        self.tls.is_none() && !loopback
    }

    /// `GET /health`, without the token: whoever answers there gets no secret.
    pub(crate) async fn health(&self) -> Result<(), ClientError> {
        let (status, body) = self.send_as(Method::GET, "/health", None, false).await?;
        Self::check(status, &body)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        content: Option<(String, Vec<u8>)>,
    ) -> Result<(StatusCode, Bytes), ClientError> {
        self.send_as(method, path, content, true).await
    }

    async fn send_as(
        &self,
        method: Method,
        path: &str,
        content: Option<(String, Vec<u8>)>,
        authenticated: bool,
    ) -> Result<(StatusCode, Bytes), ClientError> {
        let unreachable = |source| ClientError::Unreachable {
            url: self.url.clone(),
            source,
        };
        let io = self.connect().await?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(io))
            .await
            .map_err(|e| unreachable(io::Error::other(e)))?;
        tokio::spawn(async move {
            if let Err(error) = connection.await {
                tracing::debug!(%error, "API connection error");
            }
        });

        let mut request = Request::builder()
            .method(method)
            .uri(format!("{}api/v1{path}", self.base_path))
            .header(header::HOST, &self.authority)
            .header(
                header::USER_AGENT,
                concat!("roal-cli/", env!("CARGO_PKG_VERSION")),
            )
            .header(header::ACCEPT, "application/json");
        if authenticated {
            let mut value = HeaderValue::try_from(format!("Bearer {}", self.token.expose()))
                .expect("a SecretToken is printable ASCII");
            value.set_sensitive(true);
            request = request.header(header::AUTHORIZATION, value);
        }
        let body = match content {
            Some((content_type, bytes)) => {
                request = request.header(header::CONTENT_TYPE, content_type);
                Full::new(Bytes::from(bytes))
            }
            None => Full::default(),
        };
        let request = request
            .body(body)
            .map_err(|e| ClientError::Protocol(e.to_string()))?;

        let exchange = async {
            let response = sender
                .send_request(request)
                .await
                .map_err(|e| unreachable(io::Error::other(e)))?;
            let status = response.status();
            let body = Limited::new(response.into_body(), MAX_RESPONSE)
                .collect()
                .await
                .map_err(|e| ClientError::Protocol(e.to_string()))?
                .to_bytes();
            Ok((status, body))
        };
        tokio::time::timeout(REQUEST_TIMEOUT, exchange)
            .await
            .map_err(|_| {
                unreachable(io::Error::new(io::ErrorKind::TimedOut, "request timed out"))
            })?
    }

    fn check(status: StatusCode, body: &[u8]) -> Result<(), ClientError> {
        #[derive(serde::Deserialize)]
        struct Envelope {
            error: Inner,
        }
        #[derive(serde::Deserialize)]
        struct Inner {
            code: String,
            message: String,
        }
        if status.is_success() {
            return Ok(());
        }
        Err(match serde_json::from_slice::<Envelope>(body) {
            Ok(Envelope { error }) => ClientError::Api {
                status,
                code: error.code,
                message: error.message,
            },
            Err(_) => ClientError::Api {
                status,
                code: if status == StatusCode::NOT_FOUND {
                    "not_found"
                } else {
                    "internal"
                }
                .to_owned(),
                message: format!("the server answered {status}"),
            },
        })
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        content: Option<(String, Vec<u8>)>,
    ) -> Result<T, ClientError> {
        let (status, body) = self.send(method, path, content).await?;
        Self::check(status, &body)?;
        serde_json::from_slice(&body).map_err(|e| ClientError::Protocol(e.to_string()))
    }

    async fn call_empty(&self, method: Method, path: &str) -> Result<(), ClientError> {
        let (status, body) = self.send(method, path, None).await?;
        Self::check(status, &body)
    }

    /// `GET path`, JSON answer.
    pub(crate) async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ClientError> {
        self.call(Method::GET, path, None).await
    }

    /// `PUT path` with a JSON body, JSON answer.
    pub(crate) async fn put<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        let json = serde_json::to_vec(body).map_err(|e| ClientError::Protocol(e.to_string()))?;
        self.call(
            Method::PUT,
            path,
            Some(("application/json".to_owned(), json)),
        )
        .await
    }

    /// `POST path` without body, expecting no content.
    pub(crate) async fn post(&self, path: &str) -> Result<(), ClientError> {
        self.call_empty(Method::POST, path).await
    }

    /// `DELETE path`, expecting no content.
    pub(crate) async fn delete(&self, path: &str) -> Result<(), ClientError> {
        self.call_empty(Method::DELETE, path).await
    }

    /// `POST path` with one multipart `file` part, JSON answer.
    pub(crate) async fn upload<T: DeserializeOwned>(
        &self,
        path: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<T, ClientError> {
        let (content_type, body) = multipart(file_name, bytes)?;
        self.call(Method::POST, path, Some((content_type, body)))
            .await
    }

    /// Opens and authenticates the event stream (the first frame received is the snapshot).
    pub(crate) async fn events(&self) -> Result<WebSocketStream<Stream>, ClientError> {
        let scheme = if self.tls.is_some() { "wss" } else { "ws" };
        let url = format!(
            "{scheme}://{}{}api/v1/events",
            self.authority, self.base_path
        );
        let io = self.connect().await?;
        let (mut socket, _) = tokio_tungstenite::client_async(url, io)
            .await
            .map_err(|e| ClientError::Protocol(e.to_string()))?;
        let auth = serde_json::json!({ "type": "auth", "token": self.token.expose() }).to_string();
        socket
            .send(Message::text(auth))
            .await
            .map_err(|e| ClientError::Protocol(e.to_string()))?;
        Ok(socket)
    }
}

/// A `multipart/form-data` body with one `file` part: (content type, body).
fn multipart(file_name: &str, bytes: &[u8]) -> Result<(String, Vec<u8>), ClientError> {
    let mut random = [0_u8; 12];
    getrandom::fill(&mut random).map_err(|e| ClientError::Protocol(e.to_string()))?;
    let boundary: String = std::iter::once("roal-".to_owned())
        .chain(random.iter().map(|b| format!("{b:02x}")))
        .collect();
    // Quotes and line breaks cannot appear in a quoted parameter: replace them.
    let safe_name: String = file_name
        .chars()
        .map(|c| {
            if matches!(c, '"' | '\r' | '\n' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{safe_name}\"\r\n\
             Content-Type: application/x-bittorrent\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    Ok((format!("multipart/form-data; boundary={boundary}"), body))
}

fn tls_connector() -> Result<TlsConnector, ClientError> {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    // Same provider as roal-core (see its `tracker::tls` for why `ring`).
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| ClientError::Protocol(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

/// A TCP stream, optionally wrapped in TLS.
pub(crate) enum Stream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_flush(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Self::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token() -> SecretToken {
        SecretToken::new("t").unwrap()
    }

    #[test]
    fn parses_instance_urls() {
        let c = ApiClient::new("http://127.0.0.1:8080/roal/", token()).unwrap();
        assert_eq!((c.host.as_str(), c.port), ("127.0.0.1", 8080));
        assert_eq!(c.base_path, "/roal/");
        let c = ApiClient::new("http://[::1]:9000/p/api/v1", token()).unwrap();
        assert_eq!(
            (c.host.as_str(), c.port, c.authority.as_str()),
            ("::1", 9000, "[::1]:9000")
        );
        assert_eq!(c.base_path, "/p/");
        let c = ApiClient::new("https://roal.example.org", token()).unwrap();
        assert_eq!((c.port, c.base_path.as_str()), (443, "/"));
        assert!(c.tls.is_some());
        assert!(ApiClient::new("ftp://x", token()).is_err());
        assert!(ApiClient::new("not a url", token()).is_err());
    }

    #[test]
    fn flags_tokens_sent_in_clear() {
        let clear = |url| ApiClient::new(url, token()).unwrap().sends_token_in_clear();
        assert!(!clear("http://127.0.0.1:8080/"));
        assert!(!clear("http://[::1]:8080/"));
        assert!(!clear("http://LOCALHOST:8080/"));
        assert!(!clear("https://roal.example.org/"));
        assert!(clear("http://roal.example.org/"));
        assert!(clear("http://192.168.1.10:8080/"));
    }

    /// Regression: the health probe of a (possibly stale) instance.json sent the token to
    /// whatever listened on the port it names.
    #[tokio::test]
    async fn health_probes_carry_no_token() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buf = [0_u8; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                let n = socket.read(&mut buf).await.unwrap();
                request.extend_from_slice(&buf[..n]);
            }
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 15\r\n\r\n{\"status\":\"ok\"}")
                .await
                .unwrap();
            String::from_utf8(request).unwrap()
        });
        let client = ApiClient::new(
            &format!("http://127.0.0.1:{port}/"),
            SecretToken::new("s3cret").unwrap(),
        )
        .unwrap();
        client.health().await.unwrap();
        let request = server.await.unwrap();
        assert!(request.starts_with("GET /api/v1/health "), "{request}");
        assert!(
            !request.to_ascii_lowercase().contains("authorization"),
            "{request}"
        );
        assert!(!request.contains("s3cret"), "{request}");
    }

    #[test]
    fn builds_multipart_bodies() {
        let (content_type, body) = multipart("a\"b.torrent", b"d4:infoe").unwrap();
        let boundary = content_type.split("boundary=").nth(1).unwrap();
        let text = String::from_utf8(body).unwrap();
        assert!(text.starts_with(&format!("--{boundary}\r\n")));
        assert!(text.contains("filename=\"a_b.torrent\""));
        assert!(text.ends_with(&format!("\r\n--{boundary}--\r\n")));
    }
}
