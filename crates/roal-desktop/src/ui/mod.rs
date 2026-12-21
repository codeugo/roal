//! The native user interface (wxWidgets through wxdragon).

mod announce_log_dialog;
mod app;
mod dialogs;
mod icons;
mod ids;
mod settings_dialog;
mod tray;
mod window;

use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use roal_core::DataDir;
use wxdragon::prelude::*;

use crate::bridge::{Bridge, Message, Runtime, Sink};
use crate::cli::LaunchArgs;
use crate::i18n::tr;
use crate::instance;
use crate::model::Model;
use crate::settings::{SettingsStore, Theme};

/// A start-up failure shows a dialog and exits with status 1.
pub(crate) fn run(
    args: LaunchArgs,
    data: Option<(DataDir, SettingsStore)>,
    server: Option<instance::Server>,
) -> ExitCode {
    let result = wxdragon::main(move |wx| {
        if let Err(message) = start(wx, &args, data, server) {
            fatal(&message.0, &message.1);
        }
    });
    let code = match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "the event loop ended with an error");
            ExitCode::FAILURE
        }
    };
    drop(app::take());
    tracing::info!("exited");
    code
}

/// On failure, the dialog `(title, message)` to show.
fn start(
    wx: App,
    args: &LaunchArgs,
    data: Option<(DataDir, SettingsStore)>,
    server: Option<instance::Server>,
) -> Result<(), (String, String)> {
    let s = tr();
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
    // Before the engine loads, which can outlast a second launch's patience; requests queue meanwhile.
    let server = server.map(Arc::new);
    if let Some(server) = &server {
        let forward = Arc::clone(&sink);
        let result = Arc::clone(server).serve(Arc::clone(&leaving), move |request| {
            forward(Message::SecondLaunch(request));
        });
        if let Err(error) = result {
            tracing::warn!(%error, "cannot serve second launches");
        }
    }
    let bridge = Bridge::start(&runtime, data_dir.clone(), Arc::clone(&sink)).map_err(|error| {
        tracing::error!(%error, "the engine could not start");
        // The failure dialog may stay open: a new launch tries again instead of being handed over.
        leaving.store(true, Ordering::Release);
        if let Some(server) = &server {
            server.release();
        }
        match error {
            roal_core::Error::Conflict(_) => (
                s.already_running_title.to_owned(),
                s.already_running(&data_dir),
            ),
            other => (
                s.cannot_start_title.to_owned(),
                s.engine_failure(&data_dir, &other),
            ),
        }
    })?;

    let model = Model::new(settings.get().sort.unwrap_or_default());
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
        leaving,
    });

    // macOS: Finder opens, Dock clicks, logout.
    wx.on_open_files(|files| app::open_files(files.into_iter().map(PathBuf::from).collect()));
    wx.on_reopen_app(app::reopen);
    wx.on_should_terminate(|| {
        app::session_ending();
        true
    });
    // Windows: wx's default closes the window, which hides to the tray and so blocks the logoff.
    wx.on_query_end_session(|event| event.skip(false));
    wx.on_end_session(|_| app::session_ending());
    app::dispatch(|controller| {
        controller.start(args);
        Vec::new()
    });
    Ok(())
}

/// Before any window exists. The system theme is pinned: the toolbar glyphs would not follow it.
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
            // On Windows the toolkit reports light until it follows the system theme.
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

/// Schedules one pump on the UI thread unless one is already pending.
fn sink(sender: mpsc::Sender<Message>, pump_scheduled: Arc<AtomicBool>) -> Sink {
    Arc::new(move |message| {
        let sent = sender.send(message).is_ok();
        if sent && !pump_scheduled.swap(true, Ordering::AcqRel) {
            wxdragon::call_after(Box::new(app::pump));
            wxdragon::wake_up_idle();
        }
    })
}

fn fatal(title: &str, message: &str) -> ! {
    tracing::error!(title, message, "cannot start");
    let parent = Frame::builder().with_title("ROAL").build();
    dialogs::error(&parent, title, message);
    std::process::exit(1);
}
