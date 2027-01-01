//! A folder of its own per test with a home, settings, data and a vault, and the built `shale` in a window on a virtual screen of its own,
//! driven by the `--keys` script (BUILD-007, DEV-254): the part of the harness of the finished program that these tests use.

use std::fs::File;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use test_dir::TestDir;

/// How long a program or a wait may take before the test calls it a hang: far more than it needs.
const HANG_LIMIT: Duration = test_dir::HANG_GUARD;

/// One test's folder.
pub struct Case {
    dir: TestDir,
}

impl Case {
    pub fn new(tag: &str) -> Case {
        let dir = TestDir::new(&format!("ot-{tag}"));
        for sub in ["home", "config", "data", "cache", "state", "run", "tmp", "out", "vault"] {
            std::fs::create_dir(dir.join(sub)).expect("a folder of the case");
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o700)).expect("the runtime folder");
        Case { dir }
    }

    pub fn vault(&self) -> PathBuf {
        self.dir.join("vault")
    }

    /// A path in the test's folder, outside the vault.
    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    /// A program with nothing of this computer: no settings, keyring, session bus or display.
    pub fn command(&self, program: &str) -> Command {
        let mut c = Command::new(program);
        c.env_clear().current_dir(self.dir.path()).stdin(Stdio::null());
        for (name, sub) in [("HOME", "home"), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state"), ("XDG_RUNTIME_DIR", "run"), ("TMPDIR", "tmp")] {
            c.env(name, self.dir.join(sub));
        }
        c.env("PATH", "/usr/bin").env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent").env("TZ", "UTC").env("LC_ALL", "C.UTF-8");
        c.env("SHALE_FAKE_NOW", "2026-11-15T10:00:00").env("GIT_CONFIG_NOSYSTEM", "1");
        // measured for coverage (DEV-010), the program writes its profile where the measurement asks
        if let Some(profile) = std::env::var_os("LLVM_PROFILE_FILE") {
            c.env("LLVM_PROFILE_FILE", profile);
        }
        c
    }
}

/// Polls until `done` holds; fails after [`HANG_LIMIT`] with what the window said in `log`.
fn wait_until(what: &str, log: &Path, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        if started.elapsed() > HANG_LIMIT {
            panic!("waited too long for {what}:\n{}", said(log));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// An X server of this test alone, ended when dropped.
struct Screen {
    server: Child,
    display: String,
}

impl Screen {
    fn start() -> Screen {
        let mut command = Command::new("Xvfb");
        command.args(["-displayfd", "1", "-screen", "0", "1360x840x24", "-nolisten", "tcp"]).env_clear().env("PATH", "/usr/bin");
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut server = command.spawn().unwrap_or_else(|e| panic!("the tests of the window need Xvfb, which did not start: {e}"));
        let pipe = server.stdout.take().expect("the pipe");
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = std::io::BufReader::new(pipe).read_line(&mut line);
            let _ = send.send(line);
        });
        let line = receive.recv_timeout(HANG_LIMIT).unwrap_or_default();
        let screen = Screen { server, display: format!(":{}", line.trim()) };
        assert!(!line.trim().is_empty(), "Xvfb gave no display number");
        screen
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

/// Writes a file under another name and renames it, as other programs do.
pub fn write_whole(path: &Path, bytes: &[u8]) {
    let mut name = path.file_name().expect("a file").to_owned();
    name.push(".test-new");
    let new = path.with_file_name(name);
    std::fs::write(&new, bytes).expect("write");
    std::fs::rename(&new, path).expect("rename");
}

/// A running window as a person has it: it keeps its settings and state and ends when its script closes it. Killed when dropped.
pub struct Window {
    program: Child,
    log: PathBuf,
    _screen: Screen,
}

/// Starts a window on the vault of `case` with the note `open` and the script `steps` (joined by `|`).
pub fn window(case: &Case, open: &str, steps: &str) -> Window {
    let screen = Screen::start();
    let log = case.path("out").join("window.log");
    let out = File::create(&log).expect("a log");
    let mut command = case.command(env!("CARGO_BIN_EXE_shale"));
    command.env("DISPLAY", &screen.display).env("LIBGL_ALWAYS_SOFTWARE", "1");
    command.arg("--vault").arg(case.vault()).arg("--view").arg(format!("open:{open}"));
    // the waits of the script guard against a hang only (DEV-130)
    command.arg("--keys").arg(format!("timeout:100|{steps}"));
    command.stdout(out.try_clone().expect("a log")).stderr(out);
    let program = command.spawn().unwrap_or_else(|e| panic!("shale did not start: {e}"));
    Window { program, log, _screen: screen }
}

fn said(log: &Path) -> String {
    String::from_utf8_lossy(&std::fs::read(log).unwrap_or_default()).into_owned()
}

impl Window {
    /// Waits, while the window runs, until `done` holds.
    pub fn until(&mut self, what: &str, mut done: impl FnMut() -> bool) {
        let mut ended = None;
        wait_until(what, &self.log, || {
            ended = self.program.try_wait().expect("the program's state");
            ended.is_some() || done()
        });
        if ended.is_some() {
            assert!(done(), "the window ended while the test waited for {what}:\n{}", said(&self.log));
        }
    }

    /// Waits until the window has ended by itself, with exit code 0: every step of the script held.
    pub fn ends(mut self) {
        let mut ended = None;
        wait_until("the end of the window", &self.log, || {
            ended = self.program.try_wait().expect("the program's state");
            ended.is_some()
        });
        assert_eq!(ended.and_then(|s| s.code()), Some(0), "{}", said(&self.log));
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}
