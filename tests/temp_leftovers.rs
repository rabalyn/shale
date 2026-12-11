//! `scripts/check-temp-leftovers.sh` fails when a test run left something in its private temp
//! folder, and `scripts/land.sh` runs the tests that way (DEV-055, #751). Linux only: shell script.
#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::{Command, Output};

fn check(dir: &Path) -> Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    Command::new("sh").arg(root.join("scripts/check-temp-leftovers.sh")).arg(dir).output().expect("sh runs")
}

#[test]
fn dev_055_an_empty_temp_folder_passes() {
    let dir = test_dir::TestDir::new("leftovers-empty");
    let out = check(&dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn dev_055_a_left_over_folder_fails_and_is_named() {
    let dir = test_dir::TestDir::new("leftovers-found");
    std::fs::create_dir(dir.join("shale-forgotten-1-0")).unwrap();
    std::fs::write(dir.join(".hidden"), "x").unwrap();
    let out = check(&dir);
    let text = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("shale-forgotten-1-0") && text.contains(".hidden"), "{text}");
}

#[test]
fn dev_055_a_missing_folder_is_an_error_not_a_pass() {
    let dir = test_dir::TestDir::new("leftovers-missing");
    let out = check(&dir.join("nope"));
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn dev_055_land_runs_the_tests_with_a_private_temp_folder_and_checks_it() {
    let land = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/land.sh")).unwrap();
    // every nextest run goes through nextest_in_private_tmp (nextest_steps and the coverage steps), which sets the private TMPDIR on the run
    assert!(land.contains("nextest_in_private_tmp() {"), "the function that runs nextest in a private temp folder");
    assert!(land.contains("env TMPDIR=\"$test_tmp\" \"${NEXTEST_WRAP[@]}\" cargo nextest run"), "nextest runs with the private TMPDIR");
    assert!(land.contains("s \"$run_name\" nextest_in_private_tmp"), "and the test steps use it");
    assert!(land.contains("check-temp-leftovers.sh\" \"$test_tmp\""), "and the folder is checked afterwards");
}
