//! Bearer-token authentication with a simple per-client brute-force damper.
//!
//! A client (IPv4 address, or IPv6 /64 network) that presents a wrong token [`MAX_FAILURES`]
//! times within [`WINDOW`] is refused with 429 until the window ends, whatever token it presents
//! (requests without any token are refused but not counted). Behind a reverse proxy every request seems to come from the proxy, so the
//! damper then applies to all clients together: still a brake on guessing, at worst a one-minute
//! lockout for the legitimate user while an attack is going on.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, header};
use axum::middleware::Next;
use axum::response::Response;

use crate::config::SecretToken;
use crate::error::ApiError;
use crate::router::AppState;

/// Failed attempts tolerated per client and window.
pub(crate) const MAX_FAILURES: u32 = 10;
/// Length of the counting window (and of the lockout).
pub(crate) const WINDOW: Duration = Duration::from_secs(60);
/// Clients tracked at most; beyond, expired entries are pruned, then the table is reset.
const MAX_TRACKED: usize = 4096;

#[derive(Debug, Clone, Copy)]
struct Failures {
    since: Instant,
    count: u32,
}

/// Token verification shared by the REST middleware and the WebSocket handshake.
#[derive(Debug)]
pub(crate) struct Authenticator {
    token: SecretToken,
    failures: Mutex<HashMap<IpAddr, Failures>>,
}

impl Authenticator {
    pub(crate) fn new(token: SecretToken) -> Self {
        Self {
            token,
            failures: Mutex::new(HashMap::new()),
        }
    }

    /// Checks a presented token for a client.
    pub(crate) fn verify(&self, client: IpAddr, presented: Option<&str>) -> Result<(), ApiError> {
        self.verify_at(client, presented, Instant::now())
    }

    fn verify_at(
        &self,
        client: IpAddr,
        presented: Option<&str>,
        now: Instant,
    ) -> Result<(), ApiError> {
        let key = client_key(client);
        // The critical sections are tiny and cannot panic: a poisoned lock is still consistent.
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = failures.get(&key) {
            let elapsed = now.saturating_duration_since(entry.since);
            if elapsed < WINDOW && entry.count >= MAX_FAILURES {
                let retry_after = WINDOW.saturating_sub(elapsed).as_secs().max(1);
                return Err(ApiError::too_many_requests(retry_after));
            }
        }
        let Some(presented) = presented else {
            // Not a guess: a client that does not know it needs a token yet.
            return Err(ApiError::unauthorized());
        };
        if self.token.matches(presented.as_bytes()) {
            return Ok(());
        }

        if failures.len() >= MAX_TRACKED && !failures.contains_key(&key) {
            failures.retain(|_, f| now.saturating_duration_since(f.since) < WINDOW);
            if failures.len() >= MAX_TRACKED {
                failures.clear();
            }
        }
        let entry = failures.entry(key).or_insert(Failures {
            since: now,
            count: 0,
        });
        if now.saturating_duration_since(entry.since) >= WINDOW {
            *entry = Failures {
                since: now,
                count: 0,
            };
        }
        entry.count += 1;
        if entry.count == MAX_FAILURES {
            tracing::warn!(
                client = %key,
                "too many failed authentication attempts, client locked out for {}s",
                WINDOW.as_secs()
            );
        } else {
            tracing::debug!(client = %key, "authentication failed");
        }
        Err(ApiError::unauthorized())
    }
}

/// The damper key: IPv4 addresses as-is (IPv4-mapped IPv6 included), IPv6 by /64 network.
fn client_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                IpAddr::V4(v4)
            } else {
                let s = v6.segments();
                IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
        }
    }
}

/// The token of an `Authorization: Bearer <token>` header.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim_matches(' '))
}

/// Middleware guarding every authenticated API route.
pub(crate) async fn require_token(
    State(state): State<AppState>,
    ConnectInfo(client): ConnectInfo<std::net::SocketAddr>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    state
        .auth()
        .verify(client.ip(), bearer(request.headers()))?;
    Ok(next.run(request).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use std::net::Ipv4Addr;

    fn auth() -> Authenticator {
        Authenticator::new(SecretToken::new("right").unwrap())
    }

    #[test]
    fn parses_bearer_headers() {
        let mut headers = HeaderMap::new();
        assert_eq!(bearer(&headers), None);
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer abc"),
        );
        assert_eq!(bearer(&headers), Some("abc"));
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("bearer  abc"),
        );
        assert_eq!(bearer(&headers), Some("abc"));
        headers.insert(header::AUTHORIZATION, HeaderValue::from_static("Basic abc"));
        assert_eq!(bearer(&headers), None);
    }

    #[test]
    fn locks_out_after_repeated_failures_then_recovers() {
        let auth = auth();
        let client = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        let other = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            let err = auth.verify_at(client, Some("wrong"), t0).unwrap_err();
            assert_eq!(err.status(), axum::http::StatusCode::UNAUTHORIZED);
        }
        // Locked out, even with the right token...
        let err = auth.verify_at(client, Some("right"), t0).unwrap_err();
        assert_eq!(err.status(), axum::http::StatusCode::TOO_MANY_REQUESTS);
        // ...but other clients are not affected...
        auth.verify_at(other, Some("right"), t0).unwrap();
        // ...and the lockout ends with the window.
        auth.verify_at(client, Some("right"), t0 + WINDOW).unwrap();
        // Requests without a token are refused but are not counted as guesses.
        for _ in 0..2 * MAX_FAILURES {
            let err = auth.verify_at(other, None, t0).unwrap_err();
            assert_eq!(err.status(), axum::http::StatusCode::UNAUTHORIZED);
        }
        auth.verify_at(other, Some("right"), t0).unwrap();
    }

    #[test]
    fn ipv6_clients_are_grouped_by_network() {
        let a: IpAddr = "2001:db8:1:2:3:4:5:6".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:ffff::1".parse().unwrap();
        assert_eq!(client_key(a), client_key(b));
        let mapped: IpAddr = "::ffff:192.0.2.1".parse().unwrap();
        assert_eq!(client_key(mapped), IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)));
    }
}
