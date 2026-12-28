//! Which LFS server a repository's files go to, found as git-lfs finds it (SEC-105).

use super::*;
use crate::secret::Secret;

/// Where the LFS files of a repository are.
pub(super) enum Server {
    /// a folder or a `file://` address: git-lfs moves the files itself, with no network
    Folder,
    Http(Web),
    Ssh(SshRemote),
}

/// An LFS server reached over http.
pub(super) struct Web {
    /// the address the batch API is below, without a trailing slash and without a login
    pub base: String,
    /// the login of the address itself, when it names one
    pub user: Option<String>,
    pub password: Option<Secret>,
}

/// A remote over ssh: the server is asked for the address of its LFS server.
pub(super) struct SshRemote {
    pub url: String,
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    /// the repository on the server, as `git-lfs-authenticate` takes it
    pub path: String,
    /// the address used when the server does not know `git-lfs-authenticate`
    pub fallback: String,
}

/// The server of the vault's LFS files: the address set for LFS (the person's and the repository's configuration, then
/// `.lfsconfig`, which [`check_config`] keeps to the remote's host), else the one of the remote.
pub(super) fn find(git: &Git, vault: &Path, upload: bool) -> Result<Server, String> {
    let (url, derived) = address(git, vault, upload)?;
    classify(&url, derived)
}

/// The address [`find`] classifies; `true`: it is the remote's.
pub(super) fn address(git: &Git, vault: &Path, upload: bool) -> Result<(String, bool), String> {
    let keys = [upload.then_some("lfs.pushurl"), Some("lfs.url"), upload.then_some("remote.origin.lfspushurl"), Some("remote.origin.lfsurl")];
    match keys.into_iter().flatten().find_map(|key| setting(git, vault, key)) {
        Some(url) => Ok((url, false)),
        None => {
            let out = if upload { git.ok(vault, args!["remote", "get-url", "--push", REMOTE]) } else { git.ok(vault, args!["remote", "get-url", REMOTE]) }?;
            Ok((out.text(), true))
        }
    }
}

fn setting(git: &Git, vault: &Path, key: &str) -> Option<String> {
    let found = |args: &[&OsStr]| git.run(vault, args).ok().filter(|o| o.ok).map(|o| o.text()).filter(|v| !v.is_empty());
    found(args!["config", "--get", key]).or_else(|| found(args!["config", "-f", ".lfsconfig", "--get", key]))
}

/// What the address `url` is; `derived`: it is the remote's address, so the LFS server's path below it is added.
pub(super) fn classify(url: &str, derived: bool) -> Result<Server, String> {
    let url = url.trim();
    if url.to_ascii_lowercase().starts_with("file://") || is_folder_path(url) {
        return Ok(Server::Folder);
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        return match scheme.to_ascii_lowercase().as_str() {
            scheme @ ("http" | "https") => Ok(Server::Http(web(scheme, rest, derived))),
            "git" => Ok(Server::Http(web("https", rest, derived))),
            "ssh" | "git+ssh" | "ssh+git" => {
                let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
                let (user, host_port) = authority.rsplit_once('@').map_or((None, authority), |(u, h)| (Some(u), h));
                let (host, port) = match host_port.rsplit_once(':') {
                    Some((h, p)) if !p.ends_with(']') => (h, Some(p.parse::<u16>().map_err(|_| format!("bad port in the address of the remote: {p}"))?)),
                    _ => (host_port, None),
                };
                ssh_remote(url, user, host, port, path)
            }
            other => Err(format!("Shale cannot move Git LFS files over {other}:// addresses")),
        };
    }
    // `user@host:path`: a colon before any slash is the scp form of ssh
    let colon = url.find("]:").map(|at| at + 1).or_else(|| url.find(':'));
    match colon {
        Some(colon) if colon > 0 && url.find('/').is_none_or(|slash| slash > colon) => {
            let (authority, path) = (&url[..colon], &url[colon + 1..]);
            let (user, host) = authority.rsplit_once('@').map_or((None, authority), |(u, h)| (Some(u), h));
            ssh_remote(url, user, host, None, path)
        }
        _ => Ok(Server::Folder),
    }
}

fn web(scheme: &str, rest: &str, derived: bool) -> Web {
    let (authority, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let (login, host_port) = authority.rsplit_once('@').map_or((None, authority), |(l, h)| (Some(l), h));
    let (user, password) = match login.map(|l| l.split_once(':').map_or((l, None), |(u, p)| (u, Some(p)))) {
        Some((u, p)) => (Some(crate::markdown::percent_decode(u)).filter(|u| !u.is_empty()), p.map(|p| Secret::new(&crate::markdown::percent_decode(p)))),
        None => (None, None),
    };
    let address = format!("{scheme}://{host_port}");
    let base = if derived { below(&address, tail) } else { format!("{address}{}", tail.trim_end_matches('/')) };
    Web { base, user, password }
}

/// The LFS server of the repository at `path` of `address`, as git-lfs names it: `<path>.git/info/lfs`.
fn below(address: &str, path: &str) -> String {
    let path = path.trim_end_matches('/');
    if path.is_empty() {
        format!("{address}/info/lfs")
    } else if path.ends_with(".git") {
        format!("{address}{path}/info/lfs")
    } else {
        format!("{address}{path}.git/info/lfs")
    }
}

/// An ssh remote, refused when a part of it could be taken for an option of ssh or for more than a word by the server's shell.
fn ssh_remote(url: &str, user: Option<&str>, host: &str, port: Option<u16>, path: &str) -> Result<Server, String> {
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    let plain = |text: &str| !text.is_empty() && !text.starts_with('-') && !text.chars().any(|c| c.is_whitespace() || c.is_control() || ";&|<>()$`\"'*?[]{}!#\\".contains(c));
    if !plain(bare) || user.is_some_and(|u| !plain(u)) || !plain(path) {
        return Err(format!("the address of the remote has a part that Shale does not give to ssh, so its Git LFS files were not moved: {}", hide_passwords(url)));
    }
    let https_host = if bare.contains(':') { format!("[{bare}]") } else { bare.to_string() };
    let fallback = below(&format!("https://{https_host}"), &format!("/{}", path.trim_start_matches('/')));
    Ok(Server::Ssh(SshRemote { url: url.to_string(), user: user.map(str::to_string), host: bare.to_string(), port, path: path.to_string(), fallback }))
}

/// A repository or person setting that would send this server's files through a program of its own: Shale's transfer runs
/// none, so it says so before anything is sent.
pub(super) fn no_agent(git: &Git, vault: &Path, base: &str) -> Result<(), String> {
    let found = |args: &[&OsStr]| git.run(vault, args).ok().filter(|o| o.ok).map(|o| o.text()).filter(|v| !v.is_empty() && v != "lfs-standalone-file");
    let agent = found(args!["config", "--get-urlmatch", "lfs.standalonetransferagent", base]).or_else(|| found(args!["config", "-f", ".lfsconfig", "--get-urlmatch", "lfs.standalonetransferagent", base]));
    match agent {
        Some(name) => Err(format!("the setting lfs.standalonetransferagent names the transfer agent “{}” for this repository. Shale's Git LFS transfer runs no custom agent, so no file was sent or fetched", super::batch::words(&name))),
        None => Ok(()),
    }
}
