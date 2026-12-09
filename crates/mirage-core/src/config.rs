//! `config.json`: the user configuration, JOAL-compatible.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::url::ProxyUrl;

/// The application configuration (`<data-dir>/config.json`).
///
/// Field names, types and validation rules mirror JOAL's `AppConfiguration`; `proxy` is a Mirage
/// addition. Rates are in JOAL "kB/s" (1 kB = 1000 bytes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    /// Lower bound of the random global upload rate, in kB/s.
    pub min_upload_rate: u64,
    /// Upper bound of the random global upload rate, in kB/s.
    pub max_upload_rate: u64,
    /// Number of torrents seeded at the same time.
    pub simultaneous_seed: u32,
    /// File name of the emulated client profile (e.g. `qbittorrent-5.0.0.client`).
    pub client: String,
    /// Keep seeding torrents whose swarm has no leecher (or no other seeder).
    pub keep_torrent_with_zero_leechers: bool,
    /// Archive a torrent once `uploaded >= ratio * size`; `-1` disables the limit.
    #[serde(default = "default_ratio")]
    pub upload_ratio_target: f64,
    /// Optional outbound proxy: `http://`, `https://` or `socks5://`, with optional `user:pass@`.
    #[serde(default)]
    pub proxy: Option<String>,
}

const fn default_ratio() -> f64 {
    -1.0
}

impl Config {
    /// The default configuration, emulating the newest bundled qBittorrent profile.
    pub fn default_with_client(client: impl Into<String>) -> Self {
        Self {
            min_upload_rate: 30,
            max_upload_rate: 160,
            simultaneous_seed: 5,
            client: client.into(),
            keep_torrent_with_zero_leechers: true,
            upload_ratio_target: -1.0,
            proxy: None,
        }
    }

    /// Checks every validation rule (JOAL's, plus proxy URL syntax).
    pub fn validate(&self) -> Result<()> {
        let invalid = |message: &str| Err(Error::InvalidConfig(message.to_owned()));
        if self.max_upload_rate < self.min_upload_rate {
            return invalid("maxUploadRate must be greater or equal to minUploadRate");
        }
        if self.max_upload_rate > u64::MAX / 1000 {
            return invalid("maxUploadRate is too large");
        }
        if self.simultaneous_seed < 1 {
            return invalid("simultaneousSeed must be greater than 0");
        }
        if self.client.trim().is_empty() {
            return invalid("client is required, no file name given");
        }
        if !crate::profile::is_valid_client_name(&self.client) {
            return invalid("client must be a `.client` file name");
        }
        let ratio = self.upload_ratio_target;
        if !ratio.is_finite() || (ratio < 0.0 && (ratio - -1.0).abs() > f64::EPSILON) {
            return invalid("uploadRatioTarget must be greater than 0 (or equal to -1)");
        }
        if let Some(proxy) = &self.proxy {
            ProxyUrl::parse(proxy)
                .map_err(|e| Error::InvalidConfig(format!("invalid proxy URL: {e}")))?;
        }
        Ok(())
    }

    /// The ratio target, if enabled.
    pub(crate) fn ratio_target(&self) -> Option<f64> {
        (self.upload_ratio_target >= 0.0).then_some(self.upload_ratio_target)
    }

    /// The parsed proxy URL (only valid after [`Config::validate`]).
    pub(crate) fn proxy_url(&self) -> Result<Option<ProxyUrl>> {
        self.proxy
            .as_deref()
            .map(|p| {
                ProxyUrl::parse(p)
                    .map_err(|e| Error::InvalidConfig(format!("invalid proxy URL: {e}")))
            })
            .transpose()
    }

    /// Parses and validates a JSON document. Unknown keys are ignored.
    pub fn from_json(json: &str) -> Result<Self> {
        let config: Self =
            serde_json::from_str(json).map_err(|e| Error::InvalidConfig(e.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    /// Loads and validates a configuration file.
    pub fn load(path: &Path) -> Result<Self> {
        let json = std::fs::read_to_string(path)
            .map_err(|e| Error::io(format!("cannot read {}", path.display()), e))?;
        Self::from_json(&json)
    }

    /// Validates and atomically writes a configuration file (pretty-printed).
    ///
    /// Keys unknown to Mirage that are present in the existing file are preserved.
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        let mut document = std::fs::read_to_string(path)
            .ok()
            .and_then(|existing| {
                serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&existing).ok()
            })
            .unwrap_or_default();
        let serde_json::Value::Object(known) =
            serde_json::to_value(self).map_err(|e| Error::InvalidConfig(e.to_string()))?
        else {
            return Err(Error::InvalidConfig(
                "configuration must serialize to an object".into(),
            ));
        };
        document.extend(known);
        let mut json = serde_json::to_string_pretty(&document)
            .map_err(|e| Error::InvalidConfig(e.to_string()))?;
        json.push('\n');
        write_atomically(path, json.as_bytes())
    }
}

/// Writes `bytes` to a sibling temporary file then renames it over `path`.
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!(".{file_name}.tmp"));
    std::fs::write(&tmp, bytes)
        .map_err(|e| Error::io(format!("cannot write {}", tmp.display()), e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Error::io(format!("cannot replace {}", path.display()), e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config::default_with_client("qbittorrent-5.0.0.client")
    }

    #[test]
    fn json_shape_matches_contract() {
        let json = serde_json::to_value(config()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "minUploadRate": 30,
                "maxUploadRate": 160,
                "simultaneousSeed": 5,
                "client": "qbittorrent-5.0.0.client",
                "keepTorrentWithZeroLeechers": true,
                "uploadRatioTarget": -1.0,
                "proxy": null
            })
        );
    }

    #[test]
    fn reads_joal_config_without_optional_keys() {
        let joal = r#"{"minUploadRate":30,"maxUploadRate":160,"simultaneousSeed":20,
            "client":"qbittorrent-4.1.4.client","keepTorrentWithZeroLeechers":true,"someFutureKey":1}"#;
        let config = Config::from_json(joal).unwrap();
        assert_eq!(config.simultaneous_seed, 20);
        assert!((config.upload_ratio_target + 1.0).abs() < f64::EPSILON);
        assert_eq!(config.proxy, None);
        assert_eq!(config.ratio_target(), None);
    }

    #[test]
    fn validation_mirrors_joal() {
        let check = |f: fn(&mut Config), message: &str| {
            let mut c = config();
            f(&mut c);
            let err = c.validate().unwrap_err().to_string();
            assert!(err.contains(message), "{err}");
        };
        check(
            |c| c.max_upload_rate = 10,
            "maxUploadRate must be greater or equal to minUploadRate",
        );
        check(
            |c| c.simultaneous_seed = 0,
            "simultaneousSeed must be greater than 0",
        );
        check(|c| c.client = "   ".into(), "client is required");
        check(|c| c.client = "../evil.client".into(), "client must be");
        check(|c| c.upload_ratio_target = -0.5, "uploadRatioTarget");
        check(|c| c.upload_ratio_target = f64::NAN, "uploadRatioTarget");
        check(|c| c.proxy = Some("ftp://x".into()), "invalid proxy URL");

        let mut ok = config();
        ok.min_upload_rate = 0;
        ok.max_upload_rate = 0;
        ok.upload_ratio_target = 0.0;
        ok.proxy = Some("socks5://127.0.0.1:9050".into());
        ok.validate().unwrap();
        ok.min_upload_rate = 180;
        ok.max_upload_rate = 180;
        ok.simultaneous_seed = 1;
        ok.validate().unwrap();
    }

    #[test]
    fn rejects_negative_rates_and_malformed_json() {
        assert!(Config::from_json(r#"{"minUploadRate":-1,"maxUploadRate":1,"simultaneousSeed":1,"client":"a.client","keepTorrentWithZeroLeechers":true}"#).is_err());
        assert!(Config::from_json("{").is_err());
        assert!(Config::from_json(r#"{"maxUploadRate":1}"#).is_err());
    }

    #[test]
    fn save_preserves_unknown_keys_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(&path, r#"{"minUploadRate":1,"legacyKey":"keep me"}"#).unwrap();
        let mut c = config();
        c.proxy = Some("http://proxy:3128".into());
        c.save(&path).unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["legacyKey"], "keep me");
        assert_eq!(raw["minUploadRate"], 30);
        assert_eq!(Config::load(&path).unwrap(), c);
    }
}
