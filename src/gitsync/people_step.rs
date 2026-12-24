//! The git side of the merge of person and group notes (SYNC-130, SYNC-137, #1443): which notes it is for, and what a clean merge of git has to have written again.

use super::conflict_file::Wanted;
use super::cycle::Report;
use super::people_merge::{self, Differ, Outcome};
use crate::git::{names, Git};
use crate::people::waiting::store::{self, Kind, Record};
use crate::vault_state::{VaultData, VaultSettings};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Short way to build argument lists.
macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

/// What the sync puts at one path, and what it tells about it.
pub(super) struct Change {
    pub path: PathBuf,
    pub wanted: Wanted,
    /// The keys to tell the person about (SYNC-133).
    pub differ: Vec<String>,
    /// Our values of those keys, to be kept as waiting files before the path is written (PPL-062); `wanted.ours_copy` is then none.
    pub waiting: Vec<Record>,
    /// Our side, to be kept as a conflict copy when the waiting files cannot be written.
    pub fallback: Option<Vec<u8>>,
}

impl Change {
    pub(super) fn tell(&self, report: &mut Report) {
        let list = if self.waiting.is_empty() { &mut report.differing } else { &mut report.waiting };
        if !self.differ.is_empty() && !list.iter().any(|(p, _)| *p == self.path) {
            list.push((self.path.clone(), self.differ.clone()));
        }
    }
}

/// What the merge of a sync needs to know about people.
pub(super) struct People {
    books: Vec<String>,
    /// The common versions of the two sides.
    bases: Vec<String>,
}

impl People {
    /// The address books as this device's last commit has them (the file in the folder may hold the other side's by now), else as the file says; settings that cannot
    /// be read name no book, so nothing is merged by property.
    pub(super) fn read(git: &Git, vault: &Path) -> Result<People, String> {
        let file = VaultData::settings_path(vault);
        let rel = file.strip_prefix(vault).map_err(|_| "the settings file is not in the vault")?;
        let committed = git.run(vault, args!["cat-file", "blob", names::rev_path("HEAD", rel)])?;
        let bytes = if committed.ok { Some(committed.stdout) } else { crate::fsutil::read(&file).ok() };
        let settings = match bytes {
            Some(b) => serde_json::from_slice::<VaultSettings>(&b).ok(),
            None => Some(VaultSettings::default()),
        };
        let bases = git.run(vault, args!["merge-base", "--all", "HEAD", "MERGE_HEAD"])?;
        let bases = if bases.ok { bases.text().split_whitespace().map(String::from).collect() } else { vec![] };
        Ok(People { books: settings.map(|s| s.book_folders()).unwrap_or_default(), bases })
    }

    fn in_book(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) && crate::people::books::in_books(path, &self.books)
    }

    /// One common version: git's stage 1 is then the real base and no merge of its own (SYNC-129, SYNC-130).
    pub(super) fn one_base(&self) -> bool {
        self.bases.len() == 1
    }

    /// Is a conflict at `path` one to merge by property? Not with more than one common version: git's stage is then a merge of its own.
    pub(super) fn merges(&self, path: &Path) -> bool {
        self.one_base() && self.in_book(path)
    }

    /// The waiting files for the values of ours that the merged note `bytes` at `path` does not hold (PPL-062); none when not every difference
    /// is one value, then the copy keeps them.
    pub(super) fn waiting(&self, path: &Path, bytes: &[u8], values: Option<Vec<Differ>>, device: &str) -> Vec<Record> {
        let Some(values) = values else { return vec![] };
        let identities = crate::vault::decode_note(bytes.to_vec()).map(|(text, _)| store::identities(&text)).unwrap_or_default();
        let day = crate::today::today_string();
        let source: String = device.chars().filter(|c| !c.is_control()).take(100).collect();
        values.into_iter().map(|d| Record { note: path.to_path_buf(), identities: identities.clone(), field: d.key, source: source.clone(), day: day.clone(), kind: Kind::Field { value: d.ours, against: d.theirs } }).collect()
    }

    /// The address book of the waiting file or note `path`.
    pub(super) fn book_of(&self, path: &Path) -> Option<PathBuf> {
        store::book_of(path, &self.books)
    }

    /// Whether `path` is a waiting file of an address book.
    pub(super) fn is_waiting_file(&self, path: &Path) -> bool {
        self.book_of(path).is_some_and(|book| path.parent() == Some(&book.join(store::DIR)))
    }

    /// The notes that git merged cleanly and that hold something else than the merge of their properties (SYNC-137): only notes both sides changed, and of those only
    /// the ones whose properties both changed (when one side left them alone, git's text is the other side's).
    pub(super) fn clean_merge(&self, git: &Git, vault: &Path, device: &str) -> Result<Vec<Change>, String> {
        if self.books.is_empty() {
            return Ok(vec![]);
        }
        let changed = |from: &str, to: &str| -> Result<BTreeSet<PathBuf>, String> {
            let o = git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", from, to])?;
            Ok(names::paths(&o.stdout)?.into_iter().filter(|p| self.in_book(p)).collect())
        };
        let blob = |rev: &str, path: &Path| -> Result<Option<Vec<u8>>, String> {
            let o = git.run(vault, args!["cat-file", "blob", names::rev_path(rev, path)])?;
            Ok(o.ok.then_some(o.stdout))
        };
        let mut out: Vec<Change> = vec![];
        for base in &self.bases {
            let ours = changed(base, "HEAD")?;
            let theirs = changed(base, "MERGE_HEAD")?;
            for path in ours.intersection(&theirs) {
                if out.iter().any(|c| c.path == *path) {
                    continue;
                }
                // (an empty revision is the index)
                let (Some(b), Some(o), Some(t), Some(written)) = (blob(base, path)?, blob("HEAD", path)?, blob("MERGE_HEAD", path)?, blob("", path)?) else { continue };
                let (bytes, keep_ours, differ, waiting) = if self.bases.len() > 1 {
                    if !matches!(people_merge::merge(&b, &o, &t), Outcome::Merged { .. } | Outcome::Refused { .. }) || people_merge::reads_clearly(&written) {
                        continue;
                    }
                    (t.clone(), true, vec![], vec![])
                } else {
                    if !(people_merge::properties_changed(&b, &o) && people_merge::properties_changed(&b, &t)) {
                        continue;
                    }
                    match people_merge::merge(&b, &o, &t) {
                        Outcome::Other => continue,
                        Outcome::Merged { bytes, differ, .. } if differ.is_empty() && bytes == written => continue,
                        Outcome::Merged { bytes, differ, values } => {
                            let keep = !differ.is_empty();
                            let waiting = self.waiting(path, &bytes, values, device);
                            (bytes, keep, differ, waiting)
                        }
                        Outcome::Refused { differ } => (t.clone(), true, differ, vec![]),
                    }
                };
                let fallback = (keep_ours && o != bytes).then(|| o.clone());
                let ours_copy = fallback.clone().filter(|_| waiting.is_empty());
                out.push(Change { path: path.clone(), wanted: Wanted { bytes: Some(bytes), ours_copy }, differ, waiting, fallback });
            }
        }
        Ok(out)
    }
}
