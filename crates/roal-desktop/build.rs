//! Build script: embeds the Windows icon, version information and manifest.

use std::env;
use std::path::{Path, PathBuf};

fn main() {
    for input in [
        "windows/roal.rc.in",
        "windows/roal.exe.manifest",
        "icons/icon.ico",
    ] {
        println!("cargo::rerun-if-changed={input}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if let Err(error) = compile_resources() {
        // Without the manifest wxWidgets draws unthemed controls: better to fail the build.
        panic!("cannot build the Windows resources: {error}");
    }
}

fn compile_resources() -> Result<(), String> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?);
    let out_dir = PathBuf::from(env::var("OUT_DIR").map_err(|e| e.to_string())?);
    let version = env::var("CARGO_PKG_VERSION").map_err(|e| e.to_string())?;

    let template = std::fs::read_to_string(manifest_dir.join("windows/roal.rc.in"))
        .map_err(|e| format!("windows/roal.rc.in: {e}"))?;
    let rc = template
        .replace("@VERSION_COMMA@", &version_comma(&version))
        .replace("@VERSION@", &version)
        .replace("@ICON@", &rc_path(&manifest_dir.join("icons/icon.ico")))
        .replace(
            "@MANIFEST@",
            &rc_path(&manifest_dir.join("windows/roal.exe.manifest")),
        );
    let rc_file = out_dir.join("roal.rc");
    std::fs::write(&rc_file, rc).map_err(|e| format!("{}: {e}", rc_file.display()))?;

    embed_resource::compile(&rc_file, embed_resource::NONE)
        .manifest_required()
        .map_err(|e| e.to_string())
}

/// `1.2.3-beta.1` → `1,2,3,0`.
fn version_comma(version: &str) -> String {
    let mut parts = version
        .split(['.', '-', '+'])
        .map(|part| part.parse::<u16>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    format!("{},{},{},0", next(), next(), next())
}

fn rc_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "\\\\")
}
