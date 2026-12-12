//! `roal torrents list|add|remove|pause|resume`: through the running instance, or on the data
//! directory; `roal torrents log`: through the running instance.

use std::io::IsTerminal as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use roal_core::metainfo::MAX_TORRENT_FILE_SIZE;
use roal_core::model::{AnnounceEvent, AnnounceOutcome, AnnounceRecord, Torrent};
use roal_core::text::escape;
use roal_core::{DataDir, InfoHash, Metainfo, Timestamp};

use crate::cli::TorrentsCommand;
use crate::client::ApiClient;
use crate::context::Ctx;
use crate::error::Failure;
use crate::output::{self, Align, Cell, Painter, Table, style};

pub(crate) async fn run(ctx: &Ctx, command: TorrentsCommand) -> anyhow::Result<()> {
    match command {
        TorrentsCommand::List { json, connect } => {
            let instance = ctx.instance(&connect).await?;
            let torrents = list(ctx, instance.as_ref()).await?;
            if json {
                return output::print_json(&torrents);
            }
            if instance.is_none() && std::io::stdout().is_terminal() {
                output::eprintln(&ctx.err.paint(
                    "No running instance: listing the torrents directory.",
                    style::DIM,
                ));
            }
            if torrents.is_empty() {
                output::println("No torrents.")?;
                return Ok(());
            }
            let table = super::status::torrent_table(
                &torrents,
                ctx.out,
                Timestamp::now(),
                output::terminal_width(),
            );
            output::print(&table)?;
            Ok(())
        }
        TorrentsCommand::Add { files, connect } => {
            let instance = ctx.instance(&connect).await?;
            if instance.is_none() {
                ctx.data_dir.ensure()?;
            }
            add(ctx, instance.as_ref(), &files).await?;
            note_live_engine(ctx, instance.as_ref());
            Ok(())
        }
        TorrentsCommand::Remove { torrents, connect } => {
            let instance = ctx.instance(&connect).await?;
            remove(ctx, instance.as_ref(), &torrents).await?;
            note_live_engine(ctx, instance.as_ref());
            Ok(())
        }
        TorrentsCommand::Pause { torrents, connect } => {
            let instance = ctx.instance(&connect).await?;
            set_paused(ctx, instance.as_ref(), &torrents, true).await
        }
        TorrentsCommand::Resume { torrents, connect } => {
            let instance = ctx.instance(&connect).await?;
            set_paused(ctx, instance.as_ref(), &torrents, false).await
        }
        TorrentsCommand::Log {
            torrent,
            json,
            connect,
        } => {
            let client = ctx.require_instance(&connect).await?;
            show_log(ctx, &client, &torrent, json).await
        }
    }
}

/// Prints the announce log of a torrent (newest first).
async fn show_log(ctx: &Ctx, client: &ApiClient, target: &str, json: bool) -> anyhow::Result<()> {
    let torrents: Vec<Torrent> = client.get("/torrents").await?;
    let torrent = resolve(&torrents, target)?;
    let log: Vec<AnnounceRecord> = client
        .get(&format!("/torrents/{}/announces", torrent.info_hash))
        .await?;
    if json {
        return output::print_json(&log);
    }
    if log.is_empty() {
        output::println("No announces yet.")?;
        return Ok(());
    }
    output::print(&announce_table(&log, ctx.out, output::terminal_width()))?;
    Ok(())
}

/// The announce log of a torrent, in the order given.
fn announce_table(log: &[AnnounceRecord], painter: Painter, width: Option<usize>) -> String {
    let mut table = Table::new(&[
        ("TIME", Align::Left),
        ("EVENT", Align::Left),
        ("TRACKER", Align::Left),
        ("RESULT", Align::Left),
        ("UPLOADED", Align::Right),
        ("DURATION", Align::Right),
    ])
    .flexible(3);
    for record in log {
        let event = match record.event {
            AnnounceEvent::Started => "started",
            AnnounceEvent::None => "regular",
            AnnounceEvent::Stopped => "stopped",
            AnnounceEvent::Completed => "completed",
        };
        let result = match &record.outcome {
            AnnounceOutcome::Success {
                interval,
                seeders,
                leechers,
            } => Cell::new(format!(
                "{seeders} seeders, {leechers} leechers, every {}",
                output::duration(u64::from(*interval))
            )),
            AnnounceOutcome::Failure { error } => {
                Cell::styled(escape(error).into_owned(), style::BAD)
            }
        };
        table.push(vec![
            Cell::new(record.at.to_string()),
            Cell::new(event),
            Cell::new(escape(&record.tracker).into_owned()),
            result,
            Cell::new(output::bytes(record.uploaded)),
            Cell::new(format!("{} ms", record.duration_ms)),
        ]);
    }
    table.render(painter, width)
}

/// After an offline change: tells that the engine running without control endpoint (the
/// desktop app) picks it up by itself, by watching the torrents directory.
fn note_live_engine(ctx: &Ctx, instance: Option<&ApiClient>) {
    if instance.is_none() && ctx.engine_without_control() {
        output::eprintln(&ctx.err.paint(
            "ROAL (the desktop app?) is running on this data directory: it picks the change up by itself.",
            style::DIM,
        ));
    }
}

/// The torrents: from the instance, or parsed from the torrents directory, with the pauses of
/// `state.json` (invalid files are reported on stderr).
async fn list(ctx: &Ctx, instance: Option<&ApiClient>) -> anyhow::Result<Vec<Torrent>> {
    if let Some(client) = instance {
        return Ok(client.get("/torrents").await?);
    }
    let paused = ctx.data_dir.paused_torrents();
    let mut torrents = Vec::new();
    for local in ctx.data_dir.list_torrents()? {
        match local.metainfo {
            Ok(metainfo) => {
                if !torrents
                    .iter()
                    .any(|t: &Torrent| t.info_hash == metainfo.info_hash())
                {
                    let mut torrent = Torrent::from_metainfo(&metainfo);
                    torrent.paused = paused.contains(&torrent.info_hash);
                    torrents.push(torrent);
                }
            }
            Err(error) => tracing::warn!(
                "{}: invalid torrent ({error})",
                escape(&local.path.display().to_string())
            ),
        }
    }
    torrents.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(torrents)
}

async fn add(ctx: &Ctx, instance: Option<&ApiClient>, files: &[PathBuf]) -> anyhow::Result<()> {
    let mut failed = 0;
    for path in files {
        match add_one(ctx, instance, path).await {
            Ok(torrent) => output::println(&format!(
                "Added {} ({}, {})",
                ctx.out.paint(&escape(&torrent.name), style::BOLD),
                output::bytes(torrent.size),
                torrent.info_hash
            ))?,
            Err(error) => {
                failed += 1;
                crate::error::report(&error.context(path.display().to_string()), ctx.err);
            }
        }
    }
    match failed {
        0 => Ok(()),
        n => {
            Err(Failure::usage(format!("{n} of {} file(s) could not be added", files.len())).into())
        }
    }
}

async fn add_one(ctx: &Ctx, instance: Option<&ApiClient>, path: &Path) -> anyhow::Result<Torrent> {
    let size = std::fs::metadata(path)
        .context("cannot read the file")?
        .len();
    if size > MAX_TORRENT_FILE_SIZE as u64 {
        return Err(Failure::usage(format!(
            "the file is larger than {MAX_TORRENT_FILE_SIZE} bytes"
        ))
        .into());
    }
    let bytes = std::fs::read(path).context("cannot read the file")?;
    let metainfo = Metainfo::from_bytes(&bytes).map_err(roal_core::Error::from)?;
    let file_name = path.file_name().map_or_else(
        || "upload.torrent".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    if let Some(client) = instance {
        let mut added: Vec<Torrent> = client.upload("/torrents", &file_name, &bytes).await?;
        return added
            .pop()
            .ok_or_else(|| anyhow::anyhow!("the instance did not return the added torrent"));
    }
    let existing = ctx.data_dir.list_torrents()?;
    if let Some(duplicate) = existing.iter().find(|local| {
        local
            .metainfo
            .as_ref()
            .is_ok_and(|m| m.info_hash() == metainfo.info_hash())
    }) {
        return Err(roal_core::Error::Conflict(format!(
            "torrent {} is already present ({})",
            metainfo.info_hash(),
            duplicate.path.display()
        ))
        .into());
    }
    // Complete files only: an engine without control endpoint (the desktop app) may be watching.
    ctx.data_dir
        .add_torrent_file(&file_name, &metainfo, &bytes)?;
    Ok(Torrent::from_metainfo(&metainfo))
}

async fn remove(ctx: &Ctx, instance: Option<&ApiClient>, targets: &[String]) -> anyhow::Result<()> {
    let torrents = list(ctx, instance).await?;
    for torrent in resolve_all(&torrents, targets)? {
        if let Some(client) = instance {
            let path = format!("/torrents/{}", torrent.info_hash);
            client.delete(&path).await?;
        } else {
            delete_offline(&ctx.data_dir, torrent)?;
        }
        output::println(&format!(
            "Removed {}",
            ctx.out.paint(&escape(&torrent.name), style::BOLD)
        ))?;
    }
    Ok(())
}

/// Pauses or resumes torrents: through the instance, or in `state.json` for the next engine to
/// start. An engine without control endpoint (the desktop app) reads that file only when it
/// starts and rewrites it: its torrents are paused from its window, never behind its back.
async fn set_paused(
    ctx: &Ctx,
    instance: Option<&ApiClient>,
    targets: &[String],
    paused: bool,
) -> anyhow::Result<()> {
    let action = if paused { "pause" } else { "resume" };
    if instance.is_none() && ctx.engine_without_control() {
        return Err(Failure::not_running(format!(
            "ROAL is running on {} without a control endpoint (the desktop app, or `roal run --no-control`)",
            ctx.data_dir.root().display()
        ))
        .hint(format!(
            "{action} them from the desktop app's window (right-click a torrent), or once that engine has stopped"
        ))
        .into());
    }
    let torrents = list(ctx, instance).await?;
    let chosen = resolve_all(&torrents, targets)?;
    if let Some(client) = instance {
        for torrent in &chosen {
            client
                .post(&format!("/torrents/{}/{action}", torrent.info_hash))
                .await?;
        }
    } else {
        let hashes: Vec<InfoHash> = chosen.iter().map(|t| t.info_hash).collect();
        ctx.data_dir.set_paused(&hashes, paused)?;
    }
    let done = if paused { "Paused" } else { "Resumed" };
    for torrent in chosen {
        output::println(&format!(
            "{done} {}",
            ctx.out.paint(&escape(&torrent.name), style::BOLD)
        ))?;
    }
    Ok(())
}

/// Resolves every target (see [`resolve`]) before anything is done, so that a typo never leaves
/// a command half-done; a torrent named twice is listed once.
fn resolve_all<'a>(
    torrents: &'a [Torrent],
    targets: &[String],
) -> anyhow::Result<Vec<&'a Torrent>> {
    let mut chosen: Vec<&Torrent> = Vec::new();
    for target in targets {
        let torrent = resolve(torrents, target)?;
        if !chosen.iter().any(|t| t.info_hash == torrent.info_hash) {
            chosen.push(torrent);
        }
    }
    Ok(chosen)
}

/// Finds the torrent designated by a full info hash, or a unique prefix of an info hash or name
/// (case-insensitive).
fn resolve<'a>(torrents: &'a [Torrent], target: &str) -> anyhow::Result<&'a Torrent> {
    let needle = target.to_lowercase();
    if let Some(exact) = torrents.iter().find(|t| t.info_hash.to_string() == needle) {
        return Ok(exact);
    }
    let by_hash = |t: &&Torrent| {
        needle.len() >= 4
            && needle.bytes().all(|b| b.is_ascii_hexdigit())
            && t.info_hash.to_string().starts_with(&needle)
    };
    let by_name = |t: &&Torrent| t.name.to_lowercase().starts_with(&needle);
    let exact_name: Vec<&Torrent> = torrents
        .iter()
        .filter(|t| t.name.to_lowercase() == needle)
        .collect();
    let candidates: Vec<&Torrent> = if exact_name.len() == 1 {
        exact_name
    } else {
        torrents
            .iter()
            .filter(|t| by_hash(t) || by_name(t))
            .collect()
    };
    match candidates.as_slice() {
        [one] => Ok(one),
        [] => Err(Failure::usage(format!("no torrent matches `{target}`"))
            .hint("see `roal torrents list`")
            .into()),
        many => {
            let names: Vec<String> = many
                .iter()
                .map(|t| format!("{} ({})", escape(&t.name), &t.info_hash.to_string()[..10]))
                .collect();
            Err(Failure::usage(format!(
                "`{target}` matches {} torrents: {}",
                many.len(),
                names.join(", ")
            ))
            .hint("give more of the name, or the info hash")
            .into())
        }
    }
}

/// Deletes the file(s) of a torrent (no instance running).
fn delete_offline(data: &DataDir, torrent: &Torrent) -> anyhow::Result<()> {
    let mut deleted = false;
    for local in data.list_torrents()? {
        let matches = local
            .metainfo
            .as_ref()
            .is_ok_and(|m| m.info_hash() == torrent.info_hash);
        if !matches {
            continue;
        }
        std::fs::remove_file(&local.path)
            .with_context(|| format!("cannot delete {}", local.path.display()))?;
        deleted = true;
    }
    if deleted {
        Ok(())
    } else {
        Err(roal_core::Error::NotFound(format!("torrent {}", torrent.info_hash)).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn torrent(name: &str, byte: u8) -> Torrent {
        let mut meta = Torrent::from_metainfo(
            &Metainfo::from_bytes(
                b"d4:infod6:lengthi1e4:name1:x12:piece lengthi1e6:pieces20:aaaaaaaaaaaaaaaaaaaaee",
            )
            .unwrap(),
        );
        meta.name = name.into();
        meta.info_hash = InfoHash::new([byte; 20]);
        meta
    }

    #[test]
    fn resolves_hashes_and_unique_prefixes() {
        let torrents = [
            torrent("Ubuntu 24.04", 0xab),
            torrent("Ubuntu 22.04", 0xcd),
            torrent("debian", 0xef),
        ];
        assert_eq!(resolve(&torrents, "deb").unwrap().name, "debian");
        assert_eq!(
            resolve(&torrents, "ubuntu 24").unwrap().name,
            "Ubuntu 24.04"
        );
        assert_eq!(
            resolve(&torrents, &"cd".repeat(20)).unwrap().name,
            "Ubuntu 22.04"
        );
        assert_eq!(resolve(&torrents, "ABAB").unwrap().name, "Ubuntu 24.04");
        let ambiguous = resolve(&torrents, "ubuntu").unwrap_err().to_string();
        assert!(ambiguous.contains("matches 2 torrents"), "{ambiguous}");
        assert!(resolve(&torrents, "fedora").is_err());
    }

    #[test]
    fn renders_the_announce_log() {
        let record = |event, outcome| AnnounceRecord {
            at: Timestamp::from_unix_seconds(1_765_548_000),
            event,
            tracker: "https://t.example:8443".into(),
            uploaded: 1_572_864,
            duration_ms: 84,
            outcome,
        };
        let log = [
            record(
                AnnounceEvent::None,
                AnnounceOutcome::Failure {
                    error: "tracker error: unregistered\x1b[2J".into(),
                },
            ),
            record(
                AnnounceEvent::Started,
                AnnounceOutcome::Success {
                    interval: 1800,
                    seeders: 11,
                    leechers: 4,
                },
            ),
        ];
        let text = announce_table(
            &log,
            Painter::stdout(crate::cli::ColorMode::Never),
            Some(200),
        );
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("TIME"), "{text}");
        assert!(lines[1].contains(" regular "), "{text}");
        assert!(lines[1].contains("unregistered\\u{1b}[2J"), "{text}");
        assert!(lines[2].contains(" started "), "{text}");
        assert!(
            lines[2].contains("11 seeders, 4 leechers, every 30m 0s"),
            "{text}"
        );
        for line in &lines[1..] {
            assert!(line.starts_with("2025-12-12T14:00:00Z"), "{text}");
            assert!(line.contains("https://t.example:8443"), "{text}");
            assert!(
                line.contains("1.5 MiB") && line.ends_with("84 ms"),
                "{text}"
            );
        }
    }
}
