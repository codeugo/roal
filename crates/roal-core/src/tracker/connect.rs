//! Outbound TCP connections: direct, through an HTTP(S) proxy (`CONNECT` or absolute-form
//! forwarding) or through a SOCKS5 proxy, optionally wrapped in TLS.

use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use super::{TrackerError, tls};
use crate::url::{Host, ProxyKind, ProxyUrl, Scheme, TrackerUrl};

/// A bidirectional byte stream.
pub(crate) trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// A boxed stream (plain TCP, TLS, or TLS over TLS through an HTTPS proxy).
pub(crate) type BoxIo = Box<dyn Io>;

/// Largest proxy `CONNECT` response head accepted.
const MAX_PROXY_RESPONSE: usize = 16 * 1024;

/// An established connection ready for an HTTP request.
pub(crate) struct Connection {
    pub(crate) io: BoxIo,
    /// The request goes to an HTTP proxy that forwards it: use the absolute-form target.
    pub(crate) absolute_form: bool,
    /// `Proxy-Authorization` value to send with absolute-form requests.
    pub(crate) proxy_authorization: Option<String>,
}

/// Opens connections according to the proxy configuration.
#[derive(Clone)]
pub(crate) struct Connector {
    proxy: Option<ProxyUrl>,
    tls: TlsConnector,
    connect_timeout: Duration,
}

impl std::fmt::Debug for Connector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connector")
            .field("proxy", &self.proxy)
            .field("connect_timeout", &self.connect_timeout)
            .finish_non_exhaustive()
    }
}

impl Connector {
    pub(crate) fn new(
        proxy: Option<ProxyUrl>,
        tls: TlsConnector,
        connect_timeout: Duration,
    ) -> Self {
        Self {
            proxy,
            tls,
            connect_timeout,
        }
    }

    pub(crate) fn proxy(&self) -> Option<&ProxyUrl> {
        self.proxy.as_ref()
    }

    /// Connects to the host of an `http`/`https` URL.
    pub(crate) async fn connect(&self, url: &TrackerUrl) -> Result<Connection, TrackerError> {
        let Some(proxy) = &self.proxy else {
            let io = self.tcp(url.host(), url.port()).await?;
            return self.finish(url, io).await;
        };
        let proxy_io = self.tcp(&proxy.host, proxy.port).await?;
        match proxy.kind {
            ProxyKind::Socks5 => {
                let mut io = proxy_io;
                self.timed(socks5_handshake(&mut io, proxy, url.host(), url.port()))
                    .await?;
                self.finish(url, io).await
            }
            ProxyKind::Http | ProxyKind::Https => {
                let mut io = if proxy.kind == ProxyKind::Https {
                    let tls = self
                        .timed(tls::handshake(&self.tls, &proxy.host, proxy_io))
                        .await?;
                    Box::new(tls) as BoxIo
                } else {
                    proxy_io
                };
                let authorization = proxy
                    .credentials
                    .as_ref()
                    .map(|(user, pass)| basic_auth(user, pass));
                if url.scheme() == Scheme::Https {
                    self.timed(http_connect(&mut io, url, authorization.as_deref()))
                        .await?;
                    self.finish(url, io).await
                } else {
                    Ok(Connection {
                        io,
                        absolute_form: true,
                        proxy_authorization: authorization,
                    })
                }
            }
        }
    }

    /// Wraps `io` in TLS for an `https` URL.
    async fn finish(&self, url: &TrackerUrl, io: BoxIo) -> Result<Connection, TrackerError> {
        let io = if url.scheme() == Scheme::Https {
            Box::new(
                self.timed(tls::handshake(&self.tls, url.host(), io))
                    .await?,
            ) as BoxIo
        } else {
            io
        };
        Ok(Connection {
            io,
            absolute_form: false,
            proxy_authorization: None,
        })
    }

    async fn tcp(&self, host: &Host, port: u16) -> Result<BoxIo, TrackerError> {
        let target = host.to_connect_string();
        let stream = self
            .timed(async {
                TcpStream::connect((target.as_str(), port))
                    .await
                    .map_err(|e| TrackerError::Connect(format!("{host}:{port}: {e}")))
            })
            .await?;
        // Small request/response exchanges: disable Nagle like real clients do. Only latency is
        // at stake, so a failure does not fail the announce.
        if let Err(error) = stream.set_nodelay(true) {
            tracing::debug!(%error, "cannot disable Nagle's algorithm");
        }
        Ok(Box::new(stream))
    }

    async fn timed<T>(
        &self,
        future: impl Future<Output = Result<T, TrackerError>>,
    ) -> Result<T, TrackerError> {
        tokio::time::timeout(self.connect_timeout, future)
            .await
            .map_err(|_| TrackerError::Timeout)?
    }
}

/// `Basic` credentials for `Proxy-Authorization`.
pub(crate) fn basic_auth(user: &str, password: &str) -> String {
    format!("Basic {}", base64(format!("{user}:{password}").as_bytes()))
}

fn base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 0x3f) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Opens a tunnel through an HTTP proxy.
async fn http_connect(
    io: &mut BoxIo,
    url: &TrackerUrl,
    authorization: Option<&str>,
) -> Result<(), TrackerError> {
    let authority = format!("{}:{}", url.host(), url.port());
    let mut request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(value) = authorization {
        request.push_str("Proxy-Authorization: ");
        request.push_str(value);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    io.write_all(request.as_bytes())
        .await
        .map_err(|e| TrackerError::Proxy(e.to_string()))?;
    io.flush()
        .await
        .map_err(|e| TrackerError::Proxy(e.to_string()))?;

    // The proxy sends nothing after its response head until we speak, so reading in chunks
    // cannot swallow tunnel bytes.
    let mut buf = Vec::with_capacity(512);
    let mut chunk = [0_u8; 512];
    loop {
        let n = io
            .read(&mut chunk)
            .await
            .map_err(|e| TrackerError::Proxy(e.to_string()))?;
        if n == 0 {
            return Err(TrackerError::Proxy("proxy closed the connection".into()));
        }
        buf.extend_from_slice(&chunk[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut response = httparse::Response::new(&mut headers);
        match response.parse(&buf) {
            Ok(httparse::Status::Complete(_)) => {
                let code = response.code.unwrap_or(0);
                if (200..300).contains(&code) {
                    return Ok(());
                }
                return Err(TrackerError::Proxy(format!(
                    "proxy refused CONNECT: {code} {}",
                    crate::text::clean_remote_text(response.reason.unwrap_or_default())
                )));
            }
            Ok(httparse::Status::Partial) if buf.len() < MAX_PROXY_RESPONSE => {}
            Ok(httparse::Status::Partial) => {
                return Err(TrackerError::Proxy("proxy response too large".into()));
            }
            Err(e) => return Err(TrackerError::Proxy(format!("invalid proxy response: {e}"))),
        }
    }
}

/// SOCKS5 (RFC 1928) `CONNECT` with optional username/password authentication (RFC 1929).
/// Host names are always sent to the proxy for resolution, so no DNS query leaks locally.
async fn socks5_handshake(
    io: &mut BoxIo,
    proxy: &ProxyUrl,
    host: &Host,
    port: u16,
) -> Result<(), TrackerError> {
    let err = |e: std::io::Error| TrackerError::Proxy(format!("SOCKS5: {e}"));
    let greeting: &[u8] = if proxy.credentials.is_some() {
        &[5, 2, 0, 2]
    } else {
        &[5, 1, 0]
    };
    io.write_all(greeting).await.map_err(err)?;
    let mut reply = [0_u8; 2];
    io.read_exact(&mut reply).await.map_err(err)?;
    if reply[0] != 5 {
        return Err(TrackerError::Proxy("SOCKS5: not a SOCKS5 proxy".into()));
    }
    match (reply[1], &proxy.credentials) {
        (0, _) => {}
        (2, Some((user, pass))) => {
            let (user, pass) = (user.as_bytes(), pass.as_bytes());
            let (Ok(user_len), Ok(pass_len)) = (u8::try_from(user.len()), u8::try_from(pass.len()))
            else {
                return Err(TrackerError::Proxy("SOCKS5: credentials too long".into()));
            };
            let mut auth = Vec::with_capacity(3 + user.len() + pass.len());
            auth.extend_from_slice(&[1, user_len]);
            auth.extend_from_slice(user);
            auth.push(pass_len);
            auth.extend_from_slice(pass);
            io.write_all(&auth).await.map_err(err)?;
            let mut status = [0_u8; 2];
            io.read_exact(&mut status).await.map_err(err)?;
            if status[1] != 0 {
                return Err(TrackerError::Proxy("SOCKS5: authentication failed".into()));
            }
        }
        _ => {
            return Err(TrackerError::Proxy(
                "SOCKS5: no acceptable authentication method".into(),
            ));
        }
    }

    let mut request = vec![5, 1, 0];
    match host {
        Host::V4(ip) => {
            request.push(1);
            request.extend_from_slice(&ip.octets());
        }
        Host::V6(ip) => {
            request.push(4);
            request.extend_from_slice(&ip.octets());
        }
        Host::Domain(domain) => {
            let len = u8::try_from(domain.len())
                .map_err(|_| TrackerError::Proxy("SOCKS5: host name too long".into()))?;
            request.extend_from_slice(&[3, len]);
            request.extend_from_slice(domain.as_bytes());
        }
    }
    request.extend_from_slice(&port.to_be_bytes());
    io.write_all(&request).await.map_err(err)?;

    let mut head = [0_u8; 4];
    io.read_exact(&mut head).await.map_err(err)?;
    if head[1] != 0 {
        let reason = match head[1] {
            1 => "general failure",
            2 => "connection not allowed by ruleset",
            3 => "network unreachable",
            4 => "host unreachable",
            5 => "connection refused",
            6 => "TTL expired",
            7 => "command not supported",
            8 => "address type not supported",
            _ => "unknown error",
        };
        return Err(TrackerError::Proxy(format!("SOCKS5: {reason}")));
    }
    let address_len = match head[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut len = [0_u8; 1];
            io.read_exact(&mut len).await.map_err(err)?;
            usize::from(len[0])
        }
        _ => return Err(TrackerError::Proxy("SOCKS5: invalid reply".into())),
    };
    let mut bound = vec![0_u8; address_len + 2];
    io.read_exact(&mut bound).await.map_err(err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648_vectors() {
        for (input, expected) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input.as_bytes()), expected);
        }
        assert_eq!(
            basic_auth("Aladdin", "open sesame"),
            "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
        );
    }
}
