//! Which sandbox a git run of Shale gets (SEC-060, SEC-B13): the arguments say whether it is a local operation or one
//! that talks to a remote, and where; [`crate::sandbox::policies::git`] makes the policy from that.

use super::Git;
use crate::sandbox::policies::git::{self as rules, GitRun, Remote};
use crate::sandbox::Policy;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// What the arguments of a git call say: the folders it names and its words (the command and what it works on, without
/// options and without the values of `-c`).
#[derive(Debug, Default, PartialEq, Eq)]
struct Words {
    git_dir: Option<PathBuf>,
    work_tree: Option<PathBuf>,
    words: Vec<String>,
}

fn parse(args: &[&OsStr]) -> Words {
    let mut out = Words::default();
    let mut skip = false;
    for a in args {
        let text = a.to_string_lossy();
        if skip {
            skip = false;
        } else if *a == "-c" {
            skip = true;
        } else if let Some(d) = text.strip_prefix("--git-dir=") {
            out.git_dir = Some(PathBuf::from(d));
        } else if let Some(d) = text.strip_prefix("--work-tree=") {
            out.work_tree = Some(PathBuf::from(d));
        } else if !text.starts_with('-') {
            out.words.push(text.into_owned());
        }
    }
    out
}

/// Does this call talk to a remote: `fetch`, `push`, `pull`, `ls-remote`, `clone`, `remote update`, and `git lfs` `fetch`,
/// `pull` and `push` (a sync turns the LFS smudge filter off with `--skip-smudge`, so no other call downloads)?
fn talks_to_a_remote(words: &[String]) -> bool {
    let at = |i: usize| words.get(i).map(String::as_str);
    match at(0) {
        Some("fetch" | "push" | "pull" | "ls-remote" | "clone") => true,
        Some("lfs") => matches!(at(1), Some("fetch" | "pull" | "push")),
        Some("remote") => at(1) == Some("update"),
        _ => false,
    }
}

/// `url` and `pushurl` of every remote in the text of a git config file, as `(name, key, value)`.
fn remote_urls(config: &str) -> Vec<(String, String, String)> {
    let mut out = vec![];
    let mut name: Option<String> = None;
    for line in config.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[') {
            name = section.strip_prefix("remote \"").and_then(|s| s.split_once('"')).map(|(n, _)| n.to_string());
        } else if let (Some(n), Some((key, value))) = (&name, line.split_once('=')) {
            let key = key.trim().to_ascii_lowercase();
            if key == "url" || key == "pushurl" {
                out.push((n.clone(), key, value.trim().trim_matches('"').to_string()));
            }
        }
    }
    out
}

/// Does `text` look like the address of a repository and not a remote's name or a refspec?
fn looks_like_an_address(text: &str) -> bool {
    text.contains("://") || super::is_folder_path(text) || text.find(':').is_some_and(|c| c > 0 && text.find('/').is_none_or(|s| s > c) && !text.starts_with("refs"))
}

/// The address of the remote the operation of `words` goes to, from the repository's `config`; `None` when it is not known (a name that
/// no remote has: git fails, and Shale does not guess).
fn remote_url(words: &[String], config: &str) -> Option<String> {
    let first_word = words.first().map(String::as_str);
    let sub = if matches!(first_word, Some("lfs" | "remote")) { 2 } else { 1 };
    let first = words.get(sub).map(String::as_str);
    if first_word == Some("clone") {
        return first.map(str::to_string);
    }
    let urls = remote_urls(config);
    let pushes = first_word == Some("push") || (first_word == Some("lfs") && words.get(1).is_some_and(|w| w == "push"));
    let of = |name: &str| {
        let pick = |key: &str| urls.iter().find(|(n, k, _)| n == name && k == key).map(|(_, _, v)| v.clone());
        if pushes {
            pick("pushurl").or_else(|| pick("url"))
        } else {
            pick("url")
        }
    };
    match first {
        Some(f) if urls.iter().any(|(n, _, _)| n == f) => of(f),
        Some(f) if looks_like_an_address(f) => Some(f.to_string()),
        Some(_) => None,
        None => of(super::REMOTE),
    }
}

/// Where the remote operation of `words` goes, from the repository's `config`.
fn target(words: &[String], config: &str, dir: &Path) -> Remote {
    remote_url(words, config).map_or(Remote::Unknown, |u| Remote::of_url(&u, dir))
}

/// The private temporary folder of git runs (`TMPDIR`): the folder of the data of Shale when there is no better.
pub(super) fn temp_dir() -> &'static Path {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| crate::fsutil::private_temp_root("shale-git").unwrap_or_else(|_| super::no_hooks_dir().to_path_buf()))
}

/// What a git call is allowed to do (SEC-060, SEC-071): its sandbox, and for a remote operation the server it connects to.
pub(super) struct Plan {
    pub policy: Policy,
    /// the server of a remote operation over the network: the grant of its connection broker; `None` for a local operation and for
    /// a remote whose address is not understood (a policy with a network and no server is not started where there is a broker)
    pub server: Option<rules::Server>,
}

/// The plan of `git -C dir args…` that `git` starts: its sandbox (SEC-060) and the server it connects to.
pub(super) fn plan(git: &Git, dir: &Path, args: &[&OsStr]) -> Plan {
    lookup_plan(git, dir, args, |name| std::env::var_os(name))
}

/// The policy of a call with the environment of the process given: the run's own `TMPDIR` is the private folder that `finish_command`
/// sets (or what `git.env` says), never the `TMPDIR` of the process, which can be a folder with other things in it (`/tmp`).
#[cfg(test)]
fn lookup_policy(git: &Git, dir: &Path, args: &[&OsStr], process_env: impl Fn(&str) -> Option<OsString>) -> Policy {
    lookup_plan(git, dir, args, process_env).policy
}

fn lookup_plan(git: &Git, dir: &Path, args: &[&OsStr], process_env: impl Fn(&str) -> Option<OsString>) -> Plan {
    let lookup = |name: &str| -> Option<OsString> { git.env.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.clone()).or_else(|| if name == "TMPDIR" { None } else { process_env(name) }) };
    let w = parse(args);
    let absolute = |p: &PathBuf| if p.is_absolute() { p.clone() } else { dir.join(p) };
    let named: Vec<PathBuf> = [&w.git_dir, &w.work_tree].into_iter().flatten().map(absolute).collect();
    let run = GitRun { program: &git.program, dir, git_dirs: &named, temp: temp_dir(), env: &lookup };
    if w.words.first().is_some_and(|f| f == "credential") {
        // `git credential` asks the person's helpers and Shale's askpass: the files and sockets of a remote call, and no network
        let mut policy = rules::remote(&run, &Remote::Web(443));
        policy.network = false;
        policy.ports.clear();
        // no name lookup either: its sockets would let a helper send names out
        let lookup = crate::sandbox::curl::resolver_sockets();
        policy.unix_sockets.retain(|socket| !lookup.contains(socket));
        return Plan { policy, server: None };
    }
    if !talks_to_a_remote(&w.words) {
        return Plan { policy: rules::local(&run), server: None };
    }
    let git_dir = w.git_dir.as_ref().map_or_else(|| dir.join(".git"), absolute);
    let config = crate::fsutil::read_to_string(git_dir.join("config")).unwrap_or_default();
    let server = remote_url(&w.words, &config).and_then(|u| rules::Server::of_url(&u, dir));
    let mut policy = rules::remote(&run, &target(&w.words, &config, dir));
    if w.words.first().is_some_and(|f| f == "lfs") {
        // git-lfs gets no network at all (SEC-105): it moves files itself only for a folder remote
        policy.network = false;
        policy.ports.clear();
        policy.unix_sockets.clear();
        return Plan { policy, server: None };
    }
    Plan { policy, server }
}

/// The folders of a transfer (SEC-121).
pub(super) struct Place<'a> {
    /// the vault: a remote in a folder may not be inside it
    pub vault: &'a Path,
    /// Shale's repository of this run
    pub repo: &'a Path,
    pub temp: &'a Path,
    /// the object folder of the vault's repository
    pub objects: &'a Path,
}

/// The plan of the git of a transfer to `address` (SEC-121). `git` has the environment of the run, `tls` are the certificate files it names,
/// `askpass` is the socket where it may ask for a login.
pub(super) fn transfer_plan(git: &Git, place: &Place, address: &str, tls: &[PathBuf], askpass: Option<PathBuf>) -> Plan {
    let vault = [place.vault.to_path_buf()];
    let lookup = |name: &str| git.env_value(name);
    let run = GitRun { program: &git.program, dir: place.repo, git_dirs: &vault, temp: place.temp, env: &lookup };
    Plan { policy: rules::transfer(&run, &Remote::of_url(address, place.vault), place.objects, tls, askpass), server: rules::Server::of_url(address, place.vault) }
}

#[cfg(test)]
#[path = "confine_tests.rs"]
mod tests;
