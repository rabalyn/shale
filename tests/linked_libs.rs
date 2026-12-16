//! The shared libraries the built `shale` needs are only the ones on the allow list of `scripts/check-linked-libs.sh`
//! (BUILD-078, #1422, #1318). Linux only: ELF files and `readelf`.
#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;

// spec: BUILD-078
#[test]
fn build_078_the_built_shale_links_only_libraries_of_the_allow_list() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = Command::new("sh").arg(root.join("scripts/check-linked-libs.sh")).arg(env!("CARGO_BIN_EXE_shale")).current_dir(root).output().expect("sh starts");
    // readelf is part of binutils, which a Rust build on Linux needs: a missing one is a failure (exit code 2), not a skip
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

// spec: BUILD-078: the release build checks the files it ships, before it packs them
#[test]
fn build_078_the_release_build_checks_the_linked_libraries_before_packing() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let build = std::fs::read_to_string(root.join(".github/workflows/build.yml")).unwrap();
    let check = build.find("scripts/check-linked-libs.sh").expect("build.yml runs the check");
    let package = build.find("- name: Package").expect("build.yml has a Package step");
    assert!(check < package, "the check comes before the first Package step");
}
