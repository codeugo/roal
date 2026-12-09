//! The application state managed by Tauri (available to commands as `State<'_, AppState>`).
//!
//! It only exists once the engine is running: if startup fails, nothing is managed and the app
//! exits after showing the error.

use std::sync::atomic::{AtomicU8, Ordering};

use mirage_core::{DataDir, EngineHandle};

use crate::settings::SettingsStore;

/// Where the app is in its lifetime, as seen by the quit logic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Phase {
    /// Normal operation.
    Running = 0,
    /// A quit was requested; the engine is shutting down (exit is being held back).
    ShuttingDown = 1,
    /// The engine is down; the next exit request goes through.
    Done = 2,
}

/// Everything the commands and native handlers share.
#[derive(Debug)]
pub(crate) struct AppState {
    /// The in-process engine.
    pub(crate) engine: EngineHandle,
    /// The data directory in use.
    pub(crate) data_dir: DataDir,
    /// Desktop-only preferences.
    pub(crate) settings: SettingsStore,
    phase: AtomicU8,
}

impl AppState {
    /// A running app.
    pub(crate) fn new(engine: EngineHandle, data_dir: DataDir, settings: SettingsStore) -> Self {
        Self {
            engine,
            data_dir,
            settings,
            phase: AtomicU8::new(Phase::Running as u8),
        }
    }

    /// The current phase.
    pub(crate) fn phase(&self) -> Phase {
        match self.phase.load(Ordering::Acquire) {
            0 => Phase::Running,
            1 => Phase::ShuttingDown,
            _ => Phase::Done,
        }
    }

    /// Moves from `Running` to `ShuttingDown`; `false` if a shutdown already started.
    pub(crate) fn begin_shutdown(&self) -> bool {
        self.phase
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
        self.phase.store(Phase::Done as u8, Ordering::Release);
    }
}
