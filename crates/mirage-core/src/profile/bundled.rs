//! The 96 JOAL profiles from `resources/clients`, embedded at build time (see `build.rs`).

include!(concat!(env!("OUT_DIR"), "/bundled_profiles.rs"));
