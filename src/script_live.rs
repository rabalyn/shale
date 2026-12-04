//! What a `--keys` script run needs to test the parts of Shale that a plain run leaves out (DEV-101 to DEV-104, #954): the
//! settings file kept in the profile, and a second Shale process that talks to the window. Everything here acts only in a
//! script run (`--screenshot` or `--record` with `--keys`) that the environment asks for, and the test runner asks only
//! inside the fence of `tests/ui-env/ui-env.sh`, whose profile is a fresh one of its own.

use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};

/// The environment variable that makes a script run keep its settings file (DEV-101).
pub const KEEP_CONFIG: &str = "SHALE_KEEP_CONFIG";
/// The environment variable that makes a script run take the one place of the running Shale, so that `shale mcp` finds it (DEV-103).
pub const SCRIPT_INSTANCE: &str = "SHALE_SCRIPT_INSTANCE";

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
