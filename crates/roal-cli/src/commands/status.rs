use std::io::IsTerminal as _;
use std::time::Duration;

use futures_util::StreamExt as _;
use hyper::StatusCode;
use roal_core::Escaped;
use roal_core::Timestamp;
use roal_core::model::{Event, Snapshot, Torrent};
use serde::Deserialize;
use tokio_tungstenite::tungstenite::Message;

use crate::cli::StatusArgs;
use crate::client::ClientError;
use crate::context::Ctx;
use crate::error::Failure;
use crate::output::{self, Align, Cell, Painter, Table, style};

pub(crate) async fn run(ctx: &Ctx, args: StatusArgs) -> anyhow::Result<()> {
    let client = ctx.require_instance(&args.connect).await?;
    if !args.watch {
        let snapshot: Snapshot = client.get("/state").await?;
        return if args.json {
            output::print_json(&snapshot)
        } else {
            output::print(&render(
                &snapshot,
                ctx.out,
                Timestamp::now(),
                output::terminal_width(),
            ))
            .map_err(Into::into)
        };
    }

    let mut socket = client.events().await?;
    let interactive = !args.json && std::io::stdout().is_terminal();
    let mut state: Option<Snapshot> = None;
    let mut dirty = false;
    let mut notices: Vec<String> = Vec::new();
    let mut redraw = tokio::time::interval(Duration::from_millis(250));
    let terminate = crate::signals::terminate();
    tokio::pin!(terminate);
    loop {
        tokio::select! {
            () = &mut terminate => return Ok(()),
            _ = redraw.tick(), if dirty && interactive => {
                dirty = false;
                if let Some(snapshot) = &state {
                    let mut screen = String::from("\x1b[H\x1b[2J");
                    screen.push_str(&render(snapshot, ctx.out, Timestamp::now(), output::terminal_width()));
                    for notice in &notices {
                        screen.push_str(notice);
                        screen.push('\n');
                    }
                    output::print(&screen)?;
                }
            }
            message = socket.next() => {
                let text = match message {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(frame))) => {
                        // As the HTTP API answers, so that the exit status and hint are the same.
                        let status = match frame.map(|f| u16::from(f.code)) {
                            Some(roal_server::CLOSE_UNAUTHORIZED) => StatusCode::UNAUTHORIZED,
                            Some(roal_server::CLOSE_THROTTLED) => StatusCode::TOO_MANY_REQUESTS,
                            _ => return Err(Failure::not_running("the instance closed the event stream").into()),
                        };
                        return Err(ClientError::Api { status, message: "the instance rejected the token".to_owned() }.into());
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(error)) => {
                        return Err(Failure::not_running(format!("event stream interrupted: {error}")).into());
                    }
                    None => return Err(Failure::not_running("the instance closed the event stream").into()),
                };
                if args.json {
                    output::println(text.as_str())?;
                    continue;
                }
                match serde_json::from_str::<Frame>(text.as_str()) {
                    Ok(Frame::Snapshot { snapshot }) => {
                        if !interactive {
                            output::println(&summary_line(&snapshot))?;
                        }
                        state = Some(*snapshot);
                    }
                    Ok(Frame::Event(event)) => {
                        let Some(snapshot) = state.as_mut() else { continue };
                        if let Event::Notice { level, message } = &event {
                            let line = format!("{} {level:?}: {}", time_of_day(Timestamp::now()), Escaped(message));
                            if interactive {
                                notices.push(line);
                                if notices.len() > 5 {
                                    notices.remove(0);
                                }
                            } else {
                                output::println(&line)?;
                            }
                        }
                        let summary = matches!(
                            event,
                            Event::Stats { .. } | Event::SeedingStarted { .. } | Event::SeedingStopped
                        );
                        apply(snapshot, event);
                        if !interactive && summary {
                            output::println(&summary_line(snapshot))?;
                        }
                    }
                    Err(error) => tracing::debug!(%error, "unknown event frame ignored"),
                }
                dirty = true;
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Frame {
    Snapshot {
        // Present only in snapshot frames.
        snapshot: Box<Snapshot>,
    },
    Event(Event),
}

/// Mirrors the web UI.
fn apply(snapshot: &mut Snapshot, event: Event) {
    match event {
        Event::SeedingStarted { client } => {
            snapshot.seeding = true;
            snapshot.client = Some(client);
            // A new session applies pending client / proxy changes.
            snapshot.restart_required = false;
        }
        Event::SeedingStopped => {
            snapshot.seeding = false;
            snapshot.client = None;
            snapshot.restart_required = false;
            snapshot.global_speed = roal_core::BytesPerSecond::ZERO;
            for torrent in &mut snapshot.torrents {
                torrent.active = false;
                torrent.speed = roal_core::BytesPerSecond::ZERO;
                torrent.next_announce_at = None;
            }
        }
        Event::ConfigChanged {
            config,
            restart_required,
        } => {
            snapshot.config = config;
            snapshot.restart_required = restart_required;
        }
        Event::ClientsChanged { available_clients } => {
            snapshot.available_clients = available_clients;
        }
        Event::TorrentAdded { torrent } | Event::TorrentUpdated { torrent } => {
            if let Some(existing) = snapshot
                .torrents
                .iter_mut()
                .find(|t| t.info_hash == torrent.info_hash)
            {
                *existing = torrent;
            } else {
                snapshot.torrents.push(torrent);
                snapshot.torrents.sort_by(|a, b| a.name.cmp(&b.name));
            }
        }
        Event::TorrentRemoved { info_hash, .. } => {
            snapshot.torrents.retain(|t| t.info_hash != info_hash);
        }
        Event::Stats {
            global_speed,
            total_uploaded,
            torrents,
        } => {
            snapshot.global_speed = global_speed;
            snapshot.total_uploaded = total_uploaded;
            for torrent in &mut snapshot.torrents {
                match torrents.iter().find(|s| s.info_hash == torrent.info_hash) {
                    Some(stats) => {
                        torrent.speed = stats.speed;
                        torrent.uploaded = stats.uploaded;
                    }
                    None => torrent.speed = roal_core::BytesPerSecond::ZERO,
                }
            }
        }
        Event::Notice { .. } => {}
    }
}

fn time_of_day(now: Timestamp) -> String {
    let seconds = now.unix_seconds().rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}Z",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn summary_line(snapshot: &Snapshot) -> String {
    let active = snapshot.torrents.iter().filter(|t| t.active).count();
    format!(
        "{} {} · {} · {} uploaded · {active}/{} torrents active",
        time_of_day(Timestamp::now()),
        if snapshot.seeding {
            "seeding"
        } else {
            "stopped"
        },
        speed_summary(snapshot),
        output::bytes(snapshot.total_uploaded),
        snapshot.torrents.len(),
    )
}

/// Torrents without leechers get none of the global budget, so the two differ.
fn speed_summary(snapshot: &Snapshot) -> String {
    let uploading: u64 = snapshot
        .torrents
        .iter()
        .filter(|t| t.active)
        .map(|t| t.speed.get())
        .sum();
    if snapshot.seeding {
        format!(
            "{} (global budget {})",
            output::speed(uploading),
            output::speed(snapshot.global_speed.get())
        )
    } else {
        output::speed(0)
    }
}

pub(crate) fn render(
    snapshot: &Snapshot,
    painter: Painter,
    now: Timestamp,
    width: Option<usize>,
) -> String {
    let paint = |text: &str, s| painter.paint(text, s);
    let config = &snapshot.config;
    let state = if snapshot.seeding {
        paint("seeding", style::GOOD.bold())
    } else {
        paint("stopped", style::WARN.bold())
    };
    let client = match &snapshot.client {
        Some(client) => format!(
            "{} ({})",
            Escaped(&client.file),
            Escaped(&client.user_agent)
        ),
        None => format!(
            "{} {}",
            Escaped(&config.client),
            paint("(not running)", style::DIM)
        ),
    };
    let ratio = if config.upload_ratio_target < 0.0 {
        "no ratio target".to_owned()
    } else {
        format!("ratio target {}", config.upload_ratio_target)
    };
    let mut lines = vec![
        format!(
            "{} {}  {state}",
            paint("ROAL", style::ACCENT.bold()),
            paint(&snapshot.version, style::DIM)
        ),
        format!("  Client    {client}"),
        format!(
            "  Speed     {}   uploaded this session: {}",
            speed_summary(snapshot),
            output::bytes(snapshot.total_uploaded)
        ),
        format!(
            "  Config    {}-{} kB/s · {} at a time · {ratio}",
            config.min_upload_rate, config.max_upload_rate, config.simultaneous_seed
        ),
    ];
    if snapshot.restart_required {
        lines.push(format!(
            "  {}",
            paint(
                "A new client or proxy is configured: stop and start seeding to apply it.",
                style::WARN
            )
        ));
    }
    lines.push(String::new());
    if snapshot.torrents.is_empty() {
        lines.push(paint(
            "No torrents. Add some with `roal torrents add <FILE>`.\n",
            style::DIM,
        ));
    } else {
        lines.push(torrent_table(&snapshot.torrents, painter, now, width));
    }
    lines.join("\n")
}

pub(crate) fn torrent_table(
    torrents: &[Torrent],
    painter: Painter,
    now: Timestamp,
    width: Option<usize>,
) -> String {
    let mut table = Table::new(&[
        ("NAME", Align::Left),
        ("SIZE", Align::Right),
        ("STATE", Align::Left),
        ("SPEED", Align::Right),
        ("UPLOADED", Align::Right),
        ("PEERS", Align::Right),
        ("NEXT", Align::Left),
        ("HASH", Align::Left),
    ])
    .flexible(0);
    for torrent in torrents {
        let (state, state_style) = match &torrent.last_announce {
            _ if torrent.paused => ("paused".to_owned(), style::DIM),
            _ if torrent.consecutive_failures > 0 => (
                format!("failing ({})", torrent.consecutive_failures),
                style::BAD,
            ),
            Some(last) if !last.ok => ("error".to_owned(), style::BAD),
            _ if torrent.active => ("active".to_owned(), style::GOOD),
            _ => ("idle".to_owned(), style::DIM),
        };
        let peers = match (torrent.seeders, torrent.leechers) {
            (Some(s), Some(l)) => format!("{s}/{l}"),
            _ => "-".to_owned(),
        };
        let next = torrent
            .next_announce_at
            .map_or_else(|| "-".to_owned(), |at| output::relative(at, now));
        let hash = torrent.info_hash.to_string();
        table.push(vec![
            Cell::new(Escaped(&torrent.name).to_string()),
            Cell::new(output::bytes(torrent.size)),
            Cell::styled(state, state_style),
            Cell::new(if torrent.active {
                output::speed(torrent.speed.get())
            } else {
                "-".to_owned()
            }),
            Cell::new(output::bytes(torrent.uploaded)),
            Cell::new(peers),
            Cell::new(next),
            Cell::styled(hash[..10].to_owned(), style::DIM),
        ]);
    }
    table.render(painter, width)
}

#[cfg(test)]
mod tests {
    use super::*;
    use roal_core::Config;
    use roal_core::model::{ClientInfo, TorrentStats};
    use roal_core::{BytesPerSecond, InfoHash};

    fn torrent(name: &str, byte: u8) -> Torrent {
        Torrent {
            info_hash: InfoHash::new([byte; 20]),
            name: name.into(),
            size: 1024,
            active: false,
            paused: false,
            speed: BytesPerSecond::ZERO,
            uploaded: 0,
            seeders: None,
            leechers: None,
            tracker: None,
            interval: None,
            last_announce: None,
            next_announce_at: None,
            consecutive_failures: 0,
        }
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            version: "0.1.0".into(),
            seeding: false,
            restart_required: false,
            client: None,
            config: Config::default_with_client("qbittorrent-5.0.0.client"),
            available_clients: vec![],
            global_speed: BytesPerSecond::ZERO,
            total_uploaded: 0,
            torrents: vec![torrent("b", 2)],
        }
    }

    #[test]
    fn events_update_the_snapshot() {
        let mut s = snapshot();
        s.restart_required = true;
        apply(
            &mut s,
            Event::SeedingStarted {
                client: ClientInfo {
                    file: "x.client".into(),
                    user_agent: "X/1".into(),
                },
            },
        );
        assert!(s.seeding && !s.restart_required);
        let mut a = torrent("a", 1);
        a.active = true;
        apply(&mut s, Event::TorrentAdded { torrent: a });
        assert_eq!(
            s.torrents
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        apply(
            &mut s,
            Event::Stats {
                global_speed: BytesPerSecond(100),
                total_uploaded: 5,
                torrents: vec![TorrentStats {
                    info_hash: InfoHash::new([1; 20]),
                    speed: BytesPerSecond(100),
                    uploaded: 5,
                }],
            },
        );
        assert_eq!(s.torrents[0].speed.get(), 100);
        apply(
            &mut s,
            Event::TorrentRemoved {
                info_hash: InfoHash::new([1; 20]),
                name: "a".into(),
                reason: roal_core::model::RemovalReason::Deleted,
            },
        );
        assert_eq!(s.torrents.len(), 1);
        s.restart_required = true;
        apply(&mut s, Event::SeedingStopped);
        assert!(!s.seeding && s.client.is_none() && !s.restart_required);
    }

    #[test]
    fn speed_shows_what_is_uploaded_and_the_budget() {
        let mut s = snapshot();
        assert_eq!(speed_summary(&s), "0 B/s");
        s.seeding = true;
        s.global_speed = BytesPerSecond(150_000);
        let mut busy = torrent("a", 1);
        busy.active = true;
        busy.speed = BytesPerSecond(120_000);
        let mut starved = torrent("c", 3);
        starved.active = true;
        s.torrents.extend([busy, starved]);
        assert_eq!(speed_summary(&s), "120 kB/s (global budget 150 kB/s)");
        assert!(
            summary_line(&s).contains(" seeding · 120 kB/s (global budget 150 kB/s) · "),
            "{}",
            summary_line(&s)
        );
    }

    #[test]
    fn frames_are_told_apart() {
        let snapshot_frame = serde_json::json!({ "type": "snapshot", "snapshot": snapshot() });
        assert!(matches!(
            serde_json::from_value::<Frame>(snapshot_frame).unwrap(),
            Frame::Snapshot { .. }
        ));
        let event = serde_json::json!({ "type": "seedingStopped" });
        assert!(matches!(
            serde_json::from_value::<Frame>(event).unwrap(),
            Frame::Event(Event::SeedingStopped)
        ));
    }

    #[test]
    fn renders_a_readable_status() {
        let text = render(
            &snapshot(),
            Painter::stdout(crate::cli::ColorMode::Never),
            Timestamp::now(),
            Some(80),
        );
        assert!(text.contains("stopped"), "{text}");
        assert!(text.contains("qbittorrent-5.0.0.client"), "{text}");
        assert!(text.contains("NAME"), "{text}");
        let mut held = torrent("held", 3);
        held.paused = true;
        let table = torrent_table(
            &[held],
            Painter::stdout(crate::cli::ColorMode::Never),
            Timestamp::now(),
            Some(120),
        );
        assert!(table.contains(" paused "), "{table}");
        assert_eq!(time_of_day(Timestamp::from_unix_seconds(3661)), "01:01:01Z");
    }
}
