//! Self-tests of the sweep of `test-dir` (DEV-054, #802): the folders of finished processes are
//! removed, nothing else is.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use test_dir::{sweep_in, TestDir, KEPT_AGE, PANIC_MARKER, STALE_AGE};

/// The process ID of a process that has finished (and is reaped): the test binary itself, asked for
/// its list of tests, which ends at once.
fn dead_pid() -> u32 {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap()).arg("--list").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

/// A folder `name` in `parent` that is `age` old.
fn aged(parent: &Path, name: &str, age: Duration) -> PathBuf {
    let dir = parent.join(name);
    fs::create_dir_all(&dir).unwrap();
    set_age(&dir, age);
    dir
}

fn set_age(path: &Path, age: Duration) {
    // a folder is opened for writing its time with backup semantics on Windows (`File::open` gives no right to set it)
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        fs::OpenOptions::new().write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path).unwrap()
    };
    #[cfg(not(windows))]
    let file = File::open(path).unwrap();
    file.set_modified(SystemTime::now() - age).unwrap();
}

fn hour() -> Duration {
    Duration::from_secs(3600)
}

#[test]
fn dev_054_the_sweep_removes_a_stale_folder_of_a_dead_process() {
    let parent = TestDir::new("sweep-dead");
    let stale = parent.join(format!("shale-test-home-{}-7", dead_pid()));
    fs::create_dir_all(&stale).unwrap();
    fs::write(stale.join("f.txt"), "x").unwrap();
    // after the file: writing it changed the folder's time
    set_age(&stale, hour());
    assert_eq!(sweep_in(&parent, STALE_AGE, KEPT_AGE), 1);
    assert!(!stale.exists());
}

#[test]
fn dev_054_the_sweep_keeps_what_is_not_stale() {
    let parent = TestDir::new("sweep-keep");
    let pid = dead_pid();
    let me = std::process::id();
    let live = aged(&parent, &format!("shale-x-{me}-0"), hour());
    let young = aged(&parent, &format!("shale-x-{pid}-1"), Duration::from_secs(60));
    let other = aged(&parent, &format!("other-x-{pid}-2"), hour());
    let no_n = aged(&parent, &format!("shale-x-{pid}"), hour());
    let words = aged(&parent, &format!("shale-x-{pid}-n"), hour());
    let no_tag = aged(&parent, &format!("shale--{pid}-3"), hour());
    let marked = aged(&parent, &format!("shale-x-{pid}-4"), hour());
    File::create(marked.join(PANIC_MARKER)).unwrap();
    set_age(&marked, hour());
    let file = parent.join(format!("shale-x-{pid}-5"));
    fs::write(&file, "x").unwrap();
    set_age(&file, hour());
    assert_eq!(sweep_in(&parent, STALE_AGE, KEPT_AGE), 0);
    for kept in [&live, &young, &other, &no_n, &words, &no_tag, &marked] {
        assert!(kept.exists(), "{} was removed", kept.display());
    }
    assert!(file.exists(), "a file is no folder");
}

#[test]
fn dev_054_the_sweep_keeps_the_folder_of_a_live_process() {
    let parent = TestDir::new("sweep-live");
    // a process that runs for the whole test: the parent of this one on Unix (the test runner), a
    // waiting `cmd` on Windows
    #[cfg(unix)]
    let (pid, child) = (std::os::unix::process::parent_id(), None::<std::process::Child>);
    #[cfg(windows)]
    let (pid, child) = {
        let c = std::process::Command::new("cmd").args(["/C", "pause"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        (c.id(), Some(c))
    };
    let dir = aged(&parent, &format!("shale-x-{pid}-0"), hour());
    let removed = sweep_in(&parent, STALE_AGE, KEPT_AGE);
    if let Some(mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
    }
    assert_eq!(removed, 0);
    assert!(dir.exists());
}

#[test]
fn dev_054_the_sweep_removes_a_marked_folder_after_a_day() {
    let parent = TestDir::new("sweep-marked");
    let old = parent.join(format!("shale-x-{}-0", dead_pid()));
    fs::create_dir_all(&old).unwrap();
    let marker = old.join(PANIC_MARKER);
    File::create(&marker).unwrap();
    set_age(&marker, KEPT_AGE + hour());
    assert_eq!(sweep_in(&parent, STALE_AGE, KEPT_AGE), 1);
    assert!(!old.exists());
}

#[test]
fn dev_054_a_panic_leaves_the_marker() {
    let mut seen = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let dir = TestDir::new("sweep-panic");
        seen = Some(dir.path().to_path_buf());
        panic!("a failing test");
    }));
    assert!(result.is_err());
    let path = seen.unwrap();
    assert!(path.join(PANIC_MARKER).is_file());
    let _ = fs::remove_dir_all(&path);
}

#[test]
fn dev_054_the_sweep_does_not_fail_when_the_parent_cannot_be_read() {
    let parent = TestDir::new("sweep-missing");
    assert_eq!(sweep_in(&parent.join("nothing-here"), STALE_AGE, KEPT_AGE), 0);
    let file = parent.join("a-file");
    fs::write(&file, "x").unwrap();
    assert_eq!(sweep_in(&file, STALE_AGE, KEPT_AGE), 0);
}

// spec: DEV-052, DEV-049
#[cfg(unix)]
#[test]
fn dev_052_a_socket_folder_is_below_tmp_only_when_the_temp_folder_is_too_long() {
    let long = (0..8).fold(std::env::temp_dir(), |p, i| p.join(format!("a-long-folder-name-{i}")));
    assert!(long.as_os_str().len() > 100, "{}", long.display());
    let dir = TestDir::for_sockets_in(&long, "socks");
    assert!(dir.starts_with("/tmp") && dir.is_dir(), "{}", dir.display());
    // the longest socket a test makes below it still fits the 104 bytes of `sun_path` (NUL included)
    assert!(dir.as_os_str().len() + "/run/agent/s.sock".len() < 104, "{}", dir.display());
    // a short parent (`/tmp/shale-s-<pid>-<n>`, about 25 bytes) leaves room for the longest name of the tag `k`
    let short = TestDir::new_in(Path::new("/tmp"), "s");
    let kept = TestDir::for_sockets_in(&short, "k");
    assert!(kept.starts_with(&*short), "a short temp folder is kept: {}", kept.display());
    let path = dir.path().to_path_buf();
    drop(dir);
    assert!(!path.exists(), "removed on drop");
}
