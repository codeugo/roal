//! The embedded web UI: static files with content types, validators, caching and gzip.

use std::io::Read as _;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

/// One embedded file.
#[derive(Debug)]
pub(crate) struct Asset {
    /// Path relative to the UI root, `/`-separated (`index.html`, `assets/index-abc123.js`).
    pub(crate) path: &'static str,
    pub(crate) content_type: &'static str,
    /// Weak validator derived from the uncompressed content (shared by both encodings).
    pub(crate) etag: &'static str,
    /// Whether `body` is gzip-compressed.
    pub(crate) gzipped: bool,
    /// Fingerprinted file whose content never changes under this path.
    pub(crate) immutable: bool,
    pub(crate) body: &'static [u8],
}

mod generated {
    use super::Asset;
    include!(concat!(env!("OUT_DIR"), "/ui_assets.rs"));
}

/// Whether the real UI is embedded (as opposed to the build-time placeholder page).
pub(crate) const EMBEDDED: bool = !cfg!(mirage_ui_placeholder);

fn find(path: &str) -> Option<&'static Asset> {
    let assets = generated::ASSETS;
    assets
        .binary_search_by(|asset| asset.path.cmp(path))
        .ok()
        .map(|index| &assets[index])
}

/// Whether the client accepts gzip (`Accept-Encoding: gzip` without `q=0`).
fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|item| {
            let mut parts = item.split(';').map(str::trim);
            let coding = parts.next().unwrap_or_default();
            let refused = parts.any(|param| {
                param
                    .strip_prefix("q=")
                    .and_then(|q| q.parse::<f32>().ok())
                    .is_some_and(|q| q <= 0.0)
            });
            (coding.eq_ignore_ascii_case("gzip") || coding == "*") && !refused
        })
}

/// Whether `If-None-Match` matches the (weak) validator.
fn not_modified(headers: &HeaderMap, etag: &str) -> bool {
    fn bare(tag: &str) -> &str {
        let tag = tag.trim();
        tag.strip_prefix("W/").unwrap_or(tag)
    }
    let ours = bare(etag);
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|tag| tag.trim() == "*" || bare(tag) == ours)
}

fn bare_not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

/// Serves `uri` from the embedded files (`/` is `index.html`).
pub(crate) fn serve(method: &Method, uri: &Uri, headers: &HeaderMap) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let Some(asset) = find(path) else {
        return bare_not_found();
    };
    if method != Method::GET && method != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, HeaderValue::from_static("GET, HEAD"))],
        )
            .into_response();
    }

    let cache_control = if asset.immutable {
        HeaderValue::from_static("public, max-age=31536000, immutable")
    } else {
        HeaderValue::from_static("no-cache")
    };
    let mut response = if not_modified(headers, asset.etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else if !asset.gzipped {
        Response::new(Body::from(asset.body))
    } else if accepts_gzip(headers) {
        let mut response = Response::new(Body::from(asset.body));
        response
            .headers_mut()
            .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        response
    } else {
        let mut raw = Vec::with_capacity(asset.body.len() * 4);
        match flate2::read::GzDecoder::new(asset.body).read_to_end(&mut raw) {
            Ok(_) => Response::new(Body::from(raw)),
            Err(error) => {
                // Unreachable unless the build produced a corrupt blob.
                tracing::error!(path = asset.path, %error, "cannot inflate embedded file");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        }
    };
    let headers = response.headers_mut();
    if asset.gzipped {
        headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    headers.insert(header::ETAG, HeaderValue::from_static(asset.etag));
    headers.insert(header::CACHE_CONTROL, cache_control);
    if response.status() == StatusCode::OK {
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(asset.content_type),
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(header::HeaderName, &'static str)]) -> HeaderMap {
        pairs
            .iter()
            .map(|(name, value)| (name.clone(), HeaderValue::from_static(value)))
            .collect()
    }

    #[test]
    fn index_is_always_embedded() {
        let index = find("index.html").expect("index.html");
        assert!(index.content_type.starts_with("text/html"));
        assert!(!index.immutable);
        assert!(generated::ASSETS.windows(2).all(|w| w[0].path < w[1].path));
    }

    #[test]
    fn negotiates_gzip() {
        assert!(accepts_gzip(&headers(&[(
            header::ACCEPT_ENCODING,
            "gzip, deflate, br"
        )])));
        assert!(accepts_gzip(&headers(&[(
            header::ACCEPT_ENCODING,
            "br;q=1, *;q=0.5"
        )])));
        assert!(!accepts_gzip(&headers(&[(
            header::ACCEPT_ENCODING,
            "gzip;q=0"
        )])));
        assert!(!accepts_gzip(&headers(&[(header::ACCEPT_ENCODING, "br")])));
        assert!(!accepts_gzip(&HeaderMap::new()));
    }

    #[test]
    fn matches_validators() {
        let etag = "W/\"0123456789abcdef\"";
        assert!(not_modified(
            &headers(&[(header::IF_NONE_MATCH, "\"0123456789abcdef\"")]),
            etag
        ));
        assert!(not_modified(
            &headers(&[(header::IF_NONE_MATCH, "W/\"x\", W/\"0123456789abcdef\"")]),
            etag
        ));
        assert!(!not_modified(
            &headers(&[(header::IF_NONE_MATCH, "W/\"x\"")]),
            etag
        ));
        assert!(!not_modified(&HeaderMap::new(), etag));
    }

    #[test]
    fn serves_index_with_both_encodings() {
        let uri: Uri = "/".parse().unwrap();
        let plain = serve(&Method::GET, &uri, &HeaderMap::new());
        assert_eq!(plain.status(), StatusCode::OK);
        assert!(plain.headers().get(header::CONTENT_ENCODING).is_none());
        assert_eq!(plain.headers()[header::CACHE_CONTROL], "no-cache");
        let missing = serve(
            &Method::GET,
            &"/nope.js".parse().unwrap(),
            &HeaderMap::new(),
        );
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let post = serve(&Method::POST, &uri, &HeaderMap::new());
        assert_eq!(post.status(), StatusCode::METHOD_NOT_ALLOWED);
    }
}
