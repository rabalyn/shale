//! The device details in a vault: the only adapter of `device_details` to the files, through the vault's safe writes (DATA-004, DATA-022),
//! under the lock on the vault's files (SYNC-160), with no write or read through a link (SEC-047).

use crate::device_details::store::{Disk, Entry, File, Wrote};
use crate::fsutil;
use crate::git::TreeGuard;
use crate::vault::{self, BytesWrite};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[cfg(test)]
#[path = "device_details_vault_tests.rs"]
mod tests;

/// The `.shale/devices/` and `.shale/device-fields.toml` of one vault. Without the held lock it only reads.
pub struct VaultDisk<'a> {
    root: &'a Path,
    tree: Option<&'a TreeGuard>,
}

/// The folder of `file`, vault relative.
fn folder(file: &File) -> PathBuf {
    match file {
        File::Device(_) | File::Copy(..) => Path::new(".shale").join("devices"),
        File::Fields | File::FieldsCopy(_) => PathBuf::from(".shale"),
    }
}

/// The vault relative path of `file`. A name that is not one of such a file is refused.
fn rel(file: &File) -> io::Result<PathBuf> {
    let name = file.name();
    let known = match file {
        File::Device(_) | File::Copy(..) => File::of_device_name(&name),
        File::Fields | File::FieldsCopy(_) => File::of_state_name(&name),
    };
    if known.as_ref() != Some(file) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file of the device details"));
    }
    Ok(folder(file).join(name))
}

fn wrote(result: BytesWrite) -> Wrote {
    match result {
        BytesWrite::Written => Wrote::Done,
        // a third version that came out of the exchange is a conflict copy by now: the next listing shows it as a second version
        BytesWrite::Changed { .. } => Wrote::Changed,
    }
}

impl<'a> VaultDisk<'a> {
    pub fn new(root: &'a Path, tree: &'a TreeGuard) -> Self {
        VaultDisk { root, tree: Some(tree) }
    }

    pub fn read_only(root: &'a Path) -> Self {
        VaultDisk { root, tree: None }
    }

    fn held(&self) -> io::Result<&'a TreeGuard> {
        let tree = self.tree.ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "the files of the vault are not held for writing"))?;
        tree.covers(self.root)?;
        Ok(tree)
    }

    /// The entries of the folder `dir` of the vault that `kind` knows.
    fn list_folder(&self, dir: &Path, kind: fn(&str) -> Option<File>, out: &mut Vec<Entry>) -> io::Result<()> {
        let path = self.root.join(dir);
        fsutil::ensure_no_links(self.root, &path)?;
        let entries = match std::fs::read_dir(&path) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        for entry in entries {
            let entry = entry?;
            let Some(file) = entry.file_name().to_str().and_then(kind) else { continue };
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
            out.push(Entry { file, len: meta.len(), modified: meta.modified().ok(), plain: meta.is_file() && !fsutil::is_link(&meta) });
        }
        Ok(())
    }
}

impl Disk for VaultDisk<'_> {
    fn list(&self) -> io::Result<Vec<Entry>> {
        let mut out = Vec::new();
        self.list_folder(&folder(&File::Fields), File::of_state_name, &mut out)?;
        self.list_folder(&Path::new(".shale").join("devices"), File::of_device_name, &mut out)?;
        Ok(out)
    }

    fn read(&self, file: &File, max: u64) -> io::Result<Option<Vec<u8>>> {
        let path = self.root.join(rel(file)?);
        fsutil::ensure_no_links(self.root, &path)?;
        let dir = self.root.join(folder(file));
        let opened = match fsutil::open_in_folder_no_follow(&dir, &file.name()) {
            Ok(opened) => opened,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if !opened.metadata()?.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not a file"));
        }
        let mut bytes = Vec::new();
        opened.take(max + 1).read_to_end(&mut bytes)?;
        Ok(Some(bytes))
    }

    fn create(&mut self, file: &File, new: &[u8]) -> io::Result<Wrote> {
        let tree = self.held()?;
        let rel = rel(file)?;
        let dir = self.root.join(folder(file));
        vault::write_path(self.root, &dir)?;
        fsutil::make_dirs_in(self.root, &dir)?;
        fsutil::ensure_no_links(self.root, &self.root.join(&rel))?;
        vault::write_file_bytes(tree, self.root, &rel, None, new).map(wrote)
    }

    fn replace(&mut self, file: &File, read: &[u8], new: &[u8]) -> io::Result<Wrote> {
        let tree = self.held()?;
        let rel = rel(file)?;
        fsutil::ensure_no_links(self.root, &self.root.join(&rel))?;
        vault::replace_file_bytes(tree, self.root, &rel, read, new).map(wrote)
    }

    fn keep(&mut self, file: &File, bytes: &[u8]) -> io::Result<()> {
        self.held()?;
        rel(file)?;
        let day = Path::new(vault::TRASH_DIR).join(crate::today::today_string());
        let dir = self.root.join(day).join(folder(file));
        fsutil::make_dirs_in(self.root, &dir)?;
        let name = file.name();
        let stem = name.strip_suffix(".toml").unwrap_or(&name);
        for n in 1..=1000 {
            let numbered = if n == 1 { name.clone() } else { format!("{stem} ({n}).toml") };
            match fsutil::create_new(&dir.join(numbered), bytes) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                done => return done,
            }
        }
        Err(io::Error::other("there are too many files with that name in today's trash"))
    }

    fn trash(&mut self, file: &File, read: &[u8]) -> io::Result<Wrote> {
        let tree = self.held()?;
        let rel = rel(file)?;
        let Some(now) = self.read(file, read.len() as u64)? else { return Err(io::ErrorKind::NotFound.into()) };
        if now != read {
            return Ok(Wrote::Changed);
        }
        // the folder the file moves into has no link in it either
        let day = Path::new(vault::TRASH_DIR).join(crate::today::today_string());
        fsutil::ensure_no_links(self.root, &self.root.join(day).join(folder(file)))?;
        vault::move_to_trash(tree, self.root, &rel)?;
        Ok(Wrote::Done)
    }
}
