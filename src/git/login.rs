//! The login of a server over http, from git's own `credential fill`, `approve` and `reject` (SEC-105, SEC-122): the person's
//! helpers and Shale's askpass, pinned as for every git call. The password is never an argument and never logged. A login that Shale's askpass gave a
//! part of goes back to no helper: the person's helpers are told only of a login that came from them.

mod store;

use super::{credentials, Git};
use crate::secret::Secret;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use zeroize::Zeroizing;

/// A login that git gave.
pub(crate) struct Login {
    pub username: String,
    pub password: Secret,
    /// what `fill` printed, for `approve` and `reject`
    said: Zeroizing<Vec<u8>>,
    /// Shale's askpass gave a part of it, so no helper of the person hears of it again
    own: bool,
}

/// The login for the server of `url`, `user` or else the user that the address names; `Ok(None)` when there is none, an error when it
/// could not be worked out.
pub(super) fn fill(git: &Git, vault: &Path, url: &str, user: Option<&str>) -> Result<Option<Login>, String> {
    let input = question(url, user)?;
    let Some((said, own)) = credential(git, vault, "fill", input.as_bytes())? else { return Ok(None) };
    Ok(match (field(&said, "username"), field(&said, "password")) {
        (Some(username), Some(password)) if !password.is_empty() => Some(Login { username: username.to_string(), password: Secret::new(password), said: said.clone(), own }),
        _ => None,
    })
}

/// What `fill` is asked with for the server of `url`: its parts as git itself takes them out of an address, decoded.
fn question(url: &str, user: Option<&str>) -> Result<String, String> {
    let (address, named) = credentials::without_user(url);
    let origin = crate::http_curl::Origin::parse(&address)?;
    let path = address.split_once("://").and_then(|(_, rest)| rest.split_once('/')).map_or_else(String::new, |(_, path)| crate::media::percent_decode(path.trim_end_matches('/')));
    let mut input = format!("protocol={}\nhost={}\n", origin.scheme, origin.label());
    for (key, value) in [("path", Some(path.as_str()).filter(|p| !p.is_empty())), ("username", user.or(named.as_deref()))] {
        if let Some(value) = value {
            if value.chars().any(char::is_control) {
                return Err("the address of the server has control characters".to_string());
            }
            input.push_str(&format!("{key}={value}\n"));
        }
    }
    input.push('\n');
    Ok(input)
}

/// The value of `key` in what `fill` printed.
fn field<'a>(said: &'a [u8], key: &str) -> Option<&'a str> {
    said.split(|b| *b == b'\n').find_map(|line| line.strip_prefix(key.as_bytes())?.strip_prefix(b"=")).and_then(|v| std::str::from_utf8(v).ok())
}

/// The server took the login: the helpers that gave it may keep it.
pub(super) fn approve(git: &Git, vault: &Path, login: &Login) {
    if !login.own {
        told(git, vault, "approve", login);
    }
}

/// The server refused the login: the helpers that gave it forget it, and what git's `store` helper cannot do in the sandbox Shale does itself. A
/// sentence for the person when the login stays, or may stay, in a file of that helper.
pub(super) fn reject(git: &Git, vault: &Path, login: &Login) -> Option<String> {
    if login.own {
        return None;
    }
    told(git, vault, "reject", login);
    store::forget(&|name| git.env_value(name), login)
}

fn told(git: &Git, vault: &Path, verb: &str, login: &Login) {
    let mut input = login.said.clone();
    input.push(b'\n');
    match credential(git, vault, verb, &input) {
        Ok(Some(_)) => {}
        Ok(None) => tracing::warn!("git credential {verb} failed"),
        Err(e) => tracing::warn!("git credential {verb} failed: {e}"),
    }
}

/// What git printed, and whether Shale's askpass gave git something in it.
type Said = (Zeroizing<Vec<u8>>, bool);

/// What a `git credential` call printed, and whether Shale's askpass gave git something in it. `Ok(None)`: git ran and ended without
/// success, as `fill` does when there is no login anywhere.
fn credential(git: &Git, vault: &Path, verb: &str, input: &[u8]) -> Result<Option<Said>, String> {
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
    Ok(out.status.success().then(|| (said, command.answered())))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SEC-122
    #[test]
    fn sec_122_an_address_that_names_the_user_is_asked_about_as_git_takes_it_apart() {
        assert_eq!(question("http://ada@127.0.0.1:13000/shale/x.git", None).unwrap(), "protocol=http\nhost=127.0.0.1:13000\npath=shale/x.git\nusername=ada\n\n");
        assert_eq!(question("https://ada%40example.org@git.test/a%20b.git/", None).unwrap(), "protocol=https\nhost=git.test\npath=a b.git\nusername=ada@example.org\n\n");
        // a password in an address is never passed on, and a user that the caller names counts
        assert_eq!(question("https://ada:secret@git.test", None).unwrap(), "protocol=https\nhost=git.test\nusername=ada\n\n");
        assert_eq!(question("https://git.test", Some("bob")).unwrap(), "protocol=https\nhost=git.test\nusername=bob\n\n");
        let refused = question("https://ada%0a@git.test", None).unwrap_err();
        assert!(refused.contains("control characters"), "{refused}");
    }
}
