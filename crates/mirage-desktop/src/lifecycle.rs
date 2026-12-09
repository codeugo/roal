//! Shutdown sequencing and the startup failure messages.
//!
//! Quit (menu, tray, Ctrl/Cmd+Q, `--quit` from a second launch): the window and tray icon say
//! "Quitting…", the engine shuts down in the background (sending the `stopped` announces),
//! bounded by [`SHUTDOWN_TIMEOUT`], then the event loop ends. When the OS ends the user session
//! (Windows logoff / shutdown, macOS logout), the engine is shut down synchronously instead,
//! bounded by [`SESSION_END_TIMEOUT`], because the process is killed soon after. [`Phase`]
//! makes both paths agree: a session end during a quit waits for that quit's shutdown.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use mirage_core::DataDir;

use crate::i18n::Lang;

/// Upper bound on the graceful shutdown (the engine itself bounds its `stopped` announces to
/// 10 s by default).
pub(crate) const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(15);

/// Upper bound on the shutdown when the OS ends the user session: Windows reports an app that
/// takes more than about 5 s to handle `WM_ENDSESSION` as blocking the shutdown.
pub(crate) const SESSION_END_TIMEOUT: Duration = Duration::from_secs(4);

/// Where the app is in its lifetime, as seen by the quit logic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Phase {
    /// Normal operation.
    Running = 0,
    /// A quit was requested; the engine is shutting down.
    ShuttingDown = 1,
    /// The engine is down.
    Done = 2,
}

/// [`Phase`], shared between the UI thread and the engine runtime.
#[derive(Debug)]
pub(crate) struct Lifecycle(AtomicU8);

impl Default for Lifecycle {
    fn default() -> Self {
        Self(AtomicU8::new(Phase::Running as u8))
    }
}

impl Lifecycle {
    /// The current phase.
    pub(crate) fn phase(&self) -> Phase {
        match self.0.load(Ordering::Acquire) {
            0 => Phase::Running,
            1 => Phase::ShuttingDown,
            _ => Phase::Done,
        }
    }

    /// Moves from `Running` to `ShuttingDown`; `false` if a shutdown already started.
    pub(crate) fn begin_shutdown(&self) -> bool {
        self.0
            .compare_exchange(
                Phase::Running as u8,
                Phase::ShuttingDown as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    /// Marks the shutdown as complete.
    pub(crate) fn finish_shutdown(&self) {
        self.0.store(Phase::Done as u8, Ordering::Release);
    }
}

/// The dialog text when another engine (a `mirage run` daemon, typically) holds the data
/// directory. Names it (process id and URL) when its `instance.json` tells who it is; never shows
/// the token that file also holds.
pub(crate) fn already_running_message(data_dir: &DataDir, lang: Lang) -> String {
    let owner = std::fs::read(data_dir.instance_file())
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|info| {
            let pid = info.get("pid")?.as_u64()?;
            let url = info.get("url")?.as_str()?.to_owned();
            let web_ui = info.get("webUi").and_then(serde_json::Value::as_bool) == Some(true);
            Some((pid, url, web_ui))
        });
    let dir = data_dir.root().display();
    match lang {
        Lang::En => {
            let who = match owner {
                Some((pid, url, true)) => format!(
                    "It is used by a Mirage daemon (`mirage serve`, process {pid}), whose web UI is at {url}"
                ),
                Some((pid, url, false)) => format!(
                    "It is used by a Mirage daemon (`mirage run`, process {pid}, control endpoint {url})."
                ),
                None => "It is used by a Mirage daemon (`mirage run` or `mirage serve`) or a container sharing this directory.".to_owned(),
            };
            format!(
                "Mirage is already running on this data folder:\n\n{dir}\n\n{who}\n\nOnly one Mirage may announce from a data folder at a time. Stop the other one first (Ctrl-C in its terminal, or stop its service), or start the desktop app with --data-dir <another folder>."
            )
        }
        Lang::Fr => {
            let who = match owner {
                Some((pid, url, true)) => format!(
                    "Il est utilisé par un démon Mirage (`mirage serve`, processus {pid}), dont l’interface web est à l’adresse {url}"
                ),
                Some((pid, url, false)) => format!(
                    "Il est utilisé par un démon Mirage (`mirage run`, processus {pid}, point de contrôle {url})."
                ),
                None => "Il est utilisé par un démon Mirage (`mirage run` ou `mirage serve`) ou par un conteneur qui partage ce dossier.".to_owned(),
            };
            format!(
                "Mirage est déjà en cours d’exécution sur ce dossier de données :\n\n{dir}\n\n{who}\n\nUn seul Mirage peut annoncer depuis un dossier de données à la fois. Arrêtez d’abord l’autre (Ctrl-C dans son terminal, ou arrêtez son service), ou lancez l’application avec --data-dir <un autre dossier>."
            )
        }
    }
}

/// The dialog text when the engine cannot start for another reason; configuration errors point
/// at `config.json`.
pub(crate) fn engine_failure_message(
    data_dir: &DataDir,
    error: &mirage_core::Error,
    lang: Lang,
) -> String {
    let config_error = matches!(
        error,
        mirage_core::Error::InvalidConfig(_)
            | mirage_core::Error::ClientNotFound { .. }
            | mirage_core::Error::InvalidProfile { .. }
    );
    let config = data_dir.config_file();
    let root = data_dir.root().display();
    match (lang, config_error) {
        (Lang::En, true) => format!(
            "The Mirage engine could not start:\n\n{error}\n\nFix or delete {} (a default one is created when it is missing), then start Mirage again.",
            config.display()
        ),
        (Lang::En, false) => {
            format!("The Mirage engine could not start:\n\n{error}\n\nData folder: {root}")
        }
        (Lang::Fr, true) => format!(
            "Le moteur de Mirage n’a pas pu démarrer :\n\n{error}\n\nCorrigez ou supprimez {} (un fichier par défaut est créé s’il manque), puis relancez Mirage.",
            config.display()
        ),
        (Lang::Fr, false) => format!(
            "Le moteur de Mirage n’a pas pu démarrer :\n\n{error}\n\nDossier de données : {root}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_errors_point_at_config_json() {
        let data_dir = DataDir::new("conf");
        let error = mirage_core::Error::InvalidConfig("minUploadRate must be positive".into());
        for lang in [Lang::En, Lang::Fr] {
            let message = engine_failure_message(&data_dir, &error, lang);
            assert!(message.contains("minUploadRate must be positive"));
            assert!(message.contains(&data_dir.config_file().display().to_string()));
        }
        let other = engine_failure_message(&data_dir, &mirage_core::Error::EngineStopped, Lang::En);
        assert!(other.contains("Data folder: conf"), "{other}");
    }

    #[test]
    fn already_running_names_the_daemon_when_it_can() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = DataDir::new(dir.path());
        let generic = already_running_message(&data_dir, Lang::En);
        assert!(generic.contains(&dir.path().display().to_string()));
        assert!(generic.contains("mirage run"), "{generic}");
        assert!(generic.contains("--data-dir"), "{generic}");

        std::fs::write(
            data_dir.instance_file(),
            r#"{"pid":4242,"url":"http://127.0.0.1:8080/","token":"secret","webUi":true}"#,
        )
        .unwrap();
        for lang in [Lang::En, Lang::Fr] {
            let named = already_running_message(&data_dir, lang);
            assert!(named.contains("4242"), "{named}");
            assert!(named.contains("http://127.0.0.1:8080/"), "{named}");
            assert!(!named.contains("secret"), "the token is never shown");
        }

        std::fs::write(
            data_dir.instance_file(),
            r#"{"pid":7,"url":"http://127.0.0.1:5000/","webUi":false}"#,
        )
        .unwrap();
        assert!(
            already_running_message(&data_dir, Lang::En)
                .contains("control endpoint http://127.0.0.1:5000/")
        );
    }

    #[test]
    fn phases() {
        let lifecycle = Lifecycle::default();
        assert_eq!(lifecycle.phase(), Phase::Running);
        assert!(lifecycle.begin_shutdown());
        assert!(!lifecycle.begin_shutdown());
        assert_eq!(lifecycle.phase(), Phase::ShuttingDown);
        lifecycle.finish_shutdown();
        assert_eq!(lifecycle.phase(), Phase::Done);
        assert!(!lifecycle.begin_shutdown());
    }
}
