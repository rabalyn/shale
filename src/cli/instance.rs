//! `--instance` (CLI-011): whether a command uses a running Shale. The window is found over the
//! socket of `instance.rs`; this file decides what the mode makes of the answer, and starts the
//! window for `--instance start` (#754).

use super::exit::Exit;
use super::parse::InstanceMode;
use crate::actions::Failure;
use crate::instance::{self, CallError, Running};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How the window is started for `--instance start`: a test starts another program.
#[derive(Clone, Debug)]
pub struct WindowStart {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    /// how long to wait for the window to answer
    pub wait: Duration,
}

impl WindowStart {
    /// This program, as a double click starts it, with the vault folder of the command when it names one.
    pub fn real(vault: Option<&Path>) -> WindowStart {
        let program = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("shale"));
        let args = vault.map(|v| vec![std::path::absolute(v).unwrap_or_else(|_| v.to_path_buf()).into_os_string()]).unwrap_or_default();
        WindowStart { program, args, env: Vec::new(), wait: Duration::from_secs(30) }
    }

    /// Start the program on its own: no terminal, not stopped with the command (Ctrl-C, the end of the
    /// console), so the window stays when the command is done.
    fn spawn(&self) -> std::io::Result<()> {
        use std::process::Stdio;
        let mut command = crate::program::unconfined(&self.program, crate::program::Why::InstallsShale);
        command.args(&self.args).envs(self.env.iter().cloned()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};
            // out of the Job object of `shale.com`, which ends everything in it with the console; a job that
            // does not allow that refuses, and the window is started inside it (it ends with the console then)
            command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
            if command.spawn().is_ok() {
                return Ok(());
            }
            command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
        command.spawn().map(|_| ())
    }
}

/// The Shale that runs for the user of `data_dir` as `mode` wants it: `Ok(None)` when none is
/// to be used (`never`, or `auto` with none that this version can talk to). An error is exit 5.
/// `start` opens the window when none runs and waits for it. What is done with the Shale that was
/// found (the command is sent to it, CLI-035) is `cli/mod.rs`'s.
pub fn reach(mode: InstanceMode, data_dir: &Path, window: &WindowStart) -> Result<Option<Running>, Failure> {
    let no = |message: String| Failure::new(Exit::NoInstance, message);
    let usable = |r: Running| {
        if r.protocol == instance::PROTOCOL {
            Ok(Some(r))
        } else {
            Err(no(format!("the running Shale {} speaks protocol {}, this program {} speaks {}: restart Shale", r.version, r.protocol, crate::update::CURRENT, instance::PROTOCOL)))
        }
    };
    match mode {
        InstanceMode::Never => Ok(None),
        InstanceMode::Auto => Ok(instance::hello(data_dir).ok().filter(|r| r.protocol == instance::PROTOCOL)),
        InstanceMode::Require => match instance::hello(data_dir) {
            Ok(r) => usable(r),
            Err(CallError::NotRunning) => Err(no("no running Shale to send the command to".into())),
            Err(CallError::Failed(why)) => Err(no(format!("the running Shale cannot be used: {why}"))),
        },
        InstanceMode::Start => match instance::hello(data_dir) {
            Ok(r) => usable(r),
            Err(CallError::Failed(why)) => Err(no(format!("the running Shale cannot be used: {why}"))),
            Err(CallError::NotRunning) => {
                window.spawn().map_err(|e| no(format!("Shale could not be started ({}): {e}", window.program.display())))?;
                let end = Instant::now() + window.wait;
                loop {
                    match instance::hello(data_dir) {
                        Ok(r) => return usable(r),
                        Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(100)),
                        Err(_) => return Err(no(format!("Shale was started but did not answer within {} seconds", window.wait.as_secs()))),
                    }
                }
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::test_support::{cli, env, FakeWindow};
    use std::io::{BufRead, BufReader, Write};

    /// A Shale of another version: it answers `shale/hello` with this protocol number.
    fn fake_shale(dir: &Path, protocol: u64) -> std::thread::JoinHandle<()> {
        let mut listener = instance::socket::bind(dir).unwrap();
        std::thread::spawn(move || {
            if let Some(stream) = listener.accept().unwrap() {
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let id = serde_json::from_str::<serde_json::Value>(&line).unwrap()["id"].clone();
                let answer = serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": { "protocol": protocol, "version": "9.9.9", "vault": null } });
                reader.get_mut().write_all(format!("{answer}\n").as_bytes()).unwrap();
            }
        })
    }

    // spec: CLI-011
    #[test]
    fn cli_011_require_without_a_running_shale_is_exit_5_and_never_and_auto_run_headless() {
        let d = test_dir::TestDir::new("cli-require-none");
        std::fs::create_dir_all(d.join("v/.shale")).unwrap();
        let v = d.join("v");
        let at = v.to_str().unwrap();
        let (code, out, err) = cli(&["vault", "check", "--instance", "require", "--vault", at], env(&d));
        assert_eq!((code, out.as_str()), (5, ""));
        assert!(err.contains("no running Shale"), "{err}");
        for mode in ["auto", "never"] {
            let (code, _, err) = cli(&["vault", "check", "--instance", mode, "--vault", at], env(&d));
            assert_eq!(code, 0, "{mode}: {err}");
        }
        // with --json the error is a document and its exit is 5
        let (code, out, _) = cli(&["vault", "check", "--instance", "require", "--json", "--vault", at], env(&d));
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!((code, &doc["error"]["data"]), (5, &serde_json::json!({ "kind": "no-instance", "exit": 5 })));
    }

    // spec: CLI-011, CLI-004
    #[test]
    fn cli_011_with_a_running_shale_require_goes_on_and_the_vault_it_has_open_is_the_default() {
        let d = test_dir::TestDir::new("cli-require-running");
        let v = d.join("v");
        std::fs::create_dir_all(v.join(".shale")).unwrap();
        let data = d.join("data");
        let running = FakeWindow::start(&data);
        running.set_vault(Some(&v));
        // no --vault and the current folder holds no vault: the window's vault is used, in auto and in require
        for mode in ["auto", "require"] {
            let (code, out, err) = cli(&["vault", "check", "--json", "--instance", mode], env(&d));
            assert_eq!(code, 0, "{mode}: {err}");
            assert_eq!(serde_json::from_str::<serde_json::Value>(&out).unwrap()["result"]["action"], "vault.check");
        }
        // (require sent the command to the window, auto ran it here: CLI-010)
        assert_eq!(running.ran(), ["vault.check"]);
        // never does not ask the window
        let (code, _, err) = cli(&["vault", "check", "--instance", "never"], env(&d));
        assert_eq!(code, 2, "{err}");
        assert!(err.contains("--vault <folder>"), "{err}");
    }

    // spec: CLI-011, CLI-016
    #[test]
    fn cli_011_a_shale_of_another_protocol_version_is_exit_5_for_require_and_ignored_by_auto() {
        let d = test_dir::TestDir::new("cli-require-skew");
        let v = d.join("v");
        std::fs::create_dir_all(v.join(".shale")).unwrap();
        let data = d.join("data");
        let fake = fake_shale(&data, 99);
        let (code, _, err) = cli(&["vault", "check", "--instance", "require", "--vault", v.to_str().unwrap()], env(&d));
        assert_eq!(code, 5, "{err}");
        assert!(err.contains("speaks protocol 99") && err.contains("restart Shale"), "{err}");
        fake.join().unwrap();
        let fake = fake_shale(&data, 99);
        let (code, _, err) = cli(&["vault", "check", "--vault", v.to_str().unwrap()], env(&d));
        assert_eq!(code, 0, "{err}");
        fake.join().unwrap();
    }

    // spec: CLI-011
    #[test]
    fn cli_011_start_opens_the_window_when_none_runs_and_goes_on_when_it_answers() {
        let d = test_dir::TestDir::new("cli-start");
        let v = d.join("v");
        std::fs::create_dir_all(v.join(".shale")).unwrap();
        let data = d.join("data");
        // the "window": this test program, which runs a Shale in the data folder for a few seconds
        let window = WindowStart {
            program: std::env::current_exe().unwrap(),
            args: ["--exact", "cli::instance::tests::helper_that_runs_a_shale", "--nocapture"].map(OsString::from).to_vec(),
            env: vec![("SHALE_TEST_START_DIR".into(), data.clone().into_os_string())],
            wait: Duration::from_secs(20),
        };
        let mut world = env(&d);
        world.window = Some(window);
        let (code, _, err) = cli(&["vault", "check", "--instance", "start", "--vault", v.to_str().unwrap()], world);
        assert_eq!(code, 0, "{err}");
        assert_eq!(instance::hello(&data).map(|r| r.protocol), Ok(instance::PROTOCOL), "the window runs");
        // one that runs already is not started again: the same answer at once
        let mut world = env(&d);
        world.window = Some(WindowStart { program: "/nonexistent/shale".into(), args: vec![], env: vec![], wait: Duration::from_secs(1) });
        let (code, _, err) = cli(&["vault", "check", "--instance", "start", "--vault", v.to_str().unwrap()], world);
        // a start of the missing program would have failed: code 0 shows it was not made (no timing, DEV-130)
        assert_eq!(code, 0, "{err}");
    }

    /// Not a test by itself: the "window" of the test above runs a Shale for a few seconds (when run on its own, it does nothing).
    #[test]
    fn helper_that_runs_a_shale() {
        if let Some(dir) = std::env::var_os("SHALE_TEST_START_DIR") {
            let _running = FakeWindow::start(Path::new(&dir));
            std::thread::sleep(Duration::from_secs(6));
        }
    }

    // spec: CLI-011
    #[test]
    fn cli_011_a_window_that_cannot_be_started_or_does_not_answer_is_exit_5() {
        let d = test_dir::TestDir::new("cli-start-fails");
        let at = d.to_str().unwrap();
        let mut world = env(&d);
        world.window = Some(WindowStart { program: d.join("no-such-program"), args: vec![], env: vec![], wait: Duration::from_secs(1) });
        let (code, _, err) = cli(&["vault", "check", "--instance", "start", "--vault", at], world);
        assert_eq!(code, 5, "{err}");
        assert!(err.contains("could not be started"), "{err}");
        // a program that starts and never listens
        let mut world = env(&d);
        world.window = Some(WindowStart { program: std::env::current_exe().unwrap(), args: ["--exact", "no::such::test"].map(OsString::from).to_vec(), env: vec![], wait: Duration::from_secs(1) });
        let (code, _, err) = cli(&["vault", "check", "--instance", "start", "--vault", at], world);
        assert_eq!(code, 5, "{err}");
        assert!(err.contains("did not answer within 1 seconds"), "{err}");
        assert_eq!(reach(InstanceMode::Never, &d.join("data"), &WindowStart::real(None)).unwrap().map(|r| r.version), None);
    }

    /// A vault folder with one name that breaks on another system.
    fn vault_with_a_finding(d: &test_dir::TestDir, name: &str) -> PathBuf {
        let v = d.join(name);
        std::fs::create_dir_all(v.join(".shale")).unwrap();
        std::fs::write(v.join(format!("{}.md", "x".repeat(201))), "x").unwrap();
        v
    }

    // spec: CLI-012, CLI-035
    #[test]
    fn cli_012_a_command_in_the_window_gives_the_stdout_stderr_and_exit_of_the_headless_run() {
        let d = test_dir::TestDir::new("cli-contract");
        let v = vault_with_a_finding(&d, "v");
        let window = FakeWindow::start(&d.join("data"));
        let at = v.to_str().unwrap();
        let none = d.join("none");
        let runs: [&[&str]; 4] = [&["vault", "check"], &["vault", "check", "--json"], &["vault", "check", "-q"], &["vault", "check", "--vault", none.to_str().unwrap(), "--json"]];
        for (i, args) in runs.iter().enumerate() {
            let with = |mode: &str| {
                let mut a: Vec<&str> = args.to_vec();
                a.extend(["--instance", mode]);
                if !a.contains(&"--vault") {
                    a.extend(["--vault", at]);
                }
                cli(&a, env(&d))
            };
            let (headless, sent) = (with("never"), with("require"));
            assert_eq!(headless, sent, "{args:?}");
            assert_eq!(window.ran().len(), i + 1, "the command went to the window");
        }
        // the one with findings is partly done (3), the one with no folder failed (1): both exits crossed the socket
        assert_eq!((cli(&["vault", "check", "--instance", "require", "--vault", at], env(&d)).0, cli(&["vault", "check", "--instance", "require", "--vault", none.to_str().unwrap()], env(&d)).0), (3, 1));
    }

    // spec: CLI-035
    #[test]
    fn cli_035_a_window_refuses_vault_check_fix_with_exit_7_and_a_pointer_to_the_settings() {
        let d = test_dir::TestDir::new("cli-fix-refused");
        let v = vault_with_a_finding(&d, "v");
        let _window = FakeWindow::start(&d.join("data"));
        let (code, _, err) = cli(&["vault", "check", "--fix", "--instance", "require", "--vault", v.to_str().unwrap()], env(&d));
        assert_eq!(code, 7, "{err}");
        assert!(err.contains("Settings → Vault → Rename all"), "{err}");
        assert!(v.join(format!("{}.md", "x".repeat(201))).is_file(), "nothing was renamed");
    }

    // spec: CLI-010
    #[test]
    fn cli_010_auto_sends_what_the_placement_says_and_require_sends_all_but_the_local_commands() {
        let d = test_dir::TestDir::new("cli-placement");
        let (v, other) = (vault_with_a_finding(&d, "v"), vault_with_a_finding(&d, "other"));
        let window = FakeWindow::start(&d.join("data"));
        window.set_vault(Some(&v));
        let run = |args: &[&str]| cli(args, env(&d)).0;
        let (at, elsewhere) = (v.to_str().unwrap(), other.to_str().unwrap());
        // auto: exports and checks run here, `sync now` goes to the window only for the vault it has open, `mail fetch` always
        assert_eq!(run(&["vault", "check", "--vault", at]), 3);
        assert_eq!(run(&["sync", "now", "--vault", elsewhere]), 1);
        assert_eq!(window.ran(), Vec::<String>::new());
        assert_eq!(run(&["sync", "now", "--vault", at]), 1, "not a git repository, said by the window");
        assert_eq!(run(&["mail", "fetch"]), 1, "no account, said by the window");
        assert_eq!(window.ran(), ["sync.now", "mail.fetch"]);
        // `never` sends nothing, and the commands that only talk to the socket or print are never sent
        assert_eq!(run(&["mail", "fetch", "--instance", "never"]), 1);
        assert_eq!(run(&["status", "--instance", "require"]), 0);
        assert_eq!(run(&["completions", "bash", "--instance", "require"]), 0);
        assert_eq!(window.ran().len(), 2);
        // require and start send the rest
        assert_eq!(run(&["vault", "check", "--vault", at, "--instance", "require"]), 3);
        assert_eq!(run(&["sync", "now", "--vault", elsewhere, "--instance", "start"]), 1);
        assert_eq!(window.ran(), ["sync.now", "mail.fetch", "vault.check", "sync.now"]);
    }

    // spec: CLI-026
    #[test]
    fn cli_026_status_says_that_none_runs_or_the_version_the_vault_and_what_is_busy() {
        let d = test_dir::TestDir::new("cli-status");
        let (code, out, err) = cli(&["status"], env(&d));
        assert_eq!((code, out.as_str(), err.as_str()), (0, "No Shale is running.\n", ""));
        let (code, out, _) = cli(&["status", "--json"], env(&d));
        assert_eq!((code, serde_json::from_str::<serde_json::Value>(&out).unwrap()["result"]["outcome"]["running"].clone()), (0, false.into()));
        let (code, _, err) = cli(&["status", "--instance", "require"], env(&d));
        assert_eq!(code, 5, "{err}");
        let v = d.join("v");
        std::fs::create_dir_all(&v).unwrap();
        let window = FakeWindow::start(&d.join("data"));
        window.set_vault(Some(&v));
        let (code, out, _) = cli(&["status"], env(&d));
        assert_eq!(code, 0);
        assert!(out.contains(&format!("Shale {} is running", crate::update::CURRENT)) && out.contains(&format!("Vault: {}", v.display())) && out.ends_with("Nothing is busy.\n"), "{out}");
        let mut task = window.busy.begin(crate::busy::Key::new("test"), "Syncing with git…").unwrap();
        let cancel = task.cancellable();
        let (_, out, _) = cli(&["status"], env(&d));
        assert!(out.contains("Busy with 1 task:") && out.contains("Syncing with git… (for 0 s, can be cancelled)"), "{out}");
        let (_, out, _) = cli(&["status", "--json"], env(&d));
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        let t = &doc["result"]["outcome"]["tasks"][0];
        assert_eq!((&t["label"], &t["cancellable"], &doc["result"]["outcome"]["vault"]), (&"Syncing with git…".into(), &true.into(), &v.to_str().into()));
        assert!(!cancel.is_cancelled());
        drop(task);
        let (_, out, _) = cli(&["status"], env(&d));
        assert!(out.ends_with("Nothing is busy.\n"), "{out}");
    }

    // spec: CLI-011
    #[test]
    fn cli_011_the_real_start_names_this_program_and_the_vault_of_the_command() {
        let w = WindowStart::real(Some(Path::new("/some/vault")));
        assert_eq!(w.program, std::env::current_exe().unwrap());
        assert_eq!(w.args, [std::path::absolute("/some/vault").unwrap().into_os_string()]);
        assert!(WindowStart::real(None).args.is_empty());
    }
}
