//! Git's askpass helper, the real Shale executable against the real git (SYNC-054, SEC-054,
//! ADR-0029). A pretend `secret-tool` (tests/askpass/secret-tool) is the keyring and holds a token:
//! a helper that was not started by a git run of a Shale (no channel, no nonce, a made-up one)
//! never reads it. The answers of a Shale that started git are tested in
//! `src/gitsync/askpass_channel_tests.rs`, which has the channel.
//!
//! Linux only: `secret-tool` is the one keyring backend a separate process can fake.

#![cfg(target_os = "linux")]

use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use test_dir::TestDir;

#[path = "../src/test_exec.rs"]
mod test_exec;

struct Setup {
    root: TestDir,
    path: std::ffi::OsString,
}

impl Setup {
    fn new(tag: &str) -> Setup {
        let root = TestDir::new(&format!("askpass-{tag}"));
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(root.join("secrets")).unwrap();
        let fake = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/askpass/secret-tool")).unwrap();
        test_exec::write_script(&root.join("bin/secret-tool"), &fake);
        let rest = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(std::iter::once(root.join("bin")).chain(std::env::split_paths(&rest))).unwrap();
        Setup { root, path }
    }

    fn secret_tool(&self, args: &[&str], stdin: &str) {
        let mut c = Command::new(self.root.join("bin/secret-tool"));
        c.args(args).env("FAKE_SECRET_DIR", self.root.join("secrets")).stdin(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        assert!(child.wait().unwrap().success());
    }

    fn store(&self, server: &str, user: &str, token: &str) {
        self.secret_tool(&["store", "--label", "test", "application", "shale-git", "server", server, "user", user], token);
    }

    /// Shale started the way git starts its askpass program, with `extra` in its environment.
    fn askpass(&self, prompt: &str, extra: &[(&str, &OsStr)]) -> std::process::Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_shale"));
        // the program's private temp folders go into the test's own folder, not the run's (DEV-055)
        std::fs::create_dir_all(self.root.join("tmp")).unwrap();
        c.arg(prompt).env("TMPDIR", self.root.join("tmp")).env("SHALE_GIT_ASKPASS", "1").env("PATH", &self.path).env("FAKE_SECRET_DIR", self.root.join("secrets")).stdin(Stdio::null());
        for (k, v) in extra {
            c.env(k, v);
        }
        c.output().unwrap()
    }
}

// spec: SEC-054
#[test]
fn sec_054_the_executable_with_only_the_marker_gives_no_token_for_any_prompt() {
    let s = Setup::new("direct");
    s.store("https://git.test", "ada", "tok-ada");
    for prompt in ["Password for 'https://ada@git.test': ", "Password for 'https://ada@git.test:443': ", "Username for 'https://git.test': ", "Password for 'https://bob@git.test': "] {
        let o = s.askpass(prompt, &[]);
        assert_eq!(o.status.code(), Some(1), "{prompt}");
        assert!(o.stdout.is_empty(), "{prompt}");
    }
    // a channel and a nonce that no Shale stands behind
    let nobody = s.root.join("nobody");
    let o = s.askpass("Password for 'https://ada@git.test': ", &[("SHALE_GIT_ASKPASS_CHANNEL", nobody.as_os_str()), ("SHALE_GIT_ASKPASS_NONCE", OsStr::new("00112233445566778899aabbccddeeff"))]);
    assert_eq!(o.status.code(), Some(1));
    assert!(o.stdout.is_empty());
}

// spec: SEC-054
#[test]
fn sec_054_git_with_the_helper_but_without_a_channel_fails_at_once_and_gets_no_token() {
    let s = Setup::new("git");
    s.store("https://git.test", "ada", "tok-ada");
    let mut c = Command::new("git");
    // the program's private temp folders go into the test's own folder, not the run's (DEV-055)
    std::fs::create_dir_all(s.root.join("tmp")).unwrap();
    c.args(["credential", "fill"])
        .env("TMPDIR", s.root.join("tmp"))
        .env("GIT_ASKPASS", env!("CARGO_BIN_EXE_shale"))
        .env("SHALE_GIT_ASKPASS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("PATH", &s.path)
        .env("FAKE_SECRET_DIR", s.root.join("secrets"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"protocol=https\nhost=git.test\nusername=ada\n\n").unwrap();
    let o = child.wait_with_output().unwrap();
    assert!(!o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("password="), "{}", String::from_utf8_lossy(&o.stderr));
}
