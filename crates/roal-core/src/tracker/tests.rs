//! Wire-level tests against local mock trackers and proxies (no external network).

use std::io::Write as _;
use std::path::Path;

use flate2::Compression;
use flate2::write::GzEncoder;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

use super::connect::basic_auth;
use super::*;
use crate::profile::test_env;
use tokio_rustls::rustls::pki_types::CertificateDer;

const HASH: &[u8; 20] = b"\x00\x7f\xff abc-_.~()!*%XYZ0";

fn profile(name: &str) -> Arc<ClientProfile> {
    Arc::new(crate::profile::load_profile(Path::new("does-not-exist"), name, &test_env()).unwrap())
}

fn request(
    profile_name: &str,
    url: &str,
    peer_id: &[u8; 20],
    key: &[u8],
    event: AnnounceEvent,
    uploaded: u64,
) -> AnnounceRequest {
    AnnounceRequest {
        url: TrackerUrl::parse(url).unwrap(),
        profile: profile(profile_name),
        info_hash: InfoHash::new(*HASH),
        peer_id: PeerId::new(*peer_id),
        key: Some(Key::from_slice(key)),
        event,
        uploaded,
        downloaded: 0,
        left: 0,
        port: 51413,
        ipv4: None,
        ipv6: None,
    }
}

fn settings(proxy: Option<&str>) -> TransportSettings {
    TransportSettings {
        proxy: proxy.map(|p| ProxyUrl::parse(p).unwrap()),
        connect_timeout: Duration::from_secs(5),
        request_timeout: Duration::from_secs(5),
        udp: udp::UdpSettings {
            base_timeout: Duration::from_millis(200),
            max_attempts: 3,
        },
        udp_endpoint: None,
        extra_roots: Vec::new(),
    }
}

/// A shared UDP endpoint on an ephemeral loopback port (standing in for the peer port).
async fn endpoint() -> Arc<udp::Endpoint> {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    Arc::new(udp::Endpoint::new(Some(socket), None).unwrap())
}

fn client_with(endpoint: &Arc<udp::Endpoint>) -> TrackerClient {
    TrackerClient::new(TransportSettings {
        udp_endpoint: Some(Arc::clone(endpoint)),
        ..settings(None)
    })
    .unwrap()
}

type Sources = Arc<std::sync::Mutex<Vec<std::net::SocketAddr>>>;

/// A UDP tracker answering every announce with `peers` compact IPv6 peers (18 bytes each).
/// Returns its port and the source address of every datagram it received.
async fn udp_tracker(peers: usize) -> (u16, Sources) {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let sources = Sources::default();
    let log = Arc::clone(&sources);
    tokio::spawn(async move {
        let mut buf = vec![0_u8; 2048];
        loop {
            let Ok((len, from)) = socket.recv_from(&mut buf).await else {
                return;
            };
            if len < 16 {
                continue;
            }
            log.lock().unwrap().push(from);
            let action = u32::from_be_bytes(buf[8..12].try_into().unwrap());
            let mut reply = action.to_be_bytes().to_vec();
            reply.extend_from_slice(&buf[12..16]);
            if action == 0 {
                reply.extend_from_slice(&0x1234_u64.to_be_bytes());
            } else {
                for v in [1800_u32, 4, 11] {
                    reply.extend_from_slice(&v.to_be_bytes());
                }
                reply.extend(std::iter::repeat_n(7_u8, peers * 18));
            }
            let _ = socket.send_to(&reply, from).await;
        }
    });
    (port, sources)
}

fn udp_request(port: u16) -> AnnounceRequest {
    request(
        "qbittorrent-5.0.0.client",
        &format!("udp://127.0.0.1:{port}/announce"),
        b"-qB5000-abcdefghijkl",
        b"1A2B3C4D",
        AnnounceEvent::Started,
        0,
    )
}

fn client(proxy: Option<&str>) -> TrackerClient {
    TrackerClient::new(settings(proxy)).unwrap()
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

async fn read_head(socket: &mut (impl tokio::io::AsyncRead + Unpin)) -> Vec<u8> {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if socket.read(&mut byte).await.unwrap() == 0 {
            break;
        }
        head.push(byte[0]);
    }
    head
}

/// One-shot HTTP tracker: returns the raw request bytes it received.
async fn http_tracker(response: Vec<u8>) -> (u16, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let head = read_head(&mut socket).await;
        socket.write_all(&response).await.unwrap();
        socket.shutdown().await.unwrap();
        String::from_utf8_lossy(&head).into_owned()
    });
    (port, task)
}

fn gzip_response(body: &[u8]) -> Vec<u8> {
    let compressed = gzip(body);
    let mut response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n", compressed.len()).into_bytes();
    response.extend_from_slice(&compressed);
    response
}

const OK_BODY: &[u8] = b"d8:completei5e10:incompletei7e8:intervali1800e5:peers0:e";

#[tokio::test]
async fn qbittorrent_wire_format() {
    let (port, server) = http_tracker(gzip_response(OK_BODY)).await;
    let req = request(
        "qbittorrent-5.0.0.client",
        &format!("http://127.0.0.1:{port}/announce"),
        b"-qB5000-abcdefghijkl",
        b"1A2B3C4D",
        AnnounceEvent::Started,
        0,
    );
    let response = client(None).announce(req).await.unwrap();
    assert_eq!(
        response,
        AnnounceResponse {
            interval: 1800,
            min_interval: None,
            complete: 5,
            incomplete: 7,
            warning: None
        }
    );
    assert_eq!(
        server.await.unwrap(),
        format!(
            "GET /announce?info_hash=%00%7f%ff%20abc-_.~()!*%25XYZ0&peer_id=-qB5000-abcdefghijkl&port=51413&uploaded=0\
             &downloaded=0&left=0&corrupt=0&key=1A2B3C4D&event=started&numwant=200&compact=1&no_peer_id=1&supportcrypto=1\
             &redundant=0 HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             User-Agent: qBittorrent/5.0.0\r\n\
             Accept-Encoding: gzip\r\n\
             Connection: close\r\n\r\n"
        )
    );
}

#[tokio::test]
async fn utorrent_wire_format() {
    let (port, server) = http_tracker(gzip_response(OK_BODY)).await;
    let req = request(
        "utorrent-3.5.4_44498.client",
        &format!("http://127.0.0.1:{port}/announce"),
        b"-UT354S-\xd2\xad\x01\x02\x03\x04\x05\x06\x07\x08\xfe\xff",
        b"0A1B2C3D",
        AnnounceEvent::None,
        123_456,
    );
    client(None).announce(req).await.unwrap();
    assert_eq!(
        server.await.unwrap(),
        format!(
            "GET /announce?info_hash=%00%7f%ff%20abc-%5f%2e%7e%28%29%21%2a%25XYZ0\
             &peer_id=-UT354S-%d2%ad%01%02%03%04%05%06%07%08%fe%ff&port=51413&uploaded=123456&downloaded=0&left=0\
             &corrupt=0&key=0A1B2C3D&numwant=200&compact=1&no_peer_id=1 HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             User-Agent: uTorrent/354(111783378)(44498)\r\n\
             Accept-Encoding: gzip\r\n\
             Connection: Close\r\n\r\n"
        )
    );
}

#[tokio::test]
async fn transmission_wire_format_with_passkey_url() {
    let (port, server) =
        http_tracker(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\nd5:peers0:ee".to_vec()).await;
    let req = request(
        "transmission-3.00.client",
        &format!("http://127.0.0.1:{port}/a/announce.php?passkey=s3cr3t"),
        b"-TR3000-abcdefghijkl",
        b"6f9c2a1",
        AnnounceEvent::Stopped,
        7,
    );
    // A `stopped` answer without interval is accepted.
    assert_eq!(client(None).announce(req).await.unwrap().interval, 0);
    assert_eq!(
        server.await.unwrap(),
        format!(
            "GET /a/announce.php?passkey=s3cr3t&info_hash=%00%7f%ff%20abc-%5f%2e%7e%28%29%21%2a%25XYZ0\
             &peer_id=-TR3000-abcdefghijkl&port=51413&uploaded=7&downloaded=0&left=0&numwant=0&key=6f9c2a1&compact=1\
             &supportcrypto=1&event=stopped HTTP/1.1\r\n\
             Host: 127.0.0.1:{port}\r\n\
             User-Agent: Transmission/3.00\r\n\
             Accept: */*\r\n\
             Accept-Encoding: deflate, gzip\r\n\r\n"
        )
    );
}

#[tokio::test]
async fn tracker_failures_and_errors() {
    let (port, server) = http_tracker(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 36\r\n\r\nd14:failure reason14:not registerede".to_vec()).await;
    let req = request(
        "qbittorrent-5.0.0.client",
        &format!("http://127.0.0.1:{port}/announce"),
        b"-qB5000-abcdefghijkl",
        b"1",
        AnnounceEvent::Started,
        0,
    );
    assert_eq!(
        client(None).announce(req.clone()).await,
        Err(TrackerError::Failure("not registered".into()))
    );
    server.await.unwrap();

    let (port, server) =
        http_tracker(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 5\r\n\r\n<h1/>".to_vec()).await;
    let req = AnnounceRequest {
        url: TrackerUrl::parse(&format!("http://127.0.0.1:{port}/announce")).unwrap(),
        ..req
    };
    assert_eq!(
        client(None).announce(req.clone()).await,
        Err(TrackerError::Status(502))
    );
    server.await.unwrap();

    // Nothing listens on this port any more.
    let closed = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let req = AnnounceRequest {
        url: TrackerUrl::parse(&format!("http://127.0.0.1:{closed}/announce")).unwrap(),
        ..req
    };
    assert!(matches!(
        client(None).announce(req).await,
        Err(TrackerError::Connect(_))
    ));
}

#[tokio::test]
async fn http_proxy_forwards_absolute_form_requests() {
    let (port, proxy) = http_tracker(gzip_response(OK_BODY)).await;
    let req = request(
        "qbittorrent-5.0.0.client",
        "http://tracker.example:6969/announce",
        b"-qB5000-abcdefghijkl",
        b"1A2B3C4D",
        AnnounceEvent::Started,
        0,
    );
    let response = client(Some(&format!("http://user:p%40ss@127.0.0.1:{port}")))
        .announce(req)
        .await
        .unwrap();
    assert_eq!(response.interval, 1800);
    let head = proxy.await.unwrap();
    assert!(
        head.starts_with("GET http://tracker.example:6969/announce?info_hash=%00"),
        "{head}"
    );
    assert!(
        head.ends_with(&format!(
            "\r\nHost: tracker.example:6969\r\nUser-Agent: qBittorrent/5.0.0\r\nAccept-Encoding: gzip\r\nConnection: close\r\nProxy-Authorization: {}\r\n\r\n",
            basic_auth("user", "p@ss")
        )),
        "{head}"
    );
}

#[tokio::test]
async fn socks5_proxy_resolves_names_remotely() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let proxy = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut greeting = [0_u8; 4];
        s.read_exact(&mut greeting).await.unwrap();
        assert_eq!(greeting, [5, 2, 0, 2]);
        s.write_all(&[5, 2]).await.unwrap();
        let mut auth = [0_u8; 1 + 1 + 3 + 1 + 4];
        s.read_exact(&mut auth).await.unwrap();
        assert_eq!(&auth, b"\x01\x03bob\x04hunt");
        s.write_all(&[1, 0]).await.unwrap();
        let mut connect = vec![0_u8; 4 + 1 + "tracker.example".len() + 2];
        s.read_exact(&mut connect).await.unwrap();
        assert_eq!(&connect[..5], &[5, 1, 0, 3, 15]);
        assert_eq!(&connect[5..20], b"tracker.example");
        assert_eq!(&connect[20..], &80_u16.to_be_bytes());
        s.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 80])
            .await
            .unwrap();
        let head = read_head(&mut s).await;
        s.write_all(&gzip_response(OK_BODY)).await.unwrap();
        s.shutdown().await.unwrap();
        String::from_utf8(head).unwrap()
    });
    let req = request(
        "qbittorrent-5.0.0.client",
        "http://tracker.example/announce",
        b"-qB5000-abcdefghijkl",
        b"1A2B3C4D",
        AnnounceEvent::Started,
        0,
    );
    client(Some(&format!("socks5h://bob:hunt@127.0.0.1:{port}")))
        .announce(req)
        .await
        .unwrap();
    let head = proxy.await.unwrap();
    assert!(head.starts_with("GET /announce?info_hash="), "{head}");
    assert!(head.contains("\r\nHost: tracker.example\r\n"), "{head}");
}

#[tokio::test]
async fn udp_trackers_are_not_used_through_a_proxy() {
    let req = request(
        "qbittorrent-5.0.0.client",
        "udp://127.0.0.1:1/announce",
        b"-qB5000-abcdefghijkl",
        b"1",
        AnnounceEvent::Started,
        0,
    );
    assert_eq!(
        client(Some("socks5://127.0.0.1:1")).announce(req).await,
        Err(TrackerError::UdpThroughProxy)
    );
}

#[tokio::test]
async fn udp_announce_with_retransmission_and_connection_reuse() {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let mut buf = [0_u8; 2048];
        let mut packets = Vec::new();
        let mut dropped_one = false;
        while packets.len() < 3 {
            let (len, from) = socket.recv_from(&mut buf).await.unwrap();
            let packet = buf[..len].to_vec();
            let action = u32::from_be_bytes(packet[8..12].try_into().unwrap());
            let tid = &packet[12..16];
            if action == 0 {
                assert_eq!(&packet[..8], &0x0417_2710_1980_u64.to_be_bytes());
                if !dropped_one {
                    // Simulate a lost datagram: the client must retransmit.
                    dropped_one = true;
                    continue;
                }
                let mut reply = vec![0, 0, 0, 0];
                reply.extend_from_slice(tid);
                reply.extend_from_slice(&0xDEAD_BEEF_u64.to_be_bytes());
                socket.send_to(&reply, from).await.unwrap();
            } else {
                // A stray datagram with another transaction id must be ignored.
                socket
                    .send_to(
                        &[0, 0, 0, 1, 9, 9, 9, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                        from,
                    )
                    .await
                    .unwrap();
                let mut reply = vec![0, 0, 0, 1];
                reply.extend_from_slice(tid);
                for v in [1800_u32, 4, 11] {
                    reply.extend_from_slice(&v.to_be_bytes());
                }
                socket.send_to(&reply, from).await.unwrap();
            }
            packets.push(packet);
        }
        packets
    });

    let client = client(None);
    let req = request(
        "qbittorrent-5.0.0.client",
        &format!("udp://127.0.0.1:{port}/announce?pk=1"),
        b"-qB5000-abcdefghijkl",
        b"1A2B3C4D",
        AnnounceEvent::Started,
        1000,
    );
    let response = client.announce(req.clone()).await.unwrap();
    assert_eq!(
        (response.interval, response.incomplete, response.complete),
        (1800, 4, 11)
    );
    let second = client
        .announce(AnnounceRequest {
            event: AnnounceEvent::None,
            ..req
        })
        .await
        .unwrap();
    assert_eq!(second.interval, 1800);

    let packets = server.await.unwrap();
    // connect, announce, announce (the connection id was reused).
    let actions: Vec<u32> = packets
        .iter()
        .map(|p| u32::from_be_bytes(p[8..12].try_into().unwrap()))
        .collect();
    assert_eq!(actions, [0, 1, 1]);
    let announce = &packets[1];
    assert_eq!(&announce[..8], &0xDEAD_BEEF_u64.to_be_bytes());
    assert_eq!(&announce[16..36], HASH);
    assert_eq!(&announce[36..56], b"-qB5000-abcdefghijkl");
    assert_eq!(&announce[56..64], &0_u64.to_be_bytes()); // downloaded
    assert_eq!(&announce[64..72], &0_u64.to_be_bytes()); // left
    assert_eq!(&announce[72..80], &1000_u64.to_be_bytes()); // uploaded
    assert_eq!(&announce[80..84], &2_u32.to_be_bytes()); // started
    assert_eq!(&announce[88..92], &0x1A2B_3C4D_u32.to_be_bytes()); // key
    assert_eq!(&announce[92..96], &200_i32.to_be_bytes()); // numwant
    assert_eq!(&announce[96..98], &51413_u16.to_be_bytes());
    assert_eq!(&announce[98..], b"\x02\x0e/announce?pk=1");
    assert_eq!(&packets[2][80..84], &0_u32.to_be_bytes()); // regular announce
}

#[tokio::test]
async fn udp_timeout_after_max_attempts() {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let mut s = settings(None);
    s.udp = udp::UdpSettings {
        base_timeout: Duration::from_millis(20),
        max_attempts: 2,
    };
    let req = request(
        "qbittorrent-5.0.0.client",
        &format!("udp://127.0.0.1:{port}"),
        b"-qB5000-abcdefghijkl",
        b"1",
        AnnounceEvent::Started,
        0,
    );
    assert_eq!(
        TrackerClient::new(s).unwrap().announce(req).await,
        Err(TrackerError::Timeout)
    );
    drop(socket);
}

/// Regression: a 2048-byte receive buffer made Windows fail (WSAEMSGSIZE) on bigger replies,
/// such as an IPv6 tracker returning 200 peers (3620 bytes).
#[tokio::test]
async fn udp_replies_larger_than_2048_bytes_are_received() {
    let (port, sources) = udp_tracker(200).await;
    // From an ephemeral socket...
    let response = client(None).announce(udp_request(port)).await.unwrap();
    assert_eq!((response.interval, response.complete), (1800, 11));
    // ...and through the shared endpoint.
    let endpoint = endpoint().await;
    let response = client_with(&endpoint)
        .announce(udp_request(port))
        .await
        .unwrap();
    assert_eq!((response.interval, response.complete), (1800, 11));
    assert_eq!(sources.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn udp_exchanges_leave_from_the_peer_port() {
    let (port_a, sources_a) = udp_tracker(0).await;
    let (port_b, sources_b) = udp_tracker(0).await;
    let endpoint = endpoint().await;
    let peer_port = endpoint.port().unwrap();
    let client = client_with(&endpoint);
    // Concurrent exchanges over the one socket are told apart by transaction id.
    let (a, b) = tokio::join!(
        client.announce(udp_request(port_a)),
        client.announce(udp_request(port_b))
    );
    assert_eq!(a.unwrap().interval, 1800);
    assert_eq!(b.unwrap().interval, 1800);
    client.announce(udp_request(port_a)).await.unwrap();
    for (sources, datagrams) in [(&sources_a, 3), (&sources_b, 2)] {
        let sources = sources.lock().unwrap();
        // connect + announce(s): the connection id is reused.
        assert_eq!(sources.len(), datagrams);
        assert!(
            sources.iter().all(|from| from.port() == peer_port),
            "{sources:?}"
        );
    }
    // A closed endpoint (engine shutting down) is not used any more.
    endpoint.close().await;
    client.announce(udp_request(port_a)).await.unwrap();
    assert_ne!(sources_a.lock().unwrap().last().unwrap().port(), peer_port);
}

#[tokio::test]
async fn udp_replies_from_another_address_are_ignored() {
    let tracker = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let rogue = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = tracker.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let mut buf = vec![0_u8; 2048];
        let (_, from) = tracker.recv_from(&mut buf).await.unwrap();
        let connect_reply = |id: u64| {
            let mut reply = vec![0, 0, 0, 0];
            reply.extend_from_slice(&buf[12..16]);
            reply.extend_from_slice(&id.to_be_bytes());
            reply
        };
        // Right transaction id, wrong source: must not be taken for the tracker's answer.
        rogue.send_to(&connect_reply(0xBAD), from).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        tracker.send_to(&connect_reply(0x600D), from).await.unwrap();
        let (_, from) = tracker.recv_from(&mut buf).await.unwrap();
        let connection_id = u64::from_be_bytes(buf[..8].try_into().unwrap());
        let mut reply = vec![0, 0, 0, 1];
        reply.extend_from_slice(&buf[12..16]);
        for v in [1800_u32, 1, 1] {
            reply.extend_from_slice(&v.to_be_bytes());
        }
        tracker.send_to(&reply, from).await.unwrap();
        connection_id
    });
    let endpoint = endpoint().await;
    client_with(&endpoint)
        .announce(udp_request(port))
        .await
        .unwrap();
    assert_eq!(server.await.unwrap(), 0x600D);
}

#[tokio::test]
async fn udp_tries_every_resolved_address() {
    let (port, sources) = udp_tracker(0).await;
    let closed = {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        socket.local_addr().unwrap().port()
    };
    // IPv6 first (unreachable, or no IPv6 at all), then a dead IPv4 address, then the tracker.
    let addrs: Vec<std::net::SocketAddr> = vec![
        (Ipv6Addr::LOCALHOST, closed).into(),
        (Ipv4Addr::LOCALHOST, closed).into(),
        (Ipv4Addr::LOCALHOST, port).into(),
    ];
    let quick = udp::UdpSettings {
        base_timeout: Duration::from_millis(100),
        max_attempts: 1,
    };
    let response = udp::announce_to_addrs(&udp_request(port), quick, None, &addrs)
        .await
        .unwrap();
    assert_eq!(response.interval, 1800);
    // Through the endpoint too (dead addresses then time out instead of failing fast).
    let endpoint = endpoint().await;
    let response = udp::announce_to_addrs(&udp_request(port), quick, Some(&endpoint), &addrs)
        .await
        .unwrap();
    assert_eq!(response.interval, 1800);
    assert_eq!(sources.lock().unwrap().len(), 4);
    // When every address fails, the announce fails.
    let dead = &addrs[..2];
    assert!(
        udp::announce_to_addrs(&udp_request(port), quick, None, dead)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn fetch_returns_body_of_successful_responses() {
    let (port, server) =
        http_tracker(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\n1.2.3.4".to_vec()).await;
    let body = client(None)
        .fetch(
            &format!("http://127.0.0.1:{port}/ip"),
            &[("User-Agent", "x")],
        )
        .await
        .unwrap();
    assert_eq!(body, b"1.2.3.4");
    assert!(
        server
            .await
            .unwrap()
            .starts_with("GET /ip HTTP/1.1\r\nHost: 127.0.0.1:")
    );
}

/// A TLS tracker for `localhost` with a fresh self-signed certificate; returns the port, the
/// certificate to trust, and the captured request head.
async fn tls_tracker() -> (
    u16,
    CertificateDer<'static>,
    tokio::task::JoinHandle<String>,
) {
    tls_tracker_replying(gzip_response(OK_BODY)).await
}

/// [`tls_tracker`] answering `response`.
async fn tls_tracker_replying(
    response: Vec<u8>,
) -> (
    u16,
    CertificateDer<'static>,
    tokio::task::JoinHandle<String>,
) {
    use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio_rustls::rustls::{self, ServerConfig};

    let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let cert = certified.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
        certified.signing_key.serialize_der(),
    ));
    #[allow(deprecated)] // same provider as the client
    let provider = rustls::crypto::ring::default_provider();
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut tls = acceptor.accept(socket).await.unwrap();
        let head = read_head(&mut tls).await;
        tls.write_all(&response).await.unwrap();
        tls.shutdown().await.unwrap();
        String::from_utf8(head).unwrap()
    });
    (port, cert, task)
}

/// Regression: an HTTPS tracker could redirect the announce (passkey included) to plain HTTP.
#[tokio::test]
async fn https_redirects_to_plain_http_are_refused() {
    let plain = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let plain_port = plain.local_addr().unwrap().port();
    let redirect = format!(
        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{plain_port}/announce?passkey=s3cret\r\nContent-Length: 0\r\n\r\n"
    );
    let (port, cert, server) = tls_tracker_replying(redirect.into_bytes()).await;
    let mut s = settings(None);
    s.extra_roots = vec![cert];
    let req = request(
        "qbittorrent-5.0.0.client",
        &format!("https://localhost:{port}/announce?passkey=s3cret"),
        b"-qB5000-abcdefghijkl",
        b"1",
        AnnounceEvent::Started,
        0,
    );
    let error = TrackerClient::new(s)
        .unwrap()
        .announce(req)
        .await
        .unwrap_err();
    let message = error.to_string();
    assert!(
        matches!(error, TrackerError::InvalidResponse(_)) && message.contains("plain HTTP"),
        "{message}"
    );
    assert!(!message.contains("s3cret"), "{message}");
    server.await.unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(200), plain.accept())
            .await
            .is_err(),
        "the plain HTTP tracker must not be contacted"
    );
}

#[tokio::test]
async fn https_tracker_with_verified_certificate() {
    let (port, cert, server) = tls_tracker().await;
    let mut s = settings(None);
    s.extra_roots = vec![cert];
    let req = request(
        "qbittorrent-5.0.0.client",
        &format!("https://localhost:{port}/announce"),
        b"-qB5000-abcdefghijkl",
        b"1A2B3C4D",
        AnnounceEvent::Started,
        0,
    );
    let response = TrackerClient::new(s).unwrap().announce(req).await.unwrap();
    assert_eq!(response.interval, 1800);
    let head = server.await.unwrap();
    assert!(head.starts_with("GET /announce?info_hash="), "{head}");
    assert!(
        head.contains(&format!(
            "\r\nHost: localhost:{port}\r\nUser-Agent: qBittorrent/5.0.0\r\n"
        )),
        "{head}"
    );
}

#[tokio::test]
async fn https_tracker_with_untrusted_certificate_fails() {
    let (port, _cert, server) = tls_tracker().await;
    let req = request(
        "qbittorrent-5.0.0.client",
        &format!("https://localhost:{port}/announce"),
        b"-qB5000-abcdefghijkl",
        b"1",
        AnnounceEvent::Started,
        0,
    );
    assert!(matches!(
        client(None).announce(req).await,
        Err(TrackerError::Tls(_))
    ));
    server.abort();
}

#[tokio::test]
async fn https_through_http_connect_proxy() {
    let (tls_port, cert, server) = tls_tracker().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_port = listener.local_addr().unwrap().port();
    let proxy = tokio::spawn(async move {
        let (mut inbound, _) = listener.accept().await.unwrap();
        let head = String::from_utf8(read_head(&mut inbound).await).unwrap();
        inbound
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .await
            .unwrap();
        let mut outbound = TcpStream::connect(("127.0.0.1", tls_port)).await.unwrap();
        let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
        head
    });
    let mut s = settings(Some(&format!("http://u:p@127.0.0.1:{proxy_port}")));
    s.extra_roots = vec![cert];
    let req = request(
        "qbittorrent-5.0.0.client",
        &format!("https://localhost:{tls_port}/announce"),
        b"-qB5000-abcdefghijkl",
        b"1A2B3C4D",
        AnnounceEvent::Started,
        0,
    );
    TrackerClient::new(s).unwrap().announce(req).await.unwrap();
    let connect = proxy.await.unwrap();
    assert_eq!(
        connect,
        format!(
            "CONNECT localhost:{tls_port} HTTP/1.1\r\nHost: localhost:{tls_port}\r\nProxy-Authorization: {}\r\n\r\n",
            basic_auth("u", "p")
        )
    );
    // Inside the tunnel the request is origin-form, without proxy headers.
    let head = server.await.unwrap();
    assert!(head.starts_with("GET /announce?"), "{head}");
    assert!(!head.contains("Proxy-Authorization"), "{head}");
}
