//! The ROAL engine: emulates a BitTorrent client's tracker traffic without transferring data.
//! Modules stay private so the compiler reports what front-ends no longer use.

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
