//! A minimal HTTP/1.1 client with byte-exact requests.
//!
//! General-purpose clients (hyper, reqwest) normalize header names and inject headers of their
//! own; real BitTorrent clients do not. Here the request head is written verbatim: request line,
//! `Host`, then exactly the profile's headers in declared order and case. Responses are parsed
//! with `httparse`; framing (`Content-Length`, chunked, close-delimited) and content decoding
//! (gzip, deflate) are handled here with strict size limits. One request per connection.

use std::io::Read as _;
use std::time::Duration;

use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::TrackerError;
use super::connect::{BoxIo, Connector};
use crate::url::TrackerUrl;

/// Largest response head accepted.
const MAX_HEAD: usize = 32 * 1024;
/// Largest response body accepted (before and after decoding).
pub(crate) const MAX_BODY: usize = 4 * 1024 * 1024;
/// Redirects followed before giving up.
const MAX_REDIRECTS: usize = 5;
/// Longest chunk-size / trailer line accepted.
const MAX_LINE: usize = 4096;

/// A decoded HTTP response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HttpResponse {
    pub(crate) status: u16,
    pub(crate) body: Vec<u8>,
}

/// Writes a request head: request line, `Host`, the given headers verbatim, blank line.
pub(crate) fn write_request_head<'a>(
    out: &mut Vec<u8>,
    target: &str,
    host: &str,
    headers: impl IntoIterator<Item = (&'a str, &'a str)>,
    proxy_authorization: Option<&str>,
) {
    out.extend_from_slice(b"GET ");
    out.extend_from_slice(target.as_bytes());
    out.extend_from_slice(b" HTTP/1.1\r\nHost: ");
    out.extend_from_slice(host.as_bytes());
    out.extend_from_slice(b"\r\n");
    for (name, value) in headers {
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b": ");
        out.extend_from_slice(value.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    if let Some(value) = proxy_authorization {
        out.extend_from_slice(b"Proxy-Authorization: ");
        out.extend_from_slice(value.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"\r\n");
}

/// Sends a `GET` and returns the (decoded) response, following redirects.
pub(crate) async fn get<'a>(
    connector: &Connector,
    url: &TrackerUrl,
    headers: &'a [(&'a str, &'a str)],
    timeout: Duration,
) -> Result<HttpResponse, TrackerError> {
    let mut url = url.clone();
    for _ in 0..=MAX_REDIRECTS {
        let response = tokio::time::timeout(timeout, get_once(connector, &url, headers))
            .await
            .map_err(|_| TrackerError::Timeout)??;
        match response {
            Exchange::Done(response) => return Ok(response),
            Exchange::Redirect(location) => {
                let next = url
                    .join(&location)
                    .map_err(|e| TrackerError::InvalidResponse(format!("bad redirect: {e}")))?;
                if !next.is_http() {
                    return Err(TrackerError::InvalidResponse(
                        "redirect to a non-HTTP URL".into(),
                    ));
                }
                if url.is_downgrade_to(&next) {
                    // The announce URL (passkey included) would then travel in clear.
                    return Err(TrackerError::InvalidResponse(format!(
                        "refusing to follow a redirect from HTTPS to plain HTTP ({next})"
                    )));
                }
                tracing::debug!(from = %url, to = %next, "following redirect");
                url = next;
            }
        }
    }
    Err(TrackerError::TooManyRedirects)
}

enum Exchange {
    Done(HttpResponse),
    Redirect(String),
}

async fn get_once(
    connector: &Connector,
    url: &TrackerUrl,
    headers: &[(&str, &str)],
) -> Result<Exchange, TrackerError> {
    let mut connection = connector.connect(url).await?;
    let host = url.host_header();
    let absolute;
    let target = if connection.absolute_form {
        absolute = format!("{}://{host}{}", url.scheme().as_str(), url.target());
        absolute.as_str()
    } else {
        url.target()
    };
    let mut head = Vec::with_capacity(512);
    write_request_head(
        &mut head,
        target,
        &host,
        headers.iter().copied(),
        connection.proxy_authorization.as_deref(),
    );
    connection.io.write_all(&head).await.map_err(io_error)?;
    connection.io.flush().await.map_err(io_error)?;
    read_response(&mut connection.io).await
}

#[allow(clippy::needless_pass_by_value)] // used as a `map_err` callback
fn io_error(e: std::io::Error) -> TrackerError {
    TrackerError::Io(e.to_string())
}

struct Head {
    status: u16,
    content_length: Option<u64>,
    chunked: bool,
    content_encoding: Vec<String>,
    location: Option<String>,
}

async fn read_response(io: &mut BoxIo) -> Result<Exchange, TrackerError> {
    let mut reader = Reader {
        io,
        buf: Vec::with_capacity(8192),
        pos: 0,
        eof: false,
    };
    let head = loop {
        let head = reader.read_head().await?;
        // Skip interim responses (100 Continue and friends).
        if !(100..200).contains(&head.status) {
            break head;
        }
    };
    if (300..400).contains(&head.status)
        && matches!(head.status, 301 | 302 | 303 | 307 | 308)
        && let Some(location) = head.location
    {
        return Ok(Exchange::Redirect(location));
    }
    let raw = if matches!(head.status, 204 | 304) {
        Vec::new()
    } else if head.chunked {
        reader.read_chunked().await?
    } else if let Some(length) = head.content_length {
        let length = usize::try_from(length)
            .ok()
            .filter(|&l| l <= MAX_BODY)
            .ok_or(TrackerError::TooLarge)?;
        reader.read_exact_body(length).await?
    } else {
        reader.read_to_end().await?
    };
    let body = decode_body(raw, &head.content_encoding)?;
    Ok(Exchange::Done(HttpResponse {
        status: head.status,
        body,
    }))
}

struct Reader<'a> {
    io: &'a mut BoxIo,
    buf: Vec<u8>,
    pos: usize,
    eof: bool,
}

impl Reader<'_> {
    fn available(&self) -> &[u8] {
        &self.buf[self.pos..]
    }

    /// Reads more bytes; returns `false` at end of stream.
    async fn fill(&mut self) -> Result<bool, TrackerError> {
        if self.eof {
            return Ok(false);
        }
        if self.pos > 0 && self.pos == self.buf.len() {
            self.buf.clear();
            self.pos = 0;
        }
        let mut chunk = [0_u8; 8192];
        let n = self.io.read(&mut chunk).await.map_err(io_error)?;
        if n == 0 {
            self.eof = true;
            return Ok(false);
        }
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(true)
    }

    async fn read_head(&mut self) -> Result<Head, TrackerError> {
        loop {
            let mut headers = [httparse::EMPTY_HEADER; 100];
            let mut response = httparse::Response::new(&mut headers);
            match response.parse(self.available()) {
                Ok(httparse::Status::Complete(len)) => {
                    let head = Head::from_parsed(&response)?;
                    self.pos += len;
                    return Ok(head);
                }
                Ok(httparse::Status::Partial) => {
                    if self.available().len() > MAX_HEAD {
                        return Err(TrackerError::InvalidResponse(
                            "response head too large".into(),
                        ));
                    }
                }
                Err(e) => {
                    return Err(TrackerError::InvalidResponse(format!(
                        "malformed HTTP response: {e}"
                    )));
                }
            }
            if !self.fill().await? {
                return Err(TrackerError::InvalidResponse(
                    "connection closed before the response was complete".into(),
                ));
            }
        }
    }

    async fn read_exact_body(&mut self, length: usize) -> Result<Vec<u8>, TrackerError> {
        while self.available().len() < length {
            if !self.fill().await? {
                return Err(TrackerError::InvalidResponse(
                    "connection closed before the body was complete".into(),
                ));
            }
        }
        let body = self.available()[..length].to_vec();
        self.pos += length;
        Ok(body)
    }

    async fn read_to_end(&mut self) -> Result<Vec<u8>, TrackerError> {
        while self.fill().await? {
            if self.available().len() > MAX_BODY {
                return Err(TrackerError::TooLarge);
            }
        }
        let body = self.available().to_vec();
        self.pos = self.buf.len();
        Ok(body)
    }

    async fn read_line(&mut self) -> Result<Vec<u8>, TrackerError> {
        loop {
            if let Some(end) = self.available().iter().position(|&b| b == b'\n') {
                let mut line = self.available()[..end].to_vec();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                self.pos += end + 1;
                return Ok(line);
            }
            if self.available().len() > MAX_LINE {
                return Err(TrackerError::InvalidResponse(
                    "chunked encoding line too long".into(),
                ));
            }
            if !self.fill().await? {
                return Err(TrackerError::InvalidResponse(
                    "connection closed inside a chunked body".into(),
                ));
            }
        }
    }

    async fn read_chunked(&mut self) -> Result<Vec<u8>, TrackerError> {
        let invalid = || TrackerError::InvalidResponse("invalid chunked encoding".into());
        let mut body = Vec::new();
        loop {
            let line = self.read_line().await?;
            let size_text = line.split(|&b| b == b';').next().unwrap_or_default();
            let size_text = std::str::from_utf8(size_text)
                .map_err(|_| invalid())?
                .trim();
            let size = usize::from_str_radix(size_text, 16).map_err(|_| invalid())?;
            if size == 0 {
                // Trailer section, terminated by an empty line (tolerate EOF instead).
                loop {
                    match self.read_line().await {
                        Ok(line) if line.is_empty() => return Ok(body),
                        Ok(_) => {}
                        Err(_) if self.eof => return Ok(body),
                        Err(e) => return Err(e),
                    }
                }
            }
            if body.len().saturating_add(size) > MAX_BODY {
                return Err(TrackerError::TooLarge);
            }
            let chunk = self.read_exact_body(size).await?;
            body.extend_from_slice(&chunk);
            if !self.read_line().await?.is_empty() {
                return Err(invalid());
            }
        }
    }
}

impl Head {
    fn from_parsed(response: &httparse::Response<'_, '_>) -> Result<Self, TrackerError> {
        let mut head = Self {
            status: response.code.unwrap_or(0),
            content_length: None,
            chunked: false,
            content_encoding: Vec::new(),
            location: None,
        };
        for header in response.headers.iter() {
            let value = String::from_utf8_lossy(header.value);
            let value = value.trim();
            if header.name.eq_ignore_ascii_case("content-length") {
                let length = value
                    .parse::<u64>()
                    .map_err(|_| TrackerError::InvalidResponse("invalid Content-Length".into()))?;
                if head.content_length.is_some_and(|l| l != length) {
                    return Err(TrackerError::InvalidResponse(
                        "conflicting Content-Length headers".into(),
                    ));
                }
                head.content_length = Some(length);
            } else if header.name.eq_ignore_ascii_case("transfer-encoding") {
                head.chunked = value
                    .rsplit(',')
                    .next()
                    .is_some_and(|last| last.trim().eq_ignore_ascii_case("chunked"));
            } else if header.name.eq_ignore_ascii_case("content-encoding") {
                head.content_encoding.extend(
                    value
                        .split(',')
                        .map(|v| v.trim().to_ascii_lowercase())
                        .filter(|v| !v.is_empty() && v != "identity"),
                );
            } else if header.name.eq_ignore_ascii_case("location") {
                head.location = Some(value.to_owned());
            }
        }
        Ok(head)
    }
}

/// Undoes `Content-Encoding` (applied in order, so decoded in reverse), with size limits.
/// A gzip body sent without the header is also recognized by its magic number.
pub(crate) fn decode_body(
    mut body: Vec<u8>,
    encodings: &[String],
) -> Result<Vec<u8>, TrackerError> {
    for encoding in encodings.iter().rev() {
        body = match encoding.as_str() {
            "gzip" | "x-gzip" => inflate(MultiGzDecoder::new(body.as_slice()))?,
            "deflate" => inflate(ZlibDecoder::new(body.as_slice()))
                .or_else(|_| inflate(DeflateDecoder::new(body.as_slice())))?,
            other => {
                return Err(TrackerError::InvalidResponse(format!(
                    "unsupported Content-Encoding {other}"
                )));
            }
        };
    }
    if encodings.is_empty() && body.starts_with(&[0x1f, 0x8b]) {
        body = inflate(MultiGzDecoder::new(body.as_slice()))?;
    }
    Ok(body)
}

fn inflate(decoder: impl std::io::Read) -> Result<Vec<u8>, TrackerError> {
    let mut out = Vec::new();
    decoder
        .take(MAX_BODY as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| TrackerError::InvalidResponse(format!("cannot decode response body: {e}")))?;
    if out.len() > MAX_BODY {
        return Err(TrackerError::TooLarge);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::{GzEncoder, ZlibEncoder};
    use std::io::Write as _;
    use tokio::net::TcpListener;

    fn connector() -> Connector {
        Connector::new(
            None,
            super::super::tls::connector(&[]).unwrap(),
            Duration::from_secs(5),
        )
    }

    /// Serves one connection: captures the request head, replies with `response`.
    async fn serve_once(response: Vec<u8>) -> (TrackerUrl, tokio::task::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buf = [0_u8; 1024];
            while !request.ends_with(b"\r\n\r\n") {
                let n = socket.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
            }
            socket.write_all(&response).await.unwrap();
            socket.shutdown().await.unwrap();
            request
        });
        (
            TrackerUrl::parse(&format!("http://127.0.0.1:{port}/announce?x=1")).unwrap(),
            task,
        )
    }

    async fn fetch(response: &[u8]) -> Result<HttpResponse, TrackerError> {
        let (url, server) = serve_once(response.to_vec()).await;
        let result = get(
            &connector(),
            &url,
            &[("User-Agent", "t")],
            Duration::from_secs(5),
        )
        .await;
        server.await.unwrap();
        result
    }

    #[tokio::test]
    async fn writes_exact_request_bytes() {
        let (url, server) =
            serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()).await;
        let headers = [
            ("user-agent", "Weird/1.0"),
            ("Accept-Encoding", "gzip"),
            ("Connection", "Close"),
        ];
        let response = get(&connector(), &url, &headers, Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(
            response,
            HttpResponse {
                status: 200,
                body: b"ok".to_vec()
            }
        );
        let request = server.await.unwrap();
        let expected = format!(
            "GET /announce?x=1 HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nuser-agent: Weird/1.0\r\nAccept-Encoding: gzip\r\nConnection: Close\r\n\r\n",
            url.port()
        );
        assert_eq!(String::from_utf8(request).unwrap(), expected);
    }

    #[tokio::test]
    async fn reads_chunked_bodies() {
        let response = fetch(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4;ext=1\r\nd1:a\r\n3\r\ni1e\r\n1\r\ne\r\n0\r\nX-Trailer: y\r\n\r\n").await.unwrap();
        assert_eq!(response.body, b"d1:ai1ee");
    }

    #[tokio::test]
    async fn reads_close_delimited_bodies_and_skips_interim_responses() {
        let response = fetch(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.0 404 Not Found\r\n\r\nnope")
            .await
            .unwrap();
        assert_eq!(
            response,
            HttpResponse {
                status: 404,
                body: b"nope".to_vec()
            }
        );
    }

    #[tokio::test]
    async fn decodes_gzip_and_deflate() {
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(b"d8:intervali1800ee").unwrap();
        let gz = gz.finish().unwrap();
        let mut response = format!(
            "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
            gz.len()
        )
        .into_bytes();
        response.extend_from_slice(&gz);
        assert_eq!(fetch(&response).await.unwrap().body, b"d8:intervali1800ee");

        let mut zlib = ZlibEncoder::new(Vec::new(), Compression::default());
        zlib.write_all(b"d8:intervali60ee").unwrap();
        let zlib = zlib.finish().unwrap();
        let mut response =
            b"HTTP/1.1 200 OK\r\nContent-Encoding: deflate\r\nConnection: close\r\n\r\n".to_vec();
        response.extend_from_slice(&zlib);
        assert_eq!(fetch(&response).await.unwrap().body, b"d8:intervali60ee");
    }

    #[tokio::test]
    async fn follows_redirects() {
        let (target, server_b) =
            serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nend".to_vec()).await;
        let (url, server_a) = serve_once(
            format!("HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\n\r\n")
                .into_bytes(),
        )
        .await;
        let response = get(&connector(), &url, &[], Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(response.body, b"end");
        server_a.await.unwrap();
        server_b.await.unwrap();
    }

    #[tokio::test]
    async fn follows_relative_redirects_with_urls_in_their_query() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let mut targets = Vec::new();
            for reply in [
                "HTTP/1.1 302 Found\r\nLocation: next?back=http://evil.example/\r\nContent-Length: 0\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0_u8; 1024];
                while !request.ends_with(b"\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap();
                    request.extend_from_slice(&buf[..n]);
                }
                let line = String::from_utf8_lossy(&request)
                    .lines()
                    .next()
                    .unwrap()
                    .to_owned();
                targets.push(line);
                socket.write_all(reply.as_bytes()).await.unwrap();
                socket.shutdown().await.unwrap();
            }
            targets
        });
        let url = TrackerUrl::parse(&format!("http://127.0.0.1:{port}/dir/announce")).unwrap();
        let response = get(&connector(), &url, &[], Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(response.body, b"ok");
        assert_eq!(
            server.await.unwrap(),
            [
                "GET /dir/announce HTTP/1.1",
                "GET /dir/next?back=http://evil.example/ HTTP/1.1"
            ]
        );
    }

    #[tokio::test]
    async fn rejects_malformed_and_oversized_responses() {
        assert!(matches!(
            fetch(b"garbage\r\n\r\n").await,
            Err(TrackerError::InvalidResponse(_))
        ));
        assert!(matches!(
            fetch(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc").await,
            Err(TrackerError::InvalidResponse(_))
        ));
        assert!(matches!(
            fetch(b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\n").await,
            Err(TrackerError::TooLarge)
        ));
        assert!(matches!(
            fetch(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n").await,
            Err(TrackerError::InvalidResponse(_))
        ));
        assert!(matches!(
            fetch(b"HTTP/1.1 200 OK\r\nContent-Encoding: br\r\n\r\nxx").await,
            Err(TrackerError::InvalidResponse(_))
        ));
        assert!(matches!(
            fetch(b"HTTP/1.1 200").await,
            Err(TrackerError::InvalidResponse(_))
        ));
    }

    #[test]
    fn gzip_bomb_is_bounded() {
        let mut gz = GzEncoder::new(Vec::new(), Compression::best());
        gz.write_all(&vec![0_u8; MAX_BODY + 10]).unwrap();
        let gz = gz.finish().unwrap();
        assert!(gz.len() < 64 * 1024);
        assert!(matches!(
            decode_body(gz, &["gzip".into()]),
            Err(TrackerError::TooLarge)
        ));
    }
}
