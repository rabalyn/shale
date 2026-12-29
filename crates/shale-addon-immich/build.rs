//! Copies the add-on's manifest next to the helper binary (`<profile>/shale-source-immich.toml`), so the host finds it at runtime
//! (EXT-106, EXT-083) in every build: a `cargo build`, a test run and a packaged install.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=manifest.toml");
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    // `OUT_DIR` is `<profile>/build/<crate>-<hash>/out`, or deeper in a newer cargo layout: the profile folder is the one above `build`
    let profile = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()).expect("OUT_DIR is below the profile folder");
    std::fs::copy(dir.join("manifest.toml"), profile.join("shale-source-immich.toml")).expect("copy the manifest next to the helper");
}
