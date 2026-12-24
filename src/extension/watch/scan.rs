//! One look at the folder of an add-on with `[storage]` (EXT-493): what is there, and what of it can do harm. It only
//! looks: nothing is opened for writing, moved or removed, no link is followed, and a database is never opened as one.

use shale_source_protocol::v1::StorageFile;
use std::collections::{BTreeSet, HashMap};
use std::fs::Metadata;
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// The entries one look goes through at most; a folder with more is one that has gone wrong.
pub(super) const MAX_ENTRIES: usize = 10_000;

/// The files of editors, file managers and file systems: Shale's list, not the add-on's (EXT-493).
const TEMPORARY: [&str; 10] = ["*.tmp", "*~", ".*.sw?", ".#*", ".nfs*", ".fuse_hidden*", ".DS_Store", "Thumbs.db", "desktop.ini", ".directory"];

/// What SQLite keeps beside a database.
const COMPANIONS: [&str; 3] = ["-wal", "-shm", "-journal"];

const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";
/// A database shorter than its first page is still being made.
const SQLITE_SMALLEST: u64 = 512;

/// What one look found.
#[derive(Debug, Default)]
pub(super) struct Seen {
    /// The bytes of all files, temporary and unknown ones too.
    pub size: u64,
    /// The first thing that stops the add-on at once, in words that follow "because".
    pub harm: Option<String>,
    /// The files that nobody declared and that are no temporary files.
    pub unknown: BTreeSet<String>,
}

/// The files of one inode that are in the folder, and how many it has anywhere.
struct Named {
    here: u64,
    all: u64,
    name: String,
}

struct Look<'a> {
    files: &'a [StorageFile],
    /// The folder as the system names it: what a link has to stay in.
    root: PathBuf,
    seen: Seen,
    links: HashMap<(u64, u64), Named>,
    entries: usize,
}

/// Looks at `root`, whose declared files are `files`. A folder that is not there holds nothing.
pub(super) fn scan(root: &Path, files: &[StorageFile]) -> Seen {
    let mut look = Look { files, root: PathBuf::new(), seen: Seen::default(), links: HashMap::new(), entries: 0 };
    match std::fs::symlink_metadata(root) {
        Err(_) => return look.seen,
        Ok(m) if crate::fsutil::is_link(&m) || !m.is_dir() => {
            look.seen.harm = Some("its folder was replaced by a link or a file".into());
            return look.seen;
        }
        Ok(_) => {}
    }
    look.root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut folders = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, rel)) = folders.pop() {
        look.folder(&folder, &rel, &mut folders);
        if look.entries > MAX_ENTRIES {
            look.harm(format!("its folder holds more than {MAX_ENTRIES} files"));
            break;
        }
    }
    let outside: Vec<String> = look.links.values().filter(|n| n.all > n.here).map(|n| n.name.clone()).collect();
    if let Some(name) = outside.iter().min() {
        look.harm(format!("{name} has a second name outside its folder"));
    }
    look.seen
}

impl Look<'_> {
    fn harm(&mut self, why: String) {
        self.seen.harm.get_or_insert(why);
    }

    fn folder(&mut self, folder: &Path, rel: &str, folders: &mut Vec<(PathBuf, String)>) {
        let listed = match std::fs::read_dir(folder) {
            Ok(l) => l,
            // gone since it was seen
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => return self.harm(format!("{} cannot be looked into", if rel.is_empty() { "its folder" } else { rel })),
        };
        for entry in listed.flatten() {
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                return;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
            if crate::fsutil::is_link(&meta) {
                self.link(&path, &rel);
            } else if meta.is_dir() {
                folders.push((path, rel));
            } else if meta.is_file() {
                self.file(&path, rel, &name, &meta);
            } else if is_device(&meta) {
                self.harm(format!("{rel} is a device or a pipe"));
            }
        }
    }

    /// A link is never followed; only one that leads to something that is there, outside the folder, is harm.
    fn link(&mut self, path: &Path, rel: &str) {
        if path.canonicalize().is_ok_and(|to| !to.starts_with(&self.root)) {
            self.harm(format!("{rel} is a link that leads out of its folder"));
        }
    }

    fn file(&mut self, path: &Path, rel: String, name: &str, meta: &Metadata) {
        self.seen.size = self.seen.size.saturating_add(meta.len());
        if let Some((key, all)) = links_of(meta) {
            let named = self.links.entry(key).or_insert_with(|| Named { here: 0, all, name: rel.clone() });
            named.here += 1;
        }
        if is_executable(meta) {
            return self.harm(format!("{rel} is executable"));
        }
        let declared = self.files.iter().find(|f| matches_path(&f.glob, &rel));
        if let Some(f) = declared {
            if f.kind.as_deref() == Some("sqlite") && meta.len() >= SQLITE_SMALLEST && is_sqlite(path) == Some(false) {
                self.harm(format!("{rel} should be a database and is none"));
            }
        } else if !self.is_companion(&rel) && !TEMPORARY.iter().any(|t| matches_name(t, name)) {
            self.seen.unknown.insert(rel);
        }
    }

    fn is_companion(&self, rel: &str) -> bool {
        COMPANIONS.iter().filter_map(|c| rel.strip_suffix(c)).any(|db| self.files.iter().any(|f| f.kind.as_deref() == Some("sqlite") && matches_path(&f.glob, db)))
    }
}

/// Whether the file begins as a database does; none while it cannot be read (it may be gone).
fn is_sqlite(path: &Path) -> Option<bool> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    // the name may have become a link or a pipe since it was looked at
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let mut head = [0u8; SQLITE_HEADER.len()];
    options.open(path).ok()?.read_exact(&mut head).ok()?;
    Some(&head == SQLITE_HEADER)
}

#[cfg(unix)]
fn is_device(meta: &Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt as _;
    // a socket holds no data and cannot be run: earlier versions left one here
    let t = meta.file_type();
    t.is_block_device() || t.is_char_device() || t.is_fifo()
}

#[cfg(not(unix))]
fn is_device(_: &Metadata) -> bool {
    false
}

#[cfg(unix)]
fn is_executable(meta: &Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &Metadata) -> bool {
    false
}

#[cfg(unix)]
fn links_of(meta: &Metadata) -> Option<((u64, u64), u64)> {
    use std::os::unix::fs::MetadataExt as _;
    (meta.nlink() > 1).then(|| ((meta.dev(), meta.ino()), meta.nlink()))
}

#[cfg(not(unix))]
fn links_of(_: &Metadata) -> Option<((u64, u64), u64)> {
    None
}

/// `rel`, with `/`, is what `glob` names: as many parts, each matching its own.
fn matches_path(glob: &str, rel: &str) -> bool {
    glob.split('/').count() == rel.split('/').count() && glob.split('/').zip(rel.split('/')).all(|(g, n)| matches_name(g, n))
}

/// `*` is any run of characters, `?` one.
fn matches_name(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < n.len() {
        if i < p.len() && p[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            i += 1;
            j += 1;
        } else if let Some((at, from)) = star {
            star = Some((at, from + 1));
            i = at + 1;
            j = from + 1;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}
