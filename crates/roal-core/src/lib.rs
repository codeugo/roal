//! # roal-core
//!
//! The engine of ROAL, a BitTorrent ratio emulator compatible with JOAL: it loads `.torrent`
//! files, emulates a real client's tracker traffic (HTTP(S) byte-for-byte, and UDP), and reports
//! a plausible upload without transferring any data.
//!
//! Start with [`DataDir`] and [`EngineHandle::spawn`]; observe through
//! [`EngineHandle::subscribe`] and [`EngineHandle::snapshot`]. The JSON model shared with
//! front-ends lives in [`model`].
//! Offline helpers (configuration, torrent parsing, profiles) work without an engine.

#![forbid(unsafe_code)]

mod bandwidth;
pub mod bencode;
pub mod config;
mod data_dir;
mod engine;
pub mod error;
pub mod files;
mod library;
mod lock;
pub mod metainfo;
pub mod model;
pub mod profile;
mod state;
pub mod text;
mod tracker;
mod types;
mod url;

pub use config::Config;
pub use data_dir::{DATA_DIR_ENV, DataDir, PORTABLE_MARKER};
pub use engine::{EngineHandle, EngineOptions};
pub use error::{Error, ErrorCode, Result};
pub use library::{LocalTorrent, list_torrents};
pub use lock::InstanceLock;
pub use metainfo::{Metainfo, MetainfoError, ParsedTorrent};
pub use profile::{ClientProfile, HeaderEnvironment, ProfileError};
pub use types::{BytesPerSecond, InfoHash, ParseInfoHashError, PeerId, Timestamp};
