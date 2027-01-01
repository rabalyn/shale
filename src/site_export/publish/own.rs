//! A publish never goes to the repository of the notes (SITE-063): its force-push would replace their history.
//!
//! Two nets, both before anything is sent. The address: git is asked in the publish repository and in the vault where each one goes, so the
//! person's `insteadOf` and `pushInsteadOf` count as they do for the push. The content: a target whose branches or tags hold a commit of the
//! vault is the repository of the notes, or a copy of it, under whatever address.

use super::{message, plain, process, Failure};
use crate::busy::Cancel;
use crate::git::{self, transfer, Git};
use crate::sandbox::policies::git::{Remote, Server};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub(super) const SAME_ADDRESS: &str = "This is the address the vault syncs with. A publish replaces everything on its branch, so it needs a repository of its own.";
const HOLDS_HISTORY: &str = "The target holds commits of this vault's own history, so nothing was published. A publish replaces everything on its branch, so it needs a repository of its own.";
const CUT: &str = "git's answer about the commits of the vault was cut short";

/// Refuse the target of the publish repository `publish_dir` when it is where the vault syncs to, or holds commits of the vault. A vault
/// without a repository has nothing to lose; when git cannot be asked, nothing is published either.
pub(super) fn refuse_the_notes_repository(git: &Git, vault: &Path, publish_dir: &Path, cancel: &Cancel) -> Result<(), Failure> {
    if !git::is_repo(vault) {
        return Ok(());
    }
    let theirs = addresses(git, publish_dir)?;
    refuse_the_same_address(git, vault, publish_dir, &theirs)?;
    let held = named_by(git, publish_dir, &theirs, cancel)?;
    if held.is_empty() {
        return Ok(());
    }
    let unread = |e: String| Failure::Error(format!("Shale could not read the vault's copy of a commit that the target holds, so nothing was published: {e}"));
    let answer = objects_of_the_vault(git, vault, &held).map_err(unread)?;
    if holds_history(&answer, held.len()).map_err(unread)? {
        return Err(Failure::Error(HOLDS_HISTORY.into()));
    }
    Ok(())
}

/// Every address of the remote of `dir` as git uses it, to fetch from and to push to.
fn addresses(git: &Git, dir: &Path) -> Result<Vec<String>, String> {
    let mut all = transfer::addresses(git, dir, false)?;
    all.extend(transfer::addresses(git, dir, true)?);
    Ok(all)
}

fn refuse_the_same_address(git: &Git, vault: &Path, publish_dir: &Path, theirs: &[String]) -> Result<(), Failure> {
    let unknown = |e: String| Failure::Error(format!("Shale could not ask the vault's git repository where it syncs to, so nothing was published: {e}"));
    let names = git.ok(vault, &[OsStr::new("remote")]).map_err(unknown)?;
    if !names.text().lines().any(|name| name == git::REMOTE) {
        return Ok(());
    }
    let ours = addresses(git, vault).map_err(unknown)?;
    if theirs.iter().any(|t| ours.iter().any(|o| same_repository(t, publish_dir, o, vault))) {
        return Err(Failure::Error(SAME_ADDRESS.into()));
    }
    Ok(())
}

/// The object of every branch and tag (and of what an annotated tag points to) at every one of the addresses.
fn named_by(git: &Git, publish_dir: &Path, addresses: &[String], cancel: &Cancel) -> Result<BTreeSet<String>, Failure> {
    let mut ids = BTreeSet::new();
    for address in addresses.iter().collect::<BTreeSet<_>>() {
        let args = [OsStr::new("ls-remote"), OsStr::new("--heads"), OsStr::new("--tags"), OsStr::new(git::REMOTE)];
        let listing = process::remote_at(git, publish_dir, address, &args, cancel)?;
        ids.extend(listing.text().lines().filter_map(|l| l.split_whitespace().next()).map(str::to_string));
    }
    Ok(ids)
}

/// What one `git cat-file --batch` in the vault says about these objects. Nothing is fetched for an object that a partial clone lacks.
fn objects_of_the_vault(git: &Git, vault: &Path, ids: &BTreeSet<String>) -> Result<Vec<u8>, String> {
    let mut local = git.clone();
    local.env.push(("GIT_NO_LAZY_FETCH".into(), "1".into()));
    let mut command = local.command(vault, &[OsStr::new("cat-file"), OsStr::new("--batch")]);
    command.stdin(Stdio::piped());
    let mut child = crate::program::spawn(&mut command).map_err(|e| format!("git could not be started ({}): {e}", git.program.display()))?;
    let mut stdin = child.stdin.take().ok_or("git has no input")?;
    let input: String = ids.iter().map(|id| format!("{id}\n")).collect();
    // the writer runs beside the reader: a long list must not fill the pipe while git fills its own
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let out = child.wait_with_output().map_err(|e| format!("git did not end well ({e})"))?;
    let _ = writer.join();
    let stderr = String::from_utf8_lossy(&out.stderr);
    // a damaged object can be told as "missing" with an error beside it
    if !out.status.success() || stderr.lines().any(|l| l.starts_with("error:") || l.starts_with("fatal:")) {
        return Err(git::hide_passwords(stderr.trim()));
    }
    Ok(out.stdout)
}

/// Whether the answer of `cat-file --batch` for `asked` objects has a commit of the vault that is no publish. An answer for fewer is an error.
fn holds_history(answer: &[u8], asked: usize) -> Result<bool, String> {
    let mut rest = answer;
    for _ in 0..asked {
        let end = rest.iter().position(|b| *b == b'\n').ok_or(CUT)?;
        let head = String::from_utf8_lossy(&rest[..end]).into_owned();
        rest = &rest[end + 1..];
        match head.split_whitespace().collect::<Vec<_>>().as_slice() {
            [_, "missing"] => {}
            [_, kind, size] => {
                let size: usize = size.parse().map_err(|_| CUT)?;
                let body = rest.get(..size).ok_or(CUT)?;
                rest = rest.get(size + 1..).ok_or(CUT)?;
                if *kind == "commit" && !is_publish(body) {
                    return Ok(true);
                }
            }
            _ => return Err(format!("git answered “{head}”")),
        }
    }
    Ok(false)
}

/// A commit that a publish made: it has no parent and names its vault (SITE-068, SITE-073). No commit of a sync names one.
fn is_publish(commit: &[u8]) -> bool {
    let text = String::from_utf8_lossy(commit);
    let Some((headers, words)) = text.split_once("\n\n") else { return false };
    !headers.lines().any(|l| l.starts_with("parent ")) && message::parse(words).vault_id.is_some()
}

/// Where an address leads, as far as two addresses can be compared.
enum Place {
    Folder(String),
    Server { scheme: String, host: String, port: u16, path: String },
}

/// Whether the address `a`, used in the repository `a_dir`, and `b`, used in `b_dir`, are one repository: the same text, the same folder, or
/// the same host and path. The user name and the scheme do not make another one; another port of the same scheme does.
pub(super) fn same_repository(a: &str, a_dir: &Path, b: &str, b_dir: &Path) -> bool {
    if super::same_address(a, b) {
        return true;
    }
    match (place(a, a_dir), place(b, b_dir)) {
        (Some(Place::Folder(x)), Some(Place::Folder(y))) => x == y,
        (Some(Place::Server { scheme: s, host: h, port: n, path: p }), Some(Place::Server { scheme: t, host: i, port: m, path: q })) => h == i && p == q && (s != t || n == m),
        _ => false,
    }
}

fn place(url: &str, dir: &Path) -> Option<Place> {
    let url = url.trim();
    // git decodes `%20` and the like in a `file://` address
    let text = if url.to_ascii_lowercase().starts_with("file://") { crate::markdown::percent_decode(url) } else { url.to_string() };
    let port = match Remote::of_url(&text, dir) {
        Remote::Local(path) => return Some(Place::Folder(folder(&dir.join(path)))),
        Remote::Ssh(port) => port.unwrap_or(22),
        Remote::Web(port) => port,
        Remote::Unknown => return None,
    };
    let (scheme, rest, path) = match url.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), Some(rest), crate::markdown::percent_decode(rest.split_once('/').map_or("", |(_, p)| p))),
        None => ("ssh".to_string(), None, url.split_once(':')?.1.to_string()),
    };
    let scheme = if scheme == "git+ssh" || scheme == "ssh+git" { "ssh".to_string() } else { scheme };
    // the host of a `git://` address is read like that of a web address
    let host = match rest {
        Some(rest) if scheme == "git" => Server::of_url(&format!("http://{rest}"), dir)?.host,
        _ => Server::of_url(url, dir)?.host,
    };
    let path = path.split('/').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("/");
    Some(Place::Server { scheme, host: host.to_ascii_lowercase(), port, path: plain(path.strip_prefix("~/").unwrap_or(&path)) })
}

/// A folder as it is compared: links and `..` resolved, also when the address leaves out the `.git` of its name.
fn folder(path: &Path) -> String {
    let path: PathBuf = path.components().collect();
    let mut with_git = path.clone().into_os_string();
    with_git.push(".git");
    let with_git = PathBuf::from(with_git);
    let real = if !path.exists() && with_git.exists() { with_git } else { path };
    let text = crate::known_vaults::canonical(&real).to_string_lossy().into_owned();
    plain(&if cfg!(windows) { text.replace('\\', "/") } else { text })
}
