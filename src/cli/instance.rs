//! `--instance` (CLI-011): whether a command uses a running Shale. The window is found over the
//! socket of `instance.rs`; this file decides what the mode makes of the answer.

use super::exit::Exit;
use super::parse::InstanceMode;
use crate::actions::Failure;
use crate::instance::{self, CallError, Running};
use std::path::Path;

/// The Shale that runs for the user of `data_dir` as `mode` wants it: `Ok(None)` when none is
/// to be used (`never`, or `auto` with none that this version can talk to). An error is exit 5.
/// What `require` and `start` do with the Shale beyond finding it (the command is sent to it,
/// the window is started) is not there yet: the command runs in this process.
pub fn reach(mode: InstanceMode, data_dir: &Path) -> Result<Option<Running>, Failure> {
    match mode {
        InstanceMode::Never => Ok(None),
        InstanceMode::Auto => Ok(instance::hello(data_dir).ok().filter(|r| r.protocol == instance::PROTOCOL)),
        InstanceMode::Require => match instance::hello(data_dir) {
            Ok(r) if r.protocol == instance::PROTOCOL => Ok(Some(r)),
            Ok(r) => Err(Failure::new(Exit::NoInstance, format!("the running Shale {} speaks protocol {}, this program {} speaks {}: restart Shale", r.version, r.protocol, crate::update::CURRENT, instance::PROTOCOL))),
            Err(CallError::NotRunning) => Err(Failure::new(Exit::NoInstance, "no running Shale to send the command to")),
            Err(CallError::Failed(why)) => Err(Failure::new(Exit::NoInstance, format!("the running Shale cannot be used: {why}"))),
        },
        InstanceMode::Start => Err(Failure::new(Exit::NoInstance, "no running Shale to send the command to: this version cannot start the window yet")),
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
    fn cli_011_start_is_exit_5_until_the_window_can_be_started() {
        let d = test_dir::TestDir::new("cli-start");
        let (code, _, err) = cli(&["vault", "check", "--instance", "start", "--vault", d.to_str().unwrap()], env(&d));
        assert_eq!(code, 5, "{err}");
        assert_eq!(reach(InstanceMode::Never, &d.join("data")).unwrap().map(|r| r.version), None);
    }
}
