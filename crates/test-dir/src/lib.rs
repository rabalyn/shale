//! Unique temporary folders for tests (DEV-052, #671).
//!
//! `cargo test` (and `cargo test --release`) runs all unit tests of a crate as threads of one
//! process, so a folder named after the process ID alone is shared by every test that uses the
//! same tag: one test removes and rewrites the files of another. [`TestDir`] adds a process-wide
//! counter to the name, so every call gets its own folder, and removes the folder when it is
//! dropped. A separate crate, so unit tests in `src/` and the integration tests in `tests/` use
//! the same code without dead-code warnings.
//!
//! `cargo nextest` runs a process per test, so a folder kept for the life of a process (`keep()`) is
//! left behind once per test: the first [`TestDir`] of a process removes the folders of finished
//! processes (DEV-054, #802).

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, Once, PoisonError};
use std::time::Duration;

/// How long a test waits for a job, a thread, a child process or a server before it fails: a guard against a hang, never a
/// statement about speed (DEV-130). It is long because `cargo test --release` runs thousands of tests as threads of one
/// process, where one git job can take a minute. A test that passes never waits this long.
pub const HANG_GUARD: Duration = Duration::from_secs(300);

/// Makes the names of the folders unique within this process (threads of one test binary).
static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// The longest path of a folder [`TestDir::for_sockets`] hands out. A unix socket path (`sun_path`) holds 108 bytes on Linux and 104 on
/// macOS, the terminating NUL included, so at most 103 bytes remain for the whole path of a socket; of these, 60 are for the folder
/// and 43 for what a test adds (a few folders and a socket name, like `run/agent/s.sock`).
#[cfg(unix)]
pub const SOCKET_FOLDER_MAX: usize = 60;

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
        // the first folder of the process clears what finished processes left behind (DEV-054)
        static SWEEP: Once = Once::new();
        SWEEP.call_once(|| {
            sweep_in(parent, STALE_AGE, KEPT_AGE);
        });
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("shale-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create the test folder");
        TestDir { root: path.clone(), path, keep: false }
    }

    /// A fresh folder whose path is short enough to bind a unix socket in it, or below it (a test that binds a socket itself, or starts a
    /// program with `-a <socket>`): [`TestDir::new`] when the temp folder leaves room (at most [`SOCKET_FOLDER_MAX`] bytes), otherwise
    /// a folder below `/tmp`, because a long `TMPDIR` (macOS: `/var/folders/…/T/`) makes `bind` fail with "path must be shorter than
    /// SUN_LEN" (#1249). Removed when dropped like any [`TestDir`].
    #[cfg(unix)]
    pub fn for_sockets(tag: &str) -> TestDir {
        TestDir::for_sockets_in(&std::env::temp_dir(), tag)
    }

    /// Windows: [`TestDir::new`]. The temp folder there is on a drive with a letter and short, and there is no `/tmp` to fall back
    /// to; a path that is too long all the same is a clear error of the bind (#1250).
    #[cfg(windows)]
    pub fn for_sockets(tag: &str) -> TestDir {
        TestDir::new(tag)
    }

    /// [`TestDir::for_sockets`] with the temp folder `temp` given, so that a test can pass a long one.
    #[cfg(unix)]
    pub fn for_sockets_in(temp: &Path, tag: &str) -> TestDir {
        // the longest name `new_in` makes: `shale-<tag>-<pid, 10 digits>-<n, 5 digits>`
        let name_len = "shale-".len() + tag.len() + 1 + 10 + 1 + 5;
        if temp.as_os_str().len() + 1 + name_len <= SOCKET_FOLDER_MAX {
            TestDir::new_in(temp, tag)
        } else {
            TestDir::new_in(Path::new("/tmp"), tag)
        }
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
        TestDir::for_process_in(&std::env::temp_dir(), tag)
    }

    /// [`TestDir::for_process`] below `parent` instead of the temp folder (a short folder, for a unix socket whose path must fit
    /// the 104 bytes of `sun_path`).
    pub fn for_process_in(parent: &Path, tag: &str) -> PathBuf {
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
        let path = TestDir::new_in(parent, tag).keep();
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

/// The folders a thread of the code under test is at work in, and the removals that wait for one of them (DEV-055). Each path is
/// kept in two forms: as given and with its links resolved.
struct Registry {
    next: u64,
    held: Vec<(u64, [PathBuf; 2])>,
    waiting: Vec<[PathBuf; 2]>,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry { next: 0, held: Vec::new(), waiting: Vec::new() });
static RELEASED: Condvar = Condvar::new();

/// A test that panicked while it held the lock does not break the others.
fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `path` as given, and with the links of its nearest existing folder resolved (macOS `/var`, Windows short names and `\\?\`).
fn forms(path: &Path) -> [PathBuf; 2] {
    let resolved = path.ancestors().find_map(|a| Some(a.canonicalize().ok()?.join(path.strip_prefix(a).ok()?)));
    [path.to_path_buf(), resolved.unwrap_or_else(|| path.to_path_buf())]
}

/// Is `path` at or below `root`, in one of their forms?
fn below(path: &[PathBuf; 2], root: &[PathBuf; 2]) -> bool {
    path.iter().any(|p| root.iter().any(|r| p.starts_with(r)))
}

/// The mark of [`in_use`]; dropping it lifts it.
#[must_use = "the folder is marked only while this is held"]
pub struct InUse(u64);

impl Drop for InUse {
    fn drop(&mut self) {
        registry().held.retain(|(id, _)| *id != self.0);
        RELEASED.notify_all();
    }
}

/// Marks that a thread of the code under test may make or write below `path` until the mark is dropped: a [`TestDir`] at or
/// above `path` is not removed before (DEV-055). Take it before the thread starts and move it into the thread.
pub fn in_use(path: &Path) -> InUse {
    let path = forms(path);
    let mut reg = registry();
    reg.next += 1;
    let id = reg.next;
    reg.held.push((id, path));
    InUse(id)
}

/// Does the removal of the folder that holds `path` wait for a mark of [`in_use`]? For a test of the wait.
pub fn removal_waits_for(path: &Path) -> bool {
    let path = forms(path);
    registry().waiting.iter().any(|root| below(&path, root))
}

/// Waits until nothing at or below `root` is marked. No time limit (DEV-130): after a while one line says who waits for whom,
/// so a hang explains itself.
fn wait_until_free(root: &Path) {
    let root = forms(root);
    let busy = |reg: &mut Registry| reg.held.iter().any(|(_, path)| below(path, &root));
    let mut reg = registry();
    if !busy(&mut reg) {
        return;
    }
    reg.waiting.push(root.clone());
    let (mut reg, waited) = RELEASED.wait_timeout_while(reg, Duration::from_secs(10), busy).unwrap_or_else(PoisonError::into_inner);
    if waited.timed_out() {
        let who: Vec<_> = reg.held.iter().filter(|(_, path)| below(path, &root)).map(|(_, path)| path[0].display().to_string()).collect();
        eprintln!("test-dir: the removal of {} still waits for work in {}", root[0].display(), who.join(", "));
        reg = RELEASED.wait_while(reg, busy).unwrap_or_else(PoisonError::into_inner);
    }
    if let Some(i) = reg.waiting.iter().position(|w| *w == root) {
        reg.waiting.swap_remove(i);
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
        if self.keep {
            return;
        }
        if std::thread::panicking() {
            // kept for a look, for a day (DEV-054)
            let _ = std::fs::write(self.root.join(PANIC_MARKER), b"");
            return;
        }
        // a vault load that still runs would make the folder again (DEV-055)
        wait_until_free(&self.root);
        // a thread of the app under test may still write a file while the folder is removed ("directory not empty"): tried
        // again for a moment; other errors are ignored: Windows may still hold a handle
        for _ in 0..50 {
            match std::fs::remove_dir_all(&self.root) {
                Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => std::thread::sleep(Duration::from_millis(10)),
                _ => return,
            }
        }
    }
}

/// A folder kept on purpose when its test panicked has this file in it (written by `Drop`), so the
/// sweep leaves it for [`KEPT_AGE`] instead of [`STALE_AGE`] (DEV-054).
pub const PANIC_MARKER: &str = ".kept-on-panic";

/// A folder of a finished process younger than this is left alone (DEV-054).
pub const STALE_AGE: Duration = Duration::from_secs(10 * 60);

/// A folder marked [`PANIC_MARKER`] is left alone for this long, to look at a failed test (DEV-054).
pub const KEPT_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Removes the folders of finished processes below `parent` (DEV-054): the name is
/// `shale-<tag>-<pid>-<n>`, the process `pid` is gone, and the folder is older than `stale_age`
/// (`kept_age` when it holds [`PANIC_MARKER`]). Never touches a folder of this process, of a live
/// one, or with another name; when the parent cannot be read, a folder's age is unknown or the
/// process cannot be looked up, nothing is removed. Errors are ignored. Returns how many folders
/// were removed.
pub fn sweep_in(parent: &Path, stale_age: Duration, kept_age: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(parent) else { return 0 };
    let me = std::process::id();
    let mut removed = 0;
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(pid_of) else { continue };
        if pid == me || !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let dir = entry.path();
        let marker = dir.join(PANIC_MARKER);
        let (limit, stamp) = if marker.exists() { (kept_age, marker) } else { (stale_age, dir.clone()) };
        let old = std::fs::metadata(&stamp)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > limit);
        if old && !alive(pid) && std::fs::remove_dir_all(&dir).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// The process ID in a name `shale-<tag>-<pid>-<n>`, when it is one.
fn pid_of(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("shale-")?;
    let mut parts = rest.rsplitn(3, '-');
    parts.next()?.parse::<u64>().ok()?;
    let pid = parts.next()?.parse::<u32>().ok()?;
    (!parts.next()?.is_empty()).then_some(pid)
}

/// Whether the process exists. Unknown counts as alive: a folder is only removed when it is sure.
#[cfg(unix)]
fn alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return true };
    // SAFETY: signal 0 only checks that the process exists and may be signalled.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_INVALID_PARAMETER};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    const STILL_ACTIVE: u32 = 259;
    // SAFETY: plain Win32 calls; the handle is closed before returning.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return GetLastError() != ERROR_INVALID_PARAMETER;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        !ok || code == STILL_ACTIVE
    }
}

#[cfg(not(any(unix, windows)))]
fn alive(_pid: u32) -> bool {
    true
}
