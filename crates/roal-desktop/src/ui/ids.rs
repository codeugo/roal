//! Command identifiers shared by the menus, the toolbar and the tray.

use wxdragon::prelude::{ID_ABOUT, ID_EXIT, ID_HIGHEST, Id};

// Stock identifiers, which macOS moves into the application menu.
pub(crate) const QUIT: Id = ID_EXIT;
pub(crate) const ABOUT: Id = ID_ABOUT;
/// `wxID_PREFERENCES`, not exported by wxdragon.
pub(crate) const SETTINGS: Id = 5022;
pub(crate) const ADD: Id = ID_HIGHEST + 1;
pub(crate) const START: Id = ID_HIGHEST + 2;
pub(crate) const STOP: Id = ID_HIGHEST + 3;
pub(crate) const REMOVE: Id = ID_HIGHEST + 4;
pub(crate) const SELECT_ALL: Id = ID_HIGHEST + 5;
pub(crate) const OPEN_DATA_DIR: Id = ID_HIGHEST + 6;
pub(crate) const CLOSE_WINDOW: Id = ID_HIGHEST + 7;
pub(crate) const TOGGLE_WINDOW: Id = ID_HIGHEST + 8;
pub(crate) const TOGGLE_SEEDING: Id = ID_HIGHEST + 9;
pub(crate) const PAUSE: Id = ID_HIGHEST + 10;
pub(crate) const RESUME: Id = ID_HIGHEST + 11;
pub(crate) const ANNOUNCE_LOG: Id = ID_HIGHEST + 12;
