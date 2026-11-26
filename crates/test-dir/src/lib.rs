//! Unique temporary folders for tests (DEV-052, #671).
//!
//! `cargo test` (and `cargo test --release`) runs all unit tests of a crate as threads of one
//! process, so a folder named after the process ID alone is shared by every test that uses the
//! same tag: one test removes and rewrites the files of another. [`TestDir`] adds a process-wide
//! counter to the name, so every call gets its own folder, and removes the folder when it is
//! dropped. A separate crate, so unit tests in `src/` and the integration tests in `tests/` use
//! the same code without dead-code warnings.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Makes the names of the folders unique within this process (threads of one test binary).
static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A fresh, empty folder below `std::env::temp_dir()`, removed when the guard is dropped (kept
/// when the test panics, for a look). Hold the guard for the duration of the test.
#[derive(Debug)]
pub struct TestDir {
    /// What is removed: the unique folder (the folder itself, or the one that holds a named one).
    root: PathBuf,
    path: PathBuf,
    keep: bool,
}

impl TestDir {
    /// Creates `<temp>/shale-<tag>-<pid>-<n>`: `n` counts the calls in this process, the folder is
    /// removed first when it exists (a left-over of an earlier run with the same process ID).
    pub fn new(tag: &str) -> TestDir {
        TestDir::new_in(&std::env::temp_dir(), tag)
    }

    /// The same below `parent` instead of the temp folder, for a folder that has to be where
    /// something else can see it (a container's mount).
    pub fn new_in(parent: &Path, tag: &str) -> TestDir {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("shale-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create the test folder");
        TestDir { root: path.clone(), path, keep: false }
    }

    /// A folder called `name` inside a unique one (`<temp>/shale-<tag>-<pid>-<n>/<name>`), for a test
    /// that needs the name itself (a vault is called after its folder). `parent()` is the unique
    /// folder, which is what is removed.
    pub fn with_name(tag: &str, name: &str) -> TestDir {
        let root = TestDir::new(tag).keep();
        let path = root.join(name);
        std::fs::create_dir_all(&path).expect("create the test folder");
        TestDir { root, path, keep: false }
    }

    /// The folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Gives up the guard: the folder is not removed. For a fixture that must outlive the guard
    /// (a static, or an app that owns the path); prefer holding the guard.
    pub fn keep(mut self) -> PathBuf {
        self.keep = true;
        self.path.clone()
    }
}

impl Deref for TestDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

/// So that `Command::arg(&dir)` and `.env("X", &dir)` take the guard as they take a path.
impl AsRef<std::ffi::OsStr> for TestDir {
    fn as_ref(&self) -> &std::ffi::OsStr {
        self.path.as_os_str()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        if self.keep || std::thread::panicking() {
            return;
        }
        // errors are ignored: Windows may still hold a handle
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
