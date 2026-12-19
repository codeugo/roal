//! `roal clients list|show|export`: emulation profiles, bundled and from `<data-dir>/clients`.

use std::fmt;
use std::path::Path;

use anyhow::Context as _;
use roal_core::{HeaderEnvironment, profile};
use serde::Serialize;

use crate::cli::ClientsCommand;
use crate::context::Ctx;
use crate::error::Failure;
use crate::output::{self, Align, Cell, Table, style};

/// Where a profile comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    /// Built into ROAL.
    Bundled,
    /// A file of `<data-dir>/clients`.
    User,
}

impl Source {
    fn of(ctx: &Ctx, name: &str) -> Self {
        if ctx.data_dir.clients_dir().join(name).is_file() {
            Self::User
        } else {
            Self::Bundled
        }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Bundled => "bundled",
            Self::User => "user",
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientEntry {
    name: String,
    source: Source,
    /// A user profile that replaces the bundled profile of the same name.
    overrides_bundled: bool,
    /// The profile selected in the configuration.
    current: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientDetails {
    name: String,
    source: Source,
    user_agent: String,
    headers: Vec<(String, String)>,
    query: String,
    numwant: u32,
    numwant_on_stop: u32,
}

pub(crate) fn run(ctx: &Ctx, command: ClientsCommand) -> anyhow::Result<()> {
    match command {
        ClientsCommand::List { json } => list(ctx, json),
        ClientsCommand::Show { name, json } => show(ctx, &name, json),
        ClientsCommand::Export { names, dir, force } => {
            let dir = dir.unwrap_or_else(|| ctx.data_dir.clients_dir());
            export(ctx, &names, &dir, force)
        }
    }
}

fn is_bundled(name: &str) -> bool {
    profile::bundled_profiles().any(|(bundled, _)| bundled == name)
}

fn list(ctx: &Ctx, json: bool) -> anyhow::Result<()> {
    let current = ctx.data_dir.load_config().ok().map(|c| c.client);
    let entries: Vec<ClientEntry> = ctx
        .data_dir
        .available_clients()
        .into_iter()
        .map(|name| {
            let source = Source::of(ctx, &name);
            ClientEntry {
                source,
                overrides_bundled: source == Source::User && is_bundled(&name),
                current: current.as_deref() == Some(name.as_str()),
                name,
            }
        })
        .collect();
    if json {
        return output::print_json(&entries);
    }
    let mut table = Table::new(&[
        ("", Align::Left),
        ("NAME", Align::Left),
        ("SOURCE", Align::Left),
    ]);
    for entry in &entries {
        let source = match (entry.source, entry.overrides_bundled) {
            (Source::User, true) => "user (overrides bundled)".to_owned(),
            (source, _) => source.to_string(),
        };
        let color = match entry.source {
            Source::User => style::ACCENT,
            Source::Bundled => style::DIM,
        };
        table.push(vec![
            if entry.current {
                Cell::styled("*", style::GOOD)
            } else {
                Cell::new("")
            },
            if entry.current {
                Cell::styled(entry.name.clone(), style::BOLD)
            } else {
                Cell::new(entry.name.clone())
            },
            Cell::styled(source, color),
        ]);
    }
    output::print(&table.render(ctx.out, None))?;
    Ok(())
}

/// `qbittorrent-5.0.0` → `qbittorrent-5.0.0.client`.
pub(super) fn file_name(name: &str) -> String {
    if name.ends_with(".client") {
        name.to_owned()
    } else {
        format!("{name}.client")
    }
}

fn show(ctx: &Ctx, name: &str, json: bool) -> anyhow::Result<()> {
    let name = file_name(name);
    let profile = ctx
        .data_dir
        .load_client(&name, &HeaderEnvironment::detect())
        .map_err(|error| match error {
            roal_core::Error::ClientNotFound { .. } => anyhow::Error::new(
                Failure::usage(format!("unknown client profile `{name}`"))
                    .hint("see `roal clients list`"),
            ),
            other => other.into(),
        })?;
    let details = ClientDetails {
        source: Source::of(ctx, &name),
        user_agent: profile.user_agent().to_owned(),
        headers: profile
            .headers()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        query: profile.query_template().to_owned(),
        numwant: profile.numwant(),
        numwant_on_stop: profile.numwant_on_stop(),
        name,
    };
    if json {
        return output::print_json(&details);
    }
    let label = |text: &str| ctx.out.paint(text, style::BOLD);
    let mut lines = vec![
        format!(
            "{}  {}",
            ctx.out.paint(&details.name, style::ACCENT.bold()),
            ctx.out.paint(&format!("({})", details.source), style::DIM)
        ),
        format!("{}  {}", label("User-Agent"), details.user_agent),
        format!(
            "{}     {} ({} on stop)",
            label("numwant"),
            details.numwant,
            details.numwant_on_stop
        ),
        label("Headers"),
    ];
    lines.extend(
        details
            .headers
            .iter()
            .map(|(key, value)| format!("  {key}: {value}")),
    );
    lines.push(label("Query"));
    lines.push(format!("  {}", details.query));
    output::println(&lines.join("\n"))?;
    Ok(())
}

fn export(ctx: &Ctx, names: &[String], dir: &Path, force: bool) -> anyhow::Result<()> {
    let selected: Vec<(&str, &str)> = if names.is_empty() {
        profile::bundled_profiles().collect()
    } else {
        names
            .iter()
            .map(|name| {
                let wanted = file_name(name);
                profile::bundled_profiles()
                    .find(|(bundled, _)| *bundled == wanted)
                    .ok_or_else(|| {
                        anyhow::Error::new(
                            Failure::usage(format!("`{wanted}` is not a bundled profile"))
                                .hint("see `roal clients list`"),
                        )
                    })
            })
            .collect::<anyhow::Result<_>>()?
    };
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let (mut written, mut skipped) = (0, 0);
    for (name, json) in selected {
        let path = dir.join(name);
        if path.exists() && !force {
            skipped += 1;
            continue;
        }
        std::fs::write(&path, json).with_context(|| format!("cannot write {}", path.display()))?;
        written += 1;
    }
    output::println(&format!(
        "Exported {written} profile(s) to {}",
        ctx.out.paint(&dir.display().to_string(), style::BOLD)
    ))?;
    if skipped > 0 {
        output::eprintln(&format!(
            "{skipped} existing file(s) left untouched (use --force to overwrite)"
        ));
    }
    Ok(())
}
