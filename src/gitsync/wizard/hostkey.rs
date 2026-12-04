//! The first connection to an SSH server (SYNC-085, SYNC-086, ADR-0029 decision 5): Shale asks
//! first. It reads the host's public keys with `ssh-keyscan`, shows their fingerprints, and writes
//! them to the person's `known_hosts` only after the person said yes. Every ssh of the wizard then
//! checks strictly against that file, so a host that was not confirmed and a changed key are
//! refused. The tools are OpenSSH's, run as argument lists without a shell, with the selected tool
//! set's `PATH`.

use super::ssh;
use crate::gitsync::Git;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// How long `ssh-keyscan` waits for a server, in seconds.
const SCAN_SECONDS: &str = "10";

/// The server of an SSH address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    pub name: String,
    /// None: the default port (22).
    pub port: Option<u16>,
}

impl Host {
    /// The host as `known_hosts` names it: `host`, or `[host]:port` for another port than 22.
    pub fn spec(&self) -> String {
        match self.port {
            Some(p) if p != 22 => format!("[{}]:{p}", self.name),
            _ => self.name.clone(),
        }
    }

    /// The host for a person to read: with the port when it is not 22.
    pub fn label(&self) -> String {
        match self.port {
            Some(p) if p != 22 => format!("{} (port {p})", self.name),
            _ => self.name.clone(),
        }
    }
}

/// One public key of a host, as it was scanned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostKey {
    /// The `known_hosts` line: host, type, key.
    pub line: String,
    /// `SHA256:…`, as `ssh-keygen -l` prints it and the providers publish it.
    pub fingerprint: String,
    /// `ED25519`, `RSA`, …
    pub kind: String,
}

/// What the person is asked: these keys of this host, for a connection to `url`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostAsk {
    pub host: Host,
    pub keys: Vec<HostKey>,
    pub url: String,
}

/// The file ssh remembers hosts in.
pub fn known_hosts_file(home: &Path) -> PathBuf {
    ssh::dir_of(home).join("known_hosts")
}

fn host_from(text: &str) -> Option<Host> {
    // `[v6]:port`, `host:port` (an ssh:// address) or a bare host
    let (name, port) = if let Some(rest) = text.strip_prefix('[') {
        let (name, after) = rest.split_once(']')?;
        (name, after.strip_prefix(':'))
    } else {
        match text.split_once(':') {
            Some((n, p)) => (n, Some(p)),
            None => (text, None),
        }
    };
    let port = match port {
        Some(p) => Some(p.parse::<u16>().ok()?),
        None => None,
    };
    // a name that starts with "-" would be an option of the tools; nothing else is allowed to look like one
    let ok = !name.is_empty() && !name.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '%'));
    ok.then(|| Host { name: name.to_string(), port })
}

/// The server of a remote address with SSH (`ssh://[user@]host[:port]/…` or `[user@]host:path`);
/// None for an address that is a folder, a file or a web address.
pub fn host_of(url: &str) -> Option<Host> {
    let url = url.trim();
    let (authority, scp) = if let Some(rest) = url.strip_prefix("ssh://") {
        (rest.split('/').next()?, false)
    } else if url.contains("://") {
        return None;
    } else {
        let (a, _) = url.split_once(':')?;
        // a path ("/srv/x:y"), a Windows drive ("C:") or a Windows path is not a host
        if a.contains(['/', '\\']) || a.len() < 2 {
            return None;
        }
        (a, true)
    };
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if scp {
        // `git@host:path`: what is before the first ':' is the host (no port in this form)
        host_from(hostport.trim_start_matches('[').trim_end_matches(']')).filter(|h| h.port.is_none())
    } else {
        host_from(hostport)
    }
}

fn tool(git: &Git, program: &str) -> Command {
    // the program is looked for in the tool set's folders first: the child's `PATH` does not decide where the parent looks
    let path = git.env.iter().rev().find(|(k, _)| k == "PATH").map(|(_, v)| v);
    let file = if cfg!(windows) { format!("{program}.exe") } else { program.to_string() };
    let found = path.and_then(|p| std::env::split_paths(p).map(|d| d.join(&file)).find(|f| f.is_file()));
    let mut c = crate::program::unconfined(found.as_deref().unwrap_or(Path::new(program)), crate::program::Why::UsersOwnTool);
    if let Some(p) = path {
        c.env("PATH", p);
    }
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

/// Is the host in `known_hosts` (`ssh-keygen -F`)? A missing file knows nothing.
pub fn is_known(git: &Git, known_hosts: &Path, host: &Host) -> bool {
    let mut c = tool(git, "ssh-keygen");
    c.arg("-F").arg(host.spec()).arg("-f").arg(known_hosts);
    c.output().is_ok_and(|o| o.status.success() && !o.stdout.is_empty())
}

/// The fingerprint and type of a `known_hosts` line, by `ssh-keygen -l`.
fn fingerprint(git: &Git, line: &str) -> Option<(String, String)> {
    let mut c = tool(git, "ssh-keygen");
    c.args(["-l", "-f", "-"]).stdin(Stdio::piped());
    let mut child = c.spawn().ok()?;
    child.stdin.take()?.write_all(format!("{line}\n").as_bytes()).ok()?;
    let o = child.wait_with_output().ok()?;
    let text = String::from_utf8_lossy(&o.stdout);
    let first = text.lines().next()?;
    let fp = first.split_whitespace().nth(1).filter(|f| f.starts_with("SHA256:"))?;
    let kind = first.rsplit_once('(')?.1.trim_end_matches(')').trim().to_string();
    Some((fp.to_string(), kind))
}

/// Read the host's public keys without signing in (`ssh-keyscan`), with their fingerprints.
pub fn scan(git: &Git, host: &Host) -> Result<Vec<HostKey>, String> {
    let mut c = tool(git, "ssh-keyscan");
    c.args(["-T", SCAN_SECONDS]);
    if let Some(p) = host.port {
        c.arg("-p").arg(p.to_string());
    }
    c.arg(&host.name);
    let o = c.output().map_err(|e| format!("Shale could not start ssh-keyscan ({e}); is OpenSSH installed?"))?;
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    let mut keys = vec![];
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let kind_ok = line.split_whitespace().nth(1).is_some_and(|t| t.starts_with("ssh-") || t.starts_with("ecdsa-") || t.starts_with("sk-"));
        if line.split_whitespace().count() < 3 || !kind_ok {
            continue;
        }
        if let Some((fingerprint, kind)) = fingerprint(git, line) {
            keys.push(HostKey { line: line.to_string(), fingerprint, kind });
        }
    }
    if keys.is_empty() {
        return Err(format!("Shale could not read the SSH key of {}: the server did not answer. Check the address and your internet connection, then try again.", host.label()));
    }
    Ok(keys)
}

/// Remember these keys (the ones that were shown and confirmed): appended to `known_hosts`, a line
/// that is already there is not repeated. Nothing else in the file changes.
pub fn trust(known_hosts: &Path, keys: &[HostKey]) -> Result<(), String> {
    let existing = crate::fsutil::read_to_string(known_hosts).unwrap_or_default();
    let mut text = existing.clone();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    let mut added = false;
    for k in keys.iter().filter(|k| !existing.lines().any(|l| l.trim() == k.line)) {
        text.push_str(&k.line);
        text.push('\n');
        added = true;
    }
    if !added {
        return Ok(());
    }
    if let Some(dir) = known_hosts.parent() {
        #[cfg(unix)]
        let fresh = !dir.exists();
        std::fs::create_dir_all(dir).map_err(|e| format!("Shale could not make {}: {e}", dir.display()))?;
        #[cfg(unix)]
        if fresh {
            use std::os::unix::fs::PermissionsExt;
            // a folder Shale makes for this is private, as ssh makes ~/.ssh
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
    crate::fsutil::write_atomic_follow(known_hosts, text.as_bytes()).map_err(|e| format!("Shale could not write {}: {e}", known_hosts.display()))
}
