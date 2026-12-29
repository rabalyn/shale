//! The Secret Service on Linux, through the `secret-tool` program (SEC-003, SEC-100). Every call of the
//! program ends after [`ANSWER_TIMEOUT`] at the latest: a Secret Service that never answers (an unlock
//! prompt left open, a service that is not up yet after a boot) means "no keyring" or "no answer", never
//! a hang. The module is compiled in test builds too, with a pretend `secret-tool` (`Tool::program`).

use crate::secret::Secret;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::process::{Child, ExitStatus, Stdio};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// The attribute list, after `--` so a value that starts with a dash (a user or server name)
/// is never taken for an option of `secret-tool` (SEC-049).
fn attrs<'a>(app: &'a str, server: &'a str, user: &'a str) -> [&'a str; 7] {
    ["--", "application", app, "server", server, "user", user]
}

/// The most a secret-tool answer may hold; more counts as no answer.
const MAX_ANSWER: usize = 8192;

/// How long a call of `secret-tool` may take (an unlock prompt left open) before it is killed.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);

/// The `secret-tool` program and how long a call of it may take.
pub struct Tool {
    program: OsString,
    timeout: Duration,
}

impl Tool {
    /// The `secret-tool` of this system.
    #[cfg(not(test))]
    pub fn system() -> Tool {
        Tool { program: "secret-tool".into(), timeout: ANSWER_TIMEOUT }
    }

    /// Wait for `child` until the timeout; a child that is still running then is killed and waited for.
    fn wait(&self, child: &mut Child) -> Option<ExitStatus> {
        let deadline = Instant::now() + self.timeout;
        loop {
            match child.try_wait() {
                Ok(Some(s)) => return Some(s),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
    }

    /// Run secret-tool with `input` on stdin. Gives up after the timeout.
    /// What it prints comes back in a buffer that is zeroed when dropped (it never reallocates).
    fn run(&self, args: &[&str], input: Option<&str>) -> Option<(bool, Zeroizing<Vec<u8>>)> {
        let mut child = crate::program::unconfined(&self.program, crate::program::Why::UsersOwnTool).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        {
            let mut stdin = child.stdin.take()?;
            if let Some(i) = input {
                // a borrowed slice of the caller's Secret: no copy of ours; the pipe is the kernel's
                let _ = stdin.write_all(i.as_bytes());
            }
        }
        let status = self.wait(&mut child)?;
        let mut out = Zeroizing::new(Vec::with_capacity(MAX_ANSWER));
        let mut chunk = Zeroizing::new([0u8; 1024]);
        let mut stdout = child.stdout.take()?;
        loop {
            let n = stdout.read(&mut chunk[..]).unwrap_or(0);
            if n == 0 {
                break;
            }
            if out.len() + n > MAX_ANSWER {
                return None;
            }
            out.extend_from_slice(&chunk[..n]);
        }
        Some((status.success(), out))
    }

    /// Whether a Secret Service answers. A search that finds nothing still succeeds, but only with a
    /// running Secret Service; one that does not answer in time is "not available" (SEC-100).
    pub fn available(&self) -> bool {
        let Ok(mut child) = crate::program::unconfined(&self.program, crate::program::Why::UsersOwnTool).args(["search", "application", "shale-caldav-probe"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
            return false;
        };
        self.wait(&mut child).is_some_and(|s| s.success())
    }

    pub fn lookup(&self, app: &str, server: &str, user: &str) -> Option<Secret> {
        let mut args = vec!["lookup"];
        args.extend(attrs(app, server, user));
        match self.run(&args, None) {
            Some((true, p)) if !p.is_empty() => std::str::from_utf8(&p).ok().map(Secret::new),
            _ => None,
        }
    }

    /// [`Tool::lookup`] that tells "no such entry" from "no answer" (#1599). `secret-tool lookup` ends with 1 for both and also for a locked entry whose
    /// unlock was refused, so a failed lookup is followed by a `search` without unlock: only a search that **answers and lists nothing** says the entry
    /// is not there.
    pub fn find(&self, app: &str, server: &str, user: &str) -> Result<Option<Secret>, super::NoAnswer> {
        let mut args = vec!["lookup"];
        args.extend(attrs(app, server, user));
        match self.run(&args, None) {
            Some((true, p)) if !p.is_empty() => std::str::from_utf8(&p).map(|s| Some(Secret::new(s))).map_err(|_| super::NoAnswer),
            Some(_) => {
                args[0] = "search";
                match self.run(&args, None) {
                    Some((true, found)) if found.is_empty() => Ok(None),
                    _ => Err(super::NoAnswer),
                }
            }
            None => Err(super::NoAnswer),
        }
    }

    pub fn store(&self, app: &str, server: &str, user: &str, password: &str) -> bool {
        let label = format!(
            "{}: {user} on {server}",
            if app == super::CALDAV {
                "Shale CalDAV"
            } else if app == super::SOCIAL {
                "Shale social"
            } else if app == super::GIT {
                "Shale git"
            } else if app == "shale-zammad" {
                "Shale Zammad"
            } else if app == "shale-paperless" {
                "Shale Paperless"
            } else if app == super::LOGIN_APP {
                "Shale login"
            } else if app.starts_with("shale-addon/") {
                // (the namespaced layer, `addon.rs`: the built-in sources and the extensions)
                "Shale source"
            } else if app == "shale-matrix" {
                // (the name of the Matrix accounts' keyring layer of the first client, which the move to the add-on reads, EXT-174)
                "Shale Matrix"
            } else {
                "Shale mail"
            }
        );
        let mut args = vec!["store", "--label", label.as_str()];
        args.extend(attrs(app, server, user));
        // the stored password must read back exactly (no trailing newline is added)
        matches!(self.run(&args, Some(password)), Some((true, _))) && self.lookup(app, server, user).is_some_and(|s| s.expose() == password)
    }

    pub fn clear(&self, app: &str, server: &str, user: &str) {
        let mut args = vec!["clear"];
        args.extend(attrs(app, server, user));
        let _ = self.run(&args, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `secret-tool` that writes its process id to `pid` and then never ends; the timeout is `timeout`.
    fn hanging(tag: &str, timeout: Duration) -> (test_dir::TestDir, Tool, std::path::PathBuf) {
        let dir = test_dir::TestDir::new(tag);
        let script = dir.path().join("secret-tool");
        let pid = dir.path().join("pid");
        crate::test_exec::write_script(&script, &format!("#!/bin/sh\necho $$ > '{}'\nexec sleep 100000\n", pid.display()));
        (dir, Tool { program: script.into_os_string(), timeout }, pid)
    }

    /// The process whose id is in the file `pid` is gone (it was waited for, so no zombie is left either).
    fn gone(pid: &std::path::Path) -> bool {
        // (killed before the script wrote its id under load: then it never ran far enough to leave anything)
        let Ok(id) = std::fs::read_to_string(pid) else { return true };
        let id = id.trim().to_string();
        !std::path::Path::new("/proc").join(id).exists()
    }

    // spec: SEC-100
    #[test]
    fn sec_100_a_secret_service_that_never_answers_means_no_keyring_and_the_program_is_killed() {
        let (_dir, tool, pid) = hanging("sec100-available", Duration::from_millis(50));
        assert!(!tool.available());
        assert!(gone(&pid), "the search was killed at the timeout");
    }

    // spec: SEC-100
    #[test]
    fn sec_100_lookup_store_and_clear_end_at_the_same_timeout() {
        let (_dir, tool, pid) = hanging("sec100-calls", Duration::from_millis(50));
        assert!(tool.lookup("shale-test", "server", "user").is_none());
        assert!(gone(&pid));
        assert!(!tool.store("shale-test", "server", "user", "pw"));
        assert!(gone(&pid));
        tool.clear("shale-test", "server", "user");
        assert!(gone(&pid));
    }

    // spec: SEC-100
    #[test]
    fn sec_100_a_missing_secret_tool_is_not_available() {
        let tool = Tool { program: "/nonexistent/secret-tool".into(), timeout: ANSWER_TIMEOUT };
        assert!(!tool.available());
    }

    // spec: CHAT-231
    #[test]
    fn chat_231_only_a_search_that_answers_with_nothing_says_that_an_entry_is_not_there() {
        let dir = test_dir::TestDir::new("chat231-find");
        // a `lookup` that fails (as for a missing entry and for a refused unlock), and a `search` that does what its file says
        let find = |search: &str| {
            let script = dir.path().join("secret-tool");
            crate::test_exec::write_script(&script, &format!("#!/bin/sh\nif [ \"$1\" = lookup ]; then exit 1; fi\n{search}\n"));
            Tool { program: script.into_os_string(), timeout: ANSWER_TIMEOUT }.find("shale-test", "server", "user").map(|s| s.map(|s| s.expose().to_string()))
        };
        assert_eq!(find("exit 0"), Ok(None), "the service answers and has nothing: not there");
        assert_eq!(find("echo '[/item]'; exit 0"), Err(crate::secrets::NoAnswer), "the entry is there, locked");
        assert_eq!(find("exit 1"), Err(crate::secrets::NoAnswer), "no service");
        assert_eq!(Tool { program: "/nonexistent/secret-tool".into(), timeout: ANSWER_TIMEOUT }.find("shale-test", "server", "user").map(|s| s.is_some()), Err(crate::secrets::NoAnswer));
    }
}
