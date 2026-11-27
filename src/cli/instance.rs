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
        let mut command = crate::program::command(&self.program);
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
/// `start` opens the window when none runs and waits for it. What `require` and `start` do with
/// the Shale beyond finding it (the command is sent to it, CLI-035) is not there yet: the command
/// runs in this process.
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
    use crate::actions::test_support::{cli, env};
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
        let running = instance::listen(&data).unwrap();
        running.set_vault(Some(&v));
        // no --vault and the current folder holds no vault: the window's vault is used, in auto and in require
        for mode in ["auto", "require"] {
            let (code, out, err) = cli(&["vault", "check", "--json", "--instance", mode], env(&d));
            assert_eq!(code, 0, "{mode}: {err}");
            assert_eq!(serde_json::from_str::<serde_json::Value>(&out).unwrap()["result"]["action"], "vault.check");
        }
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
        let t = Instant::now();
        let mut world = env(&d);
        world.window = Some(WindowStart { program: "/nonexistent/shale".into(), args: vec![], env: vec![], wait: Duration::from_secs(1) });
        let (code, _, err) = cli(&["vault", "check", "--instance", "start", "--vault", v.to_str().unwrap()], world);
        assert_eq!(code, 0, "{err}");
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    /// Not a test by itself: the "window" of the test above runs a Shale for a few seconds (when run on its own, it does nothing).
    #[test]
    fn helper_that_runs_a_shale() {
        if let Some(dir) = std::env::var_os("SHALE_TEST_START_DIR") {
            let _running = instance::listen(Path::new(&dir)).unwrap();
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

    // spec: CLI-011
    #[test]
    fn cli_011_the_real_start_names_this_program_and_the_vault_of_the_command() {
        let w = WindowStart::real(Some(Path::new("/some/vault")));
        assert_eq!(w.program, std::env::current_exe().unwrap());
        assert_eq!(w.args, [std::path::absolute("/some/vault").unwrap().into_os_string()]);
        assert!(WindowStart::real(None).args.is_empty());
    }
}
