//! The mode `files` of a run (EXT-133): `shale export <alias> <out>` is a run in which the helper writes what it would send into its output folder
//! and the host copies that folder to the folder the person named, reading no network. The helper never sees `<out>`; the host never overwrites a
//! file there, and a link in the output folder is not followed (the helper is hostile input, EXT-136).

use crate::git::TreeGuard;
use crate::vault::ExportPlace;
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// How much output of a run is exported (EXT-530).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Files and folders together.
    pub entries: usize,
    /// The bytes of all files together.
    pub bytes: u64,
    /// Folders inside one another.
    pub depth: usize,
}

/// The limits of every export (EXT-530).
pub const LIMITS: Limits = Limits { entries: 100_000, bytes: 20 * 1024 * 1024 * 1024, depth: 32 };

/// What the first look at the output found: paths relative to it, a folder before what is in it.
#[derive(Default)]
struct Found {
    folders: Vec<PathBuf>,
    files: Vec<PathBuf>,
}

/// Copy the folders and plain files of `from` below `to` (made when it is not there), never over a file that is there. How many files were copied.
/// What goes into the vault at `vault` is written under `tree`, the guard of its files (SYNC-160); without it nothing is made there.
/// The whole output is looked at first: what is over `limits`, a link, a special file or an entry that cannot be read is refused before anything
/// is made (EXT-530).
pub fn copy_output(tree: Option<&TreeGuard>, vault: &Path, from: &Path, to: &Path, limits: Limits) -> Result<usize, String> {
    ExportPlace::of(vault, to, tree).map_err(|e| e.to_string())?;
    let found = look(from, limits)?;
    copy(tree, vault, from, to, &found, limits.bytes)
}

fn unreadable(e: io::Error) -> String {
    format!("the output of the add-on could not be read ({e}): nothing was copied")
}

/// Every folder and file of `from`, or why the output is not exported.
fn look(from: &Path, limits: Limits) -> Result<Found, String> {
    let (mut found, mut bytes) = (Found::default(), 0u64);
    let mut open = vec![(PathBuf::new(), 0usize)];
    while let Some((dir, depth)) = open.pop() {
        for entry in std::fs::read_dir(from.join(&dir)).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let rel = dir.join(entry.file_name());
            if found.folders.len() + found.files.len() >= limits.entries {
                return Err(format!("the output of the add-on has more than {} files and folders: nothing was copied", limits.entries));
            }
            let kind = entry.file_type().map_err(unreadable)?;
            if kind.is_symlink() {
                return Err(format!("{} is a link: the output of the add-on is not copied", shown(&entry.file_name())));
            }
            if kind.is_dir() {
                if depth >= limits.depth {
                    return Err(format!("the output of the add-on has more than {} folders inside one another: nothing was copied", limits.depth));
                }
                open.push((rel.clone(), depth + 1));
                found.folders.push(rel);
            } else if kind.is_file() {
                bytes = bytes.saturating_add(entry.metadata().map_err(unreadable)?.len());
                if bytes > limits.bytes {
                    return Err(over_bytes(limits.bytes));
                }
                found.files.push(rel);
            } else {
                return Err(format!("{} is not a file or a folder: the output of the add-on is not copied", shown(&entry.file_name())));
            }
        }
    }
    Ok(found)
}

fn shown(name: &OsString) -> String {
    crate::sandbox::notice::shown(name)
}

fn over_bytes(limit: u64) -> String {
    format!("the output of the add-on is larger than {limit} bytes: it is not exported")
}

/// A file that is read up to the bytes that are left: one that has grown since the look ends the export.
struct Within<'a> {
    file: std::fs::File,
    left: &'a mut u64,
}

impl Read for Within<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        *self.left = self.left.checked_sub(n as u64).ok_or_else(|| io::Error::other("the output grew over its limit while it was copied"))?;
        Ok(n)
    }
}

/// Make the folders and copy the files that the look found, and nothing else.
fn copy(tree: Option<&TreeGuard>, vault: &Path, from: &Path, to: &Path, found: &Found, mut left: u64) -> Result<usize, String> {
    let folder = |dir: &Path| {
        ExportPlace::of(vault, dir, tree).map_err(|e| e.to_string())?;
        crate::fsutil::make_dirs_for(vault, dir).map_err(|e| format!("{} could not be made ({e})", dir.display()))
    };
    folder(to)?;
    for rel in &found.folders {
        folder(&to.join(rel))?;
    }
    for rel in &found.files {
        let dest = to.join(rel);
        ExportPlace::of(vault, &dest, tree).map_err(|e| e.to_string())?;
        let file = crate::fsutil::open_read(from.join(rel)).map_err(|e| format!("{} could not be written ({e})", dest.display()))?;
        crate::fsutil::copy_new_plain_from(&mut Within { file, left: &mut left }, &dest).map_err(|e| format!("{} could not be written ({e}): nothing is written over a file that is there", dest.display()))?;
    }
    Ok(found.files.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SYNC-160, SYNC-149
    #[test]
    fn sync_160_the_output_of_a_sink_is_not_copied_into_the_vault_without_its_lock() {
        let (vault, out) = (test_dir::TestDir::new("sink-export-vault"), test_dir::TestDir::new("sink-export-out"));
        std::fs::write(out.join("page.txt"), "x").unwrap();
        let to = vault.join("Exported");
        assert!(copy_output(None, &vault, &out, &to, LIMITS).is_err());
        assert!(!to.exists(), "nothing was made");
        let held = crate::git::TreeLock::for_vault(&vault).try_hold().unwrap();
        assert_eq!(copy_output(Some(&held), &vault, &out, &to, LIMITS), Ok(1));
        // outside every vault no lock is needed
        let elsewhere = test_dir::TestDir::new("sink-export-elsewhere");
        assert_eq!(copy_output(None, &vault, &out, &elsewhere.join("new"), LIMITS), Ok(1));
    }

    // spec: EXT-484
    #[cfg(unix)]
    #[test]
    fn ext_484_a_file_the_helper_marked_executable_is_exported_as_a_plain_file() {
        use std::os::unix::fs::PermissionsExt;
        let (vault, out) = (test_dir::TestDir::new("sink-export-mode-vault"), test_dir::TestDir::new("sink-export-mode-out"));
        std::fs::write(out.join("run.sh"), "x").unwrap();
        std::fs::set_permissions(out.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let elsewhere = test_dir::TestDir::new("sink-export-mode-to");
        assert_eq!(copy_output(None, &vault, &out, &elsewhere.join("new"), LIMITS), Ok(1));
        assert_eq!(std::fs::metadata(elsewhere.join("new").join("run.sh")).unwrap().permissions().mode() & 0o111, 0);
    }

    /// An output with one file in each of `depth` folders inside one another, `file{n}` holding `n` bytes: 2 * depth entries, 1+..+depth bytes.
    /// The path is short, so that a socket fits in it on every system.
    fn nested(tag: &str, depth: usize) -> test_dir::TestDir {
        let out = test_dir::TestDir::for_sockets(tag);
        let mut dir = out.to_path_buf();
        for n in 1..=depth {
            dir = dir.join("d");
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join(format!("file{n}")), vec![b'x'; n]).unwrap();
        }
        out
    }

    /// The export of `from` into a folder that is not there; a refused one leaves it so.
    fn export(from: &std::path::Path, limits: Limits) -> Result<usize, String> {
        let (vault, to) = (test_dir::TestDir::new("sink-limit-vault"), test_dir::TestDir::new("sink-limit-to"));
        let target = to.join("new");
        let result = copy_output(None, &vault, from, &target, limits);
        assert_eq!(target.exists(), result.is_ok(), "{result:?}");
        result
    }

    // spec: EXT-530
    #[test]
    fn ext_530_an_output_at_each_limit_is_exported_and_one_over_it_writes_nothing() {
        let out = nested("sink-limit-out", 3);
        let exact = Limits { entries: 6, bytes: 6, depth: 3 };
        assert_eq!(export(&out, exact), Ok(3));
        for (limits, word) in [(Limits { entries: 5, ..exact }, "more than 5 files and folders"), (Limits { bytes: 5, ..exact }, "larger than 5 bytes"), (Limits { depth: 2, ..exact }, "more than 2 folders")] {
            let why = export(&out, limits).expect_err(word);
            assert!(why.contains(word), "{why}");
        }
        // empty folders are exported too
        std::fs::create_dir(out.join("empty")).unwrap();
        let (vault, to) = (test_dir::TestDir::new("sink-limit-empty-vault"), test_dir::TestDir::new("sink-limit-empty-to"));
        assert_eq!(copy_output(None, &vault, &out, &to.join("new"), LIMITS), Ok(3));
        assert!(to.join("new").join("empty").is_dir());
    }

    // spec: EXT-530, EXT-136
    #[cfg(unix)]
    #[test]
    fn ext_530_a_link_or_a_special_file_deep_in_the_output_writes_nothing() {
        for name in ["link", "socket"] {
            let out = nested(&format!("sink-limit-{name}"), 3);
            let odd = out.join("d").join("d").join("d").join(name);
            let _socket = if name == "link" {
                std::os::unix::fs::symlink(out.join("d"), &odd).unwrap();
                None
            } else {
                Some(std::os::unix::net::UnixListener::bind(&odd).unwrap())
            };
            let why = export(&out, LIMITS).expect_err(name);
            assert!(why.starts_with(name), "{why}");
        }
    }

    // spec: EXT-530, SYNC-160
    #[test]
    fn ext_530_a_refused_export_into_the_vault_makes_nothing_there() {
        let (vault, out) = (test_dir::TestDir::new("sink-limit-in-vault"), nested("sink-limit-in-out", 2));
        let held = crate::git::TreeLock::for_vault(&vault).try_hold().unwrap();
        let to = vault.join("Exported");
        assert!(copy_output(Some(&held), &vault, &out, &to, Limits { depth: 1, ..LIMITS }).is_err());
        assert!(!to.exists());
    }

    // spec: EXT-530
    #[test]
    fn ext_530_a_file_that_grew_after_the_look_is_not_copied_over_the_limit() {
        let out = nested("sink-limit-grown", 1);
        let (vault, to) = (test_dir::TestDir::new("sink-limit-grown-vault"), test_dir::TestDir::new("sink-limit-grown-to"));
        let found = look(&out, LIMITS).unwrap();
        std::fs::write(out.join("d").join("file1"), "grown").unwrap();
        assert!(copy(None, &vault, &out, &to, &found, 1).unwrap_err().contains("grew over its limit"));
        assert!(!to.join("d").join("file1").exists(), "no part of the file is left");
        assert_eq!(std::fs::read_dir(to.join("d")).unwrap().count(), 0, "nor a temporary file");
    }
}
