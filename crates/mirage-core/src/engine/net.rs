//! Peer listening port and external address discovery.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use rand::{Rng, RngExt};
use tokio::net::{TcpListener, UdpSocket};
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

/// The peer port and the sockets bound on it for the lifetime of the engine.
#[derive(Debug)]
pub(crate) struct PeerPort {
    pub(crate) port: u16,
    pub(crate) listener: TcpListener,
    /// UDP sockets on the same port number (IPv4, IPv6), for UDP tracker traffic.
    pub(crate) udp_v4: Option<UdpSocket>,
    pub(crate) udp_v6: Option<UdpSocket>,
}

/// Binds the peer port: `requested` if given (it must bind); else `saved`, the port of earlier
/// runs, if it can still be bound; else the first port of the range, from a random start, free
/// for both TCP and UDP (or for TCP only if there is none).
///
/// UDP is best effort: without it, UDP trackers are contacted from ephemeral ports.
pub(crate) async fn bind_peer_port(
    requested: Option<u16>,
    saved: Option<u16>,
    rng: &mut impl Rng,
) -> Result<PeerPort> {
    if let Some(port) = requested {
        let listener = bind_tcp(port)
            .await
            .map_err(|e| Error::io(format!("cannot bind peer port {port}"), e))?;
        let port = listener.local_addr().map_or(port, |a| a.port());
        return Ok(with_udp(port, listener));
    }
    if let Some(port) = saved.filter(|&port| port != 0) {
        match bind_tcp(port).await {
            Ok(listener) => return Ok(with_udp(port, listener)),
            Err(error) => {
                tracing::warn!(port, %error, "the peer port of previous runs is not available; choosing a new one");
            }
        }
    }
    let span = u32::from(PORT_RANGE.end() - PORT_RANGE.start()) + 1;
    let offset = rng.random_range(0..span);
    for need_udp in [true, false] {
        for i in 0..span {
            // Always < span <= 16383, so it fits in a u16.
            let port = PORT_RANGE.start() + u16::try_from((offset + i) % span).unwrap_or(0);
            let Ok(listener) = bind_tcp(port).await else {
                continue;
            };
            if !need_udp {
                return Ok(with_udp(port, listener));
            }
            if let Ok(udp_v4) = bind_udp_v4(port) {
                return Ok(PeerPort {
                    port,
                    listener,
                    udp_v4: Some(udp_v4),
                    udp_v6: bind_udp_v6(port).ok(),
                });
            }
        }
    }
    Err(Error::io(
        "no free peer port in 49152-65534",
        std::io::Error::from(std::io::ErrorKind::AddrInUse),
    ))
}

async fn bind_tcp(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))).await
}

/// Adds the UDP sockets of `port`, if they can be bound.
fn with_udp(port: u16, listener: TcpListener) -> PeerPort {
    let udp_v4 = bind_udp_v4(port)
        .map_err(|error| {
            tracing::warn!(port, %error, "cannot bind the peer port for UDP: UDP trackers will be contacted from ephemeral ports");
        })
        .ok();
    let udp_v6 = bind_udp_v6(port)
        .map_err(|error| tracing::debug!(port, %error, "no IPv6 UDP socket on the peer port"))
        .ok();
    PeerPort {
        port,
        listener,
        udp_v4,
        udp_v6,
    }
}

fn bind_udp_v4(port: u16) -> std::io::Result<UdpSocket> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))?;
    socket.set_nonblocking(true)?;
    UdpSocket::from_std(socket)
}

/// An IPv6-only socket (dual-stack sockets are the default on Linux, and would collide with the
/// IPv4 socket bound on the same port).
fn bind_udp_v6(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_only_v6(true)?;
    socket.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)).into())?;
    socket.set_nonblocking(true)?;
    UdpSocket::from_std(socket.into())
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
        let first = bind_peer_port(None, None, &mut rng).await.unwrap();
        assert!(PORT_RANGE.contains(&first.port));
        // A random choice is free for UDP too, on the same port number.
        let udp = first.udp_v4.as_ref().unwrap();
        assert_eq!(udp.local_addr().unwrap().port(), first.port);
        if let Some(v6) = &first.udp_v6 {
            assert_eq!(v6.local_addr().unwrap().port(), first.port);
        }
        let explicit = bind_peer_port(Some(0), None, &mut rng).await.unwrap();
        assert_ne!(explicit.port, 0);
        assert!(
            bind_peer_port(Some(first.port), None, &mut rng)
                .await
                .is_err()
        );

        // A saved port is reused when free, replaced when busy.
        let busy = first.port;
        let other = bind_peer_port(None, Some(busy), &mut rng).await.unwrap();
        assert_ne!(other.port, busy);
        let other_port = other.port;
        drop(other);
        let reused = bind_peer_port(None, Some(other_port), &mut rng)
            .await
            .unwrap();
        assert_eq!(reused.port, other_port);
        assert!(reused.udp_v4.is_some());
    }

    #[tokio::test]
    async fn busy_udp_port_degrades_to_tcp_only() {
        let mut rng = StdRng::seed_from_u64(2);
        let udp = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = udp.local_addr().unwrap().port();
        let Ok(peer) = bind_peer_port(Some(port), None, &mut rng).await else {
            // The TCP port of the same number happens to be taken: nothing to test.
            return;
        };
        assert_eq!(peer.port, port);
        assert!(peer.udp_v4.is_none());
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
