//! `mirage config show|get|set|path`.

use anyhow::Context as _;
use mirage_core::model::{Config, Snapshot};
use mirage_core::{HeaderEnvironment, profile};
use serde_json::Value;

use crate::cli::ConfigCommand;
use crate::client::ApiClient;
use crate::context::Ctx;
use crate::error::Failure;
use crate::output::{self, Align, Cell, Table, style};

/// The configuration keys, their value type and a short description.
const KEYS: [(&str, Kind, &str); 7] = [
    (
        "minUploadRate",
        Kind::Integer,
        "lower bound of the global upload rate, kB/s",
    ),
    (
        "maxUploadRate",
        Kind::Integer,
        "upper bound of the global upload rate, kB/s",
    ),
    (
        "simultaneousSeed",
        Kind::Integer,
        "torrents seeded at the same time",
    ),
    ("client", Kind::Client, "emulated client profile"),
    (
        "keepTorrentWithZeroLeechers",
        Kind::Bool,
        "keep seeding torrents without leechers",
    ),
    (
        "uploadRatioTarget",
        Kind::Ratio,
        "archive a torrent at this ratio (-1: never)",
    ),
    (
        "proxy",
        Kind::Proxy,
        "outbound proxy URL (http, https, socks5), or none",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Integer,
    Bool,
    Ratio,
    Client,
    Proxy,
}

pub(crate) async fn run(ctx: &Ctx, command: ConfigCommand) -> anyhow::Result<()> {
    match command {
        ConfigCommand::Path => {
            output::println(&ctx.data_dir.config_file().display().to_string())?;
            Ok(())
        }
        ConfigCommand::Show { json, connect } => {
            let instance = ctx.instance(&connect).await?;
            let config = load(ctx, instance.as_ref()).await?;
            if json {
                return output::print_json(&config);
            }
            let value = serde_json::to_value(&config)?;
            let mut table = Table::new(&[
                ("KEY", Align::Left),
                ("VALUE", Align::Left),
                ("", Align::Left),
            ]);
            for (key, _, description) in KEYS {
                table.push(vec![
                    Cell::styled(key, style::BOLD),
                    Cell::new(display(&value[key])),
                    Cell::styled(description, style::DIM),
                ]);
            }
            output::print(&table.render(ctx.out, None))?;
            if instance.is_none() {
                output::eprintln(&ctx.err.paint(
                    &format!("(from {})", ctx.data_dir.config_file().display()),
                    style::DIM,
                ));
            }
            Ok(())
        }
        ConfigCommand::Get { key, connect } => {
            let key = canonical_key(&key)?.0;
            let instance = ctx.instance(&connect).await?;
            let config = serde_json::to_value(load(ctx, instance.as_ref()).await?)?;
            output::println(&display(&config[key]))?;
            Ok(())
        }
        ConfigCommand::Set {
            assignments,
            connect,
        } => {
            // Parse everything before touching anything.
            let mut changes = Vec::with_capacity(assignments.len());
            for assignment in &assignments {
                let (key, raw) = assignment.split_once('=').ok_or_else(|| {
                    Failure::usage(format!("`{assignment}` is not of the form KEY=VALUE"))
                })?;
                let (key, kind) = canonical_key(key.trim())?;
                changes.push((key, parse_value(key, kind, raw.trim())?));
            }
            let instance = ctx.instance(&connect).await?;
            if instance.is_none() {
                ctx.data_dir.ensure()?;
            }
            let mut document = serde_json::to_value(load(ctx, instance.as_ref()).await?)?;
            for (key, value) in &changes {
                document[*key] = value.clone();
            }
            let config: Config = serde_json::from_value(document)
                .map_err(|e| mirage_core::Error::InvalidConfig(e.to_string()))?;
            config.validate()?;
            let applied: Config = if let Some(client) = &instance {
                client.put("/config", &config).await?
            } else {
                // The engine would refuse an unknown or invalid profile at start: check now.
                ctx.data_dir
                    .load_client(&config.client, &HeaderEnvironment::detect())?;
                ctx.data_dir.save_config(&config)?;
                config
            };
            let value = serde_json::to_value(&applied)?;
            for (key, _) in &changes {
                output::println(&format!(
                    "{} = {}",
                    ctx.out.paint(key, style::BOLD),
                    display(&value[*key])
                ))?;
            }
            if let Some(client) = &instance {
                let snapshot: Snapshot = client.get("/state").await?;
                if snapshot.restart_required {
                    output::eprintln(&ctx.err.paint(
                        "The new client/proxy applies at the next start: run `mirage stop` then `mirage start`.",
                        style::WARN,
                    ));
                }
            } else if ctx.engine_without_control() {
                note_live_engine(ctx, changes.iter().map(|(key, _)| *key));
            }
            Ok(())
        }
    }
}

/// After an offline `set` while an engine without control endpoint (the desktop app) runs on
/// the data directory: it watches `config.json` and applies the change like one made from its UI.
fn note_live_engine<'a>(ctx: &Ctx, mut keys: impl Iterator<Item = &'a str>) {
    let restart = keys.any(|key| matches!(key, "client" | "proxy"));
    output::eprintln(&ctx.err.paint(
        if restart {
            "Mirage (the desktop app?) is running on this data directory: the new client/proxy applies when it next starts seeding."
        } else {
            "Mirage (the desktop app?) is running on this data directory: it applies the change live."
        },
        style::DIM,
    ));
}

async fn load(ctx: &Ctx, instance: Option<&ApiClient>) -> anyhow::Result<Config> {
    if let Some(client) = instance {
        return Ok(client.get("/config").await?);
    }
    let path = ctx.data_dir.config_file();
    if !path.is_file() {
        return Err(Failure::usage(format!("{} does not exist", path.display()))
            .hint("create it with `mirage init`")
            .into());
    }
    ctx.data_dir
        .load_config()
        .with_context(|| format!("cannot load {}", path.display()))
}

/// Maps `max-upload-rate`, `max_upload_rate`, `MaxUploadRate`... to `maxUploadRate`.
fn canonical_key(key: &str) -> anyhow::Result<(&'static str, Kind)> {
    let normalize = |s: &str| -> String {
        s.chars()
            .filter(|c| !matches!(c, '-' | '_'))
            .flat_map(char::to_lowercase)
            .collect()
    };
    let wanted = normalize(key);
    KEYS.iter()
        .find(|(name, _, _)| normalize(name) == wanted)
        .map(|(name, kind, _)| (*name, *kind))
        .ok_or_else(|| {
            let known: Vec<&str> = KEYS.iter().map(|(name, _, _)| *name).collect();
            Failure::usage(format!("unknown configuration key `{key}`"))
                .hint(format!("known keys: {}", known.join(", ")))
                .into()
        })
}

fn parse_value(key: &str, kind: Kind, raw: &str) -> anyhow::Result<Value> {
    let invalid = |expected: &str| -> anyhow::Error {
        Failure::usage(format!(
            "invalid value `{raw}` for {key}: expected {expected}"
        ))
        .into()
    };
    let none = |raw: &str| {
        matches!(
            raw.to_ascii_lowercase().as_str(),
            "" | "none" | "null" | "off"
        )
    };
    Ok(match kind {
        Kind::Integer => Value::from(
            raw.parse::<u64>()
                .map_err(|_| invalid("a non-negative integer"))?,
        ),
        Kind::Bool => Value::Bool(match raw.to_ascii_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => true,
            "false" | "no" | "off" | "0" => false,
            _ => return Err(invalid("true or false")),
        }),
        Kind::Ratio if none(raw) => Value::from(-1.0),
        Kind::Ratio => Value::from(
            raw.parse::<f64>()
                .ok()
                .filter(|r| r.is_finite())
                .ok_or_else(|| invalid("a number, or -1 / none"))?,
        ),
        Kind::Client => {
            let name = if raw.ends_with(".client") {
                raw.to_owned()
            } else {
                format!("{raw}.client")
            };
            if !profile::is_valid_client_name(&name) {
                return Err(invalid("a profile name such as qbittorrent-5.0.0"));
            }
            Value::from(name)
        }
        Kind::Proxy if none(raw) => Value::Null,
        Kind::Proxy => Value::from(raw),
    })
}

/// A value as printed by `get`/`show`: strings unquoted, `null` as `none`.
fn display(value: &Value) -> String {
    match value {
        Value::Null => "none".to_owned(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_accept_several_spellings() {
        assert_eq!(canonical_key("maxUploadRate").unwrap().0, "maxUploadRate");
        assert_eq!(canonical_key("max-upload-rate").unwrap().0, "maxUploadRate");
        assert_eq!(canonical_key("MAX_UPLOAD_RATE").unwrap().0, "maxUploadRate");
        assert!(canonical_key("speed").is_err());
    }

    #[test]
    fn values_are_typed() {
        assert_eq!(
            parse_value("k", Kind::Integer, "42").unwrap(),
            Value::from(42)
        );
        assert!(parse_value("k", Kind::Integer, "-1").is_err());
        assert_eq!(
            parse_value("k", Kind::Bool, "no").unwrap(),
            Value::Bool(false)
        );
        assert!(parse_value("k", Kind::Bool, "maybe").is_err());
        assert_eq!(
            parse_value("k", Kind::Ratio, "none").unwrap(),
            Value::from(-1.0)
        );
        assert_eq!(
            parse_value("k", Kind::Ratio, "2.5").unwrap(),
            Value::from(2.5)
        );
        assert_eq!(
            parse_value("k", Kind::Client, "qbittorrent-5.0.0").unwrap(),
            Value::from("qbittorrent-5.0.0.client")
        );
        assert!(parse_value("k", Kind::Client, "../x").is_err());
        assert_eq!(parse_value("k", Kind::Proxy, "none").unwrap(), Value::Null);
        assert_eq!(display(&Value::Null), "none");
        assert_eq!(display(&Value::from("a")), "a");
        assert_eq!(display(&Value::from(-1.0)), "-1.0");
    }
}
