//! The confined starter of the TeX programs for an engine in process (EXT-271): a stand-in `lualatex` is started with the caller's variables only, writes only the folder of the run,
//! is ended at its limit, and a name outside the TeX program folder is refused. The stand-ins are shell scripts, so these tests are Unix only (a Windows start goes through the
//! AppContainer, which no script can stand in for).
#![cfg(unix)]

use super::programs::ConfinedPrograms;
use shale_source_protocol::{LatexOptions, Programs, RanEnding};
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use test_dir::TestDir;

/// A TeX program folder below `dir` with the stand-in `name` that runs `body`.
fn tex_bin(dir: &TestDir, name: &str, body: &str) -> LatexOptions {
    let bin = dir.join("tex-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let file = bin.join(name);
    crate::fsutil::create_new(&file, format!("#!/bin/sh\n{body}\n").as_bytes()).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    LatexOptions::new(&bin.display().to_string())
}

fn pair(k: &str, v: impl Into<OsString>) -> (OsString, OsString) {
    (k.into(), v.into())
}

fn run_in(p: &ConfinedPrograms, program: &str, dir: &Path, env: &[(OsString, OsString)], limit: Duration) -> std::io::Result<shale_source_protocol::Ran> {
    p.run(program, &[OsString::from("main.tex")], dir, env, limit, &AtomicBool::new(false))
}

// spec: EXT-271
#[test]
fn ext_271_the_program_gets_only_the_given_variables_writes_its_folder_and_its_output_comes_back() {
    let dir = TestDir::new("engine-programs-run");
    let latex = tex_bin(&dir, "lualatex", "echo \"arg=$1 mine=$MINE\"; echo \"home=${HOME:-none} marker=${SHALE_PROGRAMS_MARKER:-none}\"; echo done > out.aux");
    let work = dir.join("scratch");
    std::fs::create_dir_all(&work).unwrap();
    std::env::set_var("SHALE_PROGRAMS_MARKER", "secret");
    let ran = run_in(&ConfinedPrograms::new(&latex), "lualatex", &work, &[pair("MINE", "yes")], Duration::from_secs(60)).unwrap();
    assert!(ran.success(), "{ran:?}");
    assert!(ran.tail.contains("arg=main.tex mine=yes") && ran.tail.contains("home=none marker=none"), "{}", ran.tail);
    assert!(work.join("out.aux").is_file(), "the program wrote in its folder");
}

// spec: EXT-271
#[test]
fn ext_271_a_program_that_runs_past_its_limit_is_ended_and_a_missing_or_foreign_name_is_refused() {
    let dir = TestDir::new("engine-programs-limit");
    let latex = tex_bin(&dir, "lualatex", "/bin/sleep 300");
    let p = ConfinedPrograms::new(&latex);
    let work = dir.join("scratch");
    std::fs::create_dir_all(&work).unwrap();
    assert_eq!(run_in(&p, "lualatex", &work, &[], Duration::from_secs(1)).unwrap().ending, RanEnding::TimedOut);
    assert_eq!(run_in(&p, "biber", &work, &[], Duration::from_secs(1)).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    for bad in ["../lualatex", "/bin/sh", "a/b", "", "..", "C:x"] {
        assert_eq!(run_in(&p, bad, &work, &[], Duration::from_secs(1)).unwrap_err().kind(), std::io::ErrorKind::InvalidInput, "{bad:?}");
    }
}

// spec: EXT-271
#[test]
fn ext_271_a_run_whose_cancel_flag_is_set_is_ended_with_what_it_started_and_says_so() {
    let dir = TestDir::new("engine-programs-cancel");
    let latex = tex_bin(&dir, "lualatex", "/bin/sleep 300 & echo $! > child.pid; wait");
    let p = ConfinedPrograms::new(&latex);
    let work = dir.join("scratch");
    std::fs::create_dir_all(&work).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let setter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        flag.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let ran = p.run("lualatex", &[], &work, &[], Duration::from_secs(120), &cancel).unwrap();
    setter.join().unwrap();
    assert_eq!(ran.ending, RanEnding::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(60), "the run was ended, not waited for");
    let pid = std::fs::read_to_string(work.join("child.pid")).map(|t| t.trim().to_string()).unwrap_or_default();
    if !pid.is_empty() {
        std::thread::sleep(Duration::from_millis(300));
        let alive = std::process::Command::new("kill").args(["-0", &pid]).stderr(std::process::Stdio::null()).status().unwrap().success();
        assert!(!alive, "what the program started was ended with it");
    }
}

// spec: EXT-271
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn ext_271_the_program_cannot_write_outside_the_folder_of_its_run_where_the_system_confines() {
    // Linux (its sandbox) and macOS (`sandbox-exec`); run on macOS 27.2 arm64 (#1046)
    if !crate::sandbox::support().files {
        return;
    }
    let dir = TestDir::new("engine-programs-confined");
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let latex = tex_bin(&dir, "lualatex", "echo x > \"$OUTSIDE/leak.txt\"; echo y > inside.txt");
    let work = dir.join("scratch");
    std::fs::create_dir_all(&work).unwrap();
    run_in(&ConfinedPrograms::new(&latex), "lualatex", &work, &[pair("OUTSIDE", outside.as_os_str())], Duration::from_secs(60)).unwrap();
    assert!(work.join("inside.txt").is_file(), "the folder of the run is written");
    assert!(!outside.join("leak.txt").exists(), "nothing else is");
}
