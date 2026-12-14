//! The values of the settings dialog and their conversion from and to the engine
//! [`Config`], with the validation messages in the UI language. Kept apart from the widgets so
//! that it is unit-tested.

use roal_core::Config;

use crate::clients;
use crate::i18n::{Lang, Strings};
use crate::settings::Theme;

/// Largest rate offered, in kB/s (1 GB/s).
pub(crate) const MAX_RATE: i32 = 1_000_000;
/// Most simultaneous seeds offered.
pub(crate) const MAX_SEEDS: i32 = 10_000;
/// Smallest ratio target offered.
pub(crate) const MIN_RATIO: f64 = 0.1;
/// Largest ratio target offered.
pub(crate) const MAX_RATIO: f64 = 1000.0;
/// Ratio shown when the configuration has none (unlimited).
const DEFAULT_RATIO: f64 = 2.0;

/// What the settings dialog edits.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per check box of the dialog"
)]
pub(crate) struct Form {
    /// Minimum upload rate, kB/s.
    pub(crate) min_rate: i32,
    /// Maximum upload rate, kB/s.
    pub(crate) max_rate: i32,
    /// Simultaneous seeds.
    pub(crate) seeds: i32,
    /// Client profile file name.
    pub(crate) client: String,
    /// Ratio target (ignored when `unlimited`).
    pub(crate) ratio: f64,
    /// No ratio target.
    pub(crate) unlimited: bool,
    /// Keep torrents without leechers.
    pub(crate) keep_zero_leechers: bool,
    /// Proxy URL, empty for none.
    pub(crate) proxy: String,
    /// Launch at login (OS registration).
    pub(crate) launch_at_login: bool,
    /// Start hidden in the tray.
    pub(crate) start_minimized: bool,
    /// Start seeding at launch.
    pub(crate) seed_on_launch: bool,
    /// UI language, `None` for the system language.
    pub(crate) language: Option<Lang>,
    /// Light or dark windows, or as the system.
    pub(crate) theme: Theme,
}

impl Form {
    /// The form for `config` and the desktop options.
    pub(crate) fn new(
        config: &Config,
        launch_at_login: bool,
        start_minimized: bool,
        seed_on_launch: bool,
        language: Option<Lang>,
        theme: Theme,
    ) -> Self {
        let unlimited = config.upload_ratio_target < 0.0;
        Self {
            min_rate: clamp_rate(config.min_upload_rate),
            max_rate: clamp_rate(config.max_upload_rate),
            seeds: i32::try_from(config.simultaneous_seed)
                .unwrap_or(MAX_SEEDS)
                .clamp(1, MAX_SEEDS),
            client: config.client.clone(),
            ratio: if unlimited {
                DEFAULT_RATIO
            } else {
                config.upload_ratio_target.clamp(MIN_RATIO, MAX_RATIO)
            },
            unlimited,
            keep_zero_leechers: config.keep_torrent_with_zero_leechers,
            proxy: config.proxy.clone().unwrap_or_default(),
            launch_at_login,
            start_minimized,
            seed_on_launch,
            language,
            theme,
        }
    }

    /// The configuration this form describes, validated. Errors are user-facing.
    pub(crate) fn to_config(&self, s: &Strings) -> Result<Config, String> {
        if self.min_rate > self.max_rate {
            return Err(s.err_min_above_max.to_owned());
        }
        let proxy = self.proxy.trim();
        let config = Config {
            min_upload_rate: u64::try_from(self.min_rate.max(0)).unwrap_or_default(),
            max_upload_rate: u64::try_from(self.max_rate.max(0)).unwrap_or_default(),
            simultaneous_seed: u32::try_from(self.seeds.max(1)).unwrap_or(1),
            client: self.client.clone(),
            keep_torrent_with_zero_leechers: self.keep_zero_leechers,
            upload_ratio_target: if self.unlimited { -1.0 } else { self.ratio },
            proxy: (!proxy.is_empty()).then(|| proxy.to_owned()),
        };
        let without_proxy = Config {
            proxy: None,
            ..config.clone()
        };
        without_proxy
            .validate()
            .map_err(|error| error.to_string())?;
        config
            .validate()
            .map_err(|error| format!("{}\n\n{error}", s.err_proxy))?;
        Ok(config)
    }
}

/// The client profiles to offer, in display order, with `current` included even when its file
/// is gone (so that opening and confirming the dialog never changes the client by itself).
pub(crate) fn client_choices(available: &[String], current: &str) -> Vec<String> {
    let mut choices = clients::display_order(available);
    if !current.is_empty() && !choices.iter().any(|c| c == current) {
        choices.insert(0, current.to_owned());
    }
    choices
}

/// The UI languages to offer, in display order: the system language (`None`), then every
/// language.
pub(crate) fn language_choices() -> Vec<Option<Lang>> {
    std::iter::once(None).chain(Lang::ALL.map(Some)).collect()
}

/// How a UI language choice is listed: "System language" in the UI language, a language by its
/// own name.
pub(crate) fn language_label(choice: Option<Lang>, s: &Strings) -> &'static str {
    choice.map_or(s.system_language, Lang::native_name)
}

/// How a theme is listed.
pub(crate) const fn theme_label(theme: Theme, s: &Strings) -> &'static str {
    match theme {
        Theme::System => s.theme_system,
        Theme::Light => s.theme_light,
        Theme::Dark => s.theme_dark,
    }
}

fn clamp_rate(rate: u64) -> i32 {
    i32::try_from(rate).unwrap_or(MAX_RATE).min(MAX_RATE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::strings;

    fn config() -> Config {
        Config::default_with_client("qbittorrent-5.0.0.client")
    }

    #[test]
    fn round_trip() {
        let mut config = config();
        config.upload_ratio_target = 3.5;
        config.proxy = Some("socks5://127.0.0.1:1080".into());
        let form = Form::new(&config, true, false, true, Some(Lang::Ru), Theme::Dark);
        assert!(!form.unlimited);
        assert!(form.launch_at_login && form.seed_on_launch && !form.start_minimized);
        assert_eq!(form.language, Some(Lang::Ru));
        assert_eq!(form.theme, Theme::Dark);
        assert_eq!(form.to_config(strings(Lang::En)), Ok(config));
    }

    #[test]
    fn languages_are_offered_after_the_system_language() {
        let choices = language_choices();
        assert_eq!(
            choices,
            [
                None,
                Some(Lang::En),
                Some(Lang::Es),
                Some(Lang::Fr),
                Some(Lang::Ru),
                Some(Lang::Zh)
            ]
        );
        let labels = |lang| {
            choices
                .iter()
                .map(|&choice| language_label(choice, strings(lang)))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(Lang::Fr),
            [
                "Langue du système",
                "English",
                "Español",
                "Français",
                "Русский",
                "简体中文"
            ]
        );
        assert_eq!(labels(Lang::Zh)[0], "跟随系统");
        assert_eq!(labels(Lang::Zh)[1..], labels(Lang::En)[1..]);
    }

    #[test]
    fn unlimited_ratio_is_minus_one() {
        let form = Form::new(&config(), false, false, false, None, Theme::System);
        assert!(form.unlimited);
        assert!((form.ratio - DEFAULT_RATIO).abs() < f64::EPSILON);
        let back = form.to_config(strings(Lang::En)).unwrap();
        assert!((back.upload_ratio_target + 1.0).abs() < f64::EPSILON);

        let limited = Form {
            unlimited: false,
            ratio: 1.25,
            ..form
        };
        let back = limited.to_config(strings(Lang::En)).unwrap();
        assert!((back.upload_ratio_target - 1.25).abs() < f64::EPSILON);
    }

    #[test]
    fn validation_messages_are_localised() {
        let fr = strings(Lang::Fr);
        let form = Form {
            min_rate: 200,
            max_rate: 100,
            ..Form::new(&config(), false, false, false, None, Theme::System)
        };
        assert_eq!(form.to_config(fr), Err(fr.err_min_above_max.to_owned()));

        let form = Form {
            proxy: "ftp://example".into(),
            ..Form::new(&config(), false, false, false, None, Theme::System)
        };
        let error = form.to_config(fr).unwrap_err();
        assert!(error.starts_with(fr.err_proxy), "{error}");

        let blank = Form {
            proxy: "   ".into(),
            ..Form::new(&config(), false, false, false, None, Theme::System)
        };
        assert_eq!(blank.to_config(fr).unwrap().proxy, None);
    }

    #[test]
    fn huge_values_are_clamped() {
        let mut config = config();
        config.max_upload_rate = u64::MAX / 1000;
        config.simultaneous_seed = u32::MAX;
        let form = Form::new(&config, false, false, false, None, Theme::System);
        assert_eq!(form.max_rate, MAX_RATE);
        assert_eq!(form.seeds, MAX_SEEDS);
    }

    #[test]
    fn the_current_client_is_always_offered() {
        let available = vec![
            "qbittorrent-4.6.0.client".to_owned(),
            "qbittorrent-5.0.0.client".to_owned(),
        ];
        assert_eq!(
            client_choices(&available, "qbittorrent-4.6.0.client"),
            ["qbittorrent-5.0.0.client", "qbittorrent-4.6.0.client"]
        );
        assert_eq!(
            client_choices(&available, "gone-1.0.client"),
            [
                "gone-1.0.client",
                "qbittorrent-5.0.0.client",
                "qbittorrent-4.6.0.client"
            ]
        );
    }
}
