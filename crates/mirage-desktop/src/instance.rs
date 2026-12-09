//! Single instance: the first desktop app of a user session owns a lock file; later launches
//! hand their arguments to it and exit.
//!
//! ```text
//! <per-user state dir>/desktop.lock            locked (OS file lock) by the running instance
//! <per-user state dir>/desktop-endpoint.json   {"port": 50123, "token": "<64 hex chars>"}
//! ```
//!
//! The running instance listens on `127.0.0.1:<port>`. A second launch connects, sends one JSON
//! line `{"token", "cwd", "args"}` and waits for `ok`. The token (random, in a file only the
//! user can read) keeps other local users and web pages from driving the app; the lock makes
//! the election race-free; a crashed instance releases its lock with its process, and its stale
//! endpoint file is simply overwritten by the next one.
//!
//! Plain `std` networking keeps this independent of the UI toolkit and testable.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Lock file name.
const LOCK_FILE: &str = "desktop.lock";
/// Endpoint file name.
const ENDPOINT_FILE: &str = "desktop-endpoint.json";
/// Largest request accepted (a few thousand paths).
const MAX_REQUEST: u64 = 1024 * 1024;
/// Socket timeouts.
const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a second launch waits for the first one to publish its endpoint.
const CONNECT_PATIENCE: Duration = Duration::from_secs(5);

/// What a second launch sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Request {
    /// Working directory of the second launch (relative paths are resolved against it).
    pub(crate) cwd: PathBuf,
    /// Its arguments, program name excluded.
    pub(crate) args: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Envelope {
    token: String,
    #[serde(flatten)]
    request: Request,
}

#[derive(Debug, Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
}

/// The outcome of [`acquire`].
#[derive(Debug)]
pub(crate) enum Acquired {
    /// This process is the instance: serve second launches with [`Server::serve`].
    Primary(Server),
    /// Another instance took the request.
    Forwarded,
}

/// The primary instance's listener. Dropping it removes the endpoint file; the lock is released
/// when the process exits.
#[derive(Debug)]
pub(crate) struct Server {
    listener: TcpListener,
    token: String,
    endpoint_file: PathBuf,
    _lock: File,
}

/// Becomes the instance, or forwards `request` to the running one.
pub(crate) fn acquire(dir: &Path, request: &Request) -> io::Result<Acquired> {
    mirage_core::files::create_private_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(LOCK_FILE))?;
    match lock.try_lock() {
        Ok(()) => serve_from(dir, lock).map(Acquired::Primary),
        Err(std::fs::TryLockError::WouldBlock) => {
            forward(dir, request)?;
            Ok(Acquired::Forwarded)
        }
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

fn serve_from(dir: &Path, lock: File) -> io::Result<Server> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
    let token = random_token()?;
    let endpoint = Endpoint {
        port: listener.local_addr()?.port(),
        token: token.clone(),
    };
    let endpoint_file = dir.join(ENDPOINT_FILE);
    let json = serde_json::to_vec(&endpoint).map_err(io::Error::other)?;
    mirage_core::files::write_private_atomically(&endpoint_file, &json)?;
    Ok(Server {
        listener,
        token,
        endpoint_file,
        _lock: lock,
    })
}

fn forward(dir: &Path, request: &Request) -> io::Result<()> {
    let deadline = Instant::now() + CONNECT_PATIENCE;
    loop {
        // The first instance may still be starting (lock taken, endpoint not written yet), or
        // the endpoint may be a stale one being replaced: retry for a little while.
        match try_forward(dir, request) {
            Ok(()) => return Ok(()),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(error) => {
                tracing::debug!(%error, "the running instance is not reachable yet");
                std::thread::sleep(Duration::from_millis(150));
            }
        }
    }
}

fn try_forward(dir: &Path, request: &Request) -> io::Result<()> {
    let endpoint: Endpoint = serde_json::from_slice(&std::fs::read(dir.join(ENDPOINT_FILE))?)
        .map_err(io::Error::other)?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
    let mut stream = TcpStream::connect_timeout(&address, IO_TIMEOUT)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut line = serde_json::to_vec(&Envelope {
        token: endpoint.token,
        request: request.clone(),
    })
    .map_err(io::Error::other)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    let mut reply = String::new();
    BufReader::new(stream).take(16).read_line(&mut reply)?;
    if reply.trim() == "ok" {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the running instance refused the request",
        ))
    }
}

impl Server {
    /// Serves second launches on a background thread, calling `on_request` for each valid one
    /// (from that thread).
    pub(crate) fn serve(self, on_request: impl Fn(Request) + Send + 'static) -> io::Result<()> {
        std::thread::Builder::new()
            .name("single-instance".into())
            .spawn(move || {
                for stream in self.listener.incoming() {
                    match stream.and_then(|stream| self.handle(&stream)) {
                        Ok(Some(request)) => on_request(request),
                        Ok(None) => {}
                        Err(error) => tracing::debug!(%error, "bad single-instance connection"),
                    }
                }
            })
            .map(drop)
    }

    fn handle(&self, stream: &TcpStream) -> io::Result<Option<Request>> {
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        let mut line = Vec::new();
        BufReader::new(stream)
            .take(MAX_REQUEST)
            .read_until(b'\n', &mut line)?;
        let accepted = serde_json::from_slice::<Envelope>(&line)
            .ok()
            .filter(|envelope| constant_time_eq(envelope.token.as_bytes(), self.token.as_bytes()));
        let reply: &[u8] = if accepted.is_some() { b"ok\n" } else { b"no\n" };
        let mut writer = stream;
        writer.write_all(reply)?;
        Ok(accepted.map(|envelope| envelope.request))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.endpoint_file);
    }
}

fn random_token() -> io::Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes.iter().fold(String::with_capacity(64), |mut hex, b| {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
        hex
    }))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn request(arg: &str) -> Request {
        Request {
            cwd: PathBuf::from("/tmp"),
            args: vec![arg.to_owned()],
        }
    }

    #[test]
    fn second_launches_are_forwarded_to_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let Acquired::Primary(server) = acquire(dir.path(), &request("first")).unwrap() else {
            panic!("the first launch must become the instance");
        };
        let (tx, rx) = mpsc::channel();
        server
            .serve(move |request| tx.send(request).unwrap())
            .unwrap();

        for arg in ["a.torrent", "--quit"] {
            assert!(matches!(
                acquire(dir.path(), &request(arg)).unwrap(),
                Acquired::Forwarded
            ));
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(5)).unwrap(),
                request(arg)
            );
        }
    }

    #[test]
    fn requests_without_the_token_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let Acquired::Primary(server) = acquire(dir.path(), &request("first")).unwrap() else {
            panic!("the first launch must become the instance");
        };
        let port = server.listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        server
            .serve(move |request| tx.send(request).unwrap())
            .unwrap();

        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream
            .write_all(b"{\"token\":\"guess\",\"cwd\":\"/\",\"args\":[\"--quit\"]}\n")
            .unwrap();
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply).unwrap();
        assert_eq!(reply, "no\n");
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn the_endpoint_file_goes_away_with_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let acquired = acquire(dir.path(), &request("first")).unwrap();
        assert!(dir.path().join(ENDPOINT_FILE).exists());
        drop(acquired);
        assert!(!dir.path().join(ENDPOINT_FILE).exists());
        // The lock was released with the file handle: the next launch becomes the instance.
        assert!(matches!(
            acquire(dir.path(), &request("again")).unwrap(),
            Acquired::Primary(_)
        ));
    }

    #[test]
    fn tokens() {
        let a = random_token().unwrap();
        assert_eq!(a.len(), 64);
        assert_ne!(a, random_token().unwrap());
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
