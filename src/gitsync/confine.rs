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

/// Where the remote operation of `words` goes, from the repository's `config`.
fn target(words: &[String], config: &str, dir: &Path) -> Remote {
    let first_word = words.first().map(String::as_str);
    let sub = if matches!(first_word, Some("lfs" | "remote")) { 2 } else { 1 };
    let first = words.get(sub).map(String::as_str);
    if first_word == Some("clone") {
        return first.map_or(Remote::Unknown, |u| Remote::of_url(u, dir));
    }
    let urls = remote_urls(config);
    let pushes = first_word == Some("push") || (first_word == Some("lfs") && words.get(1).is_some_and(|w| w == "push"));
    let of = |name: &str| {
        let pick = |key: &str| urls.iter().find(|(n, k, _)| n == name && k == key).map(|(_, _, v)| v.as_str());
        let url = if pushes { pick("pushurl").or_else(|| pick("url")) } else { pick("url") };
        url.map(|u| Remote::of_url(u, dir))
    };
    match first {
        Some(f) if urls.iter().any(|(n, _, _)| n == f) => of(f).unwrap_or(Remote::Unknown),
        Some(f) if looks_like_an_address(f) => Remote::of_url(f, dir),
        // a name that no remote has: git fails, and Shale does not guess
        Some(_) => Remote::Unknown,
        None => of(super::REMOTE).unwrap_or(Remote::Unknown),
    }
}

/// The private temporary folder of git runs (`TMPDIR`): the folder of the data of Shale when there is no better.
pub(super) fn temp_dir() -> &'static Path {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| crate::fsutil::private_temp_root("shale-git").unwrap_or_else(|_| super::no_hooks_dir().to_path_buf()))
}

/// The policy of `git -C dir args…` that `git` starts.
pub(super) fn policy(git: &Git, dir: &Path, args: &[&OsStr]) -> Policy {
    lookup_policy(git, dir, args, |name| std::env::var_os(name))
}

/// [`policy`] with the environment of the process given: the run's own `TMPDIR` is the private folder that `finish_command`
/// sets (or what `git.env` says), never the `TMPDIR` of the process, which can be a folder with other things in it (`/tmp`).
fn lookup_policy(git: &Git, dir: &Path, args: &[&OsStr], process_env: impl Fn(&str) -> Option<OsString>) -> Policy {
    let lookup = |name: &str| -> Option<OsString> { git.env.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.clone()).or_else(|| if name == "TMPDIR" { None } else { process_env(name) }) };
    let w = parse(args);
    let absolute = |p: &PathBuf| if p.is_absolute() { p.clone() } else { dir.join(p) };
    let named: Vec<PathBuf> = [&w.git_dir, &w.work_tree].into_iter().flatten().map(absolute).collect();
    let run = GitRun { program: &git.program, dir, git_dirs: &named, temp: temp_dir(), env: &lookup };
    if !talks_to_a_remote(&w.words) {
        return rules::local(&run);
    }
    let git_dir = w.git_dir.as_ref().map_or_else(|| dir.join(".git"), absolute);
    let config = crate::fsutil::read_to_string(git_dir.join("config")).unwrap_or_default();
    rules::remote(&run, &target(&w.words, &config, dir))
}

#[cfg(test)]
#[path = "confine_tests.rs"]
mod tests;
