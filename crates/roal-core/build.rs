//! Embeds the bundled `.client` emulation profiles (`resources/clients/*.client`) into the crate.
//!
//! A generated table of `(file name, include_str!(...))` is written to `OUT_DIR`; this keeps the
//! profiles in the binary without a proc-macro dependency and with exact rebuild tracking.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

type BoxError = Box<dyn std::error::Error>;

fn env_path(name: &str) -> Result<PathBuf, BoxError> {
    env::var_os(name)
        .map(PathBuf::from)
        .ok_or_else(|| format!("{name} is not set").into())
}

fn main() -> Result<(), BoxError> {
    let clients_dir = env_path("CARGO_MANIFEST_DIR")?.join("../../resources/clients");
    println!("cargo:rerun-if-changed={}", clients_dir.display());

    let mut entries: Vec<(String, PathBuf)> = Vec::new();
    let listing = fs::read_dir(&clients_dir)
        .map_err(|e| format!("cannot read {}: {e}", clients_dir.display()))?;
    for entry in listing {
        let path = entry?.path();
        if !path.is_file() || path.extension().is_none_or(|ext| ext != "client") {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("non UTF-8 profile name: {}", path.display()))?
            .to_owned();
        println!("cargo:rerun-if-changed={}", path.display());
        entries.push((name, path));
    }
    entries.sort();

    let mut out = String::from(
        "/// Bundled profiles: `(file name, JSON content)`, sorted by file name.\n\
         pub(crate) static BUNDLED: &[(&str, &str)] = &[\n",
    );
    for (name, path) in &entries {
        writeln!(
            out,
            "    ({name:?}, include_str!({:?})),",
            path.display().to_string()
        )?;
    }
    out.push_str("];\n");

    let out_path = env_path("OUT_DIR")?.join("bundled_profiles.rs");
    fs::write(&out_path, out).map_err(|e| format!("cannot write {}: {e}", out_path.display()))?;
    Ok(())
}
