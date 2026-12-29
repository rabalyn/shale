//! Puts the manifest of the add-on next to its helper (EXT-106): `shale-source-latex.toml` beside `shale-source-latex` in
//! `target/<profile>/` (or `target/<triple>/<profile>/`), the folder the host looks in for a shipped helper in a development build and
//! the folder the packaging scripts copy the helper from. The host reads the engines from that file, so they are known before the
//! helper runs. The template sets of the catalogue (`[catalogue]`, EXT-272) are copied the same way: the folder `sets/` of the package becomes
//! `shale-source-latex.sets/` beside the helper (a shipped helper shares its folder with the program, so the data folder carries the helper's
//! name). No dependency: only the standard library.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=manifest.toml");
    println!("cargo:rerun-if-changed=sets");
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    // OUT_DIR is `<profile folder>/build/<package>-<hash>/out` (the old layout of cargo's build folder) or
    // `<profile folder>/build/<package>/<hash>/out` (the new one): either way the profile folder, the one with the binaries, is the
    // parent of the nearest ancestor called `build`
    let profile = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()).expect("OUT_DIR is below the profile folder");
    std::fs::copy(dir.join("manifest.toml"), profile.join("shale-source-latex.toml")).expect("copy the manifest next to the helper");
    let to = profile.join("shale-source-latex.sets");
    if to.exists() {
        std::fs::remove_dir_all(&to).expect("remove the old copy of the template sets");
    }
    copy_dir(&dir.join("sets"), &to);
}

/// `from` and everything below it, copied to `to`.
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap_or_else(|e| panic!("create {}: {e}", to.display()));
    for entry in std::fs::read_dir(from).unwrap_or_else(|e| panic!("read {}: {e}", from.display())) {
        let entry = entry.expect("read a folder entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("the type of a folder entry").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap_or_else(|e| panic!("copy {}: {e}", entry.path().display()));
        }
    }
}
