//! Self-tests of the `test-dir` crate (DEV-052).

use test_dir::TestDir;

#[test]
fn dev_052_same_tag_gives_different_folders() {
    let a = TestDir::new("selftest-same");
    let b = TestDir::new("selftest-same");
    assert_ne!(a.path(), b.path());
    assert!(a.is_dir() && b.is_dir());
}

#[test]
fn dev_052_drop_removes_the_folder() {
    let dir = TestDir::new("selftest-drop");
    let path = dir.path().to_path_buf();
    std::fs::write(path.join("f.txt"), "x").unwrap();
    drop(dir);
    assert!(!path.exists());
}

// Linux only: Windows refuses to remove a file that is being written with other errors, which the guard ignores
#[cfg(target_os = "linux")]
#[test]
fn dev_052_drop_removes_a_folder_that_a_thread_still_writes_in() {
    let dir = TestDir::new("test-dir-busy");
    let root = dir.to_path_buf();
    for i in 0..300 {
        std::fs::write(root.join(format!("old-{i}")), b"x").unwrap();
    }
    let (at, started) = (root.clone(), std::sync::Arc::new(std::sync::Barrier::new(2)));
    let go = started.clone();
    let writer = std::thread::spawn(move || {
        go.wait();
        let end = std::time::Instant::now() + std::time::Duration::from_millis(60);
        let mut n = 0u32;
        while std::time::Instant::now() < end {
            // fails once the folder is gone
            let _ = std::fs::write(at.join(format!("new-{n}")), b"x");
            n += 1;
        }
    });
    started.wait();
    drop(dir);
    writer.join().unwrap();
    assert!(!root.exists(), "{} was left behind", root.display());
}

#[test]
fn dev_052_panic_keeps_the_folder() {
    let mut seen = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let dir = TestDir::new("selftest-panic");
        seen = Some(dir.path().to_path_buf());
        panic!("a failing test");
    }));
    assert!(result.is_err());
    let path = seen.unwrap();
    assert!(path.is_dir());
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn dev_052_keep_outlives_the_guard() {
    let path = TestDir::new("selftest-keep").keep();
    assert!(path.is_dir());
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn dev_052_with_name_keeps_the_name_and_removes_the_unique_folder_around_it() {
    let dir = TestDir::with_name("selftest-named", "vault");
    assert_eq!(dir.file_name().unwrap(), "vault");
    let root = dir.parent().unwrap().to_path_buf();
    assert!(dir.is_dir() && root.is_dir());
    drop(dir);
    assert!(!root.exists());
}

#[test]
fn dev_052_new_in_makes_the_folder_below_the_given_one() {
    let parent = TestDir::new("selftest-parent");
    let child = TestDir::new_in(&parent, "selftest-child");
    assert_eq!(child.parent().unwrap(), parent.path());
    assert!(child.is_dir());
}

#[test]
fn dev_052_deref_and_as_ref_give_the_path() {
    let dir = TestDir::new("selftest-deref");
    let as_ref: &std::path::Path = dir.as_ref();
    assert_eq!(as_ref, dir.path());
    assert_eq!(dir.join("a"), dir.path().join("a"));
}

/// The child of the test below: makes a process folder and says where it is (does nothing otherwise).
#[test]
fn dev_055_process_folder_child() {
    if std::env::var_os("SHALE_TEST_DIR_CHILD").is_none() {
        return;
    }
    let path = TestDir::for_process("selftest-process");
    std::fs::write(path.join("f.txt"), "x").unwrap();
    println!("PROCESS-FOLDER={}", path.display());
}

#[test]
fn dev_055_for_process_folder_is_removed_when_the_process_ends() {
    let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "dev_055_process_folder_child", "--nocapture", "--test-threads=1"]).env("SHALE_TEST_DIR_CHILD", "1").output().expect("the test binary runs");
    let text = String::from_utf8_lossy(&out.stdout);
    let path = text.lines().find_map(|l| l.split_once("PROCESS-FOLDER=").map(|(_, p)| p)).unwrap_or_else(|| panic!("the child said no folder: {text}"));
    assert!(path.contains("shale-selftest-process-"), "{path}");
    assert!(!std::path::Path::new(path).exists(), "{path} is still there after the child ended");
}

/// The child of the test below: makes a process folder, says where it is and stays until its input is closed.
#[test]
fn dev_047_process_lock_child() {
    if std::env::var_os("SHALE_TEST_DIR_LOCK_CHILD").is_none() {
        return;
    }
    let path = TestDir::for_process("selftest-lock");
    println!("PROCESS-FOLDER={}", path.display());
    let mut rest = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut rest);
}

// spec: DEV-047
#[test]
fn dev_047_a_process_folder_is_locked_while_its_process_runs_and_free_once_it_ended() {
    use std::io::BufRead;
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "dev_047_process_lock_child", "--nocapture", "--test-threads=1"])
        .env("SHALE_TEST_DIR_LOCK_CHILD", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("the test binary runs");
    let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let path = lines.by_ref().map_while(Result::ok).find_map(|l| l.split_once("PROCESS-FOLDER=").map(|(_, p)| p.to_string())).expect("the child said where its folder is");
    let alive = std::path::Path::new(&path).join(test_dir::ALIVE_FILE);
    let file = std::fs::File::open(&alive).expect("the folder has its lock file");
    assert!(matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)), "the running process holds the lock");
    // the child ends (its input is closed): the folder is removed, and a lock that is left is free
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert!(!std::path::Path::new(&path).exists(), "{path} is still there after the child ended");
    assert!(file.try_lock().is_ok(), "the lock of an ended process is free");
}

// spec: DEV-055
#[test]
fn dev_055_a_folder_that_a_thread_still_writes_into_is_removed_once_it_stops() {
    let dir = TestDir::new("selftest-retry");
    let path = dir.path().to_path_buf();
    let writer = path.clone();
    let busy = std::thread::spawn(move || {
        let end = std::time::Instant::now() + std::time::Duration::from_millis(300);
        let mut n = 0;
        while std::time::Instant::now() < end {
            let _ = std::fs::create_dir_all(writer.join("sub"));
            let _ = std::fs::write(writer.join("sub").join(format!("f{n}")), "x");
            n += 1;
        }
    });
    test_dir::remove_retrying(&path);
    busy.join().unwrap();
    // the writer may have made the folder again after the last try: the removal is over once it has stopped
    test_dir::remove_retrying(&path);
    assert!(!path.exists(), "{} is still there", path.display());
}

/// Drops `dir` on a thread of its own and polls until the removal waits or is over (a bound against a hang only).
fn drop_on_a_thread(dir: TestDir) -> std::thread::JoinHandle<()> {
    let path = dir.path().to_path_buf();
    let removal = std::thread::spawn(move || drop(dir));
    for _ in 0..60_000 {
        if removal.is_finished() || test_dir::removal_waits_for(&path) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    removal
}

// spec: DEV-055
#[test]
fn dev_055_a_removal_waits_for_the_work_below_its_folder_and_not_for_other_folders() {
    let (dir, other) = (TestDir::new("selftest-in-use"), TestDir::new("selftest-in-use-other"));
    let (path, other_path) = (dir.path().to_path_buf(), other.path().to_path_buf());
    // a folder that does not exist (yet)
    let held = test_dir::in_use(&path.join("sub").join("vault"));
    // the break: in `wait_until_free` let `busy` ask `!reg.held.is_empty()`: this removal then waits for the other folder
    let removal = drop_on_a_thread(other);
    assert!(removal.is_finished() && !other_path.exists(), "the folder of another test is not waited for");
    removal.join().unwrap();
    // the break: take the `wait_until_free` call out of `Drop for TestDir` and the folder is gone at once
    let removal = drop_on_a_thread(dir);
    assert!(test_dir::removal_waits_for(&path) && !removal.is_finished() && path.is_dir(), "the removal waits");
    drop(held);
    removal.join().unwrap();
    assert!(!path.exists() && !test_dir::removal_waits_for(&path));
}

// spec: DEV-055
#[test]
fn dev_055_a_mark_of_a_thread_that_panicked_is_freed() {
    let dir = TestDir::new("selftest-in-use-panic");
    let path = dir.path().to_path_buf();
    let held = test_dir::in_use(&path);
    let work = std::thread::spawn(move || {
        let _held = held;
        panic!("work that fails");
    });
    assert!(work.join().is_err());
    // the break: make `Drop for InUse` return at once when `std::thread::panicking()`: the removal then waits for ever
    let removal = drop_on_a_thread(dir);
    assert!(removal.is_finished() && !path.exists(), "nothing holds the folder any more");
    removal.join().unwrap();
}

// spec: DEV-055, DEV-049
#[cfg(unix)]
#[test]
fn dev_055_a_removal_sees_work_that_was_marked_through_a_link() {
    let (dir, links) = (TestDir::new("selftest-in-use-target"), TestDir::new("selftest-in-use-links"));
    let link = links.join("link");
    std::os::unix::fs::symlink(dir.path(), &link).unwrap();
    let path = dir.path().to_path_buf();
    let held = test_dir::in_use(&link.join("vault"));
    // the break: make `forms` give the path as given twice: the removal does not see the work behind the link
    let removal = drop_on_a_thread(dir);
    assert!(!removal.is_finished() && path.is_dir(), "the removal waits");
    drop(held);
    removal.join().unwrap();
    assert!(!path.exists());
}
