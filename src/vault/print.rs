//! What of a vault the index of its notes is made from, as one number, so that a list made from an index can be told to be still good without opening the vault again (SYNC-244).
//! It covers the name of every folder, link and file that a scan sees, and the stamp of every note. The content of a file that is no note is no part of it: no list of names or of
//! linked files reads it.

use super::*;

impl FileStamp {
    /// Changed at `since` or later, or at a time that is not known: a write soon after may leave the same stamp, so the stamp alone does not vouch for the content.
    pub(crate) fn changed_since(&self, since: SystemTime) -> bool {
        #[cfg(unix)]
        if std::time::UNIX_EPOCH + Duration::new(u64::try_from(self.ctime.0).unwrap_or(0), u32::try_from(self.ctime.1).unwrap_or(0)) >= since {
            return true;
        }
        self.modified.is_none_or(|m| m >= since)
    }
}

/// One entry of the print: what it is, where, and for a note its stamp.
type Entry<'a> = (u8, &'a Path, Option<FileStamp>);

fn digest(mut entries: Vec<Entry>) -> Vec<u8> {
    entries.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    entries.iter().fold(Vec::new(), |mut acc, (what, path, stamp)| {
        acc.extend_from_slice(format!("{what}{path:?}{stamp:?}").as_bytes());
        crate::digest::sha256(&acc)
    })
}

fn entries<'a>(folders: &'a [PathBuf], links: &'a [LinkEntry], files: &'a [FileEntry], stamp: impl Fn(&Path) -> Option<FileStamp>) -> Option<Vec<Entry<'a>>> {
    let mut out: Vec<Entry> = folders.iter().map(|f| (0, f.as_path(), None)).chain(links.iter().map(|l| (1, l.rel.as_path(), None))).collect();
    for f in files {
        let stamp = if f.kind == FileKind::Note { Some(stamp(&f.rel)?) } else { None };
        out.push((2, f.rel.as_path(), stamp));
    }
    Some(out)
}

impl Vault {
    /// The print of what this index was made from, by the stamps its notes were read with. None when a note has no stamp.
    pub(crate) fn print_of_index(&self) -> Option<Vec<u8>> {
        entries(&self.folders, &self.links, &self.files, |rel| self.notes.get(rel).and_then(|n| n.mtime)).map(digest)
    }
}

/// The print of the vault as it is on disk now: a walk and a look at every note's metadata; no file is read. None when a note cannot be looked at.
pub(crate) fn print_of_disk(root: &Path) -> Option<Vec<u8>> {
    let (mut files, mut folders, mut links) = (Vec::new(), Vec::new(), Vec::new());
    walk(root, Path::new(""), &mut files, &mut folders, &mut links);
    entries(&folders, &links, &files, |rel| FileStamp::of(&root.join(rel))).map(digest)
}
