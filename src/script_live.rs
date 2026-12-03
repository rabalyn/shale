//! What a `--keys` script run needs to test the parts of Shale that a plain run leaves out (DEV-101 to DEV-104, #954; DEV-105, #961): the
//! settings file kept in the profile, a second Shale process that talks to the window, and a request to the test runner to change
//! the data of a test server while the window runs. Everything here acts only in a
//! script run (`--screenshot` or `--record` with `--keys`) that the environment asks for, and the test runner asks only
//! inside the fence of `tests/ui-env/ui-env.sh`, whose profile is a fresh one of its own.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

/// The environment variable that makes a script run keep its settings file (DEV-101).
pub const KEEP_CONFIG: &str = "SHALE_KEEP_CONFIG";
/// The environment variable that makes a script run take the one place of the running Shale, so that `shale mcp` finds it (DEV-103).
pub const SCRIPT_INSTANCE: &str = "SHALE_SCRIPT_INSTANCE";

/// The environment variable that names the folder through which the test runner answers a `server:` step (DEV-105). The runner sets
/// it (the folder is mounted into the fence); it is never set in a normal run.
pub const SERVER_DIR: &str = "SHALE_UI_SERVER_DIR";
/// How many `server:` steps one run may make: a script that asks for more is a mistake (the runner stops answering at the same number).
pub const MAX_SERVER_CALLS: u32 = 20;

/// Does the variable's value ask (`1`), in a run with a screenshot and a script?
fn asked(value: Option<&str>, screenshot: bool, keys: bool) -> bool {
    screenshot && keys && value == Some("1")
}

/// Does this run read and write the settings file of its profile (DEV-101)? Only a script run does, and only when
/// `SHALE_KEEP_CONFIG=1`; any other run with a screenshot keeps nothing.
pub fn keeps_config(screenshot: bool, keys: bool) -> bool {
    asked(std::env::var(KEEP_CONFIG).ok().as_deref(), screenshot, keys)
}

/// Does this run listen for a second process (DEV-103)? Only a script run does, and only when `SHALE_SCRIPT_INSTANCE=1`.
pub fn keeps_instance(screenshot: bool, keys: bool) -> bool {
    asked(std::env::var(SCRIPT_INSTANCE).ok().as_deref(), screenshot, keys)
}

/// The folder for the `server:` steps of this run (DEV-105): the value of `SHALE_UI_SERVER_DIR`, only in a script run
/// (`--screenshot` with `--keys`); any other run has none, so the step fails there.
pub fn server_dir(screenshot: bool, keys: bool) -> Option<PathBuf> {
    server_dir_of(std::env::var_os(SERVER_DIR), screenshot, keys)
}

fn server_dir_of(value: Option<std::ffi::OsString>, screenshot: bool, keys: bool) -> Option<PathBuf> {
    value.filter(|v| screenshot && keys && !v.is_empty()).map(PathBuf::from)
}

/// Is `name` the name of a prepared server command (DEV-105)? Lower-case letters, digits and `-`, 1 to 40 of them. The runner
/// looks the name up in the scenario's `server` keys; nothing else of a step ever reaches it.
pub fn valid_server_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 40 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The requests of a script to the test runner (DEV-105): `server:<name>` writes `<dir>/<n>.req` holding the name (n counts from 1),
/// and the runner answers with `<dir>/<n>.done` once it has run the command it has prepared under that name.
#[derive(Default)]
pub struct ServerCalls {
    /// where requests go and answers come from; none: this run has no runner to ask
    pub dir: Option<PathBuf>,
    made: u32,
}

impl ServerCalls {
    /// Ask the runner to run the prepared command `name`. The request is written under another name and renamed, so the runner
    /// never reads half of it. Returns the file whose appearance is the answer.
    pub fn request(&mut self, name: &str) -> Result<PathBuf, String> {
        let Some(dir) = &self.dir else { return Err(format!("server:{name} needs a run of scripts/ui-tests.sh ({SERVER_DIR} names the folder in which the runner answers)")) };
        if self.made >= MAX_SERVER_CALLS {
            return Err(format!("a script may make {MAX_SERVER_CALLS} server requests, this is one more"));
        }
        self.made += 1;
        let (tmp, req) = (dir.join(format!("{}.tmp", self.made)), dir.join(format!("{}.req", self.made)));
        std::fs::write(&tmp, format!("{name}\n")).and_then(|()| std::fs::rename(&tmp, &req)).map_err(|e| format!("could not ask the runner for {name}: {e}"))?;
        Ok(dir.join(format!("{}.done", self.made)))
    }
}

/// What the runner answered in `done`: none yet, `Ok` when its first line is `ok`, else its text as the error.
pub fn server_answer(done: &Path) -> Option<Result<(), String>> {
    let text = std::fs::read_to_string(done).ok()?;
    let first = text.lines().next().unwrap_or_default().trim();
    Some(if first == "ok" { Ok(()) } else { Err(text.trim().chars().take(300).collect()) })
}

/// The text of a step argument: `\n` is a line break (a settings file has lines, a script step has one).
pub fn unescape(text: &str) -> String {
    text.replace("\\n", "\n")
}

/// Does the settings file hold `text` (`present`), or not hold it (DEV-102)? The message says what was expected and seen.
pub fn config_holds(text: &str, present: bool) -> Result<(), String> {
    let Some(path) = crate::config::config_path() else { return Err("there is no settings file in this profile".into()) };
    let seen = crate::fsutil::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned());
    match (seen, present) {
        (Err(e), true) => Err(format!("expected the settings file to contain {text:?}; seen: no file ({e})")),
        (Err(_), false) => Ok(()),
        (Ok(c), true) if !c.contains(text) => Err(format!("expected the settings file to contain {text:?}; seen: {} bytes, starting {:?}", c.len(), c.chars().take(80).collect::<String>())),
        (Ok(c), false) if c.contains(text) => Err(format!("expected the settings file not to contain {text:?}; seen: it does")),
        _ => Ok(()),
    }
}

/// What another program does to the settings file (DEV-102): replace it with `text`.
pub fn write_config(text: &str) -> Result<(), String> {
    let path = crate::config::config_path().ok_or("there is no settings file in this profile")?;
    crate::config::write_private(&path, text.as_bytes()).map_err(|e| format!("could not write the settings file: {e}"))
}

/// The second Shale processes a script started (DEV-104), with the standard input each is held by; they end with the run.
#[derive(Default)]
pub struct Children(Vec<(Child, ChildStdin)>);

impl Children {
    /// `shale mcp` of this same program, in this profile (it inherits the environment, so the same home, data folder and
    /// settings), fed the request `line` on its standard input, which stays open until the run ends: an AI tool that is
    /// connected and waits for the person's answer. What it answers is not read (the window shows the effect).
    pub fn spawn_mcp(&mut self, line: &str) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| format!("the program cannot be found: {e}"))?;
        let mut command = crate::program::unconfined(exe, crate::program::Why::ScriptSecondProcess);
        command.arg("mcp");
        self.spawn(command, line)
    }

    /// Start `command` with `line` on its standard input, kept open; its output is dropped.
    fn spawn(&mut self, mut command: Command, line: &str) -> Result<(), String> {
        command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::inherit());
        let mut child = crate::program::spawn(&mut command).map_err(|e| format!("could not start {:?}: {e}", command.get_program()))?;
        let Some(mut stdin) = child.stdin.take() else {
            let _ = child.kill();
            return Err("the process has no standard input".into());
        };
        if let Err(e) = writeln!(stdin, "{line}").and_then(|()| stdin.flush()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("could not send the request: {e}"));
        }
        self.0.push((child, stdin));
        Ok(())
    }
}

impl Drop for Children {
    fn drop(&mut self) {
        for (child, _) in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The environment variable that slows the background jobs of a script run down (DEV-117): its value is the delay in milliseconds, 1 to
/// [`MAX_JOB_DELAY_MS`], that every task the indicator lists at once (an export, a publish, an import) waits before it starts, so a script can look at
/// the running task and cancel it. The test runner sets it for a scenario (`env = SHALE_UI_SLOW_JOBS=4000`); it is never set in a normal run.
pub const SLOW_JOBS: &str = "SHALE_UI_SLOW_JOBS";
/// The longest delay a run may ask for.
pub const MAX_JOB_DELAY_MS: u64 = 60_000;

static JOB_DELAY: std::sync::OnceLock<Option<std::time::Duration>> = std::sync::OnceLock::new();

/// The delay a value asks for: a whole number of milliseconds from 1 to the limit, only in a script run (`--screenshot` with `--keys`).
fn job_delay_of(value: Option<&str>, screenshot: bool, keys: bool) -> Option<std::time::Duration> {
    let ms: u64 = value.filter(|_| screenshot && keys)?.trim().parse().ok()?;
    (1..=MAX_JOB_DELAY_MS).contains(&ms).then(|| std::time::Duration::from_millis(ms))
}

/// Read `SHALE_UI_SLOW_JOBS` once, at the start of the program (DEV-117); a second call changes nothing.
pub fn init_job_delay(screenshot: bool, keys: bool) {
    let _ = JOB_DELAY.set(job_delay_of(std::env::var(SLOW_JOBS).ok().as_deref(), screenshot, keys));
}

/// The delay of the jobs of this run, if the run asked for one (DEV-117).
pub fn job_delay() -> Option<std::time::Duration> {
    JOB_DELAY.get().copied().flatten()
}

/// Wait up to `delay`, looking every 20 ms whether `cancelled` says so, and return at once when it does (DEV-117).
pub fn wait_unless_cancelled(delay: std::time::Duration, cancelled: impl Fn() -> bool) {
    let end = std::time::Instant::now() + delay;
    while !cancelled() {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return;
        }
        std::thread::sleep(left.min(std::time::Duration::from_millis(20)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::testing::TestConfig;

    // spec: DEV-101
    #[test]
    fn dev_101_a_run_keeps_its_settings_file_only_as_a_script_run_that_asks_for_it() {
        // the answer needs a screenshot and a script both, whatever the variable says
        let one = Some("1");
        assert_eq!([asked(one, true, true), asked(one, true, false), asked(one, false, true), asked(one, false, false)], [true, false, false, false]);
        assert!(!asked(Some("0"), true, true) && !asked(Some("yes"), true, true) && !asked(None, true, true), "only 1 asks");
        // nothing in the environment of the tests sets the variable: no run of the tests keeps a file
        assert!(!keeps_config(true, true));
    }

    // spec: DEV-103
    #[test]
    fn dev_103_a_run_takes_the_place_of_the_running_shale_only_as_a_script_run_that_asks_for_it() {
        assert!(!keeps_instance(true, true) && !keeps_instance(true, false) && !keeps_instance(false, true), "no variable in the tests: none does");
        assert!(asked(Some("1"), true, true) && !asked(Some("1"), true, false), "a screenshot without a script never does");
        assert_ne!(KEEP_CONFIG, SCRIPT_INSTANCE, "the two are asked for apart");
    }

    // spec: DEV-117
    #[test]
    fn dev_117_the_job_delay_is_only_for_a_script_run_and_a_number_of_milliseconds_within_the_limit() {
        use std::time::Duration;
        assert_eq!(job_delay_of(Some("4000"), true, true), Some(Duration::from_millis(4000)));
        assert_eq!(job_delay_of(Some(" 1 "), true, true), Some(Duration::from_millis(1)));
        assert_eq!(job_delay_of(Some("60000"), true, true), Some(Duration::from_secs(60)));
        for bad in ["0", "60001", "-5", "4s", "", "1.5"] {
            assert_eq!(job_delay_of(Some(bad), true, true), None, "{bad:?}");
        }
        assert_eq!([job_delay_of(Some("10"), true, false), job_delay_of(Some("10"), false, true), job_delay_of(None, true, true)], [None, None, None]);
        assert!(job_delay().is_none(), "no run of the tests asks for one");
    }

    // spec: DEV-117
    #[test]
    fn dev_117_the_wait_ends_at_its_time_or_when_the_request_to_stop_comes() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};
        let start = Instant::now();
        wait_unless_cancelled(Duration::from_millis(120), || false);
        assert!(start.elapsed() >= Duration::from_millis(120), "it waited its time");
        let flag = AtomicBool::new(true);
        let start = Instant::now();
        wait_unless_cancelled(Duration::from_secs(30), || flag.load(Ordering::SeqCst));
        assert!(start.elapsed() < Duration::from_secs(5), "a request that is there ends it at once");
        let flag = std::sync::Arc::new(AtomicBool::new(false));
        let setter = flag.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            setter.store(true, Ordering::SeqCst);
        });
        let start = Instant::now();
        wait_unless_cancelled(Duration::from_secs(30), || flag.load(Ordering::SeqCst));
        assert!(start.elapsed() < Duration::from_secs(5), "a request that comes while it waits ends it");
        t.join().unwrap();
    }

    // spec: DEV-105
    #[test]
    fn dev_105_the_server_folder_is_only_for_a_script_run_and_a_request_is_a_numbered_file() {
        let d = test_dir::TestDir::new("script-live-server");
        let var = || Some(d.path().as_os_str().to_os_string());
        assert_eq!(server_dir_of(var(), true, true), Some(d.path().to_path_buf()));
        assert_eq!([server_dir_of(var(), true, false), server_dir_of(var(), false, true), server_dir_of(Some("".into()), true, true), server_dir_of(None, true, true)], [None, None, None, None]);
        assert!(server_dir(true, true).is_none(), "nothing in the environment of the tests sets the variable");
        assert!(valid_server_name("change-1") && !valid_server_name("") && !valid_server_name("A") && !valid_server_name("a b") && !valid_server_name("a/b") && !valid_server_name(&"a".repeat(41)));
        // no folder: refused, naming the variable
        assert!(ServerCalls::default().request("x").unwrap_err().contains(SERVER_DIR));
        let mut calls = ServerCalls { dir: Some(d.path().to_path_buf()), ..Default::default() };
        let done = calls.request("change-one").unwrap();
        assert_eq!(done, d.join("1.done"));
        assert_eq!(std::fs::read_to_string(d.join("1.req")).unwrap(), "change-one\n");
        assert!(!d.join("1.tmp").exists(), "the request appears whole, by a rename");
        assert_eq!(calls.request("other").unwrap(), d.join("2.done"));
        // the answer: none yet, ok, or the text of a failure
        assert_eq!(server_answer(&done), None);
        std::fs::write(&done, "ok\n").unwrap();
        assert_eq!(server_answer(&done), Some(Ok(())));
        std::fs::write(&done, "failed (exit 1)\nno event titled x\n").unwrap();
        assert_eq!(server_answer(&done), Some(Err("failed (exit 1)\nno event titled x".into())));
        // too many requests
        for _ in 2..MAX_SERVER_CALLS {
            calls.request("again").unwrap();
        }
        assert!(calls.request("again").unwrap_err().contains("20 server requests"));
        // a folder that is not there: an error, not a panic
        let mut gone = ServerCalls { dir: Some(d.join("no-such-folder")), ..Default::default() };
        assert!(gone.request("x").unwrap_err().contains("could not ask the runner for x"));
    }

    // spec: DEV-102
    #[test]
    fn dev_102_the_checks_and_the_write_of_the_settings_file_use_the_file_of_the_profile() {
        let t = TestConfig::new("script-live-config");
        assert!(config_holds("a = 1", true).is_err() && config_holds("a = 1", false).is_ok(), "no file: nothing is in it");
        write_config(&unescape("a = 1\nb = 2\n")).unwrap();
        assert_eq!(std::fs::read_to_string(t.file()).unwrap(), "a = 1\nb = 2\n");
        assert!(config_holds("b = 2", true).is_ok() && config_holds("a = 1\\nb", true).is_err(), "the \\n of a step is a line break only after unescape");
        assert!(config_holds(&unescape("a = 1\nb"), true).is_ok());
        let seen = config_holds("c = 3", true).unwrap_err();
        assert!(seen.contains("expected the settings file to contain \"c = 3\"") && seen.contains("a = 1"), "{seen}");
        assert!(config_holds("c = 3", false).is_ok());
        assert!(config_holds("a = 1", false).unwrap_err().contains("not to contain"));
    }

    // spec: DEV-104
    #[cfg(unix)]
    #[test]
    fn dev_104_a_spawned_process_gets_its_line_and_is_ended_with_the_run() {
        let d = test_dir::TestDir::new("script-live-spawn");
        let out = d.join("got.txt");
        let mut children = Children::default();
        let mut cat = crate::program::unconfined("sh", crate::program::Why::TestOnly);
        cat.arg("-c").arg(format!("head -n 1 > '{}'; cat >/dev/null", out.display()));
        children.spawn(cat, "{\"hello\":1}").unwrap();
        let t0 = std::time::Instant::now();
        while std::fs::read_to_string(&out).unwrap_or_default().is_empty() && t0.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(std::fs::read_to_string(&out).unwrap().trim(), "{\"hello\":1}");
        // it still runs (its input is open) until the children go
        assert!(children.0[0].0.try_wait().unwrap().is_none());
        drop(children);
        // a program that does not exist is an error naming it
        let err = Children::default().spawn(crate::program::unconfined(d.join("no-such-program"), crate::program::Why::TestOnly), "x").unwrap_err();
        assert!(err.contains("could not start") && err.contains("no-such-program"), "{err}");
    }
}
