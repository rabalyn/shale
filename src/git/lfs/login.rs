//! The login of an LFS server over https, from git's own `credential fill`, `approve` and `reject` (SEC-105): the person's
//! helpers and Shale's askpass, pinned as for every git call. The password is never an argument and never logged.

use super::*;
use crate::secret::Secret;
use std::io::Write;
use zeroize::Zeroizing;

/// A login that git gave.
pub(super) struct Login {
    pub username: String,
    pub password: Secret,
    /// what `fill` printed, for `approve` and `reject`
    said: Zeroizing<Vec<u8>>,
}

/// The login for the server of `url`, `user` when the address names one.
pub(super) fn fill(git: &Git, vault: &Path, url: &str, user: Option<&str>) -> Result<Login, String> {
    let origin = crate::http_curl::Origin::parse(url)?;
    let path = url.split_once("://").and_then(|(_, rest)| rest.split_once('/')).map_or("", |(_, path)| path);
    let mut input = format!("protocol={}\nhost={}\n", origin.scheme, origin.label());
    for (key, value) in [("path", Some(path).filter(|p| !p.is_empty())), ("username", user)] {
        if let Some(value) = value {
            if value.chars().any(char::is_control) {
                return Err("the address of the LFS server has control characters".to_string());
            }
            input.push_str(&format!("{key}={value}\n"));
        }
    }
    input.push('\n');
    let none = || format!("the Git LFS server {} asks for a login and none is stored for it (sign in to the remote with git once, or enter the token in the sync settings)", origin.label());
    let said = credential(git, vault, "fill", input.as_bytes()).map_err(|_| none())?;
    let field = |key: &str| said.split(|b| *b == b'\n').find_map(|line| line.strip_prefix(key.as_bytes())?.strip_prefix(b"=")).and_then(|v| std::str::from_utf8(v).ok());
    match (field("username"), field("password")) {
        (Some(username), Some(password)) if !password.is_empty() => Ok(Login { username: username.to_string(), password: Secret::new(password), said: said.clone() }),
        _ => Err(none()),
    }
}

/// The server took the login: the person's helpers may keep it.
pub(super) fn approve(git: &Git, vault: &Path, login: &Login) {
    told(git, vault, "approve", login);
}

/// The server refused the login: the person's helpers forget it.
pub(super) fn reject(git: &Git, vault: &Path, login: &Login) {
    told(git, vault, "reject", login);
}

fn told(git: &Git, vault: &Path, verb: &str, login: &Login) {
    let mut input = login.said.clone();
    input.push(b'\n');
    if let Err(e) = credential(git, vault, verb, &input) {
        tracing::warn!("git credential {verb} failed: {e}");
    }
}

fn credential(git: &Git, vault: &Path, verb: &str, input: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    let (mut command, refused) = git.prepare(vault, args!["credential", verb]);
    if let Some(why) = refused {
        return Err(why);
    }
    command.stdin(Stdio::piped()).stderr(Stdio::null());
    let mut child = crate::program::spawn(&mut command).map_err(|e| format!("git could not be started ({e})"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // a git that ended before it read says why by its exit code
        let _ = stdin.write_all(input);
    }
    let out = child.wait_with_output().map_err(|e| format!("git did not end well ({e})"))?;
    let said = Zeroizing::new(out.stdout);
    if out.status.success() {
        Ok(said)
    } else {
        Err(format!("git credential {verb} failed"))
    }
}
