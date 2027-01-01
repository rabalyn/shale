//! Finding the note of an item and naming a new one (EXT-099, EXT-111, ZAM-050, ADDON-010, ADDON-012, ADDON-013, ADDON-026):
//! the host finds an add-on's note by the identity keys of the layout in the front matter of the files below the
//! family's folder (the `data/` folder and the folders of the add-on's other families apart, a conflict copy skipped), so a note that the person renamed or moved there
//! is still the note, is updated where it is and never moved back. The host keeps no map of written notes: a scan is made
//! when a batch of proposals is written.

use super::{HEADER_BYTES, MY_EDIT};
use crate::addons::layout::{self, Month};
use crate::markdown::front_matter_values;
use shale_source_protocol::{LayoutProposal, NoteLayout};
use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// How deep below the account's folder a note is looked for.
const MAX_DEPTH: usize = 8;

/// The notes below a folder, the folder of the files (`data/`, ADDON-009) left out at the top and the folders in `skip` (the folders of the
/// add-on's other families, EXT-111) at any depth; the folders are read in name order. A link to a folder is not followed: the walk stays
/// inside the folder. The hidden files of an interrupted save (`shale_fsio::is_save_leftover`) are no notes: one has the keys of its note and
/// sorts before it, so an update would go into it and the note would stay as it was (DATA-022). A note whose rename was interrupted (`.shale-case-*`) is
/// still found, or a second one would be made.
pub fn notes_below(dir: &Path, top: bool, depth: usize, skip: &[PathBuf], out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if shale_fsio::is_save_leftover(&name) {
            continue;
        }
        if meta.is_dir() {
            if depth < MAX_DEPTH && !(top && name == layout::DATA_DIR) && !skip.contains(&p) {
                notes_below(&p, false, depth + 1, skip, out);
            }
        } else if meta.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
            out.push(p);
        }
    }
}

/// Whether a file name is a copy of a note: the copy of a version the person edited (EXT-098), or a conflict copy of the sync or the window
/// (`X (conflict <date>).md`, the names `crate::conflict` knows, also those of other clients): it is never the note of an item, so a later
/// update never goes into it (#1390). A title that only contains the word is no copy.
pub fn is_conflict_copy(path: &Path) -> bool {
    path.file_name().is_some_and(|n| {
        let name = n.to_string_lossy();
        name.contains(MY_EDIT) || crate::conflict::original_of(&name).is_some()
    })
}

/// The head of a note as text: its first bytes.
fn read_head(path: &Path) -> Option<String> {
    let mut f = crate::fsutil::open_read(path).ok()?;
    let mut buf = Vec::new();
    (&mut f).take(HEADER_BYTES as u64).read_to_end(&mut buf).ok()?;
    Some(crate::vault::without_mark(&String::from_utf8_lossy(&buf)).to_string())
}

/// The front matter of a note, read from its first bytes.
pub fn read_front(path: &Path) -> Option<Vec<(String, Vec<String>)>> {
    read_head(path).map(|h| front_matter_values(&h))
}

/// The front matter of a note with, per key, whether its value was written as one plain value and not as a list.
pub fn read_entries(path: &Path) -> Option<Vec<(String, Vec<String>, bool)>> {
    let head = read_head(path)?;
    // (under test, a text that holds the marker fails as an error in the parser would, DATA-034)
    #[cfg(test)]
    assert!(!head.contains(crate::vault::PANIC_MARKER), "the reader of the note {head} fails");
    Some(crate::markdown::front_matter_entries(&head))
}

fn first_of(values: &[(String, Vec<String>)], key: &str) -> Option<String> {
    values.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).and_then(|(_, v)| v.first().cloned())
}

/// The values of the identity keys of a note, in the layout's order; `None` when the note lacks one of them.
pub fn identity_of(layout: &NoteLayout, values: &[(String, Vec<String>)]) -> Option<Vec<String>> {
    layout.identity_keys.iter().map(|k| first_of(values, k)).collect()
}

/// The values of the identity keys a proposal names, in the layout's order (a number as written); `None` when it names
/// no value for one of them.
pub fn identity_of_proposal(layout: &NoteLayout, proposal: &LayoutProposal) -> Option<Vec<String>> {
    layout.identity_keys.iter().map(|k| proposal.keys.iter().find(|x| &x.key == k).and_then(|x| super::scalar::identity_text(&x.value))).collect()
}

/// The identity of an item that is named by its account and id only, as a part after the first of a note names it (EXT-096): the
/// account and the id in the order of the layout's identity keys (the first names the account, the last the item; with one key
/// only the item). `None` for a layout with more keys, which cannot be asked for by account and id.
pub fn identity_of_ids(layout: &NoteLayout, account: &str, id: &str) -> Option<Vec<String>> {
    match layout.identity_keys.len() {
        1 => Some(vec![id.to_string()]),
        2 => Some(vec![account.to_string(), id.to_string()]),
        _ => None,
    }
}

/// The notes of a family by their identity.
#[derive(Debug, Default)]
pub struct Index {
    /// Every note of an identity, in path order: the first is the note of the item, and an identity with more than one is no target of a link
    /// (EXT-113).
    by_identity: HashMap<Vec<String>, Vec<PathBuf>>,
}

impl Index {
    /// Scan the notes of the family below `dir` (absolute), the folders `skip` apart (EXT-111); of two notes with the same identity the first
    /// by path is the note.
    pub fn scan(dir: &Path, layout: &NoteLayout, skip: &[PathBuf]) -> Index {
        let mut files = Vec::new();
        notes_below(dir, true, 0, skip, &mut files);
        let mut by_identity: HashMap<Vec<String>, Vec<PathBuf>> = HashMap::new();
        for p in files {
            if is_conflict_copy(&p) {
                continue;
            }
            if let Some(id) = read_front(&p).and_then(|v| identity_of(layout, &v)) {
                by_identity.entry(id).or_default().push(p);
            }
        }
        Index { by_identity }
    }

    pub fn get(&self, identity: &[String]) -> Option<&PathBuf> {
        self.by_identity.get(identity).and_then(|v| v.first())
    }

    /// The note of an identity when exactly one note has it (EXT-113): none for no note and for two or more.
    pub fn only(&self, identity: &[String]) -> Option<&PathBuf> {
        match self.by_identity.get(identity).map(Vec::as_slice) {
            Some([one]) => Some(one),
            _ => None,
        }
    }

    /// A note that is gone: it is no note of its identity any more.
    pub fn forget(&mut self, identity: &[String], path: &Path) {
        if let Some(notes) = self.by_identity.get_mut(identity) {
            notes.retain(|p| p != path);
            if notes.is_empty() {
                self.by_identity.remove(identity);
            }
        }
    }

    /// A note written in this batch: it is the note of its identity from now on, and the one other notes of it that were there stay known.
    pub fn insert(&mut self, identity: Vec<String>, path: PathBuf) {
        let notes = self.by_identity.entry(identity).or_default();
        if !notes.contains(&path) {
            notes.push(path);
        }
    }
}

/// The name of a new note (without `.md`'s number): the proposal's `name` hint, which is frozen at creation, with only the
/// title part shortened on Windows (ADDON-026); a taken name gets a number (ADDON-013). `prefix` is the part of the hint
/// that stays (`<number> `), `longest_file` the length of the longest file name of the note's files in UTF-16 units.
/// `notes` and `data` are the absolute folders of the month's notes and of its files (ADDON-009).
pub fn new_name(limit: Option<usize>, notes: &Path, data: &Path, longest_file: usize, hint: &str, prefix_value: Option<&str>) -> String {
    let hint: String = hint.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string();
    let (prefix, title) = match prefix_value.map(|v| crate::fsutil::portable_name(v, 40)).filter(|v| !v.is_empty()) {
        Some(v) if hint.strip_prefix(v.as_str()).is_some_and(|r| r.starts_with(' ')) => (format!("{v} "), hint[v.len()..].trim().to_string()),
        _ => (String::new(), hint),
    };
    let title = crate::fsutil::portable_name(&title, crate::fsutil::MADE_NAME_MAX.saturating_sub(3 + prefix.len()));
    let name = if title.trim().is_empty() {
        let stem = prefix.trim_end();
        if stem.is_empty() {
            "Untitled.md".to_string()
        } else {
            format!("{stem}.md")
        }
    } else {
        layout::fit_name(limit, notes, data, longest_file, &prefix, &title, ".md")
    };
    layout::free_name(notes, &name, false)
}

/// The vault-relative path of a new note: `<account folder>/<YYYY>/<MM>/<name>.md` (EXT-099). `account` is the account's
/// folder, vault-relative; `root` the vault's folder.
pub fn new_path(root: &Path, account: &Path, month: Month, hint: &str, prefix_value: Option<&str>, longest_file: usize) -> Result<PathBuf, String> {
    let notes_rel = layout::notes_dir(account, None, month).map_err(|r| r.to_string())?;
    let notes = root.join(&notes_rel);
    let data = root.join(layout::data_dir(account, month));
    Ok(notes_rel.join(new_name(layout::platform_limit(), &notes, &data, longest_file, hint, prefix_value)))
}

/// `YYYY-MM` as a month.
pub fn parse_month(text: &str) -> Option<Month> {
    let (y, m) = text.split_once('-')?;
    let (y, m): (i32, u32) = (y.parse().ok()?, m.parse().ok()?);
    (text.len() == 7 && (1..=12).contains(&m)).then_some((y, m))
}

/// The folder of the files that an item has in the data folder of `month` below the account's folder, when one is there:
/// a name that starts with the value of the layout's files-folder key and ends with ` files` (the title between them is the
/// note's; the folder is found by the value, so it is still found when the person renamed the note).
pub fn find_files_dir(root: &Path, account: &Path, month: Month, value: &str) -> Option<String> {
    let value = crate::fsutil::portable_name(value, 40);
    if value.is_empty() {
        return None;
    }
    let abs = root.join(layout::data_dir(account, month));
    let mut names: Vec<String> = std::fs::read_dir(abs).ok()?.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names.into_iter().find(|n| n.strip_prefix(value.as_str()).is_some_and(|rest| rest == " files" || (rest.starts_with(' ') && rest.ends_with(" files"))))
}

/// Every folder of an item's files below the account's folder, in any month, found by the value of the files-folder key
/// (the files of an item whose month is not known, as the retention sees it): absolute paths, in name order.
pub fn find_files_dirs(root: &Path, account: &Path, value: &str) -> Vec<PathBuf> {
    let value = crate::fsutil::portable_name(value, 40);
    let mut found = Vec::new();
    if value.is_empty() {
        return found;
    }
    let subdirs = |dir: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
        v.sort();
        v
    };
    for year in subdirs(&root.join(account).join(layout::DATA_DIR)) {
        for month in subdirs(&year) {
            for dir in subdirs(&month) {
                let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if name.strip_prefix(value.as_str()).is_some_and(|rest| rest == " files" || (rest.starts_with(' ') && rest.ends_with(" files"))) {
                    found.push(dir);
                }
            }
        }
    }
    found
}

/// The folder of an item's files below the vault root and the same folder as a vault path:
/// `<account>/data/<YYYY>/<MM>/<name> files` (EXT-101): the one that is there for the item (found by the value of the
/// files-folder key), else the one named like the note `note_name`.
pub fn files_dir(root: &Path, account: &Path, month: Month, value: Option<&str>, note_name: &str) -> (PathBuf, String) {
    let rel = match value.and_then(|v| find_files_dir(root, account, month, v)) {
        Some(name) => layout::data_dir(account, month).join(name),
        None => layout::item_files_dir(account, month, note_name),
    };
    let rel = crate::vault::rel_to_string(&rel);
    (root.join(&rel), rel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::{contact_layout, zammad_layout};

    fn note(root: &Path, rel: &str, front: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("---\n{front}---\n# t\n")).unwrap();
    }

    fn key(account: &str, id: &str) -> Vec<String> {
        vec![account.to_string(), id.to_string()]
    }

    // spec: EXT-099, EXT-098, EXT-287
    #[test]
    fn ext_099_a_conflict_copy_of_the_sync_or_the_window_is_never_the_note_of_an_item_but_a_title_with_the_word_is() {
        let dir = test_dir::TestDir::new("ext-099-conflict-copy");
        let ticket = "type: zammad-ticket\nzammad-account: Work\nzammad-id: 1\n";
        note(&dir, "addons/Zammad/2026/10/Ticket (conflict 2026-11-21 1424).md", ticket);
        note(&dir, "addons/Zammad/2026/10/Ticket (my edit 2026-11-21 1424).md", ticket);
        note(&dir, "addons/Zammad/2026/10/Ticket.md", ticket);
        note(&dir, "addons/Zammad/2026/10/Server conflict.md", &ticket.replace("id: 1", "id: 2"));
        let index = Index::scan(&dir.join("addons/Zammad"), &zammad_layout(), &[]);
        let name = |id: &str| index.get(&key("Work", id)).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(name("1").as_deref(), Some("Ticket.md"), "the copy sorts before the note and is not the target");
        assert_eq!(name("2").as_deref(), Some("Server conflict.md"));
        assert!(is_conflict_copy(Path::new("a/X (conflict 2026-11-21 1424 2).md")) && !is_conflict_copy(Path::new("a/Server conflict.md")));
    }

    // spec: EXT-099, DATA-022
    // the break: in `notes_below` delete the look at `is_save_leftover`; or ask `is_hidden_name` there: the note under its `.shale-case-` name is not found then
    #[test]
    fn ext_099_the_hidden_file_of_an_interrupted_save_is_never_the_note_of_an_item() {
        let dir = test_dir::TestDir::new("ext-099-hidden");
        let ticket = "type: zammad-ticket\nzammad-account: Work\nzammad-id: 1\n";
        note(&dir, "addons/Zammad/2026/10/.shale-swap-1-1-0-0000000000000000-Ticket.md", ticket);
        note(&dir, "addons/Zammad/2026/10/Ticket.md", ticket);
        let account = dir.join("addons/Zammad");
        let index = Index::scan(&account, &zammad_layout(), &[]);
        assert_eq!(index.only(&key("Work", "1")), Some(&account.join("2026").join("10").join("Ticket.md")));
        let mut listed = vec![];
        notes_below(&account, true, 0, &[], &mut listed);
        assert_eq!(listed.len(), 1, "{listed:?}");
        let renamed = "addons/Zammad/2026/10/.shale-case-1-1-0-Other.md";
        note(&dir, renamed, &ticket.replace("id: 1", "id: 2"));
        assert!(Index::scan(&account, &zammad_layout(), &[]).get(&key("Work", "2")).is_some(), "the only file of a note whose rename was interrupted");
    }

    // spec: EXT-111
    #[test]
    fn ext_111_the_scan_of_a_family_skips_data_and_the_folders_of_the_other_families() {
        let dir = test_dir::TestDir::new("ext-111-scan");
        let ticket = "type: zammad-ticket\nzammad-account: Work\nzammad-id: 1\n";
        let contact = "type: zammad-contact\nzammad-account: Work\nzammad-user-id: 7\n";
        note(&dir, "addons/Zammad/2026/10/ticket.md", ticket);
        note(&dir, "addons/Zammad/data/2026/10/hidden.md", &ticket.replace("id: 1", "id: 2"));
        // a family in a subfolder of the account's folder: its notes are never read as tickets
        note(&dir, "addons/Zammad/People/2026/12/julia.md", contact);
        note(&dir, "addons/Zammad/People/2026/12/odd.md", &ticket.replace("id: 1", "id: 3"));
        let account = dir.join("addons/Zammad");
        let skip = vec![account.join("People")];
        let tickets = Index::scan(&account, &zammad_layout(), &skip);
        assert!(tickets.get(&key("Work", "1")).is_some());
        assert!(tickets.get(&key("Work", "2")).is_none(), "the folder of the files is skipped");
        assert!(tickets.get(&key("Work", "3")).is_none(), "the folder of the other family is skipped");
        let all = Index::scan(&account, &zammad_layout(), &[]);
        assert!(all.get(&key("Work", "3")).is_some(), "without the skip the odd note of the subfolder is read as a ticket");
        let mut sub = contact_layout();
        sub.folder = None;
        sub.subfolder = Some("People".into());
        let contacts = Index::scan(&account.join("People"), &sub, &[]);
        assert!(contacts.get(&key("Work", "7")).is_some(), "the family is found below its own folder");
        // two notes with an identity: the first by path is the note, and none is a link target
        note(&dir, "addons/Zammad/Archive/dup.md", ticket);
        let twice = Index::scan(&account, &zammad_layout(), &skip);
        let name = |i: &Index| i.get(&key("Work", "1")).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
        assert_eq!(name(&twice).as_deref(), Some("ticket.md"), "2026 comes before Archive: the first by path");
        assert!(twice.only(&key("Work", "1")).is_none() && tickets.only(&key("Work", "1")).is_some());
    }
}
