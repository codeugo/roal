//! Peer listening port and external address discovery.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use rand::{Rng, RngExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::error::{Error, Result};
use crate::tracker::Announcer;

/// Ephemeral port range scanned for a free peer port (JOAL: 49152..=65534).
const PORT_RANGE: std::ops::RangeInclusive<u16> = 49152..=65534;

/// Public IPv4 echo services (JOAL's list), queried in random order through the tracker transport.
const IPV4_PROVIDERS: &[&str] = &[
    "http://whatismyip.akamai.com",
    "http://ipecho.net/plain",
    "http://ip.tyk.nu/",
    "http://l2.io/ip",
    "http://ident.me/",
    "http://icanhazip.com/",
    "https://api.ipify.org",
    "https://ipinfo.io/ip",
    "https://checkip.amazonaws.com",
];

/// Binds the peer port: `requested`, or the first free port of the range from a random start.
pub(crate) async fn bind_peer_port(
    requested: Option<u16>,
    rng: &mut impl Rng,
) -> Result<(u16, TcpListener)> {
    let bind = |port: u16| TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)));
    if let Some(port) = requested {
        let listener = bind(port)
            .await
            .map_err(|e| Error::io(format!("cannot bind peer port {port}"), e))?;
        let port = listener.local_addr().map_or(port, |a| a.port());
        return Ok((port, listener));
    }
    let span = u32::from(PORT_RANGE.end() - PORT_RANGE.start()) + 1;
    let offset = rng.random_range(0..span);
    for i in 0..span {
        // Always < span <= 16383, so it fits in a u16.
        let port = PORT_RANGE.start() + u16::try_from((offset + i) % span).unwrap_or(0);
        if let Ok(listener) = bind(port).await {
            return Ok((port, listener));
        }
    }
    Err(Error::io(
        "no free peer port in 49152-65534",
        std::io::Error::from(std::io::ErrorKind::AddrInUse),
    ))
}

/// Accepts and immediately closes incoming connections, so the port looks like a live client.
pub(crate) fn spawn_accept_loop(listener: TcpListener) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((socket, _)) => drop(socket),
                Err(e) => {
                    tracing::debug!(error = %e, "peer port accept failed");
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            }
        }
    })
}

/// The global IPv6 address the OS would use to reach the Internet, if any. Uses an unconnected
/// UDP "connect" (route lookup only): no packet is sent.
pub(crate) fn local_global_ipv6() -> Option<Ipv6Addr> {
    let socket = std::net::UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).ok()?;
    socket
        .connect((
            Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888),
            53,
        ))
        .ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V6(ip) if is_global_ipv6(ip) => Some(ip),
        _ => None,
    }
}

fn is_global_ipv6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // 2000::/3 is global unicast, minus documentation (2001:db8::/32) and Teredo (2001::/32).
    (s[0] & 0xe000) == 0x2000 && !(s[0] == 0x2001 && (s[1] == 0x0db8 || s[1] == 0))
}

/// Asks the IPv4 echo services (in random order) until one answers with an address.
pub(crate) async fn discover_ipv4(
    announcer: Arc<dyn Announcer>,
    order_seed: u64,
) -> Option<Ipv4Addr> {
    let mut providers = IPV4_PROVIDERS.to_vec();
    rand::seq::SliceRandom::shuffle(
        providers.as_mut_slice(),
        &mut <rand::rngs::StdRng as rand::SeedableRng>::seed_from_u64(order_seed),
    );
    // A browser-like User-Agent: some services reject unknown clients.
    let headers = vec![(
        "User-Agent".to_owned(),
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36".to_owned(),
    )];
    for provider in providers {
        match announcer.fetch(provider.to_owned(), headers.clone()).await {
            Ok(body) => {
                if let Some(ip) = std::str::from_utf8(&body)
                    .ok()
                    .and_then(|text| text.trim().parse::<Ipv4Addr>().ok())
                {
                    tracing::info!(%ip, provider, "external IPv4 address discovered");
                    return Some(ip);
                }
            }
            Err(e) => tracing::debug!(provider, error = %e, "IP provider failed"),
        }
    }
    tracing::warn!("could not discover the external IPv4 address");
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    #[tokio::test]
    async fn binds_a_port_in_range_and_skips_busy_ones() {
        let mut rng = StdRng::seed_from_u64(1);
        let (port, listener) = bind_peer_port(None, &mut rng).await.unwrap();
        assert!(PORT_RANGE.contains(&port));
        let (explicit, _l) = bind_peer_port(Some(0), &mut rng).await.unwrap();
        assert_ne!(explicit, 0);
        assert!(bind_peer_port(Some(port), &mut rng).await.is_err());
        drop(listener);
    }

    #[test]
    fn global_ipv6_classification() {
        for (ip, global) in [
            ("2a01:e0a::1", true),
            ("2001:4860::1", true),
            ("2001:db8::1", false),
            ("fe80::1", false),
            ("fd00::1", false),
            ("::1", false),
            ("3fff::1", true),
        ] {
            assert_eq!(is_global_ipv6(ip.parse().unwrap()), global, "{ip}");
        }
    }
}
