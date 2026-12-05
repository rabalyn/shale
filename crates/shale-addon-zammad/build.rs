//! Puts the manifest of the add-on next to its helper (EXT-106): `shale-source-zammad.toml` beside `shale-source-zammad` in
//! `target/<profile>/` (or `target/<triple>/<profile>/`), the folder the host looks in for a shipped helper in a development build and
//! the folder the packaging scripts copy the helper from. The host reads capabilities and schema from that file, so they are known
//! before the helper runs. No dependency: only the standard library.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=manifest.toml");
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    // OUT_DIR is `<profile folder>/build/<package>-<hash>/out` (the old layout of cargo's build folder) or
    // `<profile folder>/build/<package>/<hash>/out` (the new one): either way the profile folder, the one with the binaries, is the
    // parent of the nearest ancestor called `build`
    let profile = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()).expect("OUT_DIR is below the profile folder");
    std::fs::copy(dir.join("manifest.toml"), profile.join("shale-source-zammad.toml")).expect("copy the manifest next to the helper");
}
