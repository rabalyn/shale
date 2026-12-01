//! The Windows trampoline against the real system (SEC-060, SEC-061, ADR-0055): `shale --confine-exec … -- <program>`
//! starts the program at the low integrity level. The program is this test program again, told what to try by
//! `SHALE_CONFINE_TRY`. Only Windows runs the tests (GitHub's `main-check.yml`); on other systems the file has none.
#![cfg(windows)]

use std::path::Path;
use std::process::{Command, Output};

const TRY: &str = "SHALE_CONFINE_TRY";

/// The child: does what `SHALE_CONFINE_TRY` says (`write:<file>`, `exit:<code>`, `say:<text>`, `args`) and ends with 0 when it worked
/// and 1 when it did not. Without the variable it is a test that passes.
#[test]
fn child_of_the_windows_confinement_tests() {
    let Ok(what) = std::env::var(TRY) else { return };
    let (kind, arg) = what.split_once(':').unwrap_or((&what, ""));
    let worked = match kind {
        "write" => std::fs::write(arg, b"x").is_ok(),
        "exit" => std::process::exit(arg.parse().unwrap()),
        "say" => {
            println!("SAID[{arg}]");
            true
        }
        "args" => {
            for a in std::env::args().skip(1) {
                println!("ARG[{a}]");
            }
            true
        }
        _ => false,
    };
    std::process::exit(if worked { 0 } else { 1 });
}

/// Run the child under the trampoline with the folders `write` and the extra arguments `extra`.
fn run(write: &[&Path], what: &str, extra: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_shale"));
    cmd.arg("--confine-exec");
    for w in write {
        cmd.arg("--write").arg(w);
    }
    cmd.arg("--").arg(std::env::current_exe().unwrap());
    cmd.args(["--exact", "child_of_the_windows_confinement_tests", "--nocapture", "--test-threads=1"]).args(extra).env(TRY, what);
    cmd.output().unwrap()
}

// spec: SEC-060
#[test]
fn sec_060_a_program_in_the_trampoline_writes_in_its_folder_and_not_in_another() {
    let dir = test_dir::TestDir::new("win-confine-write");
    let (work, other) = (dir.join("work"), dir.join("other"));
    for d in [&work, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    let inside = run(&[&work], &format!("write:{}", work.join("out.txt").display()), &[]);
    assert!(inside.status.success(), "{inside:?}");
    assert!(work.join("out.txt").exists(), "the file of the work folder is there");
    let outside = run(&[&work], &format!("write:{}", other.join("new.txt").display()), &[]);
    assert_eq!(outside.status.code(), Some(1), "{outside:?}");
    assert!(!other.join("new.txt").exists(), "nothing is written outside the policy");
    // a policy without a folder: no write at all
    assert_eq!(run(&[], &format!("write:{}", work.join("again.txt").display()), &[]).status.code(), Some(1));
}

// spec: SEC-060
#[test]
fn sec_060_a_policy_with_dev_null_in_its_write_list_still_confines_a_program_to_its_temporary_folder() {
    // the `--write` list of a policy from `policies::base` (`/dev/null` first) as an old trampoline start gets it;
    // that `sandbox::unconfined_reason` is None for such a policy is `sandbox/windows.rs`'s test (this file cannot call the crate)
    let dir = test_dir::TestDir::new("win-confine-devnull");
    let (work, other) = (dir.join("work"), dir.join("other"));
    for d in [&work, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    let null = Path::new("/dev/null");
    let inside = run(&[null, &work], &format!("write:{}", work.join("out.txt").display()), &[]);
    assert!(inside.status.success(), "{inside:?}");
    let outside = run(&[null, &work], &format!("write:{}", other.join("new.txt").display()), &[]);
    assert_eq!(outside.status.code(), Some(1), "{outside:?}");
}

// spec: SEC-060
#[test]
fn sec_060_the_trampoline_passes_the_exit_code_and_the_output_of_the_program_through() {
    assert_eq!(run(&[], "exit:7", &[]).status.code(), Some(7));
    let said = run(&[], "say:hello world", &[]);
    assert!(said.status.success() && String::from_utf8_lossy(&said.stdout).contains("SAID[hello world]"), "{said:?}");
    let missing = Command::new(env!("CARGO_BIN_EXE_shale")).args(["--confine-exec", "--", "no-such-program-for-shale.exe"]).output().unwrap();
    assert_eq!(missing.status.code(), Some(125), "a program that cannot start is the trampoline's failure: {missing:?}");
    let bad = Command::new(env!("CARGO_BIN_EXE_shale")).args(["--confine-exec", "--write"]).output().unwrap();
    assert_eq!(bad.status.code(), Some(125), "{bad:?}");
}

// spec: SEC-060
#[test]
fn sec_060_arguments_with_spaces_quotes_and_unicode_reach_the_program_as_they_were() {
    let awkward = ["two words", "say \"hi\"", "back\\slash\\", "ünï 日本", "a=b c"];
    let out = run(&[], "args", &awkward);
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    for a in awkward {
        assert!(text.contains(&format!("ARG[{a}]")), "{a:?} in {text}");
    }
}
