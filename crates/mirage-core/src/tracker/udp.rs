//! UDP tracker protocol (BEP 15) with BEP 41 URL data.
//!
//! Like libtorrent and Transmission, tracker traffic leaves from the peer port: an [`Endpoint`]
//! holds one socket per address family bound on it and multiplexes every exchange of the engine,
//! matching replies by transaction id and source address. Addresses the endpoint cannot serve
//! (the port could not be bound for UDP, or not for that family) get a socket of their own.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rand::RngExt;
use tokio::net::UdpSocket;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::{AnnounceRequest, AnnounceResponse, TrackerError, response::truncate};

const PROTOCOL_ID: u64 = 0x0417_2710_1980;
const ACTION_CONNECT: u32 = 0;
const ACTION_ANNOUNCE: u32 = 1;
const ACTION_ERROR: u32 = 3;
/// A connection id may be reused for one minute (BEP 15).
const CONNECTION_ID_LIFETIME: Duration = Duration::from_secs(60);
/// Size of the fixed part of an announce request.
pub(crate) const ANNOUNCE_LEN: usize = 98;
/// Receive buffer size: any UDP datagram fits. With a smaller buffer, Windows fails the receive
/// (`WSAEMSGSIZE`) instead of truncating, and an IPv6 tracker returning 200 peers sends 3620 bytes.
pub(crate) const MAX_DATAGRAM: usize = 65_536;

/// Retransmission settings: attempt `n` (from 0) waits `base_timeout * 2^n`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct UdpSettings {
    pub(crate) base_timeout: Duration,
    pub(crate) max_attempts: u32,
}

/// Connection ids by tracker address. The lock is never held across an await.
#[derive(Debug, Default)]
pub(crate) struct ConnectionCache {
    ids: Mutex<HashMap<SocketAddr, (u64, Instant)>>,
}

impl ConnectionCache {
    fn get(&self, addr: SocketAddr, now: Instant) -> Option<u64> {
        let ids = self.ids.lock().ok()?;
        ids.get(&addr)
            .filter(|(_, at)| now.duration_since(*at) < CONNECTION_ID_LIFETIME)
            .map(|(id, _)| *id)
    }

    fn put(&self, addr: SocketAddr, id: u64, now: Instant) {
        if let Ok(mut ids) = self.ids.lock() {
            ids.retain(|_, (_, at)| now.duration_since(*at) < CONNECTION_ID_LIFETIME);
            ids.insert(addr, (id, now));
        }
    }

    fn forget(&self, addr: SocketAddr) {
        if let Ok(mut ids) = self.ids.lock() {
            ids.remove(&addr);
        }
    }
}

/// Exchanges waiting for a reply: transaction id -> (tracker address, registration number,
/// where to deliver the datagram).
type Waiters = Mutex<HashMap<u32, (SocketAddr, u64, oneshot::Sender<Vec<u8>>)>>;

/// The UDP sockets bound on the peer port, shared by every UDP tracker exchange of the engine.
/// Locks are never held across an await.
#[derive(Debug)]
pub(crate) struct Endpoint {
    v4: Mutex<Option<Arc<UdpSocket>>>,
    v6: Mutex<Option<Arc<UdpSocket>>>,
    waiters: Arc<Waiters>,
    registrations: AtomicU64,
    readers: Mutex<Vec<JoinHandle<()>>>,
}

impl Endpoint {
    /// Starts receiving on the given sockets; `None` without any. Must be called within a Tokio
    /// runtime.
    pub(crate) fn new(v4: Option<UdpSocket>, v6: Option<UdpSocket>) -> Option<Self> {
        if v4.is_none() && v6.is_none() {
            return None;
        }
        let waiters = Arc::new(Waiters::default());
        let mut readers = Vec::new();
        let mut start = |socket: Option<UdpSocket>| {
            socket.map(|socket| {
                let socket = Arc::new(socket);
                readers.push(tokio::spawn(read_loop(
                    Arc::clone(&socket),
                    Arc::clone(&waiters),
                )));
                socket
            })
        };
        let (v4, v6) = (start(v4), start(v6));
        Some(Self {
            v4: Mutex::new(v4),
            v6: Mutex::new(v6),
            waiters,
            registrations: AtomicU64::new(0),
            readers: Mutex::new(readers),
        })
    }

    /// The socket for the family of `addr`, unless closed or never bound.
    fn socket(&self, addr: SocketAddr) -> Option<Arc<UdpSocket>> {
        let slot = if addr.is_ipv4() { &self.v4 } else { &self.v6 };
        slot.lock().ok()?.clone()
    }

    /// The local port of the endpoint (the peer port).
    #[cfg(test)]
    pub(crate) fn port(&self) -> Option<u16> {
        let socket = self.socket(SocketAddr::from((Ipv4Addr::LOCALHOST, 1)))?;
        socket.local_addr().ok().map(|a| a.port())
    }

    /// Reserves a fresh transaction id for an exchange with `addr`.
    fn register(&self, addr: SocketAddr) -> Registration<'_> {
        let number = self.registrations.fetch_add(1, Ordering::Relaxed);
        let (sender, reply) = oneshot::channel();
        let mut transaction_id = rand::rng().random::<u32>();
        if let Ok(mut waiters) = self.waiters.lock() {
            while waiters.contains_key(&transaction_id) {
                transaction_id = rand::rng().random();
            }
            waiters.insert(transaction_id, (addr, number, sender));
        }
        Registration {
            transaction_id,
            number,
            reply,
            waiters: &self.waiters,
        }
    }

    /// Stops receiving and releases the sockets; exchanges still waiting fail.
    pub(crate) async fn close(&self) {
        for slot in [&self.v4, &self.v6] {
            if let Ok(mut socket) = slot.lock() {
                socket.take();
            }
        }
        let readers = self
            .readers
            .lock()
            .map(|mut readers| std::mem::take(&mut *readers))
            .unwrap_or_default();
        for reader in readers {
            reader.abort();
            // Completes once the task (and its socket) is dropped.
            let _ = reader.await;
        }
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.clear();
        }
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if let Ok(readers) = self.readers.get_mut() {
            for reader in readers.iter() {
                reader.abort();
            }
        }
    }
}

/// A transaction id reserved on an [`Endpoint`], released when dropped.
struct Registration<'a> {
    transaction_id: u32,
    number: u64,
    reply: oneshot::Receiver<Vec<u8>>,
    waiters: &'a Waiters,
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        if let Ok(mut waiters) = self.waiters.lock()
            && waiters
                .get(&self.transaction_id)
                .is_some_and(|(_, number, _)| *number == self.number)
        {
            waiters.remove(&self.transaction_id);
        }
    }
}

/// Delivers each datagram to the exchange waiting for its transaction id, if it comes from the
/// tracker that exchange talks to; everything else is dropped.
async fn read_loop(socket: Arc<UdpSocket>, waiters: Arc<Waiters>) {
    let mut buf = vec![0_u8; MAX_DATAGRAM];
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((len, from)) => {
                if len < 8 {
                    continue;
                }
                let transaction_id = read_u32(&buf, 4);
                let waiter = waiters.lock().ok().and_then(|mut waiters| {
                    let (expected, ..) = waiters.get(&transaction_id)?;
                    if same_endpoint(*expected, from) {
                        waiters.remove(&transaction_id)
                    } else {
                        None
                    }
                });
                if let Some((.., sender)) = waiter {
                    let _ = sender.send(buf[..len].to_vec());
                } else {
                    tracing::trace!(%from, len, "ignoring an unexpected UDP datagram");
                }
            }
            // An ICMP "port unreachable" caused by an earlier datagram (reported on unconnected
            // sockets by Windows): it says nothing about the other exchanges.
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionRefused
                ) => {}
            Err(error) => {
                tracing::debug!(%error, "UDP receive failed");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

/// Same IP (IPv4-mapped IPv6 and IPv4 compare equal) and port; flow info and scope are ignored.
fn same_endpoint(a: SocketAddr, b: SocketAddr) -> bool {
    a.port() == b.port() && a.ip().to_canonical() == b.ip().to_canonical()
}

/// How one tracker address is reached.
enum Link<'a> {
    /// Through the shared endpoint, from the peer port.
    Shared {
        endpoint: &'a Endpoint,
        addr: SocketAddr,
    },
    /// Through a socket of its own (ephemeral port), connected to the tracker.
    Own {
        socket: UdpSocket,
        buf: &'a mut Vec<u8>,
    },
}

impl<'a> Link<'a> {
    async fn open(
        endpoint: Option<&'a Endpoint>,
        addr: SocketAddr,
        buf: &'a mut Vec<u8>,
    ) -> Result<Self, TrackerError> {
        if let Some(endpoint) = endpoint
            && endpoint.socket(addr).is_some()
        {
            return Ok(Self::Shared { endpoint, addr });
        }
        let bind: SocketAddr = if addr.is_ipv4() {
            (Ipv4Addr::UNSPECIFIED, 0).into()
        } else {
            (Ipv6Addr::UNSPECIFIED, 0).into()
        };
        let socket = UdpSocket::bind(bind)
            .await
            .map_err(|e| TrackerError::Io(e.to_string()))?;
        socket
            .connect(addr)
            .await
            .map_err(|e| TrackerError::Connect(e.to_string()))?;
        // Allocated once per announce, on the first address that needs it.
        if buf.len() < MAX_DATAGRAM {
            buf.resize(MAX_DATAGRAM, 0);
        }
        Ok(Self::Own { socket, buf })
    }

    /// Sends the packet `encode` writes for a fresh transaction id, and waits up to `timeout` for
    /// the reply carrying that id (`None` on timeout).
    async fn exchange(
        &mut self,
        packet: &mut Vec<u8>,
        timeout: Duration,
        encode: impl FnOnce(&mut Vec<u8>, u32),
    ) -> Result<Option<Vec<u8>>, TrackerError> {
        packet.clear();
        match self {
            Self::Shared { endpoint, addr } => {
                let mut registration = endpoint.register(*addr);
                encode(packet, registration.transaction_id);
                let closed = || TrackerError::Io("the UDP endpoint is closed".into());
                // Not kept while waiting, so that closing the endpoint releases the port.
                let socket = endpoint.socket(*addr).ok_or_else(closed)?;
                socket
                    .send_to(packet, *addr)
                    .await
                    .map_err(|e| TrackerError::Io(e.to_string()))?;
                drop(socket);
                match tokio::time::timeout(timeout, &mut registration.reply).await {
                    Err(_) => Ok(None),
                    Ok(Ok(reply)) => Ok(Some(reply)),
                    Ok(Err(_)) => Err(closed()),
                }
            }
            Self::Own { socket, buf } => {
                let transaction_id = rand::rng().random::<u32>();
                encode(packet, transaction_id);
                socket
                    .send(packet)
                    .await
                    .map_err(|e| TrackerError::Io(e.to_string()))?;
                Ok(receive(socket, buf, transaction_id, timeout)
                    .await?
                    .map(<[u8]>::to_vec))
            }
        }
    }
}

fn encode_connect(out: &mut Vec<u8>, transaction_id: u32) {
    out.extend_from_slice(&PROTOCOL_ID.to_be_bytes());
    out.extend_from_slice(&ACTION_CONNECT.to_be_bytes());
    out.extend_from_slice(&transaction_id.to_be_bytes());
}

/// Encodes an announce request (98 bytes + BEP 41 options).
pub(crate) fn encode_announce(
    out: &mut Vec<u8>,
    connection_id: u64,
    transaction_id: u32,
    request: &AnnounceRequest,
) {
    out.extend_from_slice(&connection_id.to_be_bytes());
    out.extend_from_slice(&ACTION_ANNOUNCE.to_be_bytes());
    out.extend_from_slice(&transaction_id.to_be_bytes());
    out.extend_from_slice(request.info_hash.as_bytes());
    out.extend_from_slice(request.peer_id.as_bytes());
    out.extend_from_slice(&request.downloaded.to_be_bytes());
    out.extend_from_slice(&request.left.to_be_bytes());
    out.extend_from_slice(&request.uploaded.to_be_bytes());
    out.extend_from_slice(&request.event.udp_code().to_be_bytes());
    out.extend_from_slice(&0_u32.to_be_bytes()); // IP address: default (the sender's)
    out.extend_from_slice(&request.key.map_or(0, |k| k.udp_value()).to_be_bytes());
    let numwant = i32::try_from(request.profile.numwant_for(request.event)).unwrap_or(i32::MAX);
    out.extend_from_slice(&numwant.to_be_bytes());
    out.extend_from_slice(&request.port.to_be_bytes());
    // BEP 41: the path and query of the announce URL, in chunks of at most 255 bytes.
    let target = request.url.target().as_bytes();
    if target != b"/" {
        for chunk in target.chunks(255) {
            out.push(2);
            // chunks(255) guarantees the length fits in a u8.
            out.push(u8::try_from(chunk.len()).unwrap_or(u8::MAX));
            out.extend_from_slice(chunk);
        }
    }
}

/// Announces to a UDP tracker, trying its resolved addresses in order (an IPv6-first answer
/// must not fail the announce on a machine without IPv6 connectivity).
pub(crate) async fn announce(
    request: &AnnounceRequest,
    settings: UdpSettings,
    cache: &ConnectionCache,
    endpoint: Option<&Endpoint>,
) -> Result<AnnounceResponse, TrackerError> {
    let host = request.url.host().to_connect_string();
    let mut addrs: Vec<SocketAddr> = Vec::new();
    for addr in tokio::net::lookup_host((host.as_str(), request.url.port()))
        .await
        .map_err(|e| TrackerError::Connect(format!("{}: {e}", request.url.host())))?
    {
        if !addrs.contains(&addr) {
            addrs.push(addr);
        }
    }
    if addrs.is_empty() {
        return Err(TrackerError::Connect(format!(
            "{}: no address",
            request.url.host()
        )));
    }
    announce_to_any(request, settings, cache, endpoint, &addrs).await
}

/// Announces to the first of `addrs` that answers. A tracker answer (even an error) ends the
/// search; unreachable addresses and timeouts move on to the next address.
async fn announce_to_any(
    request: &AnnounceRequest,
    settings: UdpSettings,
    cache: &ConnectionCache,
    endpoint: Option<&Endpoint>,
    addrs: &[SocketAddr],
) -> Result<AnnounceResponse, TrackerError> {
    let mut buf = Vec::new();
    let mut last = TrackerError::Connect(format!("{}: no address", request.url.host()));
    for &addr in addrs {
        match announce_to(request, settings, cache, endpoint, addr, &mut buf).await {
            result @ (Ok(_) | Err(TrackerError::Failure(_) | TrackerError::InvalidResponse(_))) => {
                return result;
            }
            Err(error) => {
                tracing::debug!(tracker = %request.url, %addr, %error, "UDP tracker address failed");
                last = error;
            }
        }
    }
    Err(last)
}

async fn announce_to(
    request: &AnnounceRequest,
    settings: UdpSettings,
    cache: &ConnectionCache,
    endpoint: Option<&Endpoint>,
    addr: SocketAddr,
    buf: &mut Vec<u8>,
) -> Result<AnnounceResponse, TrackerError> {
    let mut link = Link::open(endpoint, addr, buf).await?;
    let mut packet = Vec::with_capacity(ANNOUNCE_LEN + 64);
    for attempt in 0..settings.max_attempts.max(1) {
        let timeout = settings.base_timeout.saturating_mul(1 << attempt.min(8));
        let connection_id = if let Some(id) = cache.get(addr, Instant::now()) {
            id
        } else {
            let Some(reply) = link.exchange(&mut packet, timeout, encode_connect).await? else {
                continue;
            };
            let id = parse_connect(&reply)?;
            cache.put(addr, id, Instant::now());
            id
        };
        let reply = link
            .exchange(&mut packet, timeout, |out, transaction_id| {
                encode_announce(out, connection_id, transaction_id, request);
            })
            .await?;
        if let Some(reply) = reply {
            let result = parse_announce(&reply);
            if result.is_err() {
                cache.forget(addr);
            }
            return result;
        }
        tracing::debug!(tracker = %request.url, %addr, attempt, "UDP announce timed out");
    }
    cache.forget(addr);
    Err(TrackerError::Timeout)
}

/// Waits on a connected socket for a datagram with `transaction_id`, ignoring stray ones. `None`
/// on timeout.
async fn receive<'b>(
    socket: &UdpSocket,
    buf: &'b mut [u8],
    transaction_id: u32,
    timeout: Duration,
) -> Result<Option<&'b [u8]>, TrackerError> {
    let deadline = Instant::now() + timeout;
    loop {
        let received = tokio::time::timeout_at(deadline, socket.recv(buf)).await;
        let len = match received {
            Err(_) => return Ok(None),
            Ok(Ok(len)) => len,
            // ICMP port unreachable surfaces as an error on connected sockets.
            Ok(Err(e)) => return Err(TrackerError::Connect(e.to_string())),
        };
        if len >= 8 && buf[4..8] == transaction_id.to_be_bytes() {
            return Ok(Some(&buf[..len]));
        }
    }
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0_u8; 4];
    word.copy_from_slice(&bytes[at..at + 4]);
    u32::from_be_bytes(word)
}

fn error_message(reply: &[u8]) -> TrackerError {
    TrackerError::Failure(truncate(
        String::from_utf8_lossy(&reply[8..])
            .trim_end_matches('\0')
            .to_owned(),
    ))
}

fn parse_connect(reply: &[u8]) -> Result<u64, TrackerError> {
    match read_u32(reply, 0) {
        ACTION_CONNECT if reply.len() >= 16 => {
            let mut id = [0_u8; 8];
            id.copy_from_slice(&reply[8..16]);
            Ok(u64::from_be_bytes(id))
        }
        ACTION_ERROR => Err(error_message(reply)),
        _ => Err(TrackerError::InvalidResponse(
            "invalid UDP connect response".into(),
        )),
    }
}

fn parse_announce(reply: &[u8]) -> Result<AnnounceResponse, TrackerError> {
    match read_u32(reply, 0) {
        ACTION_ANNOUNCE if reply.len() >= 20 => Ok(AnnounceResponse {
            interval: read_u32(reply, 8),
            min_interval: None,
            incomplete: read_u32(reply, 12),
            complete: read_u32(reply, 16),
            warning: None,
        }),
        ACTION_ERROR => Err(error_message(reply)),
        _ => Err(TrackerError::InvalidResponse(
            "invalid UDP announce response".into(),
        )),
    }
}

#[cfg(test)]
pub(crate) async fn announce_to_addrs(
    request: &AnnounceRequest,
    settings: UdpSettings,
    endpoint: Option<&Endpoint>,
    addrs: &[SocketAddr],
) -> Result<AnnounceResponse, TrackerError> {
    announce_to_any(
        request,
        settings,
        &ConnectionCache::default(),
        endpoint,
        addrs,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_replies() {
        let mut connect = vec![0, 0, 0, 0, 1, 2, 3, 4];
        connect.extend_from_slice(&42_u64.to_be_bytes());
        assert_eq!(parse_connect(&connect).unwrap(), 42);
        let mut error = vec![0, 0, 0, 3, 1, 2, 3, 4];
        error.extend_from_slice(b"bad torrent\0");
        assert_eq!(
            parse_connect(&error),
            Err(TrackerError::Failure("bad torrent".into()))
        );
        assert_eq!(
            parse_announce(&error),
            Err(TrackerError::Failure("bad torrent".into()))
        );
        let mut announce = vec![0, 0, 0, 1, 1, 2, 3, 4];
        for v in [1800_u32, 5, 9] {
            announce.extend_from_slice(&v.to_be_bytes());
        }
        let r = parse_announce(&announce).unwrap();
        assert_eq!((r.interval, r.incomplete, r.complete), (1800, 5, 9));
        assert!(parse_announce(&announce[..16]).is_err());
    }

    #[test]
    fn endpoints_compare_across_mapped_addresses() {
        let v4: SocketAddr = "1.2.3.4:6969".parse().unwrap();
        let mapped: SocketAddr = "[::ffff:1.2.3.4]:6969".parse().unwrap();
        assert!(same_endpoint(v4, mapped));
        assert!(!same_endpoint(v4, "1.2.3.4:6970".parse().unwrap()));
        assert!(!same_endpoint(v4, "1.2.3.5:6969".parse().unwrap()));
        let scoped: SocketAddr = "[fe80::1%3]:1".parse().unwrap();
        assert!(same_endpoint(scoped, "[fe80::1]:1".parse().unwrap()));
    }
}
