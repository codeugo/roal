//! Embeds the web UI (`web/dist`, built by Vite) into the crate.
//!
//! Every file is stored once: gzip-compressed at build time when that pays off (the server
//! serves the compressed bytes as-is and inflates them only for the rare client that does not
//! accept gzip), raw otherwise. A generated table maps each path to its content type, a weak
//! `ETag` and its caching policy; it is `include!`d by `src/ui.rs`.
//!
//! This script never runs npm. When `web/dist/index.html` does not exist (a fresh checkout
//! without Node), a small placeholder page explaining how to build the UI is embedded instead
//! and a cargo warning is emitted: `cargo build` always succeeds.
//!
//! `MIRAGE_WEB_DIST` overrides the location of the built UI.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

use flate2::Compression;
use flate2::write::GzEncoder;

type BoxError = Box<dyn std::error::Error>;

const PLACEHOLDER: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex, nofollow">
<title>Mirage</title>
<link rel="stylesheet" href="placeholder.css">
</head>
<body>
<main>
<h1>Mirage</h1>
<p>The server is running, but this binary was built without the web UI.</p>
<p>Build the UI, then rebuild Mirage:</p>
<pre>cd web
npm ci
npm run build
cd ..
cargo build --release</pre>
<p class="muted">The HTTP API is available under <code>./api/v1/</code>.</p>
</main>
</body>
</html>
"#;

/// Style of the placeholder page, in a file of its own: the Content Security Policy allows no
/// inline style.
const PLACEHOLDER_CSS: &str = r#"body{margin:0;min-height:100vh;display:grid;place-items:center;background:#0F0E17;color:#ECEAF5;
font:16px/1.6 system-ui,-apple-system,"Segoe UI",sans-serif}
main{max-width:36rem;padding:2rem}
h1{margin:0 0 .5rem;font-size:2rem;background:linear-gradient(90deg,#FFB347,#FF6B5E,#7C5CFF);
-webkit-background-clip:text;background-clip:text;color:transparent}
code,pre{font-family:ui-monospace,Consolas,monospace;background:#1A1826;border:1px solid #2A2740;border-radius:6px}
code{padding:.1rem .3rem}pre{padding:.75rem 1rem;overflow:auto}
p.muted{color:#9C98B5}
"#;

/// Files with this extension are compressed when it saves at least 10 %.
const COMPRESSIBLE: &[&str] = &[
    "html",
    "js",
    "mjs",
    "css",
    "svg",
    "json",
    "webmanifest",
    "txt",
    "xml",
    "map",
    "ico",
];

fn env_path(name: &str) -> Result<PathBuf, BoxError> {
    env::var_os(name)
        .map(PathBuf::from)
        .ok_or_else(|| format!("{name} is not set").into())
}

fn content_type(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map_or("", |(_, ext)| ext);
    match ext.to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// 64-bit FNV-1a: stable across toolchains, good enough to tell file versions apart.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Collects the files under `dir` as (`/`-separated relative path, content), skipping dot files.
fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), BoxError> {
    for entry in fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect(root, &path, out)?;
        } else if path.is_file() {
            let relative = path
                .strip_prefix(root)?
                .components()
                .map(|c| {
                    c.as_os_str()
                        .to_str()
                        .ok_or_else(|| format!("non UTF-8 file name: {}", path.display()))
                })
                .collect::<Result<Vec<_>, _>>()?
                .join("/");
            let bytes =
                fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            out.push((relative, bytes));
        }
    }
    Ok(())
}

fn gzip(bytes: &[u8]) -> Result<Vec<u8>, BoxError> {
    let mut encoder = GzEncoder::new(Vec::with_capacity(bytes.len() / 3), Compression::best());
    encoder.write_all(bytes)?;
    Ok(encoder.finish()?)
}

fn main() -> Result<(), BoxError> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MIRAGE_WEB_DIST");
    println!("cargo::rustc-check-cfg=cfg(mirage_ui_placeholder)");

    let manifest_dir = env_path("CARGO_MANIFEST_DIR")?;
    let dist = env::var_os("MIRAGE_WEB_DIST")
        .map_or_else(|| manifest_dir.join("../../web/dist"), PathBuf::from);

    let mut files = Vec::new();
    if dist.join("index.html").is_file() {
        println!("cargo:rerun-if-changed={}", dist.display());
        collect(&dist, &dist, &mut files)?;
    } else {
        // Rebuild as soon as the UI gets built: creating `dist` changes its parent directory.
        if let Some(web) = dist.parent().filter(|web| web.is_dir()) {
            println!("cargo:rerun-if-changed={}", web.display());
        }
        println!(
            "cargo:warning=web UI not found ({} has no index.html): embedding a placeholder page. \
             Run `npm ci && npm run build` in web/ and rebuild to embed the real UI.",
            dist.display()
        );
        println!("cargo:rustc-cfg=mirage_ui_placeholder");
        files.push(("index.html".to_owned(), PLACEHOLDER.as_bytes().to_vec()));
        files.push((
            "placeholder.css".to_owned(),
            PLACEHOLDER_CSS.as_bytes().to_vec(),
        ));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let out_dir = env_path("OUT_DIR")?;
    let blobs = out_dir.join("ui");
    fs::create_dir_all(&blobs)?;

    let mut table = String::from(
        "/// Embedded UI files, sorted by path (binary-searchable).\n\
         pub(crate) static ASSETS: &[Asset] = &[\n",
    );
    for (index, (path, bytes)) in files.iter().enumerate() {
        let ext = path.rsplit_once('.').map_or("", |(_, ext)| ext);
        let compressed = if COMPRESSIBLE.contains(&ext.to_ascii_lowercase().as_str()) {
            Some(gzip(bytes)?).filter(|gz| gz.len() * 10 < bytes.len() * 9)
        } else {
            None
        };
        let gzipped = compressed.is_some();
        let stored = compressed.unwrap_or_else(|| bytes.clone());
        let blob = blobs.join(format!("{index}.bin"));
        fs::write(&blob, &stored).map_err(|e| format!("cannot write {}: {e}", blob.display()))?;
        // Vite fingerprints everything it emits under `assets/`: those never change.
        let immutable = path.starts_with("assets/");
        writeln!(
            table,
            "    Asset {{ path: {path:?}, content_type: {:?}, etag: \"W/\\\"{:016x}\\\"\", \
             gzipped: {gzipped}, immutable: {immutable}, body: include_bytes!({:?}) }},",
            content_type(path),
            fnv1a(bytes),
            blob.display().to_string(),
        )?;
    }
    table.push_str("];\n");

    let generated = out_dir.join("ui_assets.rs");
    fs::write(&generated, table)
        .map_err(|e| format!("cannot write {}: {e}", generated.display()))?;
    Ok(())
}
