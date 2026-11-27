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
use std::sync::{Mutex, Once};

/// Makes the names of the folders unique within this process (threads of one test binary).
static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// The name of the file a process locks in its own folder (see [`TestDir::for_process`]).
pub const ALIVE_FILE: &str = ".alive";

/// The folders [`TestDir::for_process`] removes when the process ends.
static AT_EXIT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// The `.alive` files [`TestDir::for_process`] keeps locked for as long as the process runs.
static ALIVE: Mutex<Vec<std::fs::File>> = Mutex::new(Vec::new());

/// A fresh, empty folder below `std::env::temp_dir()`, removed when the guard is dropped (kept
/// when the test panics, for a look). Hold the guard for the duration of the test.
#[derive(Debug)]
pub struct TestDir {
    /// What is removed: the unique folder (the folder itself, or the one that holds a named one).
    root: PathBuf,
    path: PathBuf,
    keep: bool,
}

/// Removes the folder `path`, again and again for about two seconds while it is still there: a thread of the process that
/// writes into it while it is removed (a mail index, a history folder of a test app that is still shutting down) makes one
/// `remove_dir_all` fail with "not empty" and leave the rest behind (#808).
pub fn remove_retrying(path: &Path) {
    for _ in 0..200 {
        if std::fs::remove_dir_all(path).is_ok() || !path.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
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

    /// A folder for the whole process (a static that must outlive any guard: the test home, a stub
    /// `PATH` folder): `<temp>/shale-<tag>-<pid>-<n>` like [`TestDir::new`], removed when the process
    /// ends normally (`atexit`; DEV-055). A process the harness kills leaves it behind. The process holds an
    /// exclusive lock on `<folder>/.alive` while it runs (the kernel drops it when the process ends, however it
    /// ends), which is how `scripts/clean-test-homes.sh` tells a folder in use from a left-over, in any PID
    /// namespace (DEV-047).
    pub fn for_process(tag: &str) -> PathBuf {
        extern "C" {
            fn atexit(callback: extern "C" fn()) -> i32;
        }
        extern "C" fn remove_all() {
            // closed first: a locked file cannot be removed on Windows
            if let Ok(mut held) = ALIVE.lock() {
                held.clear();
            }
            if let Ok(paths) = AT_EXIT.lock() {
                for p in paths.iter() {
                    remove_retrying(p);
                }
            }
        }
        static REGISTER: Once = Once::new();
        let path = TestDir::new(tag).keep();
        if let Ok(file) = std::fs::File::create(path.join(ALIVE_FILE)) {
            if file.lock().is_ok() {
                ALIVE.lock().expect("the lock list").push(file);
            }
        }
        REGISTER.call_once(|| {
            // SAFETY: `atexit` is the C library's, and the callback is a plain `extern "C" fn`
            let _ = unsafe { atexit(remove_all) };
        });
        AT_EXIT.lock().expect("the exit list").push(path.clone());
        path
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
