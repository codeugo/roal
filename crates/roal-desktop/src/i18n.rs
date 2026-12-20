//! UI strings, one field per string so that a missing translation is a compile error.

use std::sync::OnceLock;

use roal_core::{DataDir, InstanceInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Lang {
    #[default]
    En,
    Es,
    Fr,
    Ru,
    /// Simplified characters.
    Zh,
}

/// CLDR plural category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plural {
    One,
    Few,
    Many,
    Other,
}

impl Lang {
    pub(crate) const ALL: [Self; 5] = [Self::En, Self::Es, Self::Fr, Self::Ru, Self::Zh];

    /// ISO 639-1.
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Es => "es",
            Self::Fr => "fr",
            Self::Ru => "ru",
            Self::Zh => "zh",
        }
    }

    pub(crate) fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|lang| lang.code() == code)
    }

    pub(crate) const fn native_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Es => "Español",
            Self::Fr => "Français",
            Self::Ru => "Русский",
            Self::Zh => "简体中文",
        }
    }

    /// A BCP 47 or POSIX locale (`es_MX.UTF-8`); English when unsupported.
    pub(crate) fn from_locale(locale: &str) -> Self {
        let language = locale
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or_default();
        Self::ALL
            .into_iter()
            .find(|lang| language.eq_ignore_ascii_case(lang.code()))
            .unwrap_or_default()
    }

    pub(crate) fn chosen_or_system(choice: Option<Self>) -> Self {
        Self::resolve(choice, sys_locale::get_locale().as_deref())
    }

    fn resolve(choice: Option<Self>, system_locale: Option<&str>) -> Self {
        choice.unwrap_or_else(|| system_locale.map_or(Self::En, Self::from_locale))
    }

    pub(crate) const fn decimal_separator(self) -> char {
        match self {
            Self::En | Self::Zh => '.',
            Self::Es | Self::Fr | Self::Ru => ',',
        }
    }

    /// The separator, and the fewest digits a grouped number has (Spanish: `1000`, `30.000`).
    pub(crate) const fn digit_grouping(self) -> (char, usize) {
        match self {
            Self::En | Self::Zh => (',', 4),
            Self::Es => ('.', 5),
            // Narrow no-break space in French, no-break space in Russian.
            Self::Fr => ('\u{202f}', 4),
            Self::Ru => ('\u{a0}', 4),
        }
    }

    /// The Spanish and French `many` (exact millions) is left to `other`.
    const fn plural(self, count: usize) -> Plural {
        match self {
            Self::En | Self::Es => {
                if count == 1 {
                    Plural::One
                } else {
                    Plural::Other
                }
            }
            // 0 is singular in French.
            Self::Fr => {
                if count <= 1 {
                    Plural::One
                } else {
                    Plural::Other
                }
            }
            Self::Ru => match (count % 10, count % 100) {
                (1, tens) if tens != 11 => Plural::One,
                (2..=4, tens) if tens < 12 || tens > 14 => Plural::Few,
                _ => Plural::Many,
            },
            Self::Zh => Plural::Other,
        }
    }
}

static CURRENT: OnceLock<Lang> = OnceLock::new();

/// First call wins; a new choice applies at the next start.
pub(crate) fn init(lang: Lang) {
    let _ = CURRENT.set(lang);
}

pub(crate) fn lang() -> Lang {
    CURRENT.get().copied().unwrap_or_default()
}

pub(crate) fn tr() -> &'static Strings {
    strings(lang())
}

pub(crate) const fn strings(lang: Lang) -> &'static Strings {
    match lang {
        Lang::En => &EN,
        Lang::Es => &ES,
        Lang::Fr => &FR,
        Lang::Ru => &RU,
        Lang::Zh => &ZH,
    }
}

/// Menu labels carry mnemonic and accelerator; a Chinese mnemonic is bracketed (`文件(&F)`).
#[derive(Debug)]
pub(crate) struct Strings {
    pub(crate) lang: Lang,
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
    pub(crate) col_name: &'static str,
    pub(crate) col_status: &'static str,
    pub(crate) col_speed: &'static str,
    pub(crate) col_uploaded: &'static str,
    pub(crate) col_peers: &'static str,
    pub(crate) status_seeding: &'static str,
    pub(crate) status_queued: &'static str,
    pub(crate) status_paused: &'static str,
    pub(crate) status_stopped: &'static str,
    pub(crate) not_seeding: &'static str,
    pub(crate) tray_show: &'static str,
    pub(crate) tray_hide: &'static str,
    pub(crate) tray_quitting: &'static str,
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
    pub(crate) about_title: &'static str,
    pub(crate) log_col_time: &'static str,
    pub(crate) log_col_event: &'static str,
    pub(crate) log_col_tracker: &'static str,
    pub(crate) log_col_result: &'static str,
    pub(crate) event_started: &'static str,
    pub(crate) event_regular: &'static str,
    pub(crate) event_stopped: &'static str,
    pub(crate) close: &'static str,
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
    pub(crate) language: &'static str,
    pub(crate) system_language: &'static str,
    pub(crate) theme: &'static str,
    pub(crate) theme_system: &'static str,
    pub(crate) theme_light: &'static str,
    pub(crate) theme_dark: &'static str,
    pub(crate) restart_hint: &'static str,
    pub(crate) invalid_settings_title: &'static str,
    pub(crate) launch_at_login_failed: &'static str,
    pub(crate) launch_at_login_unavailable: &'static str,
    pub(crate) err_min_above_max: &'static str,
    pub(crate) err_proxy: &'static str,
    pub(crate) engine_not_responding: &'static str,
    pub(crate) ok: &'static str,
    pub(crate) cannot_add_several: &'static str,
    pub(crate) notice_title: &'static str,
    pub(crate) err_not_torrent: &'static str,
    pub(crate) err_network_path: &'static str,
    pub(crate) err_not_found: &'static str,
    pub(crate) err_not_a_file: &'static str,
    pub(crate) err_too_large: &'static str,
    pub(crate) err_read: &'static str,
}

impl Strings {
    pub(crate) fn torrent_count(&self, count: usize) -> String {
        match (self.lang, self.lang.plural(count)) {
            (Lang::En | Lang::Es | Lang::Fr, Plural::One) => format!("{count} torrent"),
            (Lang::En | Lang::Es | Lang::Fr, _) => format!("{count} torrents"),
            (Lang::Ru, Plural::One) => format!("{count} торрент"),
            (Lang::Ru, Plural::Few) => format!("{count} торрента"),
            (Lang::Ru, _) => format!("{count} торрентов"),
            (Lang::Zh, _) => format!("{count} 个 Torrent"),
        }
    }

    pub(crate) fn session_uploaded(&self, amount: &str) -> String {
        match self.lang {
            Lang::En => format!("Session: {amount}"),
            Lang::Es => format!("Sesión: {amount}"),
            Lang::Fr => format!("Session : {amount}"),
            Lang::Ru => format!("Сеанс: {amount}"),
            Lang::Zh => format!("本次会话：{amount}"),
        }
    }

    pub(crate) fn upload_speed(speed: &str) -> String {
        format!("↑ {speed}")
    }

    pub(crate) fn restart_required(&self, client: &str) -> String {
        match self.lang {
            Lang::En => format!("{client} (restart seeding to apply)"),
            Lang::Es => format!("{client} (se aplica al reiniciar la siembra)"),
            Lang::Fr => format!("{client} (redémarrez le partage pour appliquer)"),
            Lang::Ru => format!("{client} (перезапустите раздачу, чтобы применить)"),
            Lang::Zh => format!("{client}（重新开始做种后生效）"),
        }
    }

    pub(crate) fn tray_tooltip(&self, seeding: bool, speed: &str) -> String {
        match (self.lang, seeding) {
            (Lang::En, true) => format!("ROAL — seeding at {speed}"),
            (Lang::Es, true) => format!("ROAL — sembrando a {speed}"),
            (Lang::Fr, true) => format!("ROAL — en partage à {speed}"),
            (Lang::Ru, true) => format!("ROAL — раздача на скорости {speed}"),
            (Lang::Zh, true) => format!("ROAL — 正在以 {speed} 做种"),
            (Lang::En, false) => "ROAL — not seeding".to_owned(),
            (Lang::Es, false) => "ROAL — siembra detenida".to_owned(),
            (Lang::Fr, false) => "ROAL — partage arrêté".to_owned(),
            (Lang::Ru, false) => "ROAL — раздача остановлена".to_owned(),
            (Lang::Zh, false) => "ROAL — 未在做种".to_owned(),
        }
    }

    pub(crate) fn remove_question(&self, names: &[&str]) -> String {
        match (self.lang, names) {
            (Lang::En, [one]) => {
                format!("Remove «{one}»?\n\nIts .torrent file is deleted from ROAL.")
            }
            (Lang::Es, [one]) => {
                format!("¿Eliminar «{one}»?\n\nSu archivo .torrent se elimina de ROAL.")
            }
            (Lang::Fr, [one]) => {
                format!("Retirer « {one} » ?\n\nSon fichier .torrent est supprimé de ROAL.")
            }
            (Lang::Ru, [one]) => {
                format!("Удалить «{one}»?\n\nЕго файл .torrent будет удалён из ROAL.")
            }
            (Lang::Zh, [one]) => {
                format!("删除“{one}”？\n\n其 .torrent 文件将从 ROAL 中删除。")
            }
            (Lang::En, many) => format!(
                "Remove {}?\n\nTheir .torrent files are deleted from ROAL.",
                self.torrent_count(many.len())
            ),
            (Lang::Es, many) => format!(
                "¿Eliminar {}?\n\nSus archivos .torrent se eliminan de ROAL.",
                self.torrent_count(many.len())
            ),
            (Lang::Fr, many) => format!(
                "Retirer {} ?\n\nLeurs fichiers .torrent sont supprimés de ROAL.",
                self.torrent_count(many.len())
            ),
            (Lang::Ru, many) => format!(
                "Удалить {}?\n\nИх файлы .torrent будут удалены из ROAL.",
                self.torrent_count(many.len())
            ),
            (Lang::Zh, many) => format!(
                "删除 {}？\n\n它们的 .torrent 文件将从 ROAL 中删除。",
                self.torrent_count(many.len())
            ),
        }
    }

    pub(crate) fn cannot_add(&self, file: &str) -> String {
        match self.lang {
            Lang::En => format!("Could not add {file}"),
            Lang::Es => format!("No se pudo añadir {file}"),
            Lang::Fr => format!("Impossible d’ajouter {file}"),
            Lang::Ru => format!("Не удалось добавить {file}"),
            Lang::Zh => format!("无法添加 {file}"),
        }
    }

    pub(crate) fn data_dir_line(&self, dir: &str) -> String {
        match self.lang {
            Lang::En => format!("Data folder: {dir}"),
            Lang::Es => format!("Carpeta de datos: {dir}"),
            Lang::Fr => format!("Dossier de données : {dir}"),
            Lang::Ru => format!("Папка данных: {dir}"),
            Lang::Zh => format!("数据文件夹：{dir}"),
        }
    }

    pub(crate) fn log_title(&self, name: &str) -> String {
        match self.lang {
            Lang::En => format!("Announce Log — {name}"),
            Lang::Es => format!("Registro de anuncios — {name}"),
            Lang::Fr => format!("Journal des annonces — {name}"),
            Lang::Ru => format!("Журнал анонсов — {name}"),
            Lang::Zh => format!("汇报日志 — {name}"),
        }
    }

    /// Spanish and Russian name the counts (`Сиды: 12`) rather than inflect a noun after them.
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
            Lang::Es => {
                format!("Semillas: {seeders}, leechers: {leechers}, cada {interval} ({duration})")
            }
            Lang::Fr => format!(
                "{seeders} seeders, {leechers} leechers, toutes les {interval} ({duration})"
            ),
            Lang::Ru => {
                format!("Сиды: {seeders}, личи: {leechers}, интервал {interval} ({duration})")
            }
            Lang::Zh => {
                format!("{seeders} 个做种者，{leechers} 个下载者，每 {interval}一次（{duration}）")
            }
        }
    }

    pub(crate) fn announce_failure(&self, error: &str, duration: &str) -> String {
        match self.lang {
            Lang::En | Lang::Es | Lang::Fr | Lang::Ru => format!("{error} ({duration})"),
            Lang::Zh => format!("{error}（{duration}）"),
        }
    }

    /// Another engine holds the data directory; never shows the token of its `instance.json`.
    pub(crate) fn already_running(&self, data_dir: &DataDir) -> String {
        let owner = InstanceInfo::read(data_dir).map(|info| (info.pid, info.url, info.web_ui));
        let dir = data_dir.root().display();
        match self.lang {
            Lang::En => {
                let who = match owner {
                    Some((pid, url, true)) => format!(
                        "It is used by a ROAL daemon (`roal serve`, process {pid}), whose web UI is at {url}"
                    ),
                    Some((pid, url, false)) => format!(
                        "It is used by a ROAL daemon (`roal run`, process {pid}, control endpoint {url})."
                    ),
                    None => "It is used by a ROAL daemon (`roal run` or `roal serve`) or a container sharing this directory.".to_owned(),
                };
                format!(
                    "ROAL is already running on this data folder:\n\n{dir}\n\n{who}\n\nOnly one ROAL may announce from a data folder at a time. Stop the other one first (Ctrl-C in its terminal, or stop its service), or start the desktop app with --data-dir <another folder>."
                )
            }
            Lang::Es => {
                let who = match owner {
                    Some((pid, url, true)) => format!(
                        "La usa un demonio de ROAL (`roal serve`, proceso {pid}), cuya interfaz web está en {url}"
                    ),
                    Some((pid, url, false)) => format!(
                        "La usa un demonio de ROAL (`roal run`, proceso {pid}, punto de control {url})."
                    ),
                    None => "La usa un demonio de ROAL (`roal run` o `roal serve`) o un contenedor que comparte esta carpeta.".to_owned(),
                };
                format!(
                    "ROAL ya se está ejecutando con esta carpeta de datos:\n\n{dir}\n\n{who}\n\nSolo un ROAL puede anunciar desde una carpeta de datos a la vez. Primero hay que detener el otro (Ctrl-C en su terminal, o deteniendo su servicio) o iniciar la aplicación de escritorio con --data-dir <otra carpeta>."
                )
            }
            Lang::Fr => {
                let who = match owner {
                    Some((pid, url, true)) => format!(
                        "Il est utilisé par un démon ROAL (`roal serve`, processus {pid}), dont l’interface web est à l’adresse {url}"
                    ),
                    Some((pid, url, false)) => format!(
                        "Il est utilisé par un démon ROAL (`roal run`, processus {pid}, point de contrôle {url})."
                    ),
                    None => "Il est utilisé par un démon ROAL (`roal run` ou `roal serve`) ou par un conteneur qui partage ce dossier.".to_owned(),
                };
                format!(
                    "ROAL est déjà en cours d’exécution sur ce dossier de données :\n\n{dir}\n\n{who}\n\nUn seul ROAL peut annoncer depuis un dossier de données à la fois. Arrêtez d’abord l’autre (Ctrl-C dans son terminal, ou arrêtez son service), ou lancez l’application avec --data-dir <un autre dossier>."
                )
            }
            Lang::Ru => {
                let who = match owner {
                    Some((pid, url, true)) => format!(
                        "Её использует демон ROAL (`roal serve`, процесс {pid}), веб-интерфейс которого доступен по адресу {url}"
                    ),
                    Some((pid, url, false)) => format!(
                        "Её использует демон ROAL (`roal run`, процесс {pid}, точка управления {url})."
                    ),
                    None => "Её использует демон ROAL (`roal run` или `roal serve`) или контейнер, которому доступна эта папка.".to_owned(),
                };
                format!(
                    "ROAL уже работает с этой папкой данных:\n\n{dir}\n\n{who}\n\nАнонсировать из одной папки данных может только один экземпляр ROAL. Сначала остановите другой (Ctrl-C в его терминале или остановкой его службы) или запустите приложение с параметром --data-dir <другая папка>."
                )
            }
            Lang::Zh => {
                let who = match owner {
                    Some((pid, url, true)) => format!(
                        "它正被 ROAL 守护进程（`roal serve`，进程 {pid}）使用，其 Web 界面位于 {url}"
                    ),
                    Some((pid, url, false)) => {
                        format!("它正被 ROAL 守护进程（`roal run`，进程 {pid}，控制端点 {url}）使用。")
                    }
                    None => {
                        "它正被 ROAL 守护进程（`roal run` 或 `roal serve`）或共享此文件夹的容器使用。"
                            .to_owned()
                    }
                };
                format!(
                    "ROAL 已在此数据文件夹上运行：\n\n{dir}\n\n{who}\n\n同一时间只能有一个 ROAL 从同一数据文件夹发送汇报。请先停止另一个（在其终端中按 Ctrl-C，或停止其服务），或使用 --data-dir <另一个文件夹> 启动桌面应用。"
                )
            }
        }
    }

    pub(crate) fn engine_failure(&self, data_dir: &DataDir, error: &roal_core::Error) -> String {
        let config_error = matches!(
            error,
            roal_core::Error::InvalidConfig(_)
                | roal_core::Error::ClientNotFound { .. }
                | roal_core::Error::InvalidProfile { .. }
        );
        let config = data_dir.config_file();
        let config = config.display();
        let intro = match self.lang {
            Lang::En => "The ROAL engine could not start:",
            Lang::Es => "El motor de ROAL no se pudo iniciar:",
            Lang::Fr => "Le moteur de ROAL n’a pas pu démarrer :",
            Lang::Ru => "Не удалось запустить движок ROAL:",
            Lang::Zh => "ROAL 引擎无法启动：",
        };
        let advice = match (self.lang, config_error) {
            (_, false) => self.data_dir_line(&data_dir.root().display().to_string()),
            (Lang::En, true) => format!(
                "Fix or delete {config} (a default one is created when it is missing), then start ROAL again."
            ),
            (Lang::Es, true) => format!(
                "Hay que corregir o eliminar {config} (si falta, se crea uno predeterminado) y volver a iniciar ROAL."
            ),
            (Lang::Fr, true) => format!(
                "Corrigez ou supprimez {config} (un fichier par défaut est créé s’il manque), puis relancez ROAL."
            ),
            (Lang::Ru, true) => format!(
                "Исправьте или удалите {config} (если его нет, создаётся файл по умолчанию), затем снова запустите ROAL."
            ),
            (Lang::Zh, true) => {
                format!("请修复或删除 {config}（缺失时会创建默认文件），然后重新启动 ROAL。")
            }
        };
        format!("{intro}\n\n{error}\n\n{advice}")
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
    about_title: "About ROAL",
    log_col_time: "Time",
    log_col_event: "Event",
    log_col_tracker: "Tracker",
    log_col_result: "Result",
    event_started: "Started",
    event_regular: "Regular",
    event_stopped: "Stopped",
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
    language: "Language:",
    system_language: "System language",
    theme: "Theme:",
    theme_system: "System theme",
    theme_light: "Light",
    theme_dark: "Dark",
    restart_hint: "Language and theme apply the next time ROAL starts",
    invalid_settings_title: "Invalid settings",
    launch_at_login_failed: "Could not change the launch at sign-in setting",
    launch_at_login_unavailable: "Launch at sign-in is not available on this system.",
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

const ES: Strings = Strings {
    lang: Lang::Es,
    menu_file: "&Archivo",
    menu_edit: "&Edición",
    menu_help: "Ay&uda",
    menu_add: "&Añadir torrents…\tCtrl+O",
    menu_start: "&Iniciar la siembra",
    menu_stop: "&Detener la siembra",
    menu_open_data_dir: "Abrir la &carpeta de datos",
    menu_close_window: "Cerrar &ventana\tCtrl+W",
    menu_quit: "&Salir\tCtrl+Q",
    menu_remove: "&Eliminar\tDel",
    menu_pause: "&Pausar",
    menu_resume: "&Reanudar",
    menu_announce_log: "Registro de &anuncios…",
    menu_select_all: "Seleccionar &todo\tCtrl+A",
    menu_settings: "&Configuración…\tCtrl+,",
    menu_about: "&Acerca de ROAL",
    tool_start: "Iniciar",
    tool_stop: "Detener",
    tool_add: "Añadir…",
    tool_remove: "Eliminar",
    tool_settings: "Configuración…",
    tip_start: "Iniciar la siembra",
    tip_stop: "Detener la siembra",
    tip_add: "Añadir archivos .torrent",
    tip_remove: "Eliminar los torrents seleccionados",
    tip_settings: "Abrir la configuración",
    col_name: "Nombre",
    col_status: "Estado",
    col_speed: "Velocidad",
    col_uploaded: "Subido",
    col_peers: "Pares",
    status_seeding: "Sembrando",
    status_queued: "En cola",
    status_paused: "En pausa",
    status_stopped: "Detenido",
    not_seeding: "Siembra detenida",
    tray_show: "Mostrar ROAL",
    tray_hide: "Ocultar ROAL",
    tray_quitting: "Saliendo…",
    add_dialog_title: "Añadir torrents",
    torrent_files: "Archivos torrent (*.torrent)|*.torrent",
    remove_title: "Eliminar torrents",
    remove_button: "Eliminar",
    cancel: "Cancelar",
    still_running_title: "ROAL sigue en ejecución",
    still_running_tray: "La siembra continúa en segundo plano. El icono de ROAL del área de notificación permite volver a abrir la ventana o salir.",
    still_running_menu_bar: "La siembra continúa en segundo plano. El icono de ROAL de la barra de menús permite volver a abrir la ventana o salir.",
    error_title: "ROAL",
    cannot_start_title: "ROAL no se pudo iniciar",
    already_running_title: "ROAL ya está en ejecución",
    cannot_start_seeding: "No se pudo iniciar la siembra",
    cannot_stop_seeding: "No se pudo detener la siembra",
    cannot_remove: "No se pudo eliminar el torrent",
    cannot_pause: "No se pudo pausar el torrent",
    cannot_resume: "No se pudo reanudar el torrent",
    cannot_open_data_dir: "No se pudo abrir la carpeta de datos.",
    cannot_save_settings: "No se pudo guardar la configuración",
    no_data_dir: "No se puede determinar la carpeta de datos de este sistema: hay que iniciar ROAL con --data-dir <carpeta> o definir ROAL_DATA_DIR.",
    about_description: "Comunica una subida simulada a los rastreadores BitTorrent.",
    about_title: "Acerca de ROAL",
    log_col_time: "Hora",
    log_col_event: "Evento",
    log_col_tracker: "Rastreador",
    log_col_result: "Resultado",
    event_started: "Inicio",
    event_regular: "Periódico",
    event_stopped: "Detención",
    close: "Cerrar",
    settings_title: "Configuración",
    group_seeding: "Siembra",
    group_network: "Red",
    group_application: "Aplicación",
    min_rate: "Velocidad de subida mínima:",
    max_rate: "Velocidad de subida máxima:",
    rate_unit: "kB/s",
    simultaneous_seeds: "Torrents sembrados a la vez:",
    client: "Cliente emulado:",
    ratio_target: "Detener al alcanzar el ratio:",
    ratio_unlimited: "Ilimitado",
    keep_zero_leechers: "Seguir sembrando los torrents sin leechers",
    proxy: "Proxy:",
    proxy_hint: "Vacío para una conexión directa; p. ej., socks5://127.0.0.1:1080",
    launch_at_login: "Abrir ROAL al iniciar sesión",
    start_minimized: "Iniciar minimizado en el área de notificación",
    seed_on_launch: "Iniciar la siembra al abrir ROAL",
    language: "Idioma:",
    system_language: "Idioma del sistema",
    theme: "Tema:",
    theme_system: "Tema del sistema",
    theme_light: "Claro",
    theme_dark: "Oscuro",
    restart_hint: "El idioma y el tema se aplican la próxima vez que se abra ROAL",
    invalid_settings_title: "Configuración no válida",
    launch_at_login_failed: "No se pudo cambiar la apertura al iniciar sesión",
    launch_at_login_unavailable: "La apertura al iniciar sesión no está disponible en este sistema.",
    err_min_above_max: "La velocidad de subida máxima debe ser mayor o igual que la mínima.",
    err_proxy: "El proxy debe ser una URL http://, https:// o socks5://.",
    engine_not_responding: "El motor no responde.",
    ok: "Aceptar",
    cannot_add_several: "No se pudieron añadir algunos torrents",
    notice_title: "ROAL",
    err_not_torrent: "No es un archivo .torrent.",
    err_network_path: "El archivo está en un recurso compartido de red: primero hay que copiarlo a este equipo.",
    err_not_found: "El archivo no existe.",
    err_not_a_file: "No es un archivo.",
    err_too_large: "El archivo es demasiado grande para ser un archivo .torrent.",
    err_read: "No se pudo leer el archivo",
};

const FR: Strings = Strings {
    lang: Lang::Fr,
    menu_file: "&Fichier",
    menu_edit: "&Édition",
    menu_help: "&Aide",
    menu_add: "&Ajouter des torrents…\tCtrl+O",
    menu_start: "&Démarrer le partage",
    menu_stop: "Arrê&ter le partage",
    menu_open_data_dir: "&Ouvrir le dossier de données",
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
    about_title: "À propos de ROAL",
    log_col_time: "Heure",
    log_col_event: "Événement",
    log_col_tracker: "Tracker",
    log_col_result: "Résultat",
    event_started: "Démarrage",
    event_regular: "Régulière",
    event_stopped: "Arrêt",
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
    language: "Langue :",
    system_language: "Langue du système",
    theme: "Thème :",
    theme_system: "Thème du système",
    theme_light: "Clair",
    theme_dark: "Sombre",
    restart_hint: "La langue et le thème s’appliquent au prochain lancement de ROAL",
    invalid_settings_title: "Paramètres invalides",
    launch_at_login_failed: "Impossible de modifier le lancement à l’ouverture de session",
    launch_at_login_unavailable: "Le lancement à l’ouverture de session n’est pas disponible sur ce système.",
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

const RU: Strings = Strings {
    lang: Lang::Ru,
    menu_file: "&Файл",
    menu_edit: "&Правка",
    menu_help: "&Справка",
    menu_add: "Добавить &торренты…\tCtrl+O",
    menu_start: "&Запустить раздачу",
    menu_stop: "&Остановить раздачу",
    menu_open_data_dir: "Открыть папку &данных",
    menu_close_window: "За&крыть окно\tCtrl+W",
    menu_quit: "&Выход\tCtrl+Q",
    menu_remove: "&Удалить\tDel",
    menu_pause: "&Приостановить",
    menu_resume: "&Возобновить",
    menu_announce_log: "&Журнал анонсов…",
    menu_select_all: "Выделить &всё\tCtrl+A",
    menu_settings: "&Настройки…\tCtrl+,",
    menu_about: "&О программе ROAL",
    tool_start: "Запустить",
    tool_stop: "Остановить",
    tool_add: "Добавить…",
    tool_remove: "Удалить",
    tool_settings: "Настройки…",
    tip_start: "Запустить раздачу",
    tip_stop: "Остановить раздачу",
    tip_add: "Добавить файлы .torrent",
    tip_remove: "Удалить выбранные торренты",
    tip_settings: "Открыть настройки",
    col_name: "Имя",
    col_status: "Состояние",
    col_speed: "Скорость",
    col_uploaded: "Отдано",
    col_peers: "Пиры",
    status_seeding: "Раздаётся",
    status_queued: "В очереди",
    status_paused: "Приостановлен",
    status_stopped: "Остановлен",
    not_seeding: "Раздача остановлена",
    tray_show: "Показать ROAL",
    tray_hide: "Скрыть ROAL",
    tray_quitting: "Завершение работы…",
    add_dialog_title: "Добавить торренты",
    torrent_files: "Файлы торрентов (*.torrent)|*.torrent",
    remove_title: "Удаление торрентов",
    remove_button: "Удалить",
    cancel: "Отмена",
    still_running_title: "ROAL продолжает работать",
    still_running_tray: "Раздача продолжается в фоновом режиме. Чтобы снова открыть окно или выйти, воспользуйтесь значком ROAL в области уведомлений.",
    still_running_menu_bar: "Раздача продолжается в фоновом режиме. Чтобы снова открыть окно или выйти, воспользуйтесь значком ROAL в строке меню.",
    error_title: "ROAL",
    cannot_start_title: "Не удалось запустить ROAL",
    already_running_title: "ROAL уже запущен",
    cannot_start_seeding: "Не удалось запустить раздачу",
    cannot_stop_seeding: "Не удалось остановить раздачу",
    cannot_remove: "Не удалось удалить торрент",
    cannot_pause: "Не удалось приостановить торрент",
    cannot_resume: "Не удалось возобновить торрент",
    cannot_open_data_dir: "Не удалось открыть папку данных.",
    cannot_save_settings: "Не удалось сохранить настройки",
    no_data_dir: "Не удаётся определить папку данных в этой системе: запустите ROAL с параметром --data-dir <папка> или задайте переменную ROAL_DATA_DIR.",
    about_description: "Сообщает трекерам BitTorrent об имитируемой отдаче.",
    about_title: "О программе ROAL",
    log_col_time: "Время",
    log_col_event: "Событие",
    log_col_tracker: "Трекер",
    log_col_result: "Результат",
    event_started: "Запуск",
    event_regular: "Обычный",
    event_stopped: "Остановка",
    close: "Закрыть",
    settings_title: "Настройки",
    group_seeding: "Раздача",
    group_network: "Сеть",
    group_application: "Приложение",
    min_rate: "Минимальная скорость отдачи:",
    max_rate: "Максимальная скорость отдачи:",
    rate_unit: "КБ/с",
    simultaneous_seeds: "Одновременных раздач:",
    client: "Эмулируемый клиент:",
    ratio_target: "Остановить при рейтинге:",
    ratio_unlimited: "Без ограничений",
    keep_zero_leechers: "Продолжать раздавать торренты без личей",
    proxy: "Прокси:",
    proxy_hint: "Пусто для прямого подключения, например socks5://127.0.0.1:1080",
    launch_at_login: "Запускать ROAL при входе в систему",
    start_minimized: "Запускать свёрнутым в область уведомлений",
    seed_on_launch: "Начинать раздачу при запуске ROAL",
    language: "Язык:",
    system_language: "Язык системы",
    theme: "Тема:",
    theme_system: "Системная тема",
    theme_light: "Светлая",
    theme_dark: "Тёмная",
    restart_hint: "Язык и тема применяются при следующем запуске ROAL",
    invalid_settings_title: "Недопустимые настройки",
    launch_at_login_failed: "Не удалось изменить запуск при входе в систему",
    launch_at_login_unavailable: "Запуск при входе в систему здесь не поддерживается.",
    err_min_above_max: "Максимальная скорость отдачи должна быть не меньше минимальной.",
    err_proxy: "Прокси должен быть задан URL-адресом http://, https:// или socks5://.",
    engine_not_responding: "Движок не отвечает.",
    ok: "ОК",
    cannot_add_several: "Не удалось добавить некоторые торренты",
    notice_title: "ROAL",
    err_not_torrent: "Это не файл .torrent.",
    err_network_path: "Файл находится в общей сетевой папке: сначала скопируйте его на этот компьютер.",
    err_not_found: "Файл не существует.",
    err_not_a_file: "Это не файл.",
    err_too_large: "Файл слишком велик для файла .torrent.",
    err_read: "Не удалось прочитать файл",
};

const ZH: Strings = Strings {
    lang: Lang::Zh,
    menu_file: "文件(&F)",
    menu_edit: "编辑(&E)",
    menu_help: "帮助(&H)",
    menu_add: "添加 Torrent(&A)…\tCtrl+O",
    menu_start: "开始做种(&S)",
    menu_stop: "停止做种(&T)",
    menu_open_data_dir: "打开数据文件夹(&D)",
    menu_close_window: "关闭窗口(&C)\tCtrl+W",
    menu_quit: "退出(&Q)\tCtrl+Q",
    menu_remove: "删除(&R)\tDel",
    menu_pause: "暂停(&P)",
    menu_resume: "继续(&U)",
    menu_announce_log: "汇报日志(&L)…",
    menu_select_all: "全选(&A)\tCtrl+A",
    menu_settings: "设置(&S)…\tCtrl+,",
    menu_about: "关于 ROAL(&A)",
    tool_start: "开始",
    tool_stop: "停止",
    tool_add: "添加…",
    tool_remove: "删除",
    tool_settings: "设置…",
    tip_start: "开始做种",
    tip_stop: "停止做种",
    tip_add: "添加 .torrent 文件",
    tip_remove: "删除所选 Torrent",
    tip_settings: "打开设置",
    col_name: "名称",
    col_status: "状态",
    col_speed: "速度",
    col_uploaded: "已上传",
    col_peers: "用户",
    status_seeding: "做种",
    status_queued: "排队",
    status_paused: "已暂停",
    status_stopped: "已停止",
    not_seeding: "未在做种",
    tray_show: "显示 ROAL",
    tray_hide: "隐藏 ROAL",
    tray_quitting: "正在退出…",
    add_dialog_title: "添加 Torrent",
    torrent_files: "Torrent 文件 (*.torrent)|*.torrent",
    remove_title: "删除 Torrent",
    remove_button: "删除",
    cancel: "取消",
    still_running_title: "ROAL 仍在运行",
    still_running_tray: "做种将在后台继续。可通过通知区域中的 ROAL 图标重新打开窗口或退出。",
    still_running_menu_bar: "做种将在后台继续。可通过菜单栏中的 ROAL 图标重新打开窗口或退出。",
    error_title: "ROAL",
    cannot_start_title: "ROAL 无法启动",
    already_running_title: "ROAL 已在运行",
    cannot_start_seeding: "无法开始做种",
    cannot_stop_seeding: "无法停止做种",
    cannot_remove: "无法删除 Torrent",
    cannot_pause: "无法暂停 Torrent",
    cannot_resume: "无法继续 Torrent",
    cannot_open_data_dir: "无法打开数据文件夹。",
    cannot_save_settings: "无法保存设置",
    no_data_dir: "无法确定此系统的数据文件夹：请使用 --data-dir <文件夹> 启动 ROAL，或设置 ROAL_DATA_DIR。",
    about_description: "向 BitTorrent Tracker 汇报模拟的上传量。",
    about_title: "关于 ROAL",
    log_col_time: "时间",
    log_col_event: "事件",
    log_col_tracker: "Tracker",
    log_col_result: "结果",
    event_started: "开始",
    event_regular: "常规",
    event_stopped: "停止",
    close: "关闭",
    settings_title: "设置",
    group_seeding: "做种",
    group_network: "网络",
    group_application: "应用程序",
    min_rate: "最小上传速度：",
    max_rate: "最大上传速度：",
    rate_unit: "KB/s",
    simultaneous_seeds: "同时做种数：",
    client: "模拟的客户端：",
    ratio_target: "达到分享率时停止：",
    ratio_unlimited: "无限制",
    keep_zero_leechers: "继续做种没有下载者的 Torrent",
    proxy: "代理：",
    proxy_hint: "留空表示直接连接，例如 socks5://127.0.0.1:1080",
    launch_at_login: "登录时启动 ROAL",
    start_minimized: "启动时最小化到通知区域",
    seed_on_launch: "ROAL 启动时开始做种",
    language: "语言：",
    system_language: "跟随系统",
    theme: "主题：",
    theme_system: "跟随系统",
    theme_light: "浅色",
    theme_dark: "深色",
    restart_hint: "语言和主题将在下次启动 ROAL 时生效",
    invalid_settings_title: "设置无效",
    launch_at_login_failed: "无法更改登录时启动的设置",
    launch_at_login_unavailable: "此系统不支持登录时启动。",
    err_min_above_max: "最大上传速度必须大于或等于最小上传速度。",
    err_proxy: "代理必须是 http://、https:// 或 socks5:// URL。",
    engine_not_responding: "引擎没有响应。",
    ok: "确定",
    cannot_add_several: "部分 Torrent 无法添加",
    notice_title: "ROAL",
    err_not_torrent: "这不是 .torrent 文件。",
    err_network_path: "该文件位于网络共享中：请先将其复制到此计算机。",
    err_not_found: "文件不存在。",
    err_not_a_file: "这不是文件。",
    err_too_large: "文件过大，不可能是 .torrent 文件。",
    err_read: "无法读取文件",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_selection() {
        let cases: [(Lang, &[&str]); 5] = [
            (
                Lang::Es,
                &["es", "es-ES", "es_MX.UTF-8", "ES-419", "es_ES@euro"],
            ),
            (
                Lang::Fr,
                &["fr", "fr-FR", "fr_CA.UTF-8", "FR-be", "fr@euro"],
            ),
            (Lang::Ru, &["ru", "ru-RU", "ru_UA.UTF-8", "RU"]),
            (
                Lang::Zh,
                &[
                    "zh",
                    "zh-CN",
                    "zh_CN.UTF-8",
                    "zh-Hans-CN",
                    "zh_TW.UTF-8",
                    "zh-Hant-HK",
                    "zh_SG",
                ],
            ),
            (
                Lang::En,
                &[
                    "en-US", "de_DE", "C", "POSIX", "", "fry", "frr-DE", "est", "rue", "zha",
                ],
            ),
        ];
        for (lang, locales) in cases {
            for locale in locales {
                assert_eq!(Lang::from_locale(locale), lang, "{locale}");
            }
        }
    }

    #[test]
    fn the_language_chosen_in_the_settings_wins_over_the_system() {
        for lang in Lang::ALL {
            assert_eq!(Lang::resolve(Some(lang), Some("fr_FR.UTF-8")), lang);
            assert_eq!(Lang::resolve(Some(lang), None), lang);
        }
        assert_eq!(Lang::resolve(None, Some("fr_FR.UTF-8")), Lang::Fr);
        assert_eq!(Lang::resolve(None, Some("zh-Hans-CN")), Lang::Zh);
        assert_eq!(Lang::resolve(None, Some("de_DE")), Lang::En);
        assert_eq!(Lang::resolve(None, None), Lang::En);
    }

    #[test]
    fn codes_and_native_names() {
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        for unknown in ["", "de", "EN", "fr-FR", "zh_CN", "auto"] {
            assert_eq!(Lang::from_code(unknown), None, "{unknown}");
        }
        assert_eq!(
            Lang::ALL.map(Lang::native_name),
            ["English", "Español", "Français", "Русский", "简体中文"]
        );
    }

    #[test]
    fn every_language_is_complete_and_distinct() {
        let en = strings(Lang::En);
        for lang in Lang::ALL {
            let s = strings(lang);
            assert_eq!(s.lang, lang);
            assert!(s.torrent_files.ends_with("|*.torrent"), "{lang:?}");
            if lang == Lang::En {
                continue;
            }
            for (a, b) in [
                (en.menu_add, s.menu_add),
                (en.menu_quit, s.menu_quit),
                (en.menu_settings, s.menu_settings),
                (en.menu_remove, s.menu_remove),
                (en.menu_pause, s.menu_pause),
                (en.menu_resume, s.menu_resume),
                (en.menu_announce_log, s.menu_announce_log),
                (en.menu_select_all, s.menu_select_all),
                (en.menu_close_window, s.menu_close_window),
            ] {
                assert_ne!(a, b, "{lang:?}");
                assert_eq!(
                    a.split_once('\t').map(|p| p.1),
                    b.split_once('\t').map(|p| p.1),
                    "{lang:?}"
                );
            }
        }
        for (index, a) in Lang::ALL.into_iter().enumerate() {
            for b in Lang::ALL.into_iter().skip(index + 1) {
                let (a, b) = (strings(a), strings(b));
                for (x, y) in [
                    (a.menu_file, b.menu_file),
                    (a.status_seeding, b.status_seeding),
                    (a.settings_title, b.settings_title),
                    (a.about_description, b.about_description),
                    (a.language, b.language),
                    (a.system_language, b.system_language),
                    (a.restart_hint, b.restart_hint),
                ] {
                    assert_ne!(x, y, "{:?} and {:?}", a.lang, b.lang);
                }
            }
        }
    }

    #[test]
    fn settings_labels_end_with_the_colon_of_the_language() {
        for lang in Lang::ALL {
            let s = strings(lang);
            let colon = match lang {
                Lang::En | Lang::Es | Lang::Ru => ":",
                Lang::Fr => " :",
                Lang::Zh => "：",
            };
            for label in [
                s.min_rate,
                s.max_rate,
                s.simultaneous_seeds,
                s.client,
                s.ratio_target,
                s.proxy,
                s.language,
                s.theme,
            ] {
                let text = label.strip_suffix(colon);
                assert!(
                    text.is_some_and(|text| !text.ends_with(char::is_whitespace)),
                    "{lang:?}: {label}"
                );
            }
        }
    }

    fn mnemonic(label: &str) -> Option<char> {
        let (_, after) = label.split_once('&')?;
        if after.contains('&') {
            return None;
        }
        after
            .chars()
            .next()
            .map(|c| c.to_lowercase().next().unwrap_or(c))
    }

    #[test]
    fn mnemonics_are_unique_in_each_menu() {
        for lang in Lang::ALL {
            let s = strings(lang);
            // Menu bar, File, Edit, Help, list context menu, tray menu.
            let menus: [&[&str]; 6] = [
                &[s.menu_file, s.menu_edit, s.menu_help],
                &[
                    s.menu_add,
                    s.menu_start,
                    s.menu_stop,
                    s.menu_open_data_dir,
                    s.menu_close_window,
                    s.menu_quit,
                ],
                &[s.menu_remove, s.menu_select_all, s.menu_settings],
                &[s.menu_about],
                &[
                    s.menu_pause,
                    s.menu_resume,
                    s.menu_announce_log,
                    s.menu_remove,
                    s.menu_open_data_dir,
                ],
                &[s.menu_start, s.menu_stop, s.menu_open_data_dir, s.menu_quit],
            ];
            for menu in menus {
                let mut keys: Vec<char> = menu
                    .iter()
                    .map(|label| {
                        let key = mnemonic(label);
                        assert!(key.is_some_and(char::is_alphanumeric), "{label}");
                        key.unwrap_or_default()
                    })
                    .collect();
                keys.sort_unstable();
                keys.dedup();
                assert_eq!(keys.len(), menu.len(), "{lang:?}: {menu:?}");
            }
            if lang == Lang::Zh {
                for label in [s.menu_file, s.menu_add, s.menu_settings, s.menu_about] {
                    let key = mnemonic(label).unwrap_or_default();
                    assert!(key.is_ascii_lowercase(), "{label}");
                    assert!(label.contains(&format!("(&{})", key.to_ascii_uppercase())));
                }
            }
        }
    }

    #[test]
    fn plural_categories() {
        let singular_and_plural: [(Lang, &[usize], &[usize]); 3] = [
            (Lang::En, &[1], &[0, 2, 11, 21, 101]),
            (Lang::Es, &[1], &[0, 2, 11, 21, 101]),
            (Lang::Fr, &[0, 1], &[2, 11, 21, 101]),
        ];
        for (lang, one, other) in singular_and_plural {
            for &n in one {
                assert_eq!(lang.plural(n), Plural::One, "{lang:?} {n}");
            }
            for &n in other {
                assert_eq!(lang.plural(n), Plural::Other, "{lang:?} {n}");
            }
        }
        for n in [1, 21, 31, 101, 1001] {
            assert_eq!(Lang::Ru.plural(n), Plural::One, "{n}");
        }
        for n in [2, 3, 4, 22, 24, 102, 1004] {
            assert_eq!(Lang::Ru.plural(n), Plural::Few, "{n}");
        }
        for n in [
            0, 5, 9, 10, 11, 12, 13, 14, 15, 19, 20, 25, 100, 111, 112, 114, 211,
        ] {
            assert_eq!(Lang::Ru.plural(n), Plural::Many, "{n}");
        }
        for n in [0, 1, 2, 5, 21] {
            assert_eq!(Lang::Zh.plural(n), Plural::Other, "{n}");
        }
    }

    #[test]
    fn parametrised_strings() {
        let [en, es, fr, ru, zh] = Lang::ALL.map(strings);
        assert_eq!(en.torrent_count(0), "0 torrents");
        assert_eq!(en.torrent_count(1), "1 torrent");
        assert_eq!(en.torrent_count(12), "12 torrents");
        assert_eq!(es.torrent_count(0), "0 torrents");
        assert_eq!(es.torrent_count(1), "1 torrent");
        assert_eq!(fr.torrent_count(0), "0 torrent");
        assert_eq!(fr.torrent_count(1), "1 torrent");
        assert_eq!(fr.torrent_count(2), "2 torrents");
        assert_eq!(ru.torrent_count(1), "1 торрент");
        assert_eq!(ru.torrent_count(3), "3 торрента");
        assert_eq!(ru.torrent_count(5), "5 торрентов");
        assert_eq!(ru.torrent_count(11), "11 торрентов");
        assert_eq!(ru.torrent_count(21), "21 торрент");
        assert_eq!(zh.torrent_count(3), "3 个 Torrent");
        assert_eq!(en.session_uploaded("1.2 MB"), "Session: 1.2 MB");
        assert_eq!(fr.session_uploaded("1,2 Mo"), "Session : 1,2 Mo");
        assert_eq!(zh.session_uploaded("1.2 MB"), "本次会话：1.2 MB");
        assert!(
            en.remove_question(&["a.iso"])
                .starts_with("Remove «a.iso»?")
        );
        assert!(
            en.remove_question(&["a", "b"])
                .starts_with("Remove 2 torrents?\n")
        );
        assert!(
            es.remove_question(&["a.iso"])
                .starts_with("¿Eliminar «a.iso»?")
        );
        assert!(
            fr.remove_question(&["a", "b"])
                .starts_with("Retirer 2 torrents ?")
        );
        let many = ["a"; 22];
        assert!(
            ru.remove_question(&many)
                .starts_with("Удалить 22 торрента?")
        );
        assert!(
            ru.remove_question(&many[..21])
                .starts_with("Удалить 21 торрент?")
        );
        assert!(
            zh.remove_question(&["a", "b"])
                .starts_with("删除 2 个 Torrent？")
        );
        assert!(en.tray_tooltip(false, "").contains("not seeding"));
        assert!(fr.tray_tooltip(true, "1,0 ko/s").contains("1,0 ko/s"));
        assert_eq!(
            en.restart_required("qBittorrent 5.1.0"),
            "qBittorrent 5.1.0 (restart seeding to apply)"
        );
        assert_eq!(
            zh.restart_required("qBittorrent 5.1.0"),
            "qBittorrent 5.1.0（重新开始做种后生效）"
        );
        assert_eq!(en.log_title("a.iso"), "Announce Log — a.iso");
        assert_eq!(fr.log_title("a.iso"), "Journal des annonces — a.iso");
        assert_eq!(zh.announce_failure("timeout", "84 ms"), "timeout（84 ms）");
        assert_eq!(ru.announce_failure("timeout", "84 мс"), "timeout (84 мс)");
    }

    #[test]
    fn config_errors_point_at_config_json() {
        let data_dir = DataDir::new("conf");
        let error = roal_core::Error::InvalidConfig("minUploadRate must be positive".into());
        for lang in Lang::ALL {
            let message = strings(lang).engine_failure(&data_dir, &error);
            assert!(message.contains("minUploadRate must be positive"));
            assert!(message.contains(&data_dir.config_file().display().to_string()));
        }
        let other = strings(Lang::En).engine_failure(&data_dir, &roal_core::Error::EngineStopped);
        let line = format!("Data folder: {}", data_dir.root().display());
        assert!(other.contains(&line), "{other}");
    }

    #[test]
    fn already_running_names_the_daemon_when_it_can() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = DataDir::new(dir.path());
        let en = strings(Lang::En);
        let generic = en.already_running(&data_dir);
        assert!(generic.contains(&dir.path().display().to_string()));
        assert!(generic.contains("roal run"), "{generic}");
        assert!(generic.contains("--data-dir"), "{generic}");

        std::fs::write(
            data_dir.instance_file(),
            r#"{"pid":4242,"url":"http://127.0.0.1:8080/","token":"secret","startedAt":"2026-01-01T00:00:00Z","version":"0.5.4","webUi":true}"#,
        )
        .unwrap();
        for lang in Lang::ALL {
            let named = strings(lang).already_running(&data_dir);
            assert!(named.contains("4242"), "{named}");
            assert!(named.contains("http://127.0.0.1:8080/"), "{named}");
            assert!(!named.contains("secret"), "the token is never shown");
        }

        std::fs::write(
            data_dir.instance_file(),
            r#"{"pid":7,"url":"http://127.0.0.1:5000/","token":"t","startedAt":"2026-01-01T00:00:00Z","version":"0.5.4","webUi":false}"#,
        )
        .unwrap();
        assert!(
            en.already_running(&data_dir)
                .contains("control endpoint http://127.0.0.1:5000/")
        );
    }

    #[test]
    fn number_formats() {
        let formats = Lang::ALL.map(|lang| (lang.decimal_separator(), lang.digit_grouping()));
        assert_eq!(
            formats,
            [
                ('.', (',', 4)),
                (',', ('.', 5)),
                (',', ('\u{202f}', 4)),
                (',', ('\u{a0}', 4)),
                ('.', (',', 4)),
            ]
        );
    }
}
