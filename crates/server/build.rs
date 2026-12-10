use std::{io::Write as _, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/db/migrations");

    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    deflate_preloaded_json_ld(&manifest);
    let workspace = manifest.parent().and_then(|path| path.parent()).unwrap();
    println!(
        "cargo:rustc-env=MASTODON_WORKSPACE_ROOT={}",
        workspace.display()
    );

    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let description = Command::new(rustc)
        .arg("--version")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|output| output.trim().to_owned())
        .unwrap_or_else(|| "rustc".to_owned());
    let version = description
        .split_whitespace()
        .nth(1)
        .unwrap_or("unknown")
        .to_owned();
    println!("cargo:rustc-env=MASTODON_RUSTC_DESCRIPTION={description}");
    println!("cargo:rustc-env=MASTODON_RUSTC_VERSION={version}");
}

/// The preloaded JSON-LD contexts, deflated into `OUT_DIR` for `json_ld/preloaded.rs`, which
/// inflates them once. The repository keeps the readable JSON its generator writes.
fn deflate_preloaded_json_ld(manifest: &std::path::Path) {
    let source = manifest.join("src/vendor/json_ld/preloaded_data.json");
    println!("cargo:rerun-if-changed={}", source.display());
    let json = std::fs::read(&source).unwrap();
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&json).unwrap();
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(
        out.join("preloaded_data.json.deflate"),
        encoder.finish().unwrap(),
    )
    .unwrap();
}
