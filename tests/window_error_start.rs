//! The real program, started without a desktop session (BUILD-079, BUILD-080, #1441): it says why the window cannot open on stderr,
//! ends with the exit code 1, makes no vault and shows nothing on the machine of the person who runs the tests.
//!
//! Nothing can reach the desktop from this run: the environment is cleared, so no display variable is set and no dialog program is
//! looked for; the `PATH` is an empty folder; the session bus address names a socket that is not there; and the home folder, every
//! `XDG_*` folder and the temp folder are in a folder of the test.

#![cfg(target_os = "linux")]

use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use test_dir::TestDir;

/// How long the program may take before the test calls it a hang: far more than it needs.
const HANG_LIMIT: Duration = Duration::from_secs(120);

/// Every file below `dir`, as paths.
fn files_below(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_below(&path, out);
        }
        out.push(path);
    }
}

// spec: BUILD-079, BUILD-080
#[test]
fn build_079_a_start_without_a_display_says_so_ends_with_exit_code_1_and_makes_no_vault() {
    let home = TestDir::new("window-error-home");
    let path = TestDir::new("window-error-path");
    let work = TestDir::new("window-error-work");
    let out = TestDir::new("window-error-out");
    let mut command = Command::new(env!("CARGO_BIN_EXE_shale"));
    command
        .env_clear()
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_RUNTIME_DIR", home.path())
        .env("TMPDIR", home.path())
        .env("PATH", path.path())
        .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", home.join("no-bus").display()))
        .current_dir(work.path())
        .stdin(Stdio::null())
        .stdout(File::create(out.join("stdout")).unwrap())
        .stderr(File::create(out.join("stderr")).unwrap());
    // measured for coverage (DEV-010), the program writes its profile where the measurement asks, not in the working folder
    if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    let mut child = command.spawn().unwrap();
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > HANG_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the program did not end");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let (stdout, stderr) = (std::fs::read_to_string(out.join("stdout")).unwrap(), std::fs::read_to_string(out.join("stderr")).unwrap());
    assert_eq!(status.code(), Some(1), "stderr: {stderr}");
    assert!(stderr.contains("shale: Shale could not open its window: there is no screen.\n"), "{stderr}");
    assert!(stderr.contains("Shale was started without a desktop session."), "{stderr}");
    assert!(stderr.contains("What to try: "), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert_eq!(stdout, "");
    // no vault, no note: nothing in the working folder, no note file below the home folder
    assert_eq!(std::fs::read_dir(work.path()).unwrap().count(), 0, "the working folder stays empty");
    let mut made = Vec::new();
    files_below(&home, &mut made);
    assert!(!made.iter().any(|p| p.extension().is_some_and(|e| e == "md") || p.file_name().is_some_and(|n| n == "Documents")), "no vault or note was made: {made:?}");
}
