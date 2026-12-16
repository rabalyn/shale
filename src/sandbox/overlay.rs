//! Root-owned configuration files that a confined program owner-checks (SEC-060, SEC-B14). In the user namespace of
//! [`super::hide`] every file of the real root is owned by `nobody`, and `ssh` refuses a configuration file that it
//! *includes* unless root or the user owns it ("Bad owner or permissions"). So the files of the `Include` chain of the
//! system `ssh_config` are found here ([`ssh_includes`]) and a private, user-owned, read-only copy of each goes over its
//! original in the new namespace ([`overlays`]). The pure parts (the chain, the glob, the copies) take their folders as
//! arguments, so the tests build a tree of their own for `/etc/ssh`.
//!
//! Safety, in short: only a file that root owns (`Trust`), that nobody else may write, in folders of the same kind all the way up to `/`, is
//! copied, and only the files `ssh` would read from there (a chain of at most [`MAX_DEPTH`] levels, [`MAX_FILES`] files
//! of [`MAX_SIZE`] bytes); a file the user can write (the home, `~`, a link into a user's place) is left as it is and is
//! not followed. A copy is named by a hash of names and content, is compared with the real files on every reuse, and is
//! made again when it differs. A program that is not `ssh` never opens these files, so nothing here widens a policy.
//!
//! The chain itself ([`ssh_includes`]) is also what the policies of git over ssh read (SEC-101, `policies/etc.rs`), on macOS as well; the
//! copies are for the user namespace of Linux only.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The most levels of `Include` that are followed (`ssh` itself stops at 16).
pub const MAX_DEPTH: usize = 8;
/// The most files that are copied.
pub const MAX_FILES: usize = 64;
/// The largest file that is read or copied.
pub const MAX_SIZE: u64 = 64 * 1024;

/// One file bound over another: `copy` (private, read-only) goes over `target` in the new namespace.
#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overlay {
    pub copy: PathBuf,
    pub target: PathBuf,
}

/// Who must own the files and every folder above them, and where the check of folders may stop early (tests only).
#[derive(Clone, Debug)]
pub struct Trust {
    owner: u32,
    /// Folders that are one of these or above one are not checked: a test tree lies under `/tmp` or a home, which are not root's.
    /// A test root reached through a link has two forms, as written and canonical, and the ancestors of both are skipped (#1008).
    skip_above: Vec<PathBuf>,
}

impl Trust {
    /// Every folder up to `/` is checked, as `safe_path()` of OpenSSH does.
    pub fn new(owner: u32) -> Self {
        Self { owner, skip_above: Vec::new() }
    }

    /// A test tree: the folders of `root` and above are not looked at, the ones inside it are.
    #[cfg(test)]
    pub fn below(owner: u32, root: &Path) -> Self {
        let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        Self { owner, skip_above: vec![root.to_path_buf(), canonical] }
    }

    fn skipped(&self, folder: &Path) -> bool {
        self.skip_above.iter().any(|top| top.starts_with(folder) || std::fs::canonicalize(folder).is_ok_and(|f| top.starts_with(f)))
    }
}

/// Whether `path` is a file that the owner of `trust` owns, that is neither group- nor world-writable, and whose every folder
/// up to `/` is the same (like OpenSSH's `safe_path()`: a folder of root's under a folder the user can write could be
/// replaced), for the path as written and as the kernel resolves it: what a configuration file of the system looks like.
fn trusted(path: &Path, trust: &Trust) -> bool {
    let plain = |m: &std::fs::Metadata| m.uid() == trust.owner && m.mode() & 0o022 == 0;
    let one = |p: &Path| {
        let (Ok(file), Some(dir)) = (std::fs::metadata(p), p.parent()) else { return false };
        file.is_file() && file.len() <= MAX_SIZE && plain(&file) && dir.ancestors().all(|a| trust.skipped(a) || std::fs::metadata(a).is_ok_and(|d| d.is_dir() && plain(&d)))
    };
    one(path) && std::fs::canonicalize(path).is_ok_and(|real| one(&real))
}

/// The arguments of an `Include` line (`Include a b "c d"`), or none for another line.
fn include_args(line: &str) -> Vec<String> {
    let line = line.trim();
    let Some(head) = line.get(..7) else { return vec![] };
    let rest = &line[7..];
    if !head.eq_ignore_ascii_case("include") || !(rest.starts_with(|c: char| c.is_whitespace()) || rest.starts_with('=')) {
        return vec![];
    }
    let mut args = vec![];
    let mut current = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in rest.trim_start_matches(|c: char| c.is_whitespace() || c == '=').chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '#' if !quoted => break,
            c if c.is_whitespace() && !quoted => {
                if any {
                    args.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            c => {
                current.push(c);
                any = true;
            }
        }
    }
    if any {
        args.push(current);
    }
    args
}

/// `glob(3)` for one name: `*`, `?` and `[a-z]` / `[!a]`; a leading dot is matched only by a dot in the pattern.
fn wild(pattern: &str, name: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|i| go(rest, &t[i..])),
            Some(('?', rest)) => !t.is_empty() && go(rest, &t[1..]),
            Some(('[', rest)) => {
                let Some(end) = rest.iter().skip(1).position(|&c| c == ']').map(|i| i + 1) else { return t.first() == Some(&'[') && go(rest, &t[1..]) };
                let (set, after) = (&rest[..end], &rest[end + 1..]);
                let (negate, set) = match set.first() {
                    Some('!' | '^') => (true, &set[1..]),
                    _ => (false, set),
                };
                let Some(&c) = t.first() else { return false };
                let mut hit = false;
                let mut i = 0;
                while i < set.len() {
                    if i + 2 < set.len() && set[i + 1] == '-' {
                        hit |= set[i] <= c && c <= set[i + 2];
                        i += 3;
                    } else {
                        hit |= set[i] == c;
                        i += 1;
                    }
                }
                hit != negate && go(after, &t[1..])
            }
            Some((c, rest)) => t.first() == Some(c) && go(rest, &t[1..]),
        }
    }
    if name.starts_with('.') && !pattern.starts_with('.') {
        return false;
    }
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    go(&p, &t)
}

/// The files an absolute `pattern` names, sorted, at most [`MAX_FILES`] (a folder is read only for a name with a wildcard).
fn expand(pattern: &Path) -> Vec<PathBuf> {
    let mut found = vec![PathBuf::new()];
    for part in pattern.components() {
        let text = part.as_os_str().to_string_lossy();
        let mut next = vec![];
        for base in &found {
            if !text.contains(['*', '?', '[']) {
                next.push(base.join(part.as_os_str()));
                continue;
            }
            let Ok(entries) = std::fs::read_dir(base) else { continue };
            let mut names: Vec<OsString> = entries.filter_map(Result::ok).map(|e| e.file_name()).filter(|n| wild(&text, &n.to_string_lossy())).collect();
            names.sort();
            next.extend(names.into_iter().take(MAX_FILES).map(|n| base.join(n)));
        }
        next.truncate(MAX_FILES * 4);
        found = next;
    }
    found.sort();
    found.into_iter().filter(|p| p.is_file()).take(MAX_FILES).collect()
}

/// The files of the `Include` chain of `ssh_dir/ssh_config` that the owner of `trust` owns and nobody else may write, as the paths `ssh`
/// opens them (a relative path is read from `ssh_dir`, as `ssh` does for the system file), in the order met, without the main
/// file (`ssh` does not check its owner) and without duplicates. A pattern with `~`, `%` or `$` in it names a place of the user
/// and is not followed, nor is a file that fails [`trusted`] (its own includes are not read either).
pub fn ssh_includes(ssh_dir: &Path, trust: &Trust) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = vec![];
    let mut seen = BTreeSet::new();
    let main = ssh_dir.join("ssh_config");
    seen.insert(std::fs::canonicalize(&main).unwrap_or_else(|_| main.clone()));
    let mut level = vec![main];
    for _ in 0..MAX_DEPTH {
        let mut next = vec![];
        for file in &level {
            let Ok(meta) = std::fs::metadata(file) else { continue };
            if meta.len() > MAX_SIZE {
                continue;
            }
            let Ok(text) = crate::fsutil::read(file) else { continue };
            for line in String::from_utf8_lossy(&text).lines() {
                for pattern in include_args(line) {
                    if pattern.contains(['~', '%', '$']) {
                        continue;
                    }
                    let pattern = if Path::new(&pattern).is_absolute() { PathBuf::from(&pattern) } else { ssh_dir.join(&pattern) };
                    for path in expand(&pattern) {
                        if found.len() >= MAX_FILES || !trusted(&path, trust) {
                            continue;
                        }
                        let real = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                        if seen.insert(real) {
                            found.push(path.clone());
                            next.push(path);
                        }
                    }
                }
            }
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    found
}

/// The overlays for the system `ssh_config` of `ssh_dir`: `(copy, target)` for each file of [`ssh_includes`] that `readable`
/// allows (a file the policy does not let the program read needs nothing), with the copies in `copies` (see [`copy_files`]).
/// Empty when the main file is not readable either, or nothing is included.
#[cfg(any(target_os = "linux", test))]
pub fn overlays(ssh_dir: &Path, copies: &Path, trust: &Trust, readable: impl Fn(&Path) -> bool) -> Vec<Overlay> {
    if !readable(&ssh_dir.join("ssh_config")) {
        return vec![];
    }
    let targets: Vec<PathBuf> = ssh_includes(ssh_dir, trust).into_iter().filter(|t| readable(t)).collect();
    copy_files(&targets, copies, trust).unwrap_or_default()
}

/// The copy of `targets` in `copies`: a folder named by a hash of the names and the text, one file per target. The name is
/// not trusted: a copy that is there is compared with the real files and made again when it differs in a name or a byte
/// (a tampered copy cannot carry a `ProxyCommand` into the next run), and when a copy is written the older ones go.
/// A file that changed or went since [`ssh_includes`] looked fails the whole copy (no overlay at all, never half).
#[cfg(any(target_os = "linux", test))]
pub fn copy_files(targets: &[PathBuf], copies: &Path, trust: &Trust) -> Option<Vec<Overlay>> {
    if targets.is_empty() {
        return Some(vec![]);
    }
    let mut files: Vec<(PathBuf, String, Vec<u8>)> = vec![];
    for (i, target) in targets.iter().enumerate() {
        if !trusted(target, trust) {
            return None;
        }
        let text = crate::fsutil::read(target).ok().filter(|t| t.len() as u64 <= MAX_SIZE)?;
        let base: String = target.file_name()?.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
        files.push((target.clone(), format!("{i:03}-{base}"), text));
    }
    // `DefaultHasher` may give another value in another Rust version: that only makes the copy once more (a copy that is
    // reused is compared byte for byte below anyway), so the folder name is no more than a label.
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    files.hash(&mut hasher);
    let copy = copies.join(format!("{:016x}", hasher.finish()));
    let overlays = || files.iter().map(|(target, name, _)| Overlay { copy: copy.join(name), target: target.clone() }).collect::<Vec<_>>();
    let same = || {
        let mut have: Vec<(String, Vec<u8>)> = std::fs::read_dir(&copy).ok()?.filter_map(Result::ok).filter_map(|e| crate::fsutil::read(e.path()).ok().map(|t| (e.file_name().to_string_lossy().into_owned(), t))).collect();
        have.sort();
        let count = std::fs::read_dir(&copy).ok()?.count();
        let mut want: Vec<(String, Vec<u8>)> = files.iter().map(|(_, n, t)| (n.clone(), t.clone())).collect();
        want.sort();
        Some(have == want && count == want.len())
    };
    if copy.is_dir() && same() == Some(true) {
        return Some(overlays());
    }
    let part = copy.with_extension(format!("part{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
    let _ = std::fs::remove_dir_all(&part);
    crate::fsutil::create_private_dir_new(&part).ok()?;
    if !files.iter().all(|(_, name, text)| crate::fsutil::write_atomic_private(&part.join(name), text).is_ok()) {
        let _ = std::fs::remove_dir_all(&part);
        return None;
    }
    let _ = std::fs::remove_dir_all(&copy);
    if crate::fsutil::rename_noreplace(&part, &copy).is_err() {
        let _ = std::fs::remove_dir_all(&part);
        return None;
    }
    // the older copies
    for old in std::fs::read_dir(copies).ok()?.filter_map(Result::ok) {
        if old.path() != copy && !old.file_name().to_string_lossy().contains('.') {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    Some(overlays())
}

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;
