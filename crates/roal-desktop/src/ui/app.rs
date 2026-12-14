//! The controller: owns the window, the tray, the model and the engine bridge, and reacts to
//! user commands and engine messages.
//!
//! wxWidgets objects live on the UI thread only, so the controller is a thread-local
//! ([`CONTROLLER`]). Event handlers reach it through [`dispatch`], which never holds the borrow while a
//! modal dialog runs: handlers return [`Deferred`] work (dialogs) that runs after the borrow is
//! released, so that engine messages keep being processed while a dialog is open.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use roal_core::model::NoticeLevel;
use roal_core::{DataDir, InfoHash};
use wxdragon::prelude::*;

use crate::autostart::Autostart;
use crate::bridge::{Bridge, Command, Message, Runtime};
use crate::cli::LaunchArgs;
use crate::format;
use crate::i18n::{Lang, tr};
use crate::instance;
use crate::model::{Change, Model, Row};
use crate::settings::SettingsStore;
use crate::settings_form::Form;

use super::tray::{self, Tray};
use super::window::{Commands, MainWindow};
use super::{announce_log_dialog, dialogs, ids, settings_dialog};

/// Upper bound on a configuration change (the engine validates and saves it).
const CONFIG_TIMEOUT: Duration = Duration::from_secs(10);
/// Upper bound on reading an announce log (the dialog reads it every second).
const LOG_TIMEOUT: Duration = Duration::from_millis(500);

thread_local! {
    /// The controller, while the app runs.
    static CONTROLLER: RefCell<Option<Controller>> = const { RefCell::new(None) };
    /// The controller after [`exit`], until the event loop ends.
    static RETIRED: RefCell<Option<Controller>> = const { RefCell::new(None) };
    /// Number of modal dialogs open.
    static MODAL: Cell<u32> = const { Cell::new(0) };
}

/// Work to do once the controller is no longer borrowed.
#[derive(Debug)]
pub(crate) enum Deferred {
    /// An error message box.
    Error {
        /// Title.
        title: String,
        /// Message.
        message: String,
    },
    /// The open dialog for `.torrent` files.
    PickTorrents,
    /// Confirm, then remove these torrents.
    ConfirmRemove(Vec<(InfoHash, String)>),
    /// The Settings dialog.
    Settings,
    /// The About box.
    About,
    /// The announce log of a torrent.
    AnnounceLog {
        /// The torrent.
        info_hash: InfoHash,
        /// Its name.
        name: String,
    },
    /// The list's context menu.
    ContextMenu {
        /// Whether Pause is enabled (a selected torrent is not paused).
        can_pause: bool,
        /// Whether Resume is enabled (a selected torrent is paused).
        can_resume: bool,
        /// Whether Announce Log is enabled (one torrent is selected).
        can_show_log: bool,
        /// Whether Remove is enabled.
        can_remove: bool,
    },
    /// The engine is down: leave.
    Exit,
}

/// Everything the controller needs, assembled at startup.
pub(crate) struct Parts {
    /// The wxWidgets application.
    pub(crate) wx: App,
    /// The window.
    pub(crate) window: MainWindow,
    /// Shared with the list's cell callback.
    pub(crate) model: Rc<RefCell<Model>>,
    /// `desktop.json`.
    pub(crate) settings: SettingsStore,
    /// The engine.
    pub(crate) bridge: Bridge,
    /// The engine's runtime.
    pub(crate) runtime: Rc<Runtime>,
    /// The data directory.
    pub(crate) data_dir: DataDir,
    /// Messages from the engine side.
    pub(crate) messages: mpsc::Receiver<Message>,
    /// Set while a pump is scheduled (see `ui::sink`).
    pub(crate) pump_scheduled: Arc<AtomicBool>,
    /// Set when the quit starts, for the single-instance server (see `instance::Server::serve`).
    pub(crate) leaving: Arc<AtomicBool>,
    /// The UI language.
    pub(crate) lang: Lang,
}

/// The controller.
#[allow(clippy::struct_excessive_bools, reason = "independent lifecycle flags")]
pub(crate) struct Controller {
    wx: App,
    window: MainWindow,
    tray: Option<Tray>,
    model: Rc<RefCell<Model>>,
    settings: SettingsStore,
    autostart: Autostart,
    bridge: Bridge,
    runtime: Rc<Runtime>,
    data_dir: DataDir,
    messages: mpsc::Receiver<Message>,
    pump_scheduled: Arc<AtomicBool>,
    leaving: Arc<AtomicBool>,
    timer: Timer<Frame>,
    lang: Lang,
    /// A start or stop is in flight.
    busy: bool,
    /// Quit requested.
    quitting: bool,
    /// The engine is down but a modal dialog is open: exit when it closes.
    exit_pending: bool,
    /// The OS is ending the session: windows close for good.
    terminating: bool,
    /// The last notification (kept alive while it shows).
    notification: Option<NotificationMessage>,
}

/// Installs the controller and wires the event handlers.
pub(crate) fn install(parts: Parts) {
    let window = &parts.window;
    let frame = window.frame;
    let timer = Timer::new(&frame);
    let autostart = Autostart::new(parts.data_dir.root());
    // Without a tray, closing the window quits and the app never starts hidden.
    let tray = tray::host_available(&parts.runtime).then(|| {
        Tray::install(on_command, || {
            dispatch(Controller::toggle_window);
        })
    });

    let controller = Controller {
        wx: parts.wx,
        window: parts.window,
        tray,
        model: parts.model,
        settings: parts.settings,
        autostart,
        bridge: parts.bridge,
        runtime: parts.runtime,
        data_dir: parts.data_dir,
        messages: parts.messages,
        pump_scheduled: parts.pump_scheduled,
        leaving: parts.leaving,
        timer,
        lang: parts.lang,
        busy: false,
        quitting: false,
        exit_pending: false,
        terminating: false,
        notification: None,
    };
    bind_window_events(&controller.window);
    controller.timer.on_tick(|_| {
        dispatch(Controller::tick);
    });
    // Commands that depend on the selection are refreshed on this tick (virtual lists do not
    // report every selection change); it also drains messages should a pump be lost.
    controller.timer.start(250, false);
    CONTROLLER.with(|cell| *cell.borrow_mut() = Some(controller));
}

/// Wires the window's handlers to the controller.
fn bind_window_events(window: &MainWindow) {
    let frame = window.frame;
    frame.on_menu(|event| {
        event.skip(false);
        on_command(event.get_id());
    });
    frame.on_close(|data| {
        let WindowEventData::General(event) = &data else {
            return;
        };
        if event.can_veto() && !is_terminating() {
            event.veto();
            dispatch(Controller::close_requested);
        } else {
            // A close that cannot be refused: the session is ending (no-op if already done).
            // wx then destroys the window.
            session_ending();
        }
    });
    let list = window.list;
    list.on_column_click(|event| {
        if let Some(column) = event.get_column() {
            dispatch(|c| c.sort_by(column));
        }
    });
    list.on_item_right_click(|_| {
        dispatch(|c| c.context_menu());
    });
    // macOS: the key labelled "delete" sends a backspace, and removes like the Delete key of the
    // other keyboards. Caught on its way up to the frame, whose only control is the list (the
    // list's own key event carries no key code in wxdragon).
    if cfg!(target_os = "macos") {
        frame.on_char_hook(|data| {
            if let WindowEventData::Keyboard(key) = &data
                && key.get_key_code() == Some(WXK_BACK)
            {
                data.skip(false);
                on_command(ids::REMOVE);
            }
        });
    }
    FileDropTarget::builder(&list)
        .with_on_drop_files(|files, _, _| {
            let paths: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
            dispatch(|c| {
                c.add(paths);
                Vec::new()
            });
            true
        })
        .build();
}

/// A menu, toolbar or tray command.
pub(crate) fn on_command(id: Id) {
    dispatch(|c| c.command(id));
}

/// Processes the pending engine messages.
pub(crate) fn pump() {
    dispatch(Controller::drain);
}

/// Second launch or macOS "open file": adds `.torrent` files given by path.
pub(crate) fn open_files(paths: Vec<PathBuf>) {
    dispatch(|c| {
        c.window.present();
        c.add(paths);
        Vec::new()
    });
}

/// macOS Dock click: show the window.
pub(crate) fn reopen() {
    dispatch(|c| {
        c.window.present();
        c.refresh_chrome();
        Vec::new()
    });
}

/// The OS ends the session (Windows logoff/shutdown, macOS logout): stop the engine now,
/// bounded, and let the windows close.
pub(crate) fn session_ending() {
    dispatch(|c| {
        c.terminating = true;
        c.timer.stop();
        c.end_session();
        // Only the notification-area entry: wxWidgets deletes its top-level windows, the
        // tray's hidden one included, and deleting it here as well would free it twice.
        if let Some(tray) = &c.tray {
            tray.hide();
        }
        Vec::new()
    });
    // wxWidgets now deletes the windows and ends the process (on Windows it calls `exit()`
    // without returning to `ui::run`): nothing is left to clean up (engine and runtime are
    // stopped), and the controller's wxWidgets objects must not be destroyed after the toolkit
    // is gone, so it is deliberately leaked.
    std::mem::forget(take());
}

/// Takes the controller out once the event loop has ended (dropping it joins the runtime).
pub(crate) fn take() -> Option<Controller> {
    CONTROLLER
        .with(|cell| cell.try_borrow_mut().ok().and_then(|mut c| c.take()))
        .or_else(|| RETIRED.with(|cell| cell.try_borrow_mut().ok().and_then(|mut c| c.take())))
}

fn is_terminating() -> bool {
    CONTROLLER.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|c| c.as_ref().map(|c| c.terminating))
            .unwrap_or(true)
    })
}

/// Runs `f` on the controller, then the work it deferred. Does nothing if the controller is
/// gone or already borrowed (a re-entrant event; the periodic tick catches up).
fn dispatch(f: impl FnOnce(&mut Controller) -> Vec<Deferred>) {
    let deferred = CONTROLLER.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    });
    for work in deferred.unwrap_or_default() {
        run(work);
    }
}

/// Runs deferred work (the controller is not borrowed).
fn run(work: Deferred) {
    let Some(frame) = CONTROLLER.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|c| c.as_ref().map(|c| c.window.frame))
    }) else {
        return;
    };
    match work {
        Deferred::Error { title, message } => modal(|| dialogs::error(&frame, &title, &message)),
        Deferred::PickTorrents => {
            let paths = modal(|| dialogs::pick_torrents(&frame));
            if !paths.is_empty() {
                dispatch(|c| {
                    c.add(paths);
                    Vec::new()
                });
            }
        }
        Deferred::ConfirmRemove(torrents) => {
            let names: Vec<&str> = torrents.iter().map(|(_, name)| name.as_str()).collect();
            if modal(|| dialogs::confirm_remove(&frame, &names)) {
                let hashes = torrents.iter().map(|(hash, _)| *hash).collect();
                dispatch(|c| {
                    c.bridge.send(Command::Remove(hashes));
                    Vec::new()
                });
            }
        }
        Deferred::Settings => open_settings(&frame),
        Deferred::About => {
            let dir = CONTROLLER.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|c| c.as_ref().map(|c| c.data_dir.root().display().to_string()))
                    .unwrap_or_default()
            });
            modal(|| dialogs::about(&frame, &dir));
        }
        Deferred::AnnounceLog { info_hash, name } => open_announce_log(&frame, info_hash, &name),
        Deferred::ContextMenu {
            can_pause,
            can_resume,
            can_show_log,
            can_remove,
        } => {
            let s = tr();
            let mut menu = Menu::builder()
                .append_item(ids::PAUSE, s.menu_pause, "")
                .append_item(ids::RESUME, s.menu_resume, "")
                .append_separator()
                .append_item(ids::ANNOUNCE_LOG, s.menu_announce_log, "")
                .append_separator()
                .append_item(ids::REMOVE, s.menu_remove, s.tip_remove)
                .append_separator()
                .append_item(ids::OPEN_DATA_DIR, s.menu_open_data_dir, "")
                .build();
            menu.enable_item(ids::PAUSE, can_pause);
            menu.enable_item(ids::RESUME, can_resume);
            menu.enable_item(ids::ANNOUNCE_LOG, can_show_log);
            menu.enable_item(ids::REMOVE, can_remove);
            // Its commands reach the frame's menu handler, on Windows before `popup_menu`
            // returns: the controller must not be borrowed here, or they would be dropped.
            modal(|| frame.popup_menu(&mut menu, None));
        }
        Deferred::Exit => {
            if MODAL.get() > 0 {
                dispatch(|c| {
                    c.exit_pending = true;
                    Vec::new()
                });
            } else {
                exit();
            }
        }
    }
}

/// Runs a modal dialog, then exits if the engine stopped meanwhile.
fn modal<R>(f: impl FnOnce() -> R) -> R {
    MODAL.set(MODAL.get() + 1);
    let result = f();
    MODAL.set(MODAL.get().saturating_sub(1));
    if MODAL.get() == 0 {
        let pending = CONTROLLER.with(|cell| {
            cell.try_borrow()
                .ok()
                .and_then(|c| c.as_ref().map(|c| c.exit_pending))
                .unwrap_or(false)
        });
        if pending {
            exit();
        }
    }
    result
}

/// Ends the app: removes the tray icon, destroys the window, leaves the event loop.
fn exit() {
    let Some(mut controller) = take() else {
        return;
    };
    controller.timer.stop();
    // Now, while the toolkit runs: a notification of wxWidgets' generic implementation (its
    // fallback on Linux when libnotify is not available) owns a popup window, which wxWidgets
    // deletes with the other top-level windows when the event loop ends; destroying the
    // notification after that touches a freed window.
    controller.notification = None;
    controller.remove_tray();
    controller.window.frame.destroy();
    controller.wx.exit_main_loop();
    // Out of reach of late events; dropped after the event loop (see `ui::run`).
    RETIRED.with(|cell| *cell.borrow_mut() = Some(controller));
}

/// The Settings dialog, applied live on OK.
fn open_settings(frame: &Frame) {
    let Some((form, clients, config, engine, runtime)) = CONTROLLER.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let c = guard.as_ref()?;
        let model = c.model.borrow();
        let config = model.summary.config.clone()?;
        let stored = c.settings.get();
        let form = Form::new(
            &config,
            c.autostart.is_enabled(),
            stored.start_minimized,
            stored.seed_on_launch,
            stored.lang(),
            stored.theme,
        );
        Some((
            form,
            model.summary.available_clients.clone(),
            config,
            c.bridge.engine().clone(),
            Rc::clone(&c.runtime),
        ))
    }) else {
        return;
    };
    let launch_at_login = form.launch_at_login;
    let parent = *frame;
    let apply = move |form: &Form| -> Result<(), (String, String)> {
        let s = tr();
        let new_config = form
            .to_config(s)
            .map_err(|message| (s.invalid_settings_title.to_owned(), message))?;
        if new_config != config {
            match runtime.block_on(CONFIG_TIMEOUT, engine.update_config(new_config)) {
                Some(Ok(_)) => {}
                Some(Err(error)) => {
                    return Err((s.cannot_save_settings.to_owned(), error.to_string()));
                }
                None => {
                    return Err((
                        s.cannot_save_settings.to_owned(),
                        s.engine_not_responding.to_owned(),
                    ));
                }
            }
        }
        let warnings = CONTROLLER.with(|cell| {
            let mut guard = cell.try_borrow_mut().ok()?;
            let c = guard.as_mut()?;
            Some(c.apply_desktop_options(form, launch_at_login))
        });
        for (title, message) in warnings.unwrap_or_default() {
            dialogs::warning(&parent, &title, &message);
        }
        Ok(())
    };
    modal(|| settings_dialog::show(frame, &form, &clients, apply));
}

/// The announce log of a torrent, read from the engine while it is open.
fn open_announce_log(frame: &Frame, info_hash: InfoHash, name: &str) {
    let Some((engine, runtime)) = CONTROLLER.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let c = guard.as_ref()?;
        Some((c.bridge.engine().clone(), Rc::clone(&c.runtime)))
    }) else {
        return;
    };
    let fetch = move || {
        runtime
            .block_on(LOG_TIMEOUT, engine.announce_log(info_hash))
            .and_then(Result::ok)
    };
    modal(|| announce_log_dialog::show(frame, name, fetch));
}

impl Controller {
    /// Applies a menu, toolbar or tray command.
    fn command(&mut self, id: Id) -> Vec<Deferred> {
        let seeding = self.model.borrow().summary.seeding;
        if self.quitting && id != ids::QUIT {
            return Vec::new();
        }
        match id {
            ids::ADD => return vec![Deferred::PickTorrents],
            ids::START if !seeding && !self.busy => self.bridge.send(Command::Start),
            ids::STOP if seeding && !self.busy => self.bridge.send(Command::Stop),
            ids::TOGGLE_SEEDING if !self.busy => self.bridge.send(if seeding {
                Command::Stop
            } else {
                Command::Start
            }),
            ids::REMOVE => return self.confirm_remove(),
            ids::PAUSE => self.set_paused(true),
            ids::RESUME => self.set_paused(false),
            ids::ANNOUNCE_LOG => return self.announce_log(),
            ids::SELECT_ALL => self.window.select_all(),
            ids::SETTINGS => return vec![Deferred::Settings],
            ids::ABOUT => return vec![Deferred::About],
            ids::OPEN_DATA_DIR => return self.open_data_dir(),
            ids::CLOSE_WINDOW => return self.close_requested(),
            ids::TOGGLE_WINDOW => return self.toggle_window(),
            ids::QUIT => self.begin_quit(),
            _ => {}
        }
        self.refresh_chrome();
        Vec::new()
    }

    /// The periodic tick.
    fn tick(&mut self) -> Vec<Deferred> {
        let deferred = self.drain();
        let commands = self.commands();
        self.window.set_commands(commands);
        deferred
    }

    /// Applies the pending engine messages, then redraws once.
    fn drain(&mut self) -> Vec<Deferred> {
        self.pump_scheduled.store(false, Ordering::Release);
        let Ok(first) = self.messages.try_recv() else {
            return Vec::new();
        };
        // The selection, by identity, before rows move.
        let selection = self.selected_torrents();
        let focus = self
            .window
            .focused_row()
            .and_then(|row| self.model.borrow().torrents.get(row).map(|r| r.info_hash));

        let mut deferred = Vec::new();
        let mut change = Change::None;
        let mut summary = false;
        let mut message = Some(first);
        while let Some(current) = message {
            match current {
                Message::Snapshot(snapshot) => {
                    let effects = self.model.borrow_mut().reset(&snapshot);
                    change = change.merge(effects.list);
                    summary = true;
                }
                Message::Event(event) => {
                    let effects = self.model.borrow_mut().apply(&event);
                    change = change.merge(effects.list);
                    summary |= effects.summary;
                    if let Some((level, text)) = effects.notice {
                        self.notice(level, &text);
                    }
                }
                Message::Busy(busy) => {
                    self.busy = busy;
                    summary = true;
                }
                Message::Failed { title, message } => deferred.push(Deferred::Error {
                    title: title.to_owned(),
                    message,
                }),
                Message::AddFailed(failures) => deferred.push(add_failures(&failures)),
                Message::ShutdownComplete => deferred.push(Deferred::Exit),
                Message::SecondLaunch(request) => self.second_launch(request),
            }
            message = self.messages.try_recv().ok();
        }

        {
            let model = self.model.borrow();
            self.window.render_list(&change, &model, &selection, focus);
        }
        if summary || change == Change::Layout {
            self.refresh_chrome();
        }
        deferred
    }

    /// Redraws the status bar, the commands and the tray.
    fn refresh_chrome(&mut self) {
        let s = tr();
        {
            let model = self.model.borrow();
            self.window.render_status(&model, self.lang);
        }
        let commands = self.commands();
        self.window.set_commands(commands);
        let (seeding, speed) = {
            let model = self.model.borrow();
            (
                model.summary.seeding,
                format::speed(model.summary.global_speed, self.lang),
            )
        };
        let tooltip = if self.quitting {
            format!("ROAL — {}", s.tray_quitting)
        } else {
            s.tray_tooltip(seeding, &speed)
        };
        let visible = self.window.is_visible();
        let quitting = self.quitting;
        if let Some(tray) = &mut self.tray {
            tray.update(visible, seeding, quitting, &tooltip);
        }
    }

    fn commands(&self) -> Commands {
        let seeding = self.model.borrow().summary.seeding;
        let idle = !self.busy && !self.quitting;
        Commands {
            start: idle && !seeding,
            stop: idle && seeding,
            remove: !self.quitting && self.window.has_selection(),
            general: !self.quitting,
        }
    }

    /// The rows of the selected torrents.
    fn selection<'m>(&self, model: &'m Model) -> Vec<&'m Row> {
        self.window
            .selected_rows()
            .into_iter()
            .filter_map(|row| model.torrents.get(row))
            .collect()
    }

    fn selected_torrents(&self) -> Vec<InfoHash> {
        let model = self.model.borrow();
        self.selection(&model)
            .into_iter()
            .map(|r| r.info_hash)
            .collect()
    }

    fn confirm_remove(&self) -> Vec<Deferred> {
        let model = self.model.borrow();
        let torrents: Vec<(InfoHash, String)> = self
            .selection(&model)
            .into_iter()
            .map(|r| (r.info_hash, r.name.clone()))
            .collect();
        if torrents.is_empty() {
            Vec::new()
        } else {
            vec![Deferred::ConfirmRemove(torrents)]
        }
    }

    /// Pauses or resumes the selected torrents that are not in that state already.
    fn set_paused(&self, paused: bool) {
        let model = self.model.borrow();
        let torrents: Vec<InfoHash> = self
            .selection(&model)
            .into_iter()
            .filter(|r| r.paused != paused)
            .map(|r| r.info_hash)
            .collect();
        if !torrents.is_empty() {
            self.bridge.send(if paused {
                Command::Pause(torrents)
            } else {
                Command::Resume(torrents)
            });
        }
    }

    /// The announce log of the selected torrent, if exactly one is.
    fn announce_log(&self) -> Vec<Deferred> {
        let model = self.model.borrow();
        match self.selection(&model)[..] {
            [row] => vec![Deferred::AnnounceLog {
                info_hash: row.info_hash,
                name: row.name.clone(),
            }],
            _ => Vec::new(),
        }
    }

    fn add(&self, paths: Vec<PathBuf>) {
        if !paths.is_empty() && !self.quitting {
            self.bridge.send(Command::Add(paths));
        }
    }

    fn sort_by(&mut self, column: i32) -> Vec<Deferred> {
        let Some(column) = crate::model::Column::from_index(column) else {
            return Vec::new();
        };
        let selection = self.selected_torrents();
        let focus = self
            .window
            .focused_row()
            .and_then(|row| self.model.borrow().torrents.get(row).map(|r| r.info_hash));
        let sort = self.model.borrow().torrents.sort().clicked(column);
        let change = self.model.borrow_mut().torrents.set_sort(sort);
        {
            let model = self.model.borrow();
            self.window.render_list(&change, &model, &selection, focus);
        }
        if let Err(error) = self.settings.update(|s| s.sort = Some(sort.into())) {
            tracing::warn!(%error, "cannot save the sort order");
        }
        Vec::new()
    }

    /// The menu of a right click in the list, shown once the controller is released.
    fn context_menu(&self) -> Vec<Deferred> {
        if self.quitting {
            return Vec::new();
        }
        let model = self.model.borrow();
        let selection = self.selection(&model);
        vec![Deferred::ContextMenu {
            can_pause: selection.iter().any(|r| !r.paused),
            can_resume: selection.iter().any(|r| r.paused),
            can_show_log: selection.len() == 1,
            can_remove: !selection.is_empty(),
        }]
    }

    fn open_data_dir(&self) -> Vec<Deferred> {
        let dir = self.data_dir.root().display().to_string();
        if launch_default_application(&dir) {
            Vec::new()
        } else {
            vec![Deferred::Error {
                title: tr().error_title.to_owned(),
                message: format!("{}\n\n{dir}", tr().cannot_open_data_dir),
            }]
        }
    }

    /// Close button, Ctrl+W, or the platform's close: hide to the tray (the first time, say
    /// so); quit when there is no tray to come back from.
    fn close_requested(&mut self) -> Vec<Deferred> {
        if self.tray.is_none() {
            self.begin_quit();
            return Vec::new();
        }
        self.save_geometry();
        self.window.frame.show(false);
        if !self.settings.get().close_hint_shown {
            let s = tr();
            let text = if cfg!(target_os = "macos") {
                s.still_running_menu_bar
            } else {
                s.still_running_tray
            };
            self.notification = dialogs::notify(
                &self.window.frame,
                self.tray.as_ref(),
                s.still_running_title,
                text,
                NotificationStyle::Information,
            );
            if let Err(error) = self.settings.update(|s| s.close_hint_shown = true) {
                tracing::warn!(%error, "cannot save the desktop settings");
            }
        }
        self.refresh_chrome();
        Vec::new()
    }

    /// Tray click: show or hide the window.
    fn toggle_window(&mut self) -> Vec<Deferred> {
        if self.quitting {
            return Vec::new();
        }
        if self.window.is_visible() {
            return self.close_requested();
        }
        self.window.present();
        self.refresh_chrome();
        Vec::new()
    }

    /// Starts the graceful quit: hide, stop the engine (it sends the `stopped` announces), then
    /// exit on [`Message::ShutdownComplete`].
    fn begin_quit(&mut self) {
        if self.quitting {
            return;
        }
        tracing::info!("quit requested");
        self.quitting = true;
        // From now on a second launch waits for this instance to exit, then starts.
        self.leaving.store(true, Ordering::Release);
        self.save_geometry();
        self.window.frame.show(false);
        self.bridge.send(Command::Shutdown);
        self.refresh_chrome();
    }

    /// The session ends: shut the engine down synchronously (bounded).
    fn end_session(&mut self) {
        self.save_geometry();
        self.bridge.shutdown_for_session_end(&self.runtime);
    }

    fn remove_tray(&self) {
        if let Some(tray) = &self.tray {
            tray.remove();
        }
    }

    /// A second launch: `--quit` quits; otherwise show the window and add the files.
    fn second_launch(&mut self, request: instance::Request) {
        let args = LaunchArgs::parse(request.args, &request.cwd);
        if args.quit {
            tracing::info!("quit requested by another launch");
            self.begin_quit();
            return;
        }
        if self.quitting {
            return;
        }
        self.window.present();
        if !self.window.frame.has_focus() {
            // Windows may refuse to bring a window forward on behalf of another process: make
            // the taskbar button ask for attention instead.
            self.window
                .frame
                .request_user_attention(wxdragon::widgets::frame::UserAttentionFlag::Info);
        }
        self.add(args.torrents);
        self.refresh_chrome();
    }

    /// Saves the window geometry when it is meaningful.
    fn save_geometry(&mut self) {
        if !self.window.frame.is_shown() {
            return;
        }
        let previous = self.settings.get().window;
        if let Some(geometry) = self.window.geometry(previous)
            && Some(geometry) != previous
            && let Err(error) = self.settings.update(|s| s.window = Some(geometry))
        {
            tracing::warn!(%error, "cannot save the window geometry");
        }
    }

    /// Stores the desktop options of the Settings dialog (the language and the theme apply at
    /// the next start); returns the warnings to show.
    fn apply_desktop_options(
        &mut self,
        form: &Form,
        launch_at_login_before: bool,
    ) -> Vec<(String, String)> {
        let s = tr();
        let mut warnings = Vec::new();
        if let Err(error) = self.settings.update(|stored| {
            stored.start_minimized = form.start_minimized;
            stored.seed_on_launch = form.seed_on_launch;
            stored.theme = form.theme;
            // Left as it is when unchanged: a language of a later version, which this one shows
            // as the system language, is kept.
            if stored.lang() != form.language {
                stored.set_lang(form.language);
            }
        }) {
            warnings.push((s.cannot_save_settings.to_owned(), error.to_string()));
        }
        if form.launch_at_login != launch_at_login_before
            && let Err(error) = self.autostart.set_enabled(form.launch_at_login)
        {
            warnings.push((s.launch_at_login_failed.to_owned(), error));
        }
        warnings
    }

    /// A notice from the engine: warnings and errors are shown as a notification.
    fn notice(&mut self, level: NoticeLevel, text: &str) {
        let style = match level {
            NoticeLevel::Info => return,
            NoticeLevel::Warning => NotificationStyle::Warning,
            NoticeLevel::Error => NotificationStyle::Error,
        };
        self.notification = dialogs::notify(
            &self.window.frame,
            self.tray.as_ref(),
            tr().notice_title,
            text,
            style,
        );
    }

    /// The start-up actions: show or stay in the tray, add the launch files, seed.
    pub(crate) fn start(&mut self, args: &LaunchArgs) {
        let stored = self.settings.get().clone();
        self.window.restore_geometry(stored.window);
        if stored.start_minimized && self.tray.is_some() {
            tracing::info!("starting minimised to the tray");
        } else {
            self.window.present();
        }
        self.add(args.torrents.clone());
        if stored.seed_on_launch {
            self.bridge.send(Command::Start);
        }
        self.refresh_chrome();
    }
}

/// Runs `f` with the controller (startup helpers).
pub(crate) fn with_controller(f: impl FnOnce(&mut Controller)) {
    CONTROLLER.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut()
            && let Some(controller) = guard.as_mut()
        {
            f(controller);
        }
    });
}

/// The message box for files that could not be added.
fn add_failures(failures: &[(String, String)]) -> Deferred {
    let s = tr();
    match failures {
        [(file, reason)] => Deferred::Error {
            title: s.cannot_add(file),
            message: reason.clone(),
        },
        many => Deferred::Error {
            title: s.cannot_add_several.to_owned(),
            message: many
                .iter()
                .map(|(file, reason)| format!("{file}: {reason}"))
                .collect::<Vec<_>>()
                .join("\n"),
        },
    }
}
