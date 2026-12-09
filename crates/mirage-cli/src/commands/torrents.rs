//! `mirage torrents list|add|remove`: through the running instance, or on the data directory.

use std::io::{IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use mirage_core::metainfo::MAX_TORRENT_FILE_SIZE;
use mirage_core::model::Torrent;
use mirage_core::{DataDir, Metainfo, Timestamp};

use crate::cli::TorrentsCommand;
use crate::client::ApiClient;
use crate::context::Ctx;
use crate::error::Failure;
use crate::output::{self, style};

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
            add(ctx, instance.as_ref(), &files).await
        }
        TorrentsCommand::Remove { torrents, connect } => {
            let instance = ctx.instance(&connect).await?;
            remove(ctx, instance.as_ref(), &torrents).await
        }
    }
}

/// The torrents: from the instance, or parsed from the torrents directory (invalid files are
/// reported on stderr).
async fn list(ctx: &Ctx, instance: Option<&ApiClient>) -> anyhow::Result<Vec<Torrent>> {
    if let Some(client) = instance {
        return Ok(client.get("/torrents").await?);
    }
    let mut torrents = Vec::new();
    for local in ctx.data_dir.list_torrents()? {
        match local.metainfo {
            Ok(metainfo) => {
                if !torrents
                    .iter()
                    .any(|t: &Torrent| t.info_hash == metainfo.info_hash())
                {
                    torrents.push(Torrent::from_metainfo(&metainfo));
                }
            }
            Err(error) => tracing::warn!("{}: invalid torrent ({error})", local.path.display()),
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
                ctx.out.paint(&torrent.name, style::BOLD),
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
    let metainfo = Metainfo::from_bytes(&bytes).map_err(mirage_core::Error::from)?;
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
        return Err(mirage_core::Error::Conflict(format!(
            "torrent {} is already present ({})",
            metainfo.info_hash(),
            duplicate.path.display()
        ))
        .into());
    }
    write_unique(&ctx.data_dir.torrents_dir(), &file_name, &bytes)?;
    Ok(Torrent::from_metainfo(&metainfo))
}

/// Writes `bytes` as `<dir>/<stem>.torrent`, or `<stem> (2).torrent`... if taken.
fn write_unique(dir: &Path, file_name: &str, bytes: &[u8]) -> anyhow::Result<PathBuf> {
    let stem = Path::new(file_name).file_stem().map_or_else(
        || "torrent".to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    for n in 1..1000 {
        let name = if n == 1 {
            format!("{stem}.torrent")
        } else {
            format!("{stem} ({n}).torrent")
        };
        let path = dir.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(bytes)
                    .and_then(|()| file.sync_all())
                    .with_context(|| format!("cannot write {}", path.display()))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(
                    anyhow::Error::new(e).context(format!("cannot create {}", path.display()))
                );
            }
        }
    }
    Err(anyhow::anyhow!(
        "too many files named {stem} in {}",
        dir.display()
    ))
}

async fn remove(ctx: &Ctx, instance: Option<&ApiClient>, targets: &[String]) -> anyhow::Result<()> {
    let torrents = list(ctx, instance).await?;
    // Resolve everything first: a typo must not leave a half-done removal.
    let mut chosen = Vec::new();
    for target in targets {
        let torrent = resolve(&torrents, target)?;
        if !chosen
            .iter()
            .any(|t: &&Torrent| t.info_hash == torrent.info_hash)
        {
            chosen.push(torrent);
        }
    }
    for torrent in chosen {
        if let Some(client) = instance {
            let path = format!("/torrents/{}", torrent.info_hash);
            client.delete(&path).await?;
        } else {
            archive_offline(&ctx.data_dir, torrent)?;
        }
        output::println(&format!(
            "Removed {} (moved to torrents/archived/)",
            ctx.out.paint(&torrent.name, style::BOLD)
        ))?;
    }
    Ok(())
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
            .hint("see `mirage torrents list`")
            .into()),
        many => {
            let names: Vec<String> = many
                .iter()
                .map(|t| format!("{} ({})", t.name, &t.info_hash.to_string()[..10]))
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

/// Moves the file(s) of a torrent to `torrents/archived/` (no instance running).
fn archive_offline(data: &DataDir, torrent: &Torrent) -> anyhow::Result<()> {
    let archive = data.archive_dir();
    std::fs::create_dir_all(&archive)
        .with_context(|| format!("cannot create {}", archive.display()))?;
    let mut moved = false;
    for local in data.list_torrents()? {
        let matches = local
            .metainfo
            .as_ref()
            .is_ok_and(|m| m.info_hash() == torrent.info_hash);
        let Some(name) = local.path.file_name().filter(|_| matches) else {
            continue;
        };
        let target = archive.join(name);
        if target.exists() {
            std::fs::remove_file(&target)
                .with_context(|| format!("cannot replace {}", target.display()))?;
        }
        std::fs::rename(&local.path, &target)
            .with_context(|| format!("cannot move {}", local.path.display()))?;
        moved = true;
    }
    if moved {
        Ok(())
    } else {
        Err(mirage_core::Error::NotFound(format!("torrent {}", torrent.info_hash)).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirage_core::InfoHash;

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
    fn writes_unique_file_names() {
        let dir = tempfile::tempdir().unwrap();
        let a = write_unique(dir.path(), "x.torrent", b"1").unwrap();
        let b = write_unique(dir.path(), "x.torrent", b"2").unwrap();
        assert_eq!(a.file_name().unwrap(), "x.torrent");
        assert_eq!(b.file_name().unwrap(), "x (2).torrent");
    }
}
