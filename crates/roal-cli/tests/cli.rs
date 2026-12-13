//! End-to-end tests of the `roal` binary on temporary data directories. No tracker is
//! contacted: the live instance runs without torrents, or paused.

// Test code: a panic is the failure report.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use assert_cmd::Command;
use serde_json::Value;

/// A tiny valid single-file torrent (its tracker is a closed local port).
fn torrent(name: &str, size: u64) -> Vec<u8> {
    let announce = "http://127.0.0.1:9/announce";
    let pieces = size.div_ceil(16384).max(1);
    let mut out = format!(
        "d8:announce{}:{announce}4:infod6:lengthi{size}e4:name{}:{name}12:piece lengthi16384e6:pieces{}:",
        announce.len(),
        name.len(),
        pieces * 20
    )
    .into_bytes();
    out.extend(std::iter::repeat_n(
        0_u8,
        usize::try_from(pieces * 20).unwrap(),
    ));
    out.extend_from_slice(b"ee");
    out
}

/// `roal --data-dir <dir> --color never <args>`, isolated from the caller's environment.
fn roal(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("roal"));
    for var in [
        "ROAL_DATA_DIR",
        "ROAL_TOKEN",
        "ROAL_URL",
        "ROAL_LOG",
        "ROAL_TOKEN_FILE",
        "ROAL_ALLOWED_HOSTS",
        "ROAL_PEER_PORT",
    ] {
        cmd.env_remove(var);
    }
    cmd.arg("--data-dir")
        .arg(dir)
        .args(["--color", "never"])
        .args(args);
    cmd
}

fn stdout(cmd: &mut Command) -> String {
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{cmd:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn json(cmd: &mut Command) -> Value {
    serde_json::from_str(&stdout(cmd)).unwrap()
}

/// Runs and returns (exit code, stderr).
fn failure(cmd: &mut Command) -> (i32, String) {
    let output = cmd.output().unwrap();
    assert!(!output.status.success(), "{cmd:?} unexpectedly succeeded");
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn init_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("conf");
    let first = stdout(&mut roal(&data, &["init"]));
    assert!(first.contains("Data directory initialised"), "{first}");
    for sub in ["torrents", "torrents/archived", "clients"] {
        assert!(data.join(sub).is_dir(), "{sub}");
    }
    let config = std::fs::read_to_string(data.join("config.json")).unwrap();
    std::fs::write(
        data.join("config.json"),
        config.replace("\"simultaneousSeed\": 5", "\"simultaneousSeed\": 9"),
    )
    .unwrap();
    let second = stdout(&mut roal(&data, &["init"]));
    assert!(second.contains("already initialised"), "{second}");
    assert_eq!(
        json(&mut roal(&data, &["config", "show", "--json"]))["simultaneousSeed"],
        9
    );
    assert_eq!(
        stdout(&mut roal(&data, &["config", "path"])).trim(),
        data.join("config.json").display().to_string()
    );
}

#[test]
fn config_get_set_and_validation() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    // A missing configuration is reported with a hint.
    let (code, stderr) = failure(&mut roal(data, &["config", "show"]));
    assert_eq!(code, 2);
    assert!(stderr.contains("roal init"), "{stderr}");

    stdout(&mut roal(data, &["init"]));
    let set = stdout(&mut roal(
        data,
        &[
            "config",
            "set",
            "max-upload-rate=500",
            "simultaneous_seed=3",
            "proxy=socks5://127.0.0.1:9050",
        ],
    ));
    assert!(set.contains("maxUploadRate = 500"), "{set}");
    assert_eq!(
        stdout(&mut roal(data, &["config", "get", "maxUploadRate"])).trim(),
        "500"
    );
    assert_eq!(
        stdout(&mut roal(data, &["config", "get", "proxy"])).trim(),
        "socks5://127.0.0.1:9050"
    );
    stdout(&mut roal(
        data,
        &["config", "set", "proxy=none", "uploadRatioTarget=2.5"],
    ));
    let config = json(&mut roal(data, &["config", "show", "--json"]));
    assert_eq!(config["proxy"], Value::Null);
    assert_eq!(config["uploadRatioTarget"], 2.5);
    assert_eq!(config["simultaneousSeed"], 3);

    // Validation errors exit with 2 and change nothing.
    let (code, stderr) = failure(&mut roal(data, &["config", "set", "minUploadRate=900"]));
    assert_eq!(code, 2);
    assert!(
        stderr.contains("maxUploadRate must be greater or equal to minUploadRate"),
        "{stderr}"
    );
    let (code, stderr) = failure(&mut roal(data, &["config", "set", "speed=1"]));
    assert_eq!(code, 2);
    assert!(stderr.contains("unknown configuration key"), "{stderr}");
    let (code, _) = failure(&mut roal(data, &["config", "set", "simultaneousSeed=many"]));
    assert_eq!(code, 2);
    let (code, stderr) = failure(&mut roal(data, &["config", "set", "client=nope-1.0"]));
    assert_eq!(code, 2);
    assert!(stderr.contains("nope-1.0.client"), "{stderr}");
    let (code, _) = failure(&mut roal(data, &["config", "set", "proxy=ftp://x"]));
    assert_eq!(code, 2);
    assert_eq!(
        json(&mut roal(data, &["config", "show", "--json"]))["minUploadRate"],
        30
    );

    stdout(&mut roal(
        data,
        &["config", "set", "client=qbittorrent-5.0.0"],
    ));
    assert_eq!(
        stdout(&mut roal(data, &["config", "get", "client"])).trim(),
        "qbittorrent-5.0.0.client"
    );
}

#[test]
fn torrents_offline() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let files = dir.path().join("files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(
        files.join("ubuntu.torrent"),
        torrent("Ubuntu 24.04", 100_000),
    )
    .unwrap();
    std::fs::write(files.join("debian.torrent"), torrent("debian", 5_000)).unwrap();
    std::fs::write(files.join("broken.torrent"), b"not a torrent").unwrap();

    // `add` creates the data directory when needed.
    let added = stdout(&mut roal(
        &data,
        &[
            "torrents",
            "add",
            files.join("ubuntu.torrent").to_str().unwrap(),
            files.join("debian.torrent").to_str().unwrap(),
        ],
    ));
    assert!(added.contains("Added Ubuntu 24.04"), "{added}");
    assert!(data.join("torrents/ubuntu.torrent").is_file());

    // Invalid files and duplicates are refused (exit 2); valid ones in the batch still count.
    let (code, stderr) = failure(&mut roal(
        &data,
        &[
            "torrents",
            "add",
            files.join("broken.torrent").to_str().unwrap(),
            files.join("debian.torrent").to_str().unwrap(),
        ],
    ));
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid torrent"), "{stderr}");
    assert!(stderr.contains("already present"), "{stderr}");

    let list = json(&mut roal(&data, &["torrents", "list", "--json"]));
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Ubuntu 24.04", "debian"]);
    assert_eq!(list[0]["active"], false);
    let table = stdout(&mut roal(&data, &["torrents", "ls"]));
    assert!(
        table.contains("NAME") && table.contains("debian"),
        "{table}"
    );

    // Pauses are kept in state.json for the next engine; a typo changes nothing.
    let (code, _) = failure(&mut roal(&data, &["torrents", "pause", "deb", "nothing"]));
    assert_eq!(code, 2);
    assert!(!data.join("state.json").exists());
    let paused = stdout(&mut roal(
        &data,
        &["torrents", "pause", "deb", "ubu", "DEB"],
    ));
    assert_eq!(paused, "Paused debian\nPaused Ubuntu 24.04\n");
    stdout(&mut roal(&data, &["torrents", "resume", "ubu"]));
    let list = json(&mut roal(&data, &["torrents", "list", "--json"]));
    assert_eq!(list[0]["paused"], false);
    assert_eq!(list[1]["paused"], true);
    let state: Value =
        serde_json::from_slice(&std::fs::read(data.join("state.json")).unwrap()).unwrap();
    assert_eq!(state["paused"], serde_json::json!([list[1]["infoHash"]]));
    assert!(stdout(&mut roal(&data, &["torrents", "ls"])).contains(" paused "));

    // Removal by unique name prefix; ambiguity and unknown names are usage errors.
    let (code, _) = failure(&mut roal(&data, &["torrents", "rm", "nothing-like-this"]));
    assert_eq!(code, 2);
    let removed = stdout(&mut roal(&data, &["torrents", "remove", "ubu"]));
    assert!(removed.contains("Removed Ubuntu 24.04"), "{removed}");
    assert!(!data.join("torrents/ubuntu.torrent").exists());
    assert!(!data.join("torrents/archived/ubuntu.torrent").exists());
    let hash = list[1]["infoHash"].as_str().unwrap().to_owned();
    stdout(&mut roal(&data, &["torrents", "remove", &hash]));
    assert_eq!(
        json(&mut roal(&data, &["torrents", "list", "--json"])),
        Value::Array(vec![])
    );
}

#[test]
fn clients_list_show_export() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    stdout(&mut roal(data, &["init"]));
    let list = json(&mut roal(data, &["clients", "list", "--json"]));
    let entries = list.as_array().unwrap();
    assert!(entries.len() >= 96);
    assert_eq!(entries.iter().filter(|e| e["current"] == true).count(), 1);
    assert!(entries.iter().all(|e| e["source"] == "bundled"));

    let show = stdout(&mut roal(data, &["clients", "show", "qbittorrent-5.0.0"]));
    assert!(show.contains("User-Agent  qBittorrent/5.0.0"), "{show}");
    let details = json(&mut roal(
        data,
        &["clients", "show", "qbittorrent-5.0.0.client", "--json"],
    ));
    assert_eq!(details["userAgent"], "qBittorrent/5.0.0");
    let (code, _) = failure(&mut roal(data, &["clients", "show", "nope"]));
    assert_eq!(code, 2);

    // An exported profile becomes a user profile overriding the bundled one.
    let exported = stdout(&mut roal(data, &["clients", "export", "qbittorrent-5.0.0"]));
    assert!(exported.contains("Exported 1 profile"), "{exported}");
    let list = json(&mut roal(data, &["clients", "list", "--json"]));
    let entry = list
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "qbittorrent-5.0.0.client")
        .unwrap()
        .clone();
    assert_eq!(entry["source"], "user");
    assert_eq!(entry["overridesBundled"], true);
    let again = roal(data, &["clients", "export", "qbittorrent-5.0.0"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&again.stderr).contains("--force"));
}

#[test]
fn management_commands_need_an_instance() {
    let dir = tempfile::tempdir().unwrap();
    for command in [
        &["status"][..],
        &["start"],
        &["stop"],
        &["status", "--json"],
        &["torrents", "log", "anything"],
    ] {
        let (code, stderr) = failure(&mut roal(dir.path(), command));
        assert_eq!(code, 3, "{command:?}");
        assert!(stderr.contains("no ROAL instance is running"), "{stderr}");
    }
    let (code, _) = failure(&mut roal(
        dir.path(),
        &["status", "--url", "http://127.0.0.1:9/"],
    ));
    assert_eq!(code, 2, "--url without a token");
    let (code, _) = failure(&mut roal(
        dir.path(),
        &["status", "--url", "http://127.0.0.1:9/", "--token", "x"],
    ));
    assert_eq!(code, 3, "unreachable remote");
}

/// The desktop app holds the data directory's lock but publishes no `instance.json`.
#[test]
fn desktop_owned_data_directory() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    stdout(&mut roal(data, &["init"]));
    let lock = roal_core::InstanceLock::try_acquire(&roal_core::DataDir::new(data)).unwrap();

    for command in [
        &["status"][..],
        &["start"],
        &["stop"],
        &["torrents", "log", "x"],
    ] {
        let (code, stderr) = failure(&mut roal(data, command));
        assert_eq!(code, 3, "{command:?}");
        assert!(stderr.contains("without a control endpoint"), "{stderr}");
        assert!(stderr.contains("desktop app"), "{stderr}");
    }
    let (code, stderr) = failure(&mut roal(data, &["run", "--no-control"]));
    assert_eq!(code, 4);
    assert!(stderr.contains("the desktop app"), "{stderr}");

    // File commands work on the directory, which that engine watches.
    let file = dir.path().join("in.torrent");
    std::fs::write(&file, torrent("desk", 1000)).unwrap();
    let output = roal(data, &["torrents", "add", file.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("picks the change up by itself"));
    assert!(data.join("torrents").join("in.torrent").is_file());
    let output = roal(data, &["config", "set", "max-upload-rate=300"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("applies the change live"));

    // That engine owns state.json: pauses go through its window.
    for command in ["pause", "resume"] {
        let (code, stderr) = failure(&mut roal(data, &["torrents", command, "desk"]));
        assert_eq!(code, 3, "{command}");
        assert!(stderr.contains("without a control endpoint"), "{stderr}");
        assert!(stderr.contains("desktop app's window"), "{stderr}");
    }
    assert!(!data.join("state.json").exists());
    drop(lock);
}

#[test]
fn stale_instance_file_is_ignored_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    stdout(&mut roal(data, &["init"]));
    std::fs::write(
        data.join("instance.json"),
        r#"{"pid":999999,"url":"http://127.0.0.1:9/","token":"x","startedAt":"2026-01-01T00:00:00Z","version":"0.0.0","webUi":false}"#,
    )
    .unwrap();
    let (code, _) = failure(&mut roal(data, &["status"]));
    assert_eq!(code, 3);
    assert!(!data.join("instance.json").exists(), "stale file removed");
    // Offline commands work despite it.
    std::fs::write(data.join("instance.json"), "garbage").unwrap();
    stdout(&mut roal(data, &["torrents", "list"]));
}

/// Regression: the CLI probed the URL of a stale instance.json with the token attached, handing
/// it to whatever program had taken the port since.
#[test]
fn stale_instance_urls_are_never_contacted() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    stdout(&mut roal(data, &["init"]));
    // Whoever listens on the port now.
    let squatter = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    squatter.set_nonblocking(true).unwrap();
    let port = squatter.local_addr().unwrap().port();
    let stale = format!(
        r#"{{"pid":999999,"url":"http://127.0.0.1:{port}/","token":"s3cret","startedAt":"2026-01-01T00:00:00Z","version":"0.0.0","webUi":false}}"#
    );
    for command in [&["status"][..], &["torrents", "list"], &["config", "show"]] {
        std::fs::write(data.join("instance.json"), &stale).unwrap();
        let _ = roal(data, command).output().unwrap();
        assert!(!data.join("instance.json").exists(), "{command:?}");
        assert!(
            squatter.accept().is_err(),
            "{command:?} connected to the stale instance's port"
        );
    }
}

#[test]
fn untrusted_names_are_escaped_on_output() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    stdout(&mut roal(&data, &["init"]));
    let file = dir.path().join("evil.torrent");
    std::fs::write(&file, torrent("evil\x1b]0;owned\x07\u{202e}name", 1000)).unwrap();
    let added = stdout(&mut roal(
        &data,
        &["torrents", "add", file.to_str().unwrap()],
    ));
    assert!(
        added.contains("evil\\u{1b}]0;owned\\u{7}\\u{202e}name"),
        "{added}"
    );
    let listed = stdout(&mut roal(&data, &["torrents", "list"]));
    assert!(
        !listed.contains('\x1b') && !listed.contains('\u{202e}'),
        "{listed:?}"
    );
    // The stored name is untouched.
    let json = json(&mut roal(&data, &["torrents", "list", "--json"]));
    assert_eq!(json[0]["name"], "evil\x1b]0;owned\x07\u{202e}name");
}

// ---------------------------------------------------------------------------------------------
// Live instance
// ---------------------------------------------------------------------------------------------

struct Instance {
    child: Child,
}

impl Instance {
    fn start(data: &Path, extra: &[&str]) -> Self {
        let log = std::fs::File::create(data.with_extension("log")).unwrap();
        let mut cmd = std::process::Command::new(assert_cmd::cargo::cargo_bin!("roal"));
        for var in [
            "ROAL_DATA_DIR",
            "ROAL_TOKEN",
            "ROAL_URL",
            "ROAL_LOG",
            "ROAL_TOKEN_FILE",
            "ROAL_ALLOWED_HOSTS",
            "ROAL_PEER_PORT",
        ] {
            cmd.env_remove(var);
        }
        let child = cmd
            .arg("--data-dir")
            .arg(data)
            .args(["--color", "never", "run"])
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        let instance = Self { child };
        let deadline = Instant::now() + Duration::from_secs(30);
        while !roal(data, &["status", "--json"])
            .output()
            .unwrap()
            .status
            .success()
        {
            assert!(
                Instant::now() < deadline,
                "the instance did not come up: {}",
                Self::log(data)
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        instance
    }

    fn log(data: &Path) -> String {
        std::fs::read_to_string(data.with_extension("log")).unwrap_or_default()
    }

    /// Graceful stop where the platform allows sending a signal from a test (SIGTERM on Unix),
    /// a hard kill elsewhere.
    fn stop(mut self, data: &Path) -> bool {
        #[cfg(unix)]
        {
            let status = std::process::Command::new("kill")
                .args(["-TERM", &self.child.id().to_string()])
                .status()
                .unwrap();
            assert!(status.success());
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    assert!(status.success(), "{}", Self::log(data));
                    return true;
                }
                assert!(
                    Instant::now() < deadline,
                    "no graceful exit: {}",
                    Self::log(data)
                );
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        #[cfg(not(unix))]
        {
            let _ = data;
            self.child.kill().unwrap();
            self.child.wait().unwrap();
            false
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Without `--token`, the token is generated once and kept in the data directory.
#[test]
fn generated_token_is_kept_across_runs() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let token_of_a_run = || {
        let instance = Instance::start(&data, &["--paused"]);
        let info: Value =
            serde_json::from_slice(&std::fs::read(data.join("instance.json")).unwrap()).unwrap();
        instance.stop(&data);
        info["token"].as_str().unwrap().to_owned()
    };

    let first = token_of_a_run();
    assert_eq!(first.len(), 64);
    let stored = std::fs::read_to_string(data.join("token")).unwrap();
    assert_eq!(stored.trim(), first);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(data.join("token"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(token_of_a_run(), first);

    // An unusable file is replaced by a new token.
    std::fs::write(data.join("token"), "not a token\n").unwrap();
    let replaced = token_of_a_run();
    assert_eq!(replaced.len(), 64);
    assert_ne!(replaced, first);
}

#[test]
fn live_instance_is_managed_through_its_control_endpoint() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let instance = Instance::start(&data, &["--paused"]);

    // instance.json describes the control endpoint.
    let info: Value =
        serde_json::from_slice(&std::fs::read(data.join("instance.json")).unwrap()).unwrap();
    assert_eq!(info["pid"], instance.child.id());
    assert_eq!(info["webUi"], false);
    assert!(
        info["url"]
            .as_str()
            .unwrap()
            .starts_with("http://127.0.0.1:")
    );
    assert_eq!(info["token"].as_str().unwrap().len(), 64);

    // A second instance on the same data directory is refused.
    let (code, stderr) = failure(&mut roal(&data, &["run"]));
    assert_eq!(code, 4);
    assert!(stderr.contains("already running"), "{stderr}");

    let status = json(&mut roal(&data, &["status", "--json"]));
    assert_eq!(status["seeding"], false);
    let human = stdout(&mut roal(&data, &["status"]));
    assert!(human.contains("stopped"), "{human}");

    // No torrent: starting the session contacts no tracker.
    assert!(stdout(&mut roal(&data, &["start"])).contains("Seeding started"));
    assert_eq!(
        json(&mut roal(&data, &["status", "--json"]))["seeding"],
        true
    );
    assert!(stdout(&mut roal(&data, &["stop"])).contains("Seeding stopped"));
    assert_eq!(
        json(&mut roal(&data, &["status", "--json"]))["seeding"],
        false
    );

    // Configuration and torrents go through the instance (applied live).
    stdout(&mut roal(&data, &["config", "set", "simultaneousSeed=4"]));
    assert_eq!(
        json(&mut roal(&data, &["status", "--json"]))["config"]["simultaneousSeed"],
        4
    );
    let (code, _) = failure(&mut roal(
        &data,
        &["config", "set", "maxUploadRate=1", "minUploadRate=2"],
    ));
    assert_eq!(code, 2);
    let file = dir.path().join("live.torrent");
    std::fs::write(&file, torrent("live", 1000)).unwrap();
    stdout(&mut roal(
        &data,
        &["torrents", "add", file.to_str().unwrap()],
    ));
    let status = json(&mut roal(&data, &["status", "--json"]));
    assert_eq!(status["torrents"][0]["name"], "live");
    let (code, _) = failure(&mut roal(
        &data,
        &["torrents", "add", file.to_str().unwrap()],
    ));
    assert_eq!(code, 2, "duplicate");
    let paused = stdout(&mut roal(&data, &["torrents", "pause", "live"]));
    assert_eq!(paused, "Paused live\n");
    // Idempotent.
    stdout(&mut roal(&data, &["torrents", "pause", "live"]));
    let status = json(&mut roal(&data, &["status", "--json"]));
    assert_eq!(status["torrents"][0]["paused"], true);
    assert!(stdout(&mut roal(&data, &["status"])).contains(" paused "));
    stdout(&mut roal(&data, &["torrents", "resume", "live"]));
    assert_eq!(
        json(&mut roal(&data, &["torrents", "list", "--json"]))[0]["paused"],
        false
    );
    // Never seeded: nothing announced yet.
    assert_eq!(
        stdout(&mut roal(&data, &["torrents", "log", "live"])),
        "No announces yet.\n"
    );
    assert_eq!(
        json(&mut roal(&data, &["torrents", "log", "live", "--json"])),
        Value::Array(vec![])
    );
    let (code, _) = failure(&mut roal(&data, &["torrents", "log", "nothing-like-this"]));
    assert_eq!(code, 2);
    stdout(&mut roal(&data, &["torrents", "rm", "live"]));
    assert_eq!(
        json(&mut roal(&data, &["torrents", "list", "--json"])),
        Value::Array(vec![])
    );

    // Remote control with an explicit URL and token.
    let url = info["url"].as_str().unwrap();
    let token = info["token"].as_str().unwrap();
    let remote = json(&mut roal(
        dir.path(),
        &["status", "--json", "--url", url, "--token", token],
    ));
    assert_eq!(remote["seeding"], false);
    let token_file = dir.path().join("token");
    std::fs::write(&token_file, format!("{token}\n")).unwrap();
    let remote = json(&mut roal(
        dir.path(),
        &[
            "status",
            "--json",
            "--url",
            url,
            "--token-file",
            token_file.to_str().unwrap(),
        ],
    ));
    assert_eq!(remote["seeding"], false);
    let (code, stderr) = failure(&mut roal(
        dir.path(),
        &["status", "--url", url, "--token", "wrong"],
    ));
    assert_eq!(code, 1);
    assert!(stderr.contains("token"), "{stderr}");

    let graceful = instance.stop(&data);
    if graceful {
        assert!(
            !data.join("instance.json").exists(),
            "instance.json removed on exit"
        );
    } else {
        // Killed: the file is stale and is detected as such.
        let (code, _) = failure(&mut roal(&data, &["status"]));
        assert_eq!(code, 3);
        assert!(!data.join("instance.json").exists());
    }
    // The data directory can be used again right away (here with an explicit peer port).
    let peer_port = std::net::TcpListener::bind("0.0.0.0:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
        .to_string();
    let instance = Instance::start(&data, &["--paused", "--peer-port", &peer_port]);
    let log = Instance::log(&data);
    assert!(log.contains(&format!("port={peer_port}")), "{log}");
    instance.stop(&data);
}

#[test]
fn completions_are_generated() {
    let dir = tempfile::tempdir().unwrap();
    let script = stdout(&mut roal(dir.path(), &["completions", "bash"]));
    assert!(script.contains("roal"), "{script}");
}
