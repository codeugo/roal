//! Bearer-token auth with a per-client brute-force damper; the right token is never refused.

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

pub(crate) const MAX_FAILURES: u32 = 10;
pub(crate) const WINDOW: Duration = Duration::from_secs(60);
pub(crate) const LOCKOUT_DELAY: Duration = Duration::from_secs(1);
const MAX_TRACKED: usize = 4096;

#[derive(Debug, Clone, Copy)]
struct Failures {
    since: Instant,
    count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rejection {
    Unauthorized,
    Throttled { retry_after: u64 },
}

impl Rejection {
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

    /// Does not count a failure.
    pub(crate) fn is_valid(&self, presented: Option<&str>) -> bool {
        presented.is_some_and(|token| self.token.matches(token.as_bytes()))
    }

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
            // No token is not a guess: not counted.
            return Err(Rejection::Unauthorized);
        };
        // First, so others sharing the owner's address can never lock the owner out.
        if self.token.matches(presented.as_bytes()) {
            return Ok(());
        }

        let key = client_key(client);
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
                // Evict only the oldest: clearing the table would forget lockouts in progress.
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

/// IPv4 as is (mapped IPv6 included), IPv6 by /64 network.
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

pub(crate) fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim_matches(' '))
}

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
        assert_eq!(
            auth.verify_at(client, Some("wrong"), t0 + Duration::from_secs(20)),
            Err(Rejection::Throttled { retry_after: 40 })
        );
        auth.verify_at(client, Some("right"), t0).unwrap();
        assert_eq!(
            auth.verify_at(client, Some("wrong"), t0 + WINDOW),
            Err(Rejection::Unauthorized)
        );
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

    #[test]
    fn a_full_table_evicts_its_oldest_entries() {
        let auth = auth();
        let t0 = Instant::now();
        let locked = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1));
        for _ in 0..MAX_FAILURES {
            let _ = auth.verify_at(locked, Some("wrong"), t0 + Duration::from_secs(1));
        }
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
