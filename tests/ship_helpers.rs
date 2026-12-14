//! The add-on helpers ship next to the program (EXT-106, EXT-083): `scripts/ship-helpers.sh`, which the packaging of the Linux and
//! Windows downloads and the macOS bundle use, `scripts/install.sh`, the AUR package, and the manifest that the crate's build puts next to
//! its helper. Unix only: the scripts are POSIX `sh`.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use test_dir::TestDir;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn ship(args: &[&Path]) -> Output {
    Command::new("sh").arg(Path::new(ROOT).join("scripts/ship-helpers.sh")).args(args).output().unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

fn read(rel: &str) -> String {
    fs::read_to_string(PathBuf::from(ROOT).join(rel)).unwrap()
}

// spec: EXT-106, EXT-083
#[test]
fn ext_106_a_helper_is_copied_with_its_manifest_and_nothing_else_of_the_build_folder() {
    let dir = TestDir::new("ship-helpers");
    let (from, to) = (dir.join("from"), dir.join("to"));
    fs::create_dir_all(&from).unwrap();
    for f in ["shale-source-zammad", "shale-source-zammad.toml", "shale-source-zammad.d", "shale", "libx.rlib"] {
        fs::write(from.join(f), f).unwrap();
    }
    let done = ship(&[&from, &to]);
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    assert_eq!(names(&to), ["shale-source-zammad", "shale-source-zammad.toml"], "the helper and its manifest, not the dependency file or the program");
    assert_eq!(fs::read_to_string(to.join("shale-source-zammad.toml")).unwrap(), "shale-source-zammad.toml");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(fs::metadata(to.join("shale-source-zammad")).unwrap().permissions().mode() & 0o777, 0o755);
}

// spec: EXT-106
#[test]
fn ext_106_a_helper_without_its_manifest_or_a_manifest_without_its_helper_or_no_helper_at_all_is_an_error() {
    let dir = TestDir::new("ship-helpers-bad");
    let from = dir.join("from");
    fs::create_dir_all(&from).unwrap();
    let none = ship(&[&from, &dir.join("to0")]);
    assert!(!none.status.success() && String::from_utf8_lossy(&none.stderr).contains("no add-on helper"), "{}", String::from_utf8_lossy(&none.stderr));
    fs::write(from.join("shale-source-a"), "x").unwrap();
    let no_manifest = ship(&[&from, &dir.join("to1")]);
    assert!(!no_manifest.status.success() && String::from_utf8_lossy(&no_manifest.stderr).contains("has no manifest"), "{}", String::from_utf8_lossy(&no_manifest.stderr));
    fs::remove_file(from.join("shale-source-a")).unwrap();
    fs::write(from.join("shale-source-b.toml"), "x").unwrap();
    let no_helper = ship(&[&from, &dir.join("to2")]);
    assert!(!no_helper.status.success() && String::from_utf8_lossy(&no_helper.stderr).contains("has no helper"), "{}", String::from_utf8_lossy(&no_helper.stderr));
    assert!(!ship(&[&dir.join("missing"), &dir.join("to3")]).status.success());
}

// spec: EXT-106, EXT-083
#[test]
fn ext_106_a_windows_build_ships_the_exe_helper_with_the_manifest_beside_it() {
    let dir = TestDir::new("ship-helpers-exe");
    let (from, to) = (dir.join("from"), dir.join("to"));
    fs::create_dir_all(&from).unwrap();
    for f in ["shale-source-zammad.exe", "shale-source-zammad.toml", "shale-source-zammad.pdb", "shale.exe"] {
        fs::write(from.join(f), f).unwrap();
    }
    let done = Command::new("sh").arg(Path::new(ROOT).join("scripts/ship-helpers.sh")).arg("--exe").arg(&from).arg(&to).output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    assert_eq!(names(&to), ["shale-source-zammad.exe", "shale-source-zammad.toml"]);
}

// spec: EXT-106, BUILD-024
#[test]
fn ext_106_the_macos_bundle_has_the_helper_and_its_manifest_next_to_the_program() {
    let dir = TestDir::new("ship-helpers-macos");
    let build = dir.join("build");
    fs::create_dir_all(&build).unwrap();
    for f in ["shale", "shale-source-zammad", "shale-source-zammad.toml"] {
        fs::write(build.join(f), f).unwrap();
    }
    let out = dir.join("out");
    let made = Command::new("sh").arg(Path::new(ROOT).join("scripts/macos-app.sh")).arg(build.join("shale")).arg(&out).arg("1.2.3").arg(build.join("shale")).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    assert_eq!(names(&out.join("Shale.app/Contents/MacOS")), ["shale", "shale-source-zammad", "shale-source-zammad.toml"]);
}

// spec: EXT-106, EXT-083, EXT-199
#[test]
fn ext_106_the_workflows_package_the_helpers_and_the_release_checks_the_bundle() {
    let github = read(".github/workflows/build.yml");
    assert!(github.contains("sh scripts/ship-helpers.sh target/dist dist/shale\n"), "the Linux download");
    assert!(github.contains("sh scripts/ship-helpers.sh --exe target/dist dist/shale\n"), "the Windows download");
    for check in [
        "test -x dist/Shale.app/Contents/MacOS/shale-source-zammad",
        "test -s dist/Shale.app/Contents/MacOS/shale-source-zammad.toml",
        "\"$MOUNT/Shale.app/Contents/MacOS/shale-source-zammad\"",
        "\"$MOUNT/Shale.app/Contents/MacOS/shale-source-zammad.toml\"",
        "test -x dist/Shale.app/Contents/MacOS/shale-source-caldav",
        "test -s dist/Shale.app/Contents/MacOS/shale-source-caldav.toml",
        "\"$MOUNT/Shale.app/Contents/MacOS/shale-source-caldav\"",
        "\"$MOUNT/Shale.app/Contents/MacOS/shale-source-caldav.toml\"",
    ] {
        assert!(github.contains(check), "the bundle is checked: {check}");
    }
    assert!(read(".forgejo/workflows/ci.yml").contains("sh scripts/ship-helpers.sh \"$CARGO_TARGET_DIR/release\" dist/shale"), "the Forgejo packaging check");
}

// spec: EXT-083, EXT-106, EXT-107
#[test]
fn ext_083_the_macos_release_checks_the_helper_of_every_add_on_in_the_bundle_and_the_image() {
    // macOS runs every add-on as its own program (#1046), so each helper of the workspace must be in `Contents/MacOS`: every crate with a `manifest.toml`
    let github = read(".github/workflows/build.yml");
    let mut ids: Vec<String> = fs::read_dir(PathBuf::from(ROOT).join("crates"))
        .unwrap()
        .flatten()
        .filter_map(|e| fs::read_to_string(e.path().join("manifest.toml")).ok())
        .map(|text| text.parse::<toml::Table>().expect("a manifest is TOML")["id"].as_str().expect("a manifest has an id").to_string())
        .collect();
    ids.sort();
    assert!(ids.len() >= 7, "the add-ons of the workspace: {ids:?}");
    for id in &ids {
        for check in [
            format!("test -x dist/Shale.app/Contents/MacOS/shale-source-{id}\n"),
            format!("test -s dist/Shale.app/Contents/MacOS/shale-source-{id}.toml\n"),
            format!("test -x \"$MOUNT/Shale.app/Contents/MacOS/shale-source-{id}\"\n"),
            format!("test -s \"$MOUNT/Shale.app/Contents/MacOS/shale-source-{id}.toml\"\n"),
        ] {
            assert!(github.contains(&check), "the macOS bundle is checked for the add-on {id}: {check}");
        }
    }
    // the data folder of the LaTeX add-on goes with its helper (EXT-272)
    assert!(github.contains("test -s dist/Shale.app/Contents/MacOS/shale-source-latex.sets/index.toml\n"));
    assert!(github.contains("test -s \"$MOUNT/Shale.app/Contents/MacOS/shale-source-latex.sets/index.toml\"\n"));
}

// spec: EXT-106
#[test]
fn ext_106_install_and_uninstall_put_the_helpers_next_to_the_program() {
    let dir = TestDir::new("ship-helpers-install");
    let pkg = dir.join("pkg");
    fs::create_dir_all(pkg.join("assets/icon")).unwrap();
    for f in ["shale", "shale-source-zammad", "shale-source-zammad.toml", "shale.svg"] {
        fs::write(pkg.join(f), f).unwrap();
    }
    fs::copy(Path::new(ROOT).join("assets/icon/shale.desktop"), pkg.join("shale.desktop")).unwrap();
    fs::copy(Path::new(ROOT).join("scripts/install.sh"), pkg.join("install.sh")).unwrap();
    let prefix = dir.join("prefix");
    let run = |extra: &[&str]| Command::new("sh").arg(pkg.join("install.sh")).arg("--prefix").arg(&prefix).args(extra).output().unwrap();
    let put = run(&[]);
    assert!(put.status.success(), "{}", String::from_utf8_lossy(&put.stderr));
    assert_eq!(names(&prefix.join("bin")), ["shale", "shale-source-zammad", "shale-source-zammad.toml"]);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(fs::metadata(prefix.join("bin/shale-source-zammad")).unwrap().permissions().mode() & 0o777, 0o755);
    assert_eq!(fs::metadata(prefix.join("bin/shale-source-zammad.toml")).unwrap().permissions().mode() & 0o777, 0o644);
    let gone = run(&["--uninstall"]);
    assert!(gone.status.success(), "{}", String::from_utf8_lossy(&gone.stderr));
    assert!(names(&prefix.join("bin")).is_empty(), "{:?}", names(&prefix.join("bin")));
}

// spec: EXT-106
#[test]
fn ext_106_the_aur_package_installs_the_helpers_next_to_the_program() {
    let pkgbuild = read("packaging/aur/shale-bin/PKGBUILD");
    assert!(pkgbuild.contains("for f in shale-source-*; do") && pkgbuild.contains("\"${pkgdir}/usr/bin/$f\""), "{pkgbuild}");
}

// spec: EXT-106, EXT-199
#[test]
fn ext_106_the_crates_build_puts_the_manifest_next_to_the_helper_under_the_name_the_host_reads() {
    let build = read("crates/shale-addon-zammad/build.rs");
    assert!(build.contains("shale-source-zammad.toml") && build.contains("manifest.toml"), "{build}");
    let caldav = read("crates/shale-addon-caldav/build.rs");
    assert!(caldav.contains("shale-source-caldav.toml") && caldav.contains("manifest.toml"), "{caldav}");
}

// spec: EXT-272
#[test]
fn ext_272_the_data_folder_of_a_helper_is_copied_whole_with_it_and_an_old_copy_is_replaced() {
    let dir = TestDir::new("ship-helpers-data");
    let (from, to) = (dir.join("from"), dir.join("to"));
    let sets = from.join("shale-source-latex.sets");
    fs::create_dir_all(sets.join("tuda/kinds")).unwrap();
    for f in ["shale-source-latex", "shale-source-latex.toml", "sets-not-of-it"] {
        fs::write(from.join(f), f).unwrap();
    }
    fs::write(sets.join("index.toml"), "index").unwrap();
    fs::write(sets.join("tuda/kinds/pub.toml"), "pub").unwrap();
    // a folder of another name is not the helper's data
    fs::create_dir_all(from.join("shale-source-other.sets")).unwrap();
    // a copy from an earlier build, with a file the new build does not have
    fs::create_dir_all(to.join("shale-source-latex.sets")).unwrap();
    fs::write(to.join("shale-source-latex.sets/old.toml"), "old").unwrap();
    let done = ship(&[&from, &to]);
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    assert_eq!(names(&to), ["shale-source-latex", "shale-source-latex.sets", "shale-source-latex.toml"]);
    assert_eq!(names(&to.join("shale-source-latex.sets")), ["index.toml", "tuda"]);
    assert_eq!(fs::read_to_string(to.join("shale-source-latex.sets/tuda/kinds/pub.toml")).unwrap(), "pub");
}
