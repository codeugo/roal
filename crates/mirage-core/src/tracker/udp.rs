//! UDP tracker protocol (BEP 15) with BEP 41 URL data.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::Duration;

use rand::RngExt;
use tokio::net::UdpSocket;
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

/// Announces to a UDP tracker.
pub(crate) async fn announce(
    request: &AnnounceRequest,
    settings: UdpSettings,
    cache: &ConnectionCache,
) -> Result<AnnounceResponse, TrackerError> {
    let host = request.url.host().to_connect_string();
    let addr = tokio::net::lookup_host((host.as_str(), request.url.port()))
        .await
        .map_err(|e| TrackerError::Connect(format!("{}: {e}", request.url.host())))?
        .next()
        .ok_or_else(|| TrackerError::Connect(format!("{}: no address", request.url.host())))?;
    let bind: SocketAddr = if addr.is_ipv4() {
        ([0, 0, 0, 0], 0).into()
    } else {
        ([0_u16; 8], 0).into()
    };
    let socket = UdpSocket::bind(bind)
        .await
        .map_err(|e| TrackerError::Io(e.to_string()))?;
    socket
        .connect(addr)
        .await
        .map_err(|e| TrackerError::Connect(e.to_string()))?;

    let mut packet = Vec::with_capacity(ANNOUNCE_LEN + 64);
    let mut buf = vec![0_u8; 2048];
    for attempt in 0..settings.max_attempts.max(1) {
        let timeout = settings.base_timeout.saturating_mul(1 << attempt.min(8));
        let connection_id = if let Some(id) = cache.get(addr, Instant::now()) {
            id
        } else {
            let transaction_id = rand::rng().random::<u32>();
            let mut connect = [0_u8; 16];
            connect[..8].copy_from_slice(&PROTOCOL_ID.to_be_bytes());
            connect[8..12].copy_from_slice(&ACTION_CONNECT.to_be_bytes());
            connect[12..].copy_from_slice(&transaction_id.to_be_bytes());
            send(&socket, &connect).await?;
            let Some(reply) = receive(&socket, &mut buf, transaction_id, timeout).await? else {
                continue;
            };
            let id = parse_connect(reply)?;
            cache.put(addr, id, Instant::now());
            id
        };
        let transaction_id = rand::rng().random::<u32>();
        packet.clear();
        encode_announce(&mut packet, connection_id, transaction_id, request);
        send(&socket, &packet).await?;
        if let Some(reply) = receive(&socket, &mut buf, transaction_id, timeout).await? {
            let result = parse_announce(reply);
            if result.is_err() {
                cache.forget(addr);
            }
            return result;
        }
        tracing::debug!(tracker = %request.url, attempt, "UDP announce timed out");
    }
    cache.forget(addr);
    Err(TrackerError::Timeout)
}

async fn send(socket: &UdpSocket, packet: &[u8]) -> Result<(), TrackerError> {
    socket
        .send(packet)
        .await
        .map(|_| ())
        .map_err(|e| TrackerError::Io(e.to_string()))
}

/// Waits for a datagram with `transaction_id`, ignoring stray ones. `None` on timeout.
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
}
