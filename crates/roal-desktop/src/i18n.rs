//! User-interface strings in English and French, following the OS locale.
//!
//! A tiny in-crate dictionary: [`Strings`] has one field per fixed string, so a missing
//! translation is a compile error; strings with values are methods matching on [`Lang`].
//! The language is chosen once at startup ([`init`]) from the OS locale ([`Lang::from_locale`])
//! and read everywhere through [`tr`].
//!
//! Mnemonics (`&`) and accelerators (`\t…`) are part of menu labels, as wxWidgets expects.

use std::sync::OnceLock;

/// A supported UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Lang {
    /// English (the fallback).
    #[default]
    En,
    /// French.
    Fr,
}

impl Lang {
    /// The language for a BCP 47 / POSIX locale name (`fr-FR`, `fr_CA.UTF-8`, `en-US`, `C`):
    /// French for any `fr` locale, English otherwise.
    pub(crate) fn from_locale(locale: &str) -> Self {
        let language = locale
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or_default();
        if language.eq_ignore_ascii_case("fr") {
            Self::Fr
        } else {
            Self::En
        }
    }

    /// The language of the OS user session.
    pub(crate) fn detect() -> Self {
        sys_locale::get_locale().map_or(Self::En, |locale| Self::from_locale(&locale))
    }

    /// The decimal separator used when formatting numbers.
    pub(crate) const fn decimal_separator(self) -> char {
        match self {
            Self::En => '.',
            Self::Fr => ',',
        }
    }
}

static CURRENT: OnceLock<Lang> = OnceLock::new();

/// Chooses the UI language (first call wins; later calls are ignored).
pub(crate) fn init(lang: Lang) {
    let _ = CURRENT.set(lang);
}

/// The UI language ([`Lang::En`] until [`init`] is called).
pub(crate) fn lang() -> Lang {
    CURRENT.get().copied().unwrap_or_default()
}

/// The strings of the UI language.
pub(crate) fn tr() -> &'static Strings {
    strings(lang())
}

/// The strings of `lang`.
pub(crate) const fn strings(lang: Lang) -> &'static Strings {
    match lang {
        Lang::En => &EN,
        Lang::Fr => &FR,
    }
}

/// Every fixed UI string.
#[derive(Debug)]
pub(crate) struct Strings {
    pub(crate) lang: Lang,
    // Menus.
    pub(crate) menu_file: &'static str,
    pub(crate) menu_edit: &'static str,
    pub(crate) menu_help: &'static str,
    pub(crate) menu_add: &'static str,
    pub(crate) menu_start: &'static str,
    pub(crate) menu_stop: &'static str,
    pub(crate) menu_open_data_dir: &'static str,
    pub(crate) menu_close_window: &'static str,
    pub(crate) menu_quit: &'static str,
    pub(crate) menu_remove: &'static str,
    pub(crate) menu_pause: &'static str,
    pub(crate) menu_resume: &'static str,
    pub(crate) menu_announce_log: &'static str,
    pub(crate) menu_select_all: &'static str,
    pub(crate) menu_settings: &'static str,
    pub(crate) menu_about: &'static str,
    // Toolbar.
    pub(crate) tool_start: &'static str,
    pub(crate) tool_stop: &'static str,
    pub(crate) tool_add: &'static str,
    pub(crate) tool_remove: &'static str,
    pub(crate) tool_settings: &'static str,
    pub(crate) tip_start: &'static str,
    pub(crate) tip_stop: &'static str,
    pub(crate) tip_add: &'static str,
    pub(crate) tip_remove: &'static str,
    pub(crate) tip_settings: &'static str,
    // List.
    pub(crate) col_name: &'static str,
    pub(crate) col_status: &'static str,
    pub(crate) col_speed: &'static str,
    pub(crate) col_uploaded: &'static str,
    pub(crate) col_peers: &'static str,
    pub(crate) status_seeding: &'static str,
    pub(crate) status_queued: &'static str,
    pub(crate) status_paused: &'static str,
    pub(crate) status_stopped: &'static str,
    // Status bar.
    pub(crate) not_seeding: &'static str,
    pub(crate) restart_required: &'static str,
    // Tray.
    pub(crate) tray_show: &'static str,
    pub(crate) tray_hide: &'static str,
    pub(crate) tray_quitting: &'static str,
    // Dialogs.
    pub(crate) add_dialog_title: &'static str,
    pub(crate) torrent_files: &'static str,
    pub(crate) remove_title: &'static str,
    pub(crate) remove_button: &'static str,
    pub(crate) cancel: &'static str,
    pub(crate) still_running_title: &'static str,
    pub(crate) still_running_tray: &'static str,
    pub(crate) still_running_menu_bar: &'static str,
    pub(crate) error_title: &'static str,
    pub(crate) cannot_start_title: &'static str,
    pub(crate) already_running_title: &'static str,
    pub(crate) cannot_start_seeding: &'static str,
    pub(crate) cannot_stop_seeding: &'static str,
    pub(crate) cannot_remove: &'static str,
    pub(crate) cannot_pause: &'static str,
    pub(crate) cannot_resume: &'static str,
    pub(crate) cannot_open_data_dir: &'static str,
    pub(crate) cannot_save_settings: &'static str,
    pub(crate) no_data_dir: &'static str,
    pub(crate) about_description: &'static str,
    // Announce log dialog.
    pub(crate) log_col_time: &'static str,
    pub(crate) log_col_event: &'static str,
    pub(crate) log_col_tracker: &'static str,
    pub(crate) log_col_result: &'static str,
    pub(crate) event_started: &'static str,
    pub(crate) event_regular: &'static str,
    pub(crate) event_stopped: &'static str,
    pub(crate) event_completed: &'static str,
    pub(crate) close: &'static str,
    // Settings dialog.
    pub(crate) settings_title: &'static str,
    pub(crate) group_seeding: &'static str,
    pub(crate) group_network: &'static str,
    pub(crate) group_application: &'static str,
    pub(crate) min_rate: &'static str,
    pub(crate) max_rate: &'static str,
    pub(crate) rate_unit: &'static str,
    pub(crate) simultaneous_seeds: &'static str,
    pub(crate) client: &'static str,
    pub(crate) ratio_target: &'static str,
    pub(crate) ratio_unlimited: &'static str,
    pub(crate) keep_zero_leechers: &'static str,
    pub(crate) proxy: &'static str,
    pub(crate) proxy_hint: &'static str,
    pub(crate) launch_at_login: &'static str,
    pub(crate) start_minimized: &'static str,
    pub(crate) seed_on_launch: &'static str,
    pub(crate) invalid_settings_title: &'static str,
    pub(crate) launch_at_login_failed: &'static str,
    pub(crate) err_min_above_max: &'static str,
    pub(crate) err_proxy: &'static str,
    pub(crate) engine_not_responding: &'static str,
    pub(crate) ok: &'static str,
    pub(crate) cannot_add_several: &'static str,
    pub(crate) notice_title: &'static str,
    // Reading .torrent files.
    pub(crate) err_not_torrent: &'static str,
    pub(crate) err_network_path: &'static str,
    pub(crate) err_not_found: &'static str,
    pub(crate) err_not_a_file: &'static str,
    pub(crate) err_too_large: &'static str,
    pub(crate) err_read: &'static str,
}

impl Strings {
    /// `3 torrents` / `1 torrent`.
    pub(crate) fn torrent_count(&self, count: usize) -> String {
        match (self.lang, count) {
            (Lang::En, 1) => "1 torrent".to_owned(),
            (Lang::En, n) => format!("{n} torrents"),
            (Lang::Fr, n) => format!("{n} torrent{}", if n > 1 { "s" } else { "" }),
        }
    }

    /// Status bar: upload this session.
    pub(crate) fn session_uploaded(&self, amount: &str) -> String {
        match self.lang {
            Lang::En => format!("Session: {amount}"),
            Lang::Fr => format!("Session : {amount}"),
        }
    }

    /// Status bar and tray tooltip: global upload speed.
    pub(crate) fn upload_speed(speed: &str) -> String {
        format!("↑ {speed}")
    }

    /// Tray tooltip.
    pub(crate) fn tray_tooltip(&self, seeding: bool, speed: &str) -> String {
        match (self.lang, seeding) {
            (Lang::En, true) => format!("ROAL — seeding at {speed}"),
            (Lang::Fr, true) => format!("ROAL — en partage à {speed}"),
            (Lang::En, false) => "ROAL — not seeding".to_owned(),
            (Lang::Fr, false) => "ROAL — partage arrêté".to_owned(),
        }
    }

    /// Confirmation of a removal.
    pub(crate) fn remove_question(&self, names: &[&str]) -> String {
        match (self.lang, names) {
            (Lang::En, [one]) => {
                format!("Remove «{one}»?\n\nIts .torrent file is deleted from ROAL.")
            }
            (Lang::Fr, [one]) => {
                format!("Retirer « {one} » ?\n\nSon fichier .torrent est supprimé de ROAL.")
            }
            (Lang::En, many) => format!(
                "Remove {} torrents?\n\nTheir .torrent files are deleted from ROAL.",
                many.len()
            ),
            (Lang::Fr, many) => format!(
                "Retirer {} torrents ?\n\nLeurs fichiers .torrent sont supprimés de ROAL.",
                many.len()
            ),
        }
    }

    /// Title of the failure report of a file that could not be added.
    pub(crate) fn cannot_add(&self, file: &str) -> String {
        match self.lang {
            Lang::En => format!("Could not add {file}"),
            Lang::Fr => format!("Impossible d’ajouter {file}"),
        }
    }

    /// Data directory line (About box).
    pub(crate) fn data_dir_line(&self, dir: &str) -> String {
        match self.lang {
            Lang::En => format!("Data folder: {dir}"),
            Lang::Fr => format!("Dossier de données : {dir}"),
        }
    }

    /// Title of the announce log of a torrent.
    pub(crate) fn log_title(&self, name: &str) -> String {
        match self.lang {
            Lang::En => format!("Announce Log — {name}"),
            Lang::Fr => format!("Journal des annonces — {name}"),
        }
    }

    /// Announce log: what the tracker answered, and the round trip.
    pub(crate) fn announce_success(
        &self,
        seeders: u32,
        leechers: u32,
        interval: &str,
        duration: &str,
    ) -> String {
        match self.lang {
            Lang::En => {
                format!("{seeders} seeders, {leechers} leechers, every {interval} ({duration})")
            }
            Lang::Fr => format!(
                "{seeders} seeders, {leechers} leechers, toutes les {interval} ({duration})"
            ),
        }
    }

    /// Announce log: why the announce failed, and the round trip.
    pub(crate) fn announce_failure(error: &str, duration: &str) -> String {
        format!("{error} ({duration})")
    }
}

const EN: Strings = Strings {
    lang: Lang::En,
    menu_file: "&File",
    menu_edit: "&Edit",
    menu_help: "&Help",
    menu_add: "&Add Torrents…\tCtrl+O",
    menu_start: "&Start Seeding",
    menu_stop: "S&top Seeding",
    menu_open_data_dir: "Open &Data Folder",
    menu_close_window: "&Close Window\tCtrl+W",
    menu_quit: "&Quit\tCtrl+Q",
    menu_remove: "&Remove\tDel",
    menu_pause: "&Pause",
    menu_resume: "Res&ume",
    menu_announce_log: "Announce &Log…",
    menu_select_all: "Select &All\tCtrl+A",
    menu_settings: "&Settings…\tCtrl+,",
    menu_about: "&About ROAL",
    tool_start: "Start",
    tool_stop: "Stop",
    tool_add: "Add…",
    tool_remove: "Remove",
    tool_settings: "Settings…",
    tip_start: "Start seeding",
    tip_stop: "Stop seeding",
    tip_add: "Add .torrent files",
    tip_remove: "Remove the selected torrents",
    tip_settings: "Open the settings",
    col_name: "Name",
    col_status: "Status",
    col_speed: "Speed",
    col_uploaded: "Uploaded",
    col_peers: "Peers",
    status_seeding: "Seeding",
    status_queued: "Queued",
    status_paused: "Paused",
    status_stopped: "Stopped",
    not_seeding: "Not seeding",
    restart_required: "restart seeding to apply",
    tray_show: "Show ROAL",
    tray_hide: "Hide ROAL",
    tray_quitting: "Quitting…",
    add_dialog_title: "Add Torrents",
    torrent_files: "Torrent files (*.torrent)|*.torrent",
    remove_title: "Remove Torrents",
    remove_button: "Remove",
    cancel: "Cancel",
    still_running_title: "ROAL is still running",
    still_running_tray: "Seeding continues in the background. Use the ROAL icon in the notification area to reopen the window or to quit.",
    still_running_menu_bar: "Seeding continues in the background. Use the ROAL icon in the menu bar to reopen the window or to quit.",
    error_title: "ROAL",
    cannot_start_title: "ROAL could not start",
    already_running_title: "ROAL is already running",
    cannot_start_seeding: "Could not start seeding",
    cannot_stop_seeding: "Could not stop seeding",
    cannot_remove: "Could not remove the torrent",
    cannot_pause: "Could not pause the torrent",
    cannot_resume: "Could not resume the torrent",
    cannot_open_data_dir: "Could not open the data folder.",
    cannot_save_settings: "Could not save the settings",
    no_data_dir: "Cannot determine the data folder of this system: start ROAL with --data-dir <folder> or set ROAL_DATA_DIR.",
    about_description: "Reports simulated upload to BitTorrent trackers.",
    log_col_time: "Time",
    log_col_event: "Event",
    log_col_tracker: "Tracker",
    log_col_result: "Result",
    event_started: "Started",
    event_regular: "Regular",
    event_stopped: "Stopped",
    event_completed: "Completed",
    close: "Close",
    settings_title: "Settings",
    group_seeding: "Seeding",
    group_network: "Network",
    group_application: "Application",
    min_rate: "Minimum upload rate:",
    max_rate: "Maximum upload rate:",
    rate_unit: "kB/s",
    simultaneous_seeds: "Simultaneous seeds:",
    client: "Emulated client:",
    ratio_target: "Stop at upload ratio:",
    ratio_unlimited: "Unlimited",
    keep_zero_leechers: "Keep seeding torrents with no leechers",
    proxy: "Proxy:",
    proxy_hint: "Empty for a direct connection, e.g. socks5://127.0.0.1:1080",
    launch_at_login: "Launch ROAL when I sign in",
    start_minimized: "Start minimized to the notification area",
    seed_on_launch: "Start seeding when ROAL starts",
    invalid_settings_title: "Invalid settings",
    launch_at_login_failed: "Could not change the launch at sign-in setting",
    err_min_above_max: "The maximum upload rate must be greater than or equal to the minimum upload rate.",
    err_proxy: "The proxy must be an http://, https:// or socks5:// URL.",
    engine_not_responding: "The engine is not responding.",
    ok: "OK",
    cannot_add_several: "Some torrents could not be added",
    notice_title: "ROAL",
    err_not_torrent: "This is not a .torrent file.",
    err_network_path: "The file is on a network share: copy it to this computer first.",
    err_not_found: "The file does not exist.",
    err_not_a_file: "This is not a file.",
    err_too_large: "The file is too large to be a .torrent file.",
    err_read: "The file could not be read",
};

const FR: Strings = Strings {
    lang: Lang::Fr,
    menu_file: "&Fichier",
    menu_edit: "&Édition",
    menu_help: "&Aide",
    menu_add: "&Ajouter des torrents…\tCtrl+O",
    menu_start: "&Démarrer le partage",
    menu_stop: "&Arrêter le partage",
    menu_open_data_dir: "Ouvrir le dossier de &données",
    menu_close_window: "&Fermer la fenêtre\tCtrl+W",
    menu_quit: "&Quitter\tCtrl+Q",
    menu_remove: "&Retirer\tDel",
    menu_pause: "&Mettre en pause",
    menu_resume: "Re&prendre",
    menu_announce_log: "&Journal des annonces…",
    menu_select_all: "&Tout sélectionner\tCtrl+A",
    menu_settings: "&Paramètres…\tCtrl+,",
    menu_about: "À &propos de ROAL",
    tool_start: "Démarrer",
    tool_stop: "Arrêter",
    tool_add: "Ajouter…",
    tool_remove: "Retirer",
    tool_settings: "Paramètres…",
    tip_start: "Démarrer le partage",
    tip_stop: "Arrêter le partage",
    tip_add: "Ajouter des fichiers .torrent",
    tip_remove: "Retirer les torrents sélectionnés",
    tip_settings: "Ouvrir les paramètres",
    col_name: "Nom",
    col_status: "État",
    col_speed: "Vitesse",
    col_uploaded: "Envoyé",
    col_peers: "Pairs",
    status_seeding: "En partage",
    status_queued: "En attente",
    status_paused: "En pause",
    status_stopped: "Arrêté",
    not_seeding: "Partage arrêté",
    restart_required: "redémarrez le partage pour appliquer",
    tray_show: "Afficher ROAL",
    tray_hide: "Masquer ROAL",
    tray_quitting: "Fermeture…",
    add_dialog_title: "Ajouter des torrents",
    torrent_files: "Fichiers torrent (*.torrent)|*.torrent",
    remove_title: "Retirer des torrents",
    remove_button: "Retirer",
    cancel: "Annuler",
    still_running_title: "ROAL fonctionne toujours",
    still_running_tray: "Le partage continue en arrière-plan. Utilisez l’icône de ROAL dans la zone de notification pour rouvrir la fenêtre ou quitter.",
    still_running_menu_bar: "Le partage continue en arrière-plan. Utilisez l’icône de ROAL dans la barre des menus pour rouvrir la fenêtre ou quitter.",
    error_title: "ROAL",
    cannot_start_title: "ROAL n’a pas pu démarrer",
    already_running_title: "ROAL est déjà en cours d’exécution",
    cannot_start_seeding: "Impossible de démarrer le partage",
    cannot_stop_seeding: "Impossible d’arrêter le partage",
    cannot_remove: "Impossible de retirer le torrent",
    cannot_pause: "Impossible de mettre le torrent en pause",
    cannot_resume: "Impossible de reprendre le torrent",
    cannot_open_data_dir: "Impossible d’ouvrir le dossier de données.",
    cannot_save_settings: "Impossible d’enregistrer les paramètres",
    no_data_dir: "Impossible de déterminer le dossier de données de ce système : lancez ROAL avec --data-dir <dossier> ou définissez ROAL_DATA_DIR.",
    about_description: "Signale un envoi simulé aux trackers BitTorrent.",
    log_col_time: "Heure",
    log_col_event: "Événement",
    log_col_tracker: "Tracker",
    log_col_result: "Résultat",
    event_started: "Démarrage",
    event_regular: "Régulière",
    event_stopped: "Arrêt",
    event_completed: "Terminé",
    close: "Fermer",
    settings_title: "Paramètres",
    group_seeding: "Partage",
    group_network: "Réseau",
    group_application: "Application",
    min_rate: "Débit d’envoi minimal :",
    max_rate: "Débit d’envoi maximal :",
    rate_unit: "ko/s",
    simultaneous_seeds: "Torrents partagés simultanément :",
    client: "Client émulé :",
    ratio_target: "Arrêter au ratio d’envoi :",
    ratio_unlimited: "Illimité",
    keep_zero_leechers: "Continuer à partager les torrents sans leechers",
    proxy: "Proxy :",
    proxy_hint: "Vide pour une connexion directe, ex. socks5://127.0.0.1:1080",
    launch_at_login: "Lancer ROAL à l’ouverture de session",
    start_minimized: "Démarrer réduit dans la zone de notification",
    seed_on_launch: "Démarrer le partage au lancement de ROAL",
    invalid_settings_title: "Paramètres invalides",
    launch_at_login_failed: "Impossible de modifier le lancement à l’ouverture de session",
    err_min_above_max: "Le débit d’envoi maximal doit être supérieur ou égal au débit minimal.",
    err_proxy: "Le proxy doit être une URL http://, https:// ou socks5://.",
    engine_not_responding: "Le moteur ne répond pas.",
    ok: "OK",
    cannot_add_several: "Certains torrents n’ont pas pu être ajoutés",
    notice_title: "ROAL",
    err_not_torrent: "Ce n’est pas un fichier .torrent.",
    err_network_path: "Le fichier est sur un partage réseau : copiez-le d’abord sur cet ordinateur.",
    err_not_found: "Le fichier n’existe pas.",
    err_not_a_file: "Ce n’est pas un fichier.",
    err_too_large: "Le fichier est trop gros pour être un fichier .torrent.",
    err_read: "Le fichier n’a pas pu être lu",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_selection() {
        for french in ["fr", "fr-FR", "fr_CA.UTF-8", "FR-be", "fr@euro"] {
            assert_eq!(Lang::from_locale(french), Lang::Fr, "{french}");
        }
        for other in ["en-US", "de_DE", "C", "POSIX", "", "fry", "frr-DE"] {
            assert_eq!(Lang::from_locale(other), Lang::En, "{other}");
        }
    }

    #[test]
    fn both_languages_are_complete_and_distinct() {
        let (en, fr) = (strings(Lang::En), strings(Lang::Fr));
        assert_eq!(en.lang, Lang::En);
        assert_eq!(fr.lang, Lang::Fr);
        // Spot checks: same accelerators, translated labels.
        for (a, b) in [
            (en.menu_add, fr.menu_add),
            (en.menu_quit, fr.menu_quit),
            (en.menu_settings, fr.menu_settings),
            (en.menu_remove, fr.menu_remove),
            (en.menu_pause, fr.menu_pause),
            (en.menu_resume, fr.menu_resume),
            (en.menu_announce_log, fr.menu_announce_log),
        ] {
            assert_ne!(a, b);
            assert_eq!(
                a.split_once('\t').map(|p| p.1),
                b.split_once('\t').map(|p| p.1)
            );
        }
        assert!(en.torrent_files.ends_with("|*.torrent"));
        assert!(fr.torrent_files.ends_with("|*.torrent"));
    }

    #[test]
    fn parametrised_strings() {
        let (en, fr) = (strings(Lang::En), strings(Lang::Fr));
        assert_eq!(en.torrent_count(0), "0 torrents");
        assert_eq!(en.torrent_count(1), "1 torrent");
        assert_eq!(en.torrent_count(12), "12 torrents");
        assert_eq!(fr.torrent_count(0), "0 torrent");
        assert_eq!(fr.torrent_count(1), "1 torrent");
        assert_eq!(fr.torrent_count(2), "2 torrents");
        assert_eq!(en.session_uploaded("1.2 MB"), "Session: 1.2 MB");
        assert_eq!(fr.session_uploaded("1,2 Mo"), "Session : 1,2 Mo");
        assert!(
            en.remove_question(&["a.iso"])
                .starts_with("Remove «a.iso»?")
        );
        assert!(
            fr.remove_question(&["a", "b"])
                .starts_with("Retirer 2 torrents ?")
        );
        assert!(en.tray_tooltip(false, "").contains("not seeding"));
        assert!(fr.tray_tooltip(true, "1,0 ko/s").contains("1,0 ko/s"));
        assert_eq!(en.log_title("a.iso"), "Announce Log — a.iso");
        assert_eq!(fr.log_title("a.iso"), "Journal des annonces — a.iso");
    }

    #[test]
    fn decimal_separators() {
        assert_eq!(Lang::En.decimal_separator(), '.');
        assert_eq!(Lang::Fr.decimal_separator(), ',');
    }
}
