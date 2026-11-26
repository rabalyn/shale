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
