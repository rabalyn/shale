//! `scripts/size-report.sh` (BUILD-045, #1235) with a fake `cargo` that only records what it is asked and in which
//! linker setting: the map builds are linked with lld, the dist build with the linker of CI, whatever the caller's
//! cargo config or RUSTFLAGS name (mold). Linux x86-64 only: the script picks the variable of the host.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::fs;
use std::path::Path;
use std::process::Command;
use test_dir::TestDir;

#[path = "../src/test_exec.rs"]
mod test_exec;

const VAR: &str = "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS";

/// The folder the script measures (`--root`): the script reads only its `Cargo.toml` (and only without a version
/// argument), keeps its files in the target folder and gives `docs/` to the example, which the fake cargo does not run.
/// The real checkout is never handed over.
fn fixture(dir: &Path) -> std::path::PathBuf {
    let checkout = dir.join("checkout");
    fs::create_dir_all(checkout.join("docs")).unwrap();
    fs::write(checkout.join("Cargo.toml"), "[package]\nname = \"shale\"\nversion = \"0.0.1\"\n").unwrap();
    checkout
}

/// Nothing but the fixture was written into the checkout.
fn assert_checkout_untouched(checkout: &Path) {
    let mut names: Vec<_> = fs::read_dir(checkout).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["Cargo.toml", "docs"]);
    assert_eq!(fs::read_dir(checkout.join("docs")).unwrap().count(), 0);
}

// spec: BUILD-045
#[test]
fn build_045_size_report_links_the_maps_with_lld_whatever_the_caller_sets() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = TestDir::new("size-report-lld");
    let (checkout, bin) = (fixture(&dir), dir.join("bin"));
    let log = dir.join("calls.log");
    // every call: `<subcommand> <first args>|<RUSTFLAGS>|<target flags>`; a `rustc` call writes the map it is asked for
    test_exec::write_script(
        &bin.join("cargo"),
        &format!(
            r##"#!/bin/sh
echo "$1|${{RUSTFLAGS-unset}}|${{{VAR}-unset}}" >> "{log}"
case "$1" in
  metadata) echo '{{}}' ;;
  rustc) for a in "$@"; do case $a in link-arg=-Wl,-Map=*) echo map > "${{a#link-arg=-Wl,-Map=}}" ;; esac; done ;;
esac
exit 0
"##,
            log = log.display()
        ),
    );
    test_exec::write_script(&bin.join("strip"), "#!/bin/sh\nexit 0\n");
    let target = dir.join("target");
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let out = Command::new("bash")
        .arg(manifest.join("scripts/size-report.sh"))
        .args(["--root", &checkout.display().to_string(), "--date", "2026-01-01", "0.0.1", "--dist-bin", &dir.display().to_string()])
        .current_dir(&*dir)
        .env("PATH", path)
        .env("CARGO_TARGET_DIR", &target)
        .env("RUSTFLAGS", "-C link-arg=-fuse-ld=mold")
        .env(VAR, "-C link-arg=-fuse-ld=mold")
        .output()
        .expect("bash runs");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    // the dist folder holds no `shale`: the script stops there, after the map builds, which is what is checked
    assert!(text.contains("no shale in the folder"), "{text}");
    let calls = fs::read_to_string(&log).unwrap();
    let rustc: Vec<&str> = calls.lines().filter(|l| l.starts_with("rustc|")).collect();
    assert!(!rustc.is_empty(), "{calls}");
    for call in rustc {
        assert_eq!(call, "rustc|unset|-C link-arg=-fuse-ld=lld", "{calls}");
    }
    // the calls that link what is measured or shipped never get the caller's mold; `cargo metadata` and the run of the
    // report's own example keep the caller's flags (they link nothing that is measured)
    let linking = |l: &&str| ["clean|", "rustc|", "build|"].iter().any(|p| l.starts_with(p));
    assert!(calls.lines().filter(linking).all(|l| !l.contains("mold")), "{calls}");
    assert_checkout_untouched(&checkout);
    assert!(target.join("size-report-files/shale.map").is_file());
}

// spec: BUILD-045
#[test]
fn build_045_size_report_builds_the_dist_with_the_default_linker_not_the_callers() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = TestDir::new("size-report-dist");
    let (checkout, bin) = (fixture(&dir), dir.join("bin"));
    let log = dir.join("calls.log");
    test_exec::write_script(
        &bin.join("cargo"),
        &format!(
            r##"#!/bin/sh
echo "$1|${{{VAR}-unset}}" >> "{log}"
case "$1" in
  metadata) echo '{{}}' ;;
  rustc) for a in "$@"; do case $a in link-arg=-Wl,-Map=*) echo map > "${{a#link-arg=-Wl,-Map=}}" ;; esac; done ;;
esac
exit 0
"##,
            log = log.display()
        ),
    );
    test_exec::write_script(&bin.join("strip"), "#!/bin/sh\nexit 0\n");
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let out = Command::new("bash")
        .arg(manifest.join("scripts/size-report.sh"))
        .args(["--root", &checkout.display().to_string(), "--date", "2026-01-01", "0.0.1"])
        .current_dir(&*dir)
        .env("PATH", path)
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .env(VAR, "-C link-arg=-fuse-ld=mold")
        .env_remove("SHALE_SIZE_REPORT_DIST")
        .output()
        .expect("bash runs");
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let calls = fs::read_to_string(&log).unwrap();
    assert!(calls.lines().any(|l| l == "build|-C link-arg=-fuse-ld=lld"), "{calls}");
    // the calls that link what is measured or shipped never get the caller's mold; `cargo metadata` and the run of the
    // report's own example keep the caller's flags (they link nothing that is measured)
    let linking = |l: &&str| ["clean|", "rustc|", "build|"].iter().any(|p| l.starts_with(p));
    assert!(calls.lines().filter(linking).all(|l| !l.contains("mold")), "{calls}");
    assert_checkout_untouched(&checkout);
    assert!(dir.join("target/size-report-files/shale.map").is_file());
}
