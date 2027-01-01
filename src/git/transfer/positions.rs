//! The branch positions of a transfer (SYNC-251): read as data from the files that the run left, compared, and written as the commands of
//! one `git update-ref`. The run had the network, so a name it left counts only when git allows it, and only the tracking positions of
//! the vault's remote move.

use super::REMOTE;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

/// The positions of a repository: ref name to object id.
pub(super) type Refs = BTreeMap<String, String>;

/// Where a tracking position can be. Never a branch of the vault, whatever a refspec says.
const TRACKED: [&str; 2] = ["refs/remotes/", "refs/tags/"];

/// The most that is read of `packed-refs` or `shallow`, and of one position.
const MAX_LIST: u64 = 256 << 20;
const MAX_ONE: u64 = 4 << 10;

pub(super) fn is_object_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The rules of `git check-ref-format` for a full name.
fn is_name(name: &str) -> bool {
    let plain = |c: char| c >= ' ' && c != '\x7f' && !" ~^:?*[\\".contains(c);
    let part = |p: &str| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock");
    name.starts_with("refs/") && !name.ends_with('.') && !name.contains("..") && !name.contains("@{") && name.chars().all(plain) && name.split('/').all(part)
}

/// A file that the run left in the folder `dir`: a link is not followed, and a pipe or a file that is too big is an error. `None`: it is not there.
pub(super) fn read_left(dir: &Path, name: &str, max: u64) -> Result<Option<Vec<u8>>, String> {
    let unreadable = |e: std::io::Error| format!("what the transfer left could not be read ({e})");
    let file = match crate::fsutil::open_in_folder_no_follow(dir, name) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(unreadable(e)),
    };
    let about = file.metadata().map_err(unreadable)?;
    if !about.is_file() || about.len() > max {
        return Err(format!("what the transfer left could not be read ({name} is no file, or too big)"));
    }
    let mut out = Vec::new();
    file.take(max).read_to_end(&mut out).map_err(unreadable)?;
    Ok(Some(out))
}

/// The boundary of the history in the repository `repo`, one id each.
pub(super) fn boundary(text: &[u8]) -> BTreeSet<&[u8]> {
    text.split(|b| *b == b'\n').filter(|l| !l.is_empty()).collect()
}

/// `shallow` of the transfer repository.
pub(super) fn read_shallow(repo: &Path) -> Result<Vec<u8>, String> {
    Ok(read_left(repo, "shallow", MAX_LIST)?.unwrap_or_default())
}

/// The positions in the files of the transfer repository: `packed-refs`, and above it the loose ones. One name that git does not allow
/// refuses them all; a position that points to another one (`origin/HEAD`) is none of its own.
pub(super) fn read(repo: &Path) -> Result<Refs, String> {
    let mut out = Refs::new();
    let mut add = |name: String, id: &str| {
        if !is_name(&name) {
            let shown: String = name.chars().take(100).collect();
            return Err(format!("the transfer left a branch with a name that git does not allow ({shown:?}), so nothing of it was taken over"));
        }
        out.insert(name, id.to_string());
        Ok(())
    };
    let packed = read_left(repo, "packed-refs", MAX_LIST)?.ok_or("the list of branches of the transfer is gone")?;
    let packed = String::from_utf8(packed).map_err(|_| "the list of branches of the transfer is not text")?;
    // `#` is the header, `^` where the tag of the line before points to
    for line in packed.lines().filter(|l| !l.starts_with(['#', '^'])) {
        let (id, name) = line.split_once(' ').filter(|(id, _)| is_object_id(id)).ok_or("the list of branches of the transfer cannot be read")?;
        add(name.to_string(), id)?;
    }
    let unreadable = |e: std::io::Error| format!("the positions of the transfer could not be read ({e})");
    let mut open = vec![(repo.join("refs"), "refs".to_string())];
    while let Some((dir, name)) = open.pop() {
        for entry in std::fs::read_dir(&dir).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let part = entry.file_name().into_string().map_err(|_| "the transfer left a branch whose name is not text, so nothing of it was taken over")?;
            if entry.file_type().map_err(unreadable)?.is_dir() {
                open.push((entry.path(), format!("{name}/{part}")));
                continue;
            }
            let text = read_left(&dir, &part, MAX_ONE)?.unwrap_or_default();
            let text = String::from_utf8_lossy(&text);
            if text.starts_with("ref: ") {
                continue;
            }
            let id = Some(text.trim()).filter(|id| is_object_id(id)).ok_or("a branch of the transfer cannot be read, so nothing of it was taken over")?;
            add(format!("{name}/{part}"), id)?;
        }
    }
    Ok(out)
}

/// The refspecs of the vault's remote: where a branch of the server is recorded.
pub(super) struct Tracking(Vec<(String, String)>);

impl Tracking {
    /// From the vault's settings; without one, where git records them by itself.
    pub fn of(settings: &[(String, String)]) -> Tracking {
        let key = format!("remote.{REMOTE}.fetch");
        let pair = |spec: &str| spec.trim_start_matches('+').split_once(':').map(|(from, to)| (from.to_string(), to.to_string()));
        let mut specs: Vec<_> = settings.iter().filter(|(k, v)| *k == key && !v.starts_with('^')).filter_map(|(_, v)| pair(v)).collect();
        if specs.is_empty() {
            specs.push(("refs/heads/*".to_string(), format!("refs/remotes/{REMOTE}/*")));
        }
        Tracking(specs)
    }

    /// Whether a fetch may move `name`.
    pub fn takes(&self, name: &str) -> bool {
        TRACKED.iter().any(|t| name.starts_with(t)) && self.0.iter().any(|(_, to)| matched(to, name).is_some())
    }

    /// Whether a push to `branch` of the server may move `name`.
    pub fn records(&self, branch: &str, name: &str) -> bool {
        self.takes(name) && self.0.iter().any(|(from, to)| matched(from, branch).is_some_and(|part| to.replacen('*', part, 1) == name))
    }
}

/// What stands for the `*` of `pattern` in `name`; empty for a pattern without one that is `name`.
fn matched<'a>(pattern: &str, name: &'a str) -> Option<&'a str> {
    match pattern.split_once('*') {
        Some((before, after)) => name.strip_prefix(before)?.strip_suffix(after),
        None => (pattern == name).then_some(""),
    }
}

/// A position that a run moved: `old` and `new` are `None` for one that was not there or is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Change {
    pub name: String,
    pub old: Option<String>,
    pub new: Option<String>,
}

/// How many positions a message names.
const NAMED: usize = 3;

/// The new positions in words, for the message of a fault: `origin/main at 1f2e…`. The ids are whole, so that they can be looked up.
pub(super) fn offered(moved: &[Change]) -> String {
    let all: Vec<String> = moved.iter().filter_map(|m| m.new.as_ref().map(|id| format!("{} at {id}", m.name.strip_prefix("refs/remotes/").unwrap_or(&m.name)))).collect();
    let more = all.len().saturating_sub(NAMED);
    let named = all[..all.len() - more].join(", ");
    if more > 0 {
        format!("{named} and {more} more")
    } else {
        named
    }
}

/// What differs between two sets of positions, of the ones that `may` move.
pub(super) fn changes(before: &Refs, after: &Refs, may: impl Fn(&str) -> bool) -> Vec<Change> {
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).filter(|n| may(n)).collect();
    names.into_iter().filter(|n| before.get(*n) != after.get(*n)).map(|n| Change { name: n.clone(), old: before.get(n).cloned(), new: after.get(n).cloned() }).collect()
}

/// The commands of `git update-ref -z --stdin` for `moved`, each with the value the position had. The removed names come first and on
/// their own, as git does it: `a` may go where `a/b` was. The fields end with a NUL, which no name can hold.
pub(super) fn commands(moved: &[Change]) -> [String; 2] {
    let gone = moved.iter().filter(|m| m.new.is_none()).filter_map(|m| Some(format!("option no-deref\0delete {}\0{}\0", m.name, m.old.as_ref()?)));
    let set = moved.iter().filter_map(|m| {
        let new = m.new.as_ref()?;
        Some(match &m.old {
            Some(old) => format!("option no-deref\0update {}\0{new}\0{old}\0", m.name),
            None => format!("option no-deref\0create {}\0{new}\0", m.name),
        })
    });
    [gone.collect(), set.collect()]
}

#[cfg(test)]
#[path = "positions_tests.rs"]
mod tests;
