//! Bearer-token authentication with a per-client brute-force damper.
//!
//! The right token is always accepted. A client (IPv4 address, or IPv6 /64 network) that presents
//! a wrong token [`MAX_FAILURES`] times within [`WINDOW`] has its further wrong guesses answered
//! with 429 after [`LOCKOUT_DELAY`], until the window ends: with the connection limits of the
//! server, that bounds the guessing rate, and since the owner's token is never refused, nobody can
//! lock the owner out, not even behind a reverse proxy where every client seems to come from the
//! same address. Requests without any token are refused but not counted.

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
/// How long a locked-out client waits for the refusal of each further wrong guess.
pub(crate) const LOCKOUT_DELAY: Duration = Duration::from_secs(1);
/// Clients tracked at most; beyond, expired entries are pruned, then the oldest are evicted.
const MAX_TRACKED: usize = 4096;

#[derive(Debug, Clone, Copy)]
struct Failures {
    since: Instant,
    count: u32,
}

/// Why a token was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rejection {
    /// No token, or a wrong one.
    Unauthorized,
    /// A wrong token from a client over its failure budget: answer after [`LOCKOUT_DELAY`] with
    /// 429 (or WebSocket close code 4429).
    Throttled {
        /// Until the end of the lockout, in whole seconds (at least 1).
        retry_after: u64,
    },
}

impl Rejection {
    /// Waits as the rejection requires (throttled guesses are slowed down).
    pub(crate) async fn delay(self) {
        if let Self::Throttled { .. } = self {
            tokio::time::sleep(LOCKOUT_DELAY).await;
        }
    }
}

impl From<Rejection> for ApiError {
    fn from(rejection: Rejection) -> Self {
        match rejection {
            Rejection::Unauthorized => Self::unauthorized(),
            Rejection::Throttled { retry_after } => Self::too_many_requests(retry_after),
        }
    }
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

    /// Whether `presented` is the right token, without counting a failure.
    pub(crate) fn is_valid(&self, presented: Option<&str>) -> bool {
        presented.is_some_and(|token| self.token.matches(token.as_bytes()))
    }

    /// Checks a presented token for a client.
    pub(crate) fn verify(&self, client: IpAddr, presented: Option<&str>) -> Result<(), Rejection> {
        self.verify_at(client, presented, Instant::now())
    }

    fn verify_at(
        &self,
        client: IpAddr,
        presented: Option<&str>,
        now: Instant,
    ) -> Result<(), Rejection> {
        let Some(presented) = presented else {
            // Not a guess: a client that does not know it needs a token yet.
            return Err(Rejection::Unauthorized);
        };
        // Before anything else: the owner is never refused, whatever others do from the same
        // address.
        if self.token.matches(presented.as_bytes()) {
            return Ok(());
        }

        let key = client_key(client);
        // The critical sections are tiny and cannot panic: a poisoned lock is still consistent.
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = failures.get(&key) {
            let elapsed = now.saturating_duration_since(entry.since);
            if elapsed < WINDOW && entry.count >= MAX_FAILURES {
                let retry_after = WINDOW.saturating_sub(elapsed).as_secs().max(1);
                return Err(Rejection::Throttled { retry_after });
            }
        }
        if failures.len() >= MAX_TRACKED && !failures.contains_key(&key) {
            failures.retain(|_, f| now.saturating_duration_since(f.since) < WINDOW);
            if failures.len() >= MAX_TRACKED {
                // Still full of live entries (many attacking networks): forget the oldest one,
                // never the whole table.
                let oldest = failures
                    .iter()
                    .min_by_key(|(_, f)| f.since)
                    .map(|(key, _)| *key);
                if let Some(oldest) = oldest {
                    failures.remove(&oldest);
                }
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
                "too many failed authentication attempts: further wrong tokens from this client are refused for {}s",
                WINDOW.as_secs()
            );
        } else {
            tracing::debug!(client = %key, "authentication failed");
        }
        Err(Rejection::Unauthorized)
    }

    #[cfg(test)]
    fn tracked(&self) -> usize {
        self.failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

/// The per-client key of the damper and of the connection limits: IPv4 addresses as they are
/// (IPv4-mapped IPv6 included), IPv6 by /64 network.
pub(crate) fn client_key(ip: IpAddr) -> IpAddr {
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
pub(crate) fn bearer(headers: &HeaderMap) -> Option<&str> {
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
    let verdict = state.auth().verify(client.ip(), bearer(request.headers()));
    if let Err(rejection) = verdict {
        rejection.delay().await;
        return Err(rejection.into());
    }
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

    /// Regression: once tripped, the damper refused the right token too, so anyone sharing the
    /// owner's address (a reverse proxy, Docker's port forwarding) could lock the owner out.
    #[test]
    fn wrong_guesses_are_throttled_but_the_right_token_always_passes() {
        let auth = auth();
        let client = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            assert_eq!(
                auth.verify_at(client, Some("wrong"), t0),
                Err(Rejection::Unauthorized)
            );
        }
        // Further guesses are throttled...
        assert_eq!(
            auth.verify_at(client, Some("wrong"), t0 + Duration::from_secs(20)),
            Err(Rejection::Throttled { retry_after: 40 })
        );
        // ...but the right token is accepted, from the very same address.
        auth.verify_at(client, Some("right"), t0).unwrap();
        // The lockout ends with the window.
        assert_eq!(
            auth.verify_at(client, Some("wrong"), t0 + WINDOW),
            Err(Rejection::Unauthorized)
        );
        // Requests without a token are refused but are not counted as guesses.
        let other = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
        for _ in 0..2 * MAX_FAILURES {
            assert_eq!(
                auth.verify_at(other, None, t0),
                Err(Rejection::Unauthorized)
            );
        }
        assert_eq!(
            auth.verify_at(other, Some("wrong"), t0),
            Err(Rejection::Unauthorized)
        );
    }

    /// Regression: a full table was cleared, which also forgot every lockout in progress.
    #[test]
    fn a_full_table_evicts_its_oldest_entries() {
        let auth = auth();
        let t0 = Instant::now();
        let locked = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1));
        for _ in 0..MAX_FAILURES {
            let _ = auth.verify_at(locked, Some("wrong"), t0 + Duration::from_secs(1));
        }
        // An older entry, then enough distinct clients to fill the table.
        let _ = auth.verify_at(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), Some("x"), t0);
        let mut n = 0_u32;
        while auth.tracked() < MAX_TRACKED {
            n += 1;
            let ip = IpAddr::V4(Ipv4Addr::from(0x0b00_0000 + n));
            let _ = auth.verify_at(ip, Some("x"), t0 + Duration::from_secs(2));
        }
        let newcomer = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));
        let _ = auth.verify_at(newcomer, Some("x"), t0 + Duration::from_secs(3));
        assert_eq!(auth.tracked(), MAX_TRACKED);
        // The lockout in progress survived; the oldest entry made room.
        assert!(matches!(
            auth.verify_at(locked, Some("wrong"), t0 + Duration::from_secs(4)),
            Err(Rejection::Throttled { .. })
        ));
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
