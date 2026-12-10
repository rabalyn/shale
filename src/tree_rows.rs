//! The rows of the file list (PERF-011): every row the open folders show, top to bottom, in the
//! order of the sort setting, made once per state of the file list and not for every frame. The
//! state is the vault (`uid`, `rescan_epoch`, `generation`), the sort setting and the open
//! folders. The list draws only the rows in view (`panels.rs`), so a frame costs the rows in view,
//! not the notes of the vault.

use crate::config::FileSort;
use crate::push_status::Marks;
use crate::vault::{FileEntry, FileKind, LinkEntry, Vault};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One row of the file list.
pub struct Row {
    pub rel: PathBuf,
    /// what the row shows: the folder's name, or the file's display name
    pub name: String,
    pub depth: usize,
    /// `None` for a folder
    pub kind: Option<FileKind>,
    /// the tag at the right end of a file row ("canvas", "drawing", an extension, "conflict")
    pub badge: String,
    /// Set for a symbolic link (VAULT-008): the row is shown, never opened or followed.
    pub link: Option<LinkRow>,
    /// Set for a ghost row (XWIKI-099): a note that is gone but is still at the other end of a push, with the source's words. The row is
    /// only drawn: no file is behind it, it is never opened, and it is no drop target.
    pub ghost: Option<String>,
}

/// What the file list says of a symbolic link (VAULT-008).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkRow {
    /// where the link points, as written; None when it cannot be read
    pub target: Option<PathBuf>,
}

impl LinkRow {
    /// The note of the row: "not followed", and the target when it can be read.
    pub fn note(&self) -> String {
        match &self.target {
            Some(t) => format!("Symbolic link, not followed. It points to {}", t.display()),
            None => "Symbolic link, not followed. Its target cannot be read".to_string(),
        }
    }
}

impl Row {
    pub fn is_folder(&self) -> bool {
        self.kind.is_none()
    }
}

type Time = Option<std::time::SystemTime>;
/// An entry of a folder with what its order depends on: the lower-cased name and (created, modified).
type Entry<'a, T> = (String, (Time, Time), &'a T);

/// The entries of every folder, each list in the order of `sort`.
struct Groups<'a> {
    files: HashMap<&'a Path, Vec<Entry<'a, FileEntry>>>,
    folders: HashMap<&'a Path, Vec<Entry<'a, PathBuf>>>,
    /// the links of each folder, by name
    links: HashMap<&'a Path, Vec<&'a LinkEntry>>,
}

fn groups(v: &Vault, sort: FileSort) -> Groups<'_> {
    // one pass over the vault, not one per folder; each name is lower-cased once
    // a note's times are its `created:` and `modified:` properties, with the fallbacks of VAULT-045 and VAULT-046;
    // read once per entry, and only for the sorts that use them
    let by_time = !matches!(sort, FileSort::NameAsc | FileSort::NameDesc);
    let times = |f: &FileEntry| {
        if f.kind != FileKind::Note || !by_time {
            return (f.created, f.modified);
        }
        let text = v.notes.get(&f.rel).map_or("", |n| n.text.as_str());
        let time = |s: i64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s.max(0) as u64);
        // the file times stay as exact as the file system has them, so they are the fallback here
        (crate::note_props::created(&f.rel, text, None).map(time).or(f.created), crate::note_props::modified(text, None).map(time).or(f.modified))
    };
    let mut files: HashMap<&Path, Vec<Entry<FileEntry>>> = HashMap::new();
    for f in &v.files {
        files.entry(f.rel.parent().unwrap_or(Path::new(""))).or_default().push((f.display_name().to_lowercase(), times(f), f));
    }
    let mut folders: HashMap<&Path, Vec<Entry<PathBuf>>> = HashMap::new();
    for f in &v.folders {
        let name = f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        folders.entry(f.parent().unwrap_or(Path::new(""))).or_default().push((name, v.folder_times.get(f).copied().unwrap_or_default(), f));
    }
    for list in files.values_mut() {
        list.sort_by(|a, b| crate::panels::sort_order(sort, &a.0, &b.0, a.1, b.1));
    }
    for list in folders.values_mut() {
        list.sort_by(|a, b| crate::panels::sort_order(sort, &a.0, &b.0, a.1, b.1));
    }
    // `v.links` is in path order already
    let mut links: HashMap<&Path, Vec<&LinkEntry>> = HashMap::new();
    for l in &v.links {
        links.entry(l.rel.parent().unwrap_or(Path::new(""))).or_default().push(l);
    }
    Groups { files, folders, links }
}

/// The rows of the open folders, made now ([`TreeRows`] keeps them), with no ghost rows.
pub fn build(v: &Vault, sort: FileSort, expanded: &HashSet<PathBuf>) -> Vec<Row> {
    build_with(v, sort, expanded, &Marks::default())
}

/// [`build`], with the ghost rows of `marks` in the open folders they belong to (XWIKI-099).
pub fn build_with(v: &Vault, sort: FileSort, expanded: &HashSet<PathBuf>, marks: &Marks) -> Vec<Row> {
    fn walk(v: &Vault, g: &Groups, marks: &Marks, dir: &Path, depth: usize, expanded: &HashSet<PathBuf>, out: &mut Vec<Row>) {
        for (_, _, f) in g.folders.get(dir).into_iter().flatten() {
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            out.push(Row { rel: (*f).clone(), name, depth, kind: None, badge: String::new(), link: None, ghost: None });
            if expanded.contains(*f) {
                walk(v, g, marks, f, depth + 1, expanded, out);
            }
        }
        for (_, _, f) in g.files.get(dir).into_iter().flatten() {
            let badge = match f.kind {
                FileKind::Drawing if crate::drawing::canvas::is_canvas_path(&f.rel) => "canvas",
                FileKind::Drawing => "drawing",
                FileKind::Base => "base",
                FileKind::Text | FileKind::Other => f.rel.extension().and_then(|e| e.to_str()).unwrap_or(""),
                FileKind::Note if v.conflict_of(&f.rel).is_some() || !v.copies_of(&f.rel).is_empty() => "conflict",
                FileKind::Note => "",
            };
            out.push(Row { rel: f.rel.clone(), name: f.display_name(), depth, kind: Some(f.kind), badge: badge.to_string(), link: None, ghost: None });
        }
        // the notes that are gone but still at the other end of a push (XWIKI-099)
        for ghost in marks.ghosts_in(dir) {
            let name = ghost.rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            out.push(Row { rel: ghost.rel.clone(), name: crate::markdown::strip_md_ext(&name).to_string(), depth, kind: Some(FileKind::Note), badge: String::new(), link: None, ghost: Some(ghost.text.clone()) });
        }
        // the links of the folder come last: shown with their target, never followed (VAULT-008)
        for l in g.links.get(dir).into_iter().flatten() {
            let name = l.rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            out.push(Row { rel: l.rel.clone(), name, depth, kind: Some(FileKind::Other), badge: "link".to_string(), link: Some(LinkRow { target: l.target.clone() }), ghost: None });
        }
    }
    let g = groups(v, sort);
    let mut out = Vec::new();
    walk(v, &g, marks, Path::new(""), 0, expanded, &mut out);
    out
}

/// What the rows were made from.
struct Key {
    state: (u64, u64, u64),
    /// the push marks the ghost rows came from (XWIKI-099)
    marks: u64,
    sort: FileSort,
    expanded: HashSet<PathBuf>,
}

/// The rows of the file list, kept while their state stays the same.
#[derive(Default)]
pub struct TreeRows {
    made: Option<(Key, Arc<Vec<Row>>)>,
    /// how many times the rows were made (tests)
    #[cfg(test)]
    pub(crate) builds: usize,
}

impl TreeRows {
    /// The rows for this state; made again only when the state changed since the last call.
    pub fn get(&mut self, v: &Vault, sort: FileSort, expanded: &HashSet<PathBuf>, marks: &Marks) -> Arc<Vec<Row>> {
        let state = v.tree_state();
        if let Some((k, rows)) = &self.made {
            if k.state == state && k.marks == marks.epoch && k.sort == sort && k.expanded == *expanded {
                return rows.clone();
            }
        }
        #[cfg(test)]
        {
            self.builds += 1;
        }
        let rows = Arc::new(build_with(v, sort, expanded, marks));
        self.made = Some((Key { state, marks: marks.epoch, sort, expanded: expanded.clone() }, rows.clone()));
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FileSort;

    // spec: VAULT-008
    #[test]
    fn vault_008_a_link_is_a_row_with_a_note_and_never_a_folder_or_a_note() {
        let d = test_dir::TestDir::new("tree-rows-links");
        std::fs::create_dir_all(d.join("Sub")).unwrap();
        std::fs::write(d.join("Sub/Inner.md"), "x\n").unwrap();
        std::fs::write(d.join("Plain.md"), "x\n").unwrap();
        crate::fsutil::must_link(Path::new("Plain.md"), &d.join("Alias.md"));
        crate::fsutil::must_link(Path::new("Sub"), &d.join("Shortcut"));
        let v = Vault::open(&d).unwrap();
        let mut open = HashSet::new();
        open.insert(PathBuf::from("Shortcut"));
        let rows = build(&v, FileSort::NameAsc, &open);
        let shown: Vec<(String, usize, bool, bool)> = rows.iter().map(|r| (r.name.clone(), r.depth, r.is_folder(), r.link.is_some())).collect();
        assert_eq!(
            shown,
            [("Sub".to_string(), 0, true, false), ("Plain".to_string(), 0, false, false), ("Alias.md".to_string(), 0, false, true), ("Shortcut".to_string(), 0, false, true)],
            "the folder, the note, then the links; a link to a folder has no children even when it is listed as open"
        );
        let alias = rows.iter().find(|r| r.name == "Alias.md").unwrap();
        assert_eq!(alias.badge, "link");
        assert_eq!(alias.kind, Some(FileKind::Other));
        let note = alias.link.as_ref().unwrap().note();
        assert!(note.contains("not followed") && note.contains("Plain.md"), "{note}");
    }

    // spec: VAULT-008
    #[test]
    fn vault_008_the_note_of_a_link_whose_target_cannot_be_read_says_so() {
        let note = LinkRow { target: None }.note();
        assert!(note.contains("not followed") && note.contains("cannot be read"), "{note}");
    }
}
