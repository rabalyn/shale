//! The vendored `hayro` and the watch over it (BUILD-071, SEC-045, SEC-097, #1278). The behaviour of the patches is tested in
//! `src/pdf/hayro_tests.rs`; here the files are: every patch is marked where it is made and written in `vendor/PATCHES.md`, and a
//! release reminds of the issues that upstream closes without an advisory.

use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    let path = rel.split('/').fold(root(), |p, part| p.join(part));
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The version of the vendored hayro that the patch table of `Cargo.toml` names.
fn vendored_hayro_version() -> String {
    let toml = read("Cargo.toml");
    let line = toml.lines().find(|l| l.starts_with("hayro = { path = \"vendor/hayro-")).expect("a patch entry for hayro");
    line.split("vendor/hayro-").nth(1).and_then(|rest| rest.split('"').next()).expect("a version in the path").to_string()
}

// spec: BUILD-071
#[test]
fn build_071_every_hayro_crate_of_the_patch_table_is_a_vendored_folder_of_that_version() {
    let toml = read("Cargo.toml");
    let mut seen = 0;
    for line in toml.lines().filter(|l| l.starts_with("hayro") && l.contains("path = \"vendor/")) {
        let folder = line.split("path = \"").nth(1).and_then(|r| r.split('"').next()).expect("a path");
        let name = line.split(' ').next().expect("a key");
        let version = folder.rsplit('-').next().expect("a version");
        let manifest = read(&format!("{folder}/Cargo.toml.orig"));
        assert!(manifest.lines().any(|l| l == format!("name = \"{name}\"")), "{folder} is the crate {name}");
        assert!(manifest.lines().any(|l| l == format!("version = \"{version}\"")), "{folder} is version {version}");
        assert!(root().join(folder.replace('/', std::path::MAIN_SEPARATOR_STR)).join("src").is_dir(), "{folder} has sources");
        seen += 1;
    }
    assert_eq!(seen, 9, "hayro and its eight sub-crates are vendored");
}

// spec: BUILD-071
#[test]
fn build_071_each_change_of_the_vendored_hayro_is_marked_in_the_code_and_written_in_the_patch_list() {
    let v = vendored_hayro_version();
    let patches = read("vendor/PATCHES.md");
    for (file, marker, listed) in [
        (format!("vendor/hayro-interpret-{v}/src/interpret/mod.rs"), "Shale: a time budget", "render deadline"),
        (format!("vendor/hayro-syntax-{v}/src/filter/lzw_flate.rs"), "Shale: the most one Flate stream", "inflate output cap"),
        (format!("vendor/hayro-interpret-{v}/src/convert.rs"), "Shale: from upstream PR #1974", "#1974"),
        (format!("vendor/hayro-{v}/src/path.rs"), "Shale: from upstream PR #1974", "#1974"),
        (format!("vendor/hayro-syntax-{v}/src/content/mod.rs"), "Shale: from upstream PR #1979", "#1979"),
    ] {
        assert!(read(&file).contains(marker), "{file} carries the mark {marker:?}");
        assert!(patches.contains(listed), "vendor/PATCHES.md lists {listed}");
    }
    assert!(read(&format!("vendor/hayro-interpret-{v}/src/convert.rs")).contains("drop at hayro 0.10.1"));
    assert!(read("vendor/CHECKSUMS").contains(&format!("hayro-syntax-{v}")), "the checksum list names the changed crates");
}

// spec: BUILD-071
#[test]
fn build_071_a_release_reminds_of_the_closed_and_the_open_issues_of_hayro() {
    let lib = read("scripts/release-lib.sh");
    assert!(lib.contains("hayro_watch_note()"));
    for issue in ["1052", "1588", "1865"] {
        assert!(lib.contains(issue), "the reminder names LaurenzV/hayro#{issue}");
    }
    assert!(lib.contains("state=closed&since="), "it names the query for the issues closed since the vendored version");
    let release = read("scripts/make-release.sh");
    assert!(release.lines().any(|l| l.trim() == "hayro_watch_note"), "make-release.sh prints it");
    let spec = read("docs/spec/engineering.md");
    assert!(spec.contains("| BUILD-071 |"));
}
