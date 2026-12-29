//! The programs started as processes (EXT-277): a script in the `tex_bin` folder stands in for LuaLaTeX. Unix only (scripts); the process group, the
//! cleaned environment and the limit are what the runner promises.

#![cfg(unix)]

use crate::runner::{StdPrograms, KEEP_ENV};
use shale_source_protocol::{Programs, RanEnding};
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use test_dir::TestDir;

/// A folder of TeX programs with the script `name`.
fn bin(tag: &str, name: &str, script: &str) -> (TestDir, StdPrograms) {
    let d = TestDir::new(&format!("latex-runner-{tag}"));
    std::fs::create_dir_all(d.join("bin")).unwrap();
    let path = d.join("bin").join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let programs = StdPrograms::new(d.join("bin").to_str().unwrap());
    (d, programs)
}

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

// spec: EXT-277
#[test]
fn ext_277_a_program_of_the_tex_folder_runs_in_the_given_folder_with_its_exit_code_and_output() {
    let (d, programs) = bin("exit", "lualatex", "echo \"hello $1\"; pwd; echo oops >&2; exit 3");
    let work = d.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let ran = programs.run("lualatex", &args(&["x"]), &work, &[], Duration::from_secs(30), &AtomicBool::new(false)).unwrap();
    assert_eq!(ran.ending, RanEnding::Exited(Some(3)));
    assert!(ran.tail.contains("hello x") && ran.tail.contains("oops"), "{}", ran.tail);
    assert!(ran.tail.lines().any(|l| Path::new(l).file_name().is_some_and(|n| n == "work")), "it ran in the folder it was given: {}", ran.tail);
    assert!(!ran.success());
}

// spec: EXT-277
#[test]
fn ext_277_the_environment_is_cleaned_the_tex_folder_leads_the_path_and_the_job_s_variables_are_set() {
    let (d, programs) = bin("env", "lualatex", "echo \"path=$PATH\"; echo \"foo=$FOO\"; echo \"cargo=${CARGO_MANIFEST_DIR-unset}\"; echo \"home=${HOME-unset}\"");
    let ran = programs.run("lualatex", &[], &d, &[(OsString::from("FOO"), OsString::from("bar"))], Duration::from_secs(30), &AtomicBool::new(false)).unwrap();
    assert!(ran.success(), "{}", ran.tail);
    let bin = d.join("bin");
    assert!(ran.tail.contains(&format!("path={}", bin.display())), "{}", ran.tail);
    assert!(ran.tail.contains("foo=bar") && ran.tail.contains("cargo=unset"), "{}", ran.tail);
    assert!(KEEP_ENV.contains(&"HOME") && !KEEP_ENV.iter().any(|k| k.contains("TOKEN") || k.contains("KEY") || k.contains("SECRET")));
}

// spec: EXT-277
#[test]
fn ext_277_a_program_that_runs_too_long_is_ended_with_everything_it_started() {
    let (d, programs) = bin("limit", "lualatex", "sleep 30 & echo $! > child.pid; wait");
    // the program writes its child's pid first and then blocks. A limit that ends it before it has written (a loaded machine starts the shell late)
    // proves nothing about the child, so that run is tried again with a limit twice as long, a counted number of times (DEV-130: no assertion on time)
    let mut limit = Duration::from_millis(500);
    let mut written = false;
    for _ in 0..8 {
        let _ = std::fs::remove_file(d.join("child.pid"));
        let ran = programs.run("lualatex", &[], &d, &[], limit, &AtomicBool::new(false)).unwrap();
        assert_eq!(ran.ending, RanEnding::TimedOut);
        let pid_text = std::fs::read_to_string(d.join("child.pid")).unwrap_or_default();
        if pid_text.trim().parse::<i32>().is_ok() {
            written = true;
            break;
        }
        limit *= 2;
    }
    assert!(written, "the program wrote the pid of its child before a limit of {limit:?}");
    let pid: i32 = std::fs::read_to_string(d.join("child.pid")).unwrap().trim().parse().unwrap();
    // `run` has waited for the program, and the kill of the group is a signal: the child is gone as soon as the system has handled it, which is
    // polled for a counted number of times, not slept for a set time
    let alive = || std::process::Command::new("kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().unwrap().success();
    for _ in 0..2000 {
        if !alive() {
            break;
        }
        std::thread::yield_now();
    }
    // the child of the script is gone with its group: `kill -0` finds no such process
    assert!(!alive(), "the child of the program was ended too");
}

// spec: EXT-277
#[test]
fn ext_277_the_cancel_flag_ends_the_program_that_runs() {
    let d = TestDir::new("latex-runner-cancel");
    std::fs::create_dir_all(d.join("bin")).unwrap();
    let path = d.join("bin").join("lualatex");
    std::fs::write(&path, "#!/bin/sh\nsleep 30\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let programs = StdPrograms::new(d.join("bin").to_str().unwrap());
    let flag = Arc::clone(&cancel);
    let setter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        flag.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let ran = programs.run("lualatex", &[], &d, &[], Duration::from_secs(60), &cancel).unwrap();
    setter.join().unwrap();
    assert_eq!(ran.ending, RanEnding::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(20) && !ran.success());
}

// spec: EXT-277
#[test]
fn ext_277_only_a_plain_name_of_a_program_in_the_tex_folder_is_started() {
    let (d, programs) = bin("names", "lualatex", "exit 0");
    for bad in ["", "../sh", "/bin/sh", "a b", "lualatex;ls", "..", "a/b"] {
        assert!(programs.run(bad, &[], &d, &[], Duration::from_secs(5), &AtomicBool::new(false)).is_err(), "{bad:?}");
    }
    assert!(programs.run("nosuchprogram", &[], &d, &[], Duration::from_secs(5), &AtomicBool::new(false)).is_err(), "a program that is not in the folder is not looked for elsewhere");
    assert!(programs.run("lualatex", &[], &d, &[], Duration::from_secs(5), &AtomicBool::new(false)).unwrap().success());
}

// spec: EXT-277
#[test]
fn ext_277_a_program_that_closes_its_pipes_is_waited_for_until_it_ends() {
    // the exit code comes after the pipes are closed, once at once and once after the program has gone on for a while
    let (d, programs) = bin("closed-pipes", "lualatex", "exec >&- 2>&-\nif [ \"$1\" = slow ]; then sleep 0.3; exit 4; fi\nexit 3");
    let cancel = AtomicBool::new(false);
    let at_once = programs.run("lualatex", &args(&["quick"]), &d.join("bin"), &[], Duration::from_secs(60), &cancel).unwrap();
    assert_eq!(at_once.ending, RanEnding::Exited(Some(3)));
    let later = programs.run("lualatex", &args(&["slow"]), &d.join("bin"), &[], Duration::from_secs(60), &cancel).unwrap();
    assert_eq!(later.ending, RanEnding::Exited(Some(4)));
}
