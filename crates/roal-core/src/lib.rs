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
//!
//! Everything the front-ends use is exported here, each item under one path; the modules stay
//! private so that the compiler reports what is no longer used.

mod bandwidth;
mod bencode;
mod config;
mod data_dir;
mod engine;
mod error;
mod files;
mod instance;
mod library;
mod lock;
mod metainfo;
pub mod model;
mod profile;
mod state;
mod text;
mod tracker;
mod types;
mod url;

pub use config::Config;
pub use data_dir::DataDir;
pub use engine::{EngineHandle, EngineOptions};
pub use error::{Error, ErrorCode, Result};
pub use files::{create_private_dir_all, write_private_atomically};
pub use instance::{InstanceFile, InstanceInfo};
pub use lock::InstanceLock;
pub use metainfo::{MAX_TORRENT_FILE_SIZE, Metainfo, ParsedTorrent};
pub use profile::{HeaderEnvironment, bundled_profiles, is_valid_client_name};
pub use text::{Escaped, escape};
pub use tracker::tls_connector;
pub use types::{BytesPerSecond, InfoHash, Timestamp};
