//! Command identifiers shared by the menu bar, the toolbar, the context menu and the tray menu
//! (Pause, Resume and Announce Log are in the context menu only).
//!
//! Quit, About and Settings use the wxWidgets stock identifiers, which macOS moves into the
//! application menu (with the standard Cmd+Q / Cmd+, shortcuts).

use wxdragon::prelude::{ID_ABOUT, ID_EXIT, ID_HIGHEST, Id};

/// Quit (stock `wxID_EXIT`).
pub(crate) const QUIT: Id = ID_EXIT;
/// About ROAL (stock `wxID_ABOUT`).
pub(crate) const ABOUT: Id = ID_ABOUT;
/// Settings (stock `wxID_PREFERENCES`, not exported by wxdragon).
pub(crate) const SETTINGS: Id = 5022;
/// Add torrents.
pub(crate) const ADD: Id = ID_HIGHEST + 1;
/// Start seeding.
pub(crate) const START: Id = ID_HIGHEST + 2;
/// Stop seeding.
pub(crate) const STOP: Id = ID_HIGHEST + 3;
/// Remove the selected torrents.
pub(crate) const REMOVE: Id = ID_HIGHEST + 4;
/// Select every torrent.
pub(crate) const SELECT_ALL: Id = ID_HIGHEST + 5;
/// Open the data folder in the file manager.
pub(crate) const OPEN_DATA_DIR: Id = ID_HIGHEST + 6;
/// Close (hide) the window.
pub(crate) const CLOSE_WINDOW: Id = ID_HIGHEST + 7;
/// Tray: show or hide the window.
pub(crate) const TOGGLE_WINDOW: Id = ID_HIGHEST + 8;
/// Tray: start or stop seeding.
pub(crate) const TOGGLE_SEEDING: Id = ID_HIGHEST + 9;
/// Pause the selected torrents.
pub(crate) const PAUSE: Id = ID_HIGHEST + 10;
/// Resume the selected torrents.
pub(crate) const RESUME: Id = ID_HIGHEST + 11;
/// Show the announce log of the selected torrent.
pub(crate) const ANNOUNCE_LOG: Id = ID_HIGHEST + 12;
