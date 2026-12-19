//! The native user interface (wxWidgets through wxdragon).
//!
//! [`run`] starts the toolkit, the engine and the window, and returns the process exit code.
//! Engine messages reach the UI thread through [`sink`]: they are queued on a channel and a
//! single `pump` is scheduled on the UI thread with `call_after` until it has drained them.

mod announce_log_dialog;
mod app;
mod dialogs;
mod icons;
mod ids;
mod settings_dialog;
mod tray;
mod window;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use roal_core::DataDir;
use wxdragon::prelude::*;

use crate::bridge::{Bridge, Message, Runtime, Sink};
use crate::cli::LaunchArgs;
use crate::i18n::{self, tr};
use crate::instance;
use crate::lifecycle;
use crate::model::Model;
use crate::settings::{SettingsStore, Theme};

/// Runs the app until it quits, on the data directory and its desktop settings (absent when
/// the system has no data directory). `server` serves second launches (absent when the
/// single-instance setup failed). A start-up failure shows a dialog and exits with status 1.
pub(crate) fn run(
    args: LaunchArgs,
    data: Option<(DataDir, SettingsStore)>,
    server: Option<instance::Server>,
) {
    let result = wxdragon::main(move |wx| {
        if let Err(message) = start(wx, &args, data, server) {
            fatal(&message.0, &message.1);
        }
    });
    if let Err(error) = result {
        tracing::warn!(%error, "the event loop ended with an error");
    }
    // Drop the controller (and with it the engine runtime) now that no window is left.
    drop(app::take());
    tracing::info!("exited");
}

/// Builds everything; on failure returns the dialog `(title, message)` to show.
fn start(
    wx: App,
    args: &LaunchArgs,
    data: Option<(DataDir, SettingsStore)>,
    server: Option<instance::Server>,
) -> Result<(), (String, String)> {
    let s = tr();
    let lang = i18n::lang();
    apply_theme(
        data.as_ref()
            .map(|(_, settings)| settings.get().theme)
            .unwrap_or_default(),
    );
    wx.set_app_display_name("ROAL");
    #[cfg(windows)]
    dialogs::enable_toasts();

    let (data_dir, settings) =
        data.ok_or_else(|| (s.cannot_start_title.to_owned(), s.no_data_dir.to_owned()))?;
    tracing::info!(data_dir = %data_dir.root().display(), "starting");

    let runtime =
        Runtime::start().map_err(|error| (s.cannot_start_title.to_owned(), error.to_string()))?;
    let (sender, messages) = mpsc::channel();
    let pump_scheduled = Arc::new(AtomicBool::new(false));
    let sink = sink(sender, Arc::clone(&pump_scheduled));
    let leaving = Arc::new(AtomicBool::new(false));
    let bridge = Bridge::start(&runtime, data_dir.clone(), Arc::clone(&sink)).map_err(|error| {
        tracing::error!(%error, "the engine could not start");
        match error {
            roal_core::Error::Conflict(_) => (
                s.already_running_title.to_owned(),
                lifecycle::already_running_message(&data_dir, lang),
            ),
            other => (
                s.cannot_start_title.to_owned(),
                lifecycle::engine_failure_message(&data_dir, &other, lang),
            ),
        }
    })?;

    let sort = settings
        .get()
        .sort
        .as_ref()
        .map(crate::settings::StoredSort::to_sort)
        .unwrap_or_default();
    let model = Model::new(sort);
    let window = window::MainWindow::build();
    wx.set_top_window(&window.frame);

    app::install(app::Parts {
        wx,
        window,
        model,
        settings,
        bridge,
        runtime: Rc::new(runtime),
        data_dir,
        messages,
        pump_scheduled,
        leaving: Arc::clone(&leaving),
    });

    // macOS: files opened from the Finder, Dock clicks, logout.
    wx.on_open_files(|files| app::open_files(files.into_iter().map(PathBuf::from).collect()));
    wx.on_reopen_app(app::reopen);
    wx.on_should_terminate(|| {
        app::session_ending();
        true
    });
    // Windows: logoff / shutdown (the frame is the top window, which wx forwards it from).
    // The query is answered "yes" here: wx's default would close the window, which hides to
    // the tray, which wx takes as a refusal that blocks the logoff.
    wx.on_query_end_session(|event| event.skip(false));
    wx.on_end_session(|_| app::session_ending());

    if let Some(server) = server {
        let forward = Arc::clone(&sink);
        let result = server.serve(leaving, move |request| {
            forward(Message::SecondLaunch(request));
        });
        if let Err(error) = result {
            tracing::warn!(%error, "cannot serve second launches");
        }
    }
    app::with_controller(|controller| controller.start(args));
    Ok(())
}

/// Makes the toolkit draw every window in `theme` until the app quits; called before any
/// window exists. The system theme is the one in use right now: it is asked for as light or
/// dark, not as "the system's", which wxWidgets would follow when the system changes while the
/// toolbar keeps the glyphs it was built with, drawn in the text colour of the start-up theme.
fn apply_theme(theme: Theme) {
    let apply = |appearance| {
        let result = set_appearance(appearance);
        if result != AppearanceResult::Ok {
            tracing::warn!(?appearance, ?result, "cannot apply the theme");
        }
    };
    let dark = match theme {
        Theme::Light => false,
        Theme::Dark => true,
        Theme::System => {
            // On Windows the toolkit only knows the system theme once it follows it (until
            // then it reports the light one).
            apply(Appearance::System);
            wxdragon::appearance::is_system_dark_mode()
        }
    };
    apply(if dark {
        Appearance::Dark
    } else {
        Appearance::Light
    });
}

/// The channel end used by the engine side: queues the message and schedules one pump on the
/// UI thread unless one is already pending.
fn sink(sender: mpsc::Sender<Message>, pump_scheduled: Arc<AtomicBool>) -> Sink {
    Arc::new(move |message| {
        let sent = sender.send(message).is_ok();
        if sent && !pump_scheduled.swap(true, Ordering::AcqRel) {
            wxdragon::call_after(Box::new(app::pump));
            wxdragon::wake_up_idle();
        }
    })
}

/// Shows a startup error and exits with status 1. Nothing is running yet that needs a
/// graceful stop (the engine did not start), so the process ends right away.
fn fatal(title: &str, message: &str) -> ! {
    tracing::error!(title, message, "cannot start");
    let parent = Frame::builder().with_title("ROAL").build();
    dialogs::error(&parent, title, message);
    std::process::exit(1);
}
