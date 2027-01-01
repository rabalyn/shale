//! `vault/list` and `vault/retire` (EXT-102, #878, ZAM-046 to ZAM-049, ZAM-119, ZAM-120, ADDON-024, ADDON-034): the one
//! path through which an add-on's notes leave the vault or are rewritten without a person. The add-on decides which items
//! go (it lists its notes by identity keys and dates, never text) and the host carries it out: a note and its files folder
//! go to the vault's trash (a file another note still links to goes to `addons/shared/` first, ADR-0063 §6 and §7), or
//! the owned parts are merged from the anonymized text, replacement pairs are applied to the person's part and to every
//! text outside the owned sections, the note's own links to files go, and the frozen key is set (ZAM-048). This file and
//! `addons/shared.rs` are the only code that moves or trashes a file of a source (ZAM-122, ADDON-034).

use super::layout_note::find::{self, Index};
use super::layout_note::link;
use super::layout_note::merge::{merge, Options};
use super::layout_note::parse::Existing;
use super::layout_note::section::Resolved;
use super::layout_note::LayoutExt;
use super::shared;
use crate::git::TreeGuard;
use crate::vault::Vault;
use shale_source_protocol::{KeyValue, LayoutKey, LayoutProposal, ListedNote, NoteLayout, RetireMode, VaultList, VaultListed, VaultRetire, VaultRetired};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// How often a replace reads the note again when it was changed between the read and the write.
const REPLACE_ROUNDS: usize = 3;

/// The notes of one page of `vault/list`.
const PAGE: usize = 200;

/// The retention of one add-on in one vault.
pub struct Retirer {
    root: PathBuf,
    /// The vault's addons folder setting; the folder of the add-on is checked against it each time (ADDON-006).
    addons_typed: String,
    /// The folder of the family's notes below the addons folder, as the person named it (EXT-038, EXT-111).
    folder: String,
    /// The folders of the add-on's other families for this account, as typed: the scan of this family leaves them out (EXT-111) and the
    /// links to their notes go with a replaced note (EXT-117).
    others: Vec<String>,
    layout: NoteLayout,
    vault: Option<Vault>,
    index: Option<Index>,
}

fn to_trash(tree: &TreeGuard, root: &Path, path: &Path) -> Result<(), String> {
    let rel = path.strip_prefix(root).map_err(|_| format!("{} is not in the vault", path.display()))?;
    crate::vault::move_to_trash(tree, root, rel).map(|_| ()).map_err(|e| format!("could not move {} to the trash: {e}", rel.display()))
}

fn millis(t: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64)
}

impl Retirer {
    pub fn new(root: &Path, addons_typed: &str, folder: &str, layout: NoteLayout) -> Retirer {
        Retirer { root: root.to_path_buf(), addons_typed: addons_typed.to_string(), folder: folder.to_string(), others: Vec::new(), layout, vault: None, index: None }
    }

    /// The folders of the other families of the add-on, for the account the next call is about (EXT-111).
    pub fn set_others(&mut self, others: Vec<String>) {
        self.others = others;
    }

    /// The folders of the other families, absolute and checked on the resolved path; one that fails is left out (ADDON-006).
    fn skipped(&self) -> Vec<PathBuf> {
        self.others.iter().filter_map(|f| super::path::addon_path(&self.root, &self.addons_typed, "Family folder", f).ok()).map(|p| self.root.join(p.into_path_buf())).collect()
    }

    /// The folders of every family of the add-on for the account, vault-relative with `/` (the links to notes below them go, EXT-117).
    fn family_dirs(&self) -> Vec<String> {
        let own = self.folder_rel().ok();
        let others = self.others.iter().filter_map(|f| super::path::addon_path(&self.root, &self.addons_typed, "Family folder", f).ok()).map(|p| p.into_path_buf());
        own.into_iter().chain(others).map(|p| crate::vault::rel_to_string(&p)).collect()
    }

    /// The add-on's folder, vault-relative, checked on the resolved path now (ADDON-006).
    fn folder_rel(&self) -> Result<PathBuf, String> {
        super::path::addon_path(&self.root, &self.addons_typed, "Add-on folder", &self.folder).map(|p| p.into_path_buf()).map_err(|e| e.to_string())
    }

    /// The addons folder, vault-relative: its `shared/` takes the files that notes still link to.
    fn addons_rel(&self) -> PathBuf {
        super::path::check_addons_name(&self.addons_typed).map(|p| p.as_path().to_path_buf()).unwrap_or_else(|_| PathBuf::from(super::DEFAULT_FOLDER))
    }

    /// The identity of an item: the account and the item's id, in the order of the layout's identity keys (the first names the
    /// account, the last the item; with one key only the item).
    fn identity(&self, account: &str, id: &str) -> Result<Vec<String>, String> {
        match self.layout.identity_keys.len() {
            1 => Ok(vec![id.to_string()]),
            2 => Ok(vec![account.to_string(), id.to_string()]),
            n => Err(format!("a layout with {n} identity keys cannot be asked for by account and id")),
        }
    }

    /// The path (absolute) of the note of an item: the index is checked against the disk and made again when the note is not
    /// where it says.
    fn find(&mut self, identity: &[String]) -> Result<Option<PathBuf>, String> {
        let dir = self.root.join(self.folder_rel()?);
        let valid = |p: &PathBuf| p.is_file() && find::read_front(p).and_then(|v| find::identity_of(&self.layout, &v)).as_deref() == Some(identity);
        if let Some(p) = self.index.as_ref().and_then(|i| i.get(identity)).filter(|p| valid(p)) {
            return Ok(Some(p.clone()));
        }
        let fresh = Index::scan(&dir, &self.layout, &self.skipped());
        let found = fresh.get(identity).cloned();
        self.index = Some(fresh);
        Ok(found)
    }

    // ---------------------------------------------------------------- vault/list

    /// The notes of an account, a page of them: the identity keys, the list keys of the layout and the dates, never text
    /// (EXT-102). The cursor is the vault-relative path of the last note of the page before.
    pub fn list(&self, l: &VaultList) -> Result<VaultListed, String> {
        self.list_page(l, PAGE)
    }

    fn list_page(&self, l: &VaultList, page: usize) -> Result<VaultListed, String> {
        let dir = self.root.join(self.folder_rel()?);
        let mut files = Vec::new();
        find::notes_below(&dir, true, 0, &self.skipped(), &mut files);
        files.sort();
        let account_key = (self.layout.identity_keys.len() >= 2).then(|| self.layout.identity_keys[0].as_str());
        let mut notes: Vec<(String, ListedNote)> = Vec::new();
        for p in files {
            let rel = crate::vault::rel_to_string(p.strip_prefix(&self.root).unwrap_or(&p));
            if l.cursor.as_deref().is_some_and(|c| rel.as_str() <= c) || find::is_conflict_copy(&p) {
                continue;
            }
            let Some(entries) = find::read_entries(&p) else { continue };
            let values: Vec<(String, Vec<String>)> = entries.iter().map(|(k, v, _)| (k.clone(), v.clone())).collect();
            let Some(identity) = find::identity_of(&self.layout, &values) else { continue };
            if account_key.is_some_and(|_| identity[0] != l.account) {
                continue;
            }
            let wanted = self.layout.identity_keys.iter().chain(&self.layout.list_keys);
            let keys: Vec<LayoutKey> = wanted
                .filter_map(|k| {
                    entries
                        .iter()
                        .find(|(key, _, _)| key.eq_ignore_ascii_case(k))
                        .map(|(_, v, plain)| LayoutKey { key: k.clone(), value: if *plain { KeyValue::Text(v.first().cloned().unwrap_or_default()) } else { KeyValue::List(v.clone()) } })
                })
                .collect();
            let meta = std::fs::metadata(&p).ok();
            notes.push((rel, ListedNote { keys, created: meta.as_ref().and_then(|m| millis(m.created())), modified: meta.as_ref().and_then(|m| millis(m.modified())) }));
            if notes.len() > page {
                break;
            }
        }
        let next = (notes.len() > page).then(|| notes[page - 1].0.clone());
        notes.truncate(page);
        Ok(VaultListed { notes: notes.into_iter().map(|(_, n)| n).collect(), next })
    }

    // ---------------------------------------------------------------- vault/retire

    fn vault(&mut self) -> Result<&mut Vault, String> {
        if self.vault.is_none() {
            self.vault = Some(Vault::open_existing(&self.root).map_err(|e| format!("could not read the vault's links: {e}"))?);
        }
        let vault = self.vault.as_mut().ok_or("the vault is not open")?;
        vault.rescan();
        Ok(vault)
    }

    /// The folders of the files of the note `note` (absolute, found by the value of the layout's files-folder key).
    fn file_dirs(&self, note: &Path) -> Result<Vec<PathBuf>, String> {
        let Some(key) = &self.layout.files_folder_key else { return Ok(vec![]) };
        let Some(value) = find::read_front(note).and_then(|v| v.into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key))).and_then(|(_, v)| v.into_iter().next()) else { return Ok(vec![]) };
        Ok(find::find_files_dirs(&self.root, &self.folder_rel()?, &value).into_iter().filter(|d| std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir())).collect())
    }

    /// Move every file of the item's folders that another note links to into the shared folder (ZAM-119, ZAM-120, ADDON-032):
    /// the links to it, the item's own included, now name the new place. What is left in the folders is only the item's.
    fn keep(&mut self, tree: &TreeGuard, note: &Path, dirs: &[PathBuf]) -> Result<(), String> {
        if dirs.is_empty() {
            return Ok(());
        }
        let root = self.root.clone();
        let addons = self.addons_rel();
        let note_rel = note.strip_prefix(&root).map_err(|_| format!("{} is not in the vault", note.display()))?.to_path_buf();
        let vault = self.vault()?;
        let mut shared_files = vec![];
        for dir in dirs {
            for file in files_below(dir) {
                let Ok(rel) = file.strip_prefix(&root) else { continue };
                if shared::linked_by_others(vault, rel, &note_rel) {
                    shared_files.push(rel.to_path_buf());
                }
            }
        }
        let month = super::layout::current_month();
        for file in shared_files {
            shared::move_to_shared(tree, vault, &file, &addons, month)?;
        }
        Ok(())
    }

    /// Carry out one `vault/retire`: `found` says whether the host had the note.
    pub fn retire(&mut self, tree: &TreeGuard, r: &VaultRetire) -> Result<VaultRetired, String> {
        let identity = self.identity(&r.account, &r.id)?;
        let Some(note) = self.find(&identity)? else { return Ok(VaultRetired { found: false }) };
        let dirs = self.file_dirs(&note)?;
        self.keep(tree, &note, &dirs)?;
        match &r.mode {
            RetireMode::Trash => {
                for d in &dirs {
                    to_trash(tree, &self.root, d)?;
                }
                to_trash(tree, &self.root, &note)?;
                self.index = None;
            }
            RetireMode::Replace => {
                let parts = r.text.as_ref().ok_or("replace needs the anonymized parts")?;
                // (the people the add-on sends as links are their names here: no note of a family is looked for, EXT-117)
                let parts = LayoutProposal { files: vec![], too_big: vec![], ..link::resolve(parts, &mut |_| None) };
                let rel = note.strip_prefix(&self.root).map_err(|_| format!("{} is not in the vault", note.display()))?.to_path_buf();
                let family_dirs = self.family_dirs();
                // the text just before the write is the one that was merged, else the note is read and merged again: an edit made meanwhile is
                // never replaced without being merged (#1390)
                for round in 0..REPLACE_ROUNDS {
                    // (read after the move: the rewrite of the links changed the note)
                    let (text, _) = crate::vault::read_note_file(&note).map_err(|e| format!("could not read {}: {e}", note.display()))?;
                    let mut existing = Existing::parse(&self.layout, &text).ok_or_else(|| format!("{} has no front matter", note.display()))?;
                    anonymize(&self.layout, &mut existing, &r.replace_pairs, &family_dirs);
                    let merged = merge(&self.layout, &parts, Some(&existing), &Resolved::default(), &Options { replace: Some(crate::today::today_string()), ..Options::default() });
                    let mut changed = false;
                    self.vault()?
                        .edit_note(tree, &rel, |old| {
                            changed = old != text;
                            (!changed).then(|| merged.text.clone())
                        })
                        .map_err(|e| format!("could not write {}: {e}", rel.display()))?;
                    if !changed {
                        break;
                    }
                    if round + 1 == REPLACE_ROUNDS {
                        return Err(format!("{} changed while it was replaced: nothing was written", rel.display()));
                    }
                }
                for d in &dirs {
                    to_trash(tree, &self.root, d)?;
                }
            }
            RetireMode::Other(m) => return Err(format!("{m:?} is not a mode of this protocol version")),
        }
        if let Some(v) = self.vault.as_mut() {
            v.rescan();
        }
        Ok(VaultRetired { found: true })
    }
}

/// Every file below `dir`, in folders of any depth.
fn files_below(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            out.extend(files_below(&e.path()));
        } else if kind.is_file() {
            out.push(e.path());
        }
    }
    out
}

// ---------------------------------------------------------------- anonymizing

/// A text with the replacement pairs applied in their order (the add-on sends them longest first), and a link to a
/// replacement that made a dead link (`[[Person-1a2b3c]]`) plain text.
fn replace_all(text: &str, pairs: &[[String; 2]]) -> String {
    let mut out = text.to_string();
    for [from, to] in pairs {
        out = out.replace(from.as_str(), to);
    }
    for [_, to] in pairs {
        out = out.replace(&format!("[[{to}]]"), to);
    }
    out
}

fn unquote(v: &str) -> &str {
    v.trim().trim_matches(|c| c == '"' || c == '\'')
}

/// A link or embed of a file of the item (`![[addons/Zammad/data/2026/11/2026 files/x.png]]`, or of a file that moved to the
/// shared folder, `![[addons/shared/data/2026/12/<hash>.png]]`, or one that carries the name of one of the item's `names` of
/// attachments as its text): the item's own link goes (ZAM-120), so the note says that the file is gone.
fn drop_file_links(line: &str, names: &BTreeSet<String>) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("[[") {
        let after = &rest[at + 2..];
        let Some(end) = after.find("]]") else { break };
        let target = &after[..end];
        let (path, alias) = crate::markdown::wiki_split(target);
        let alias = alias.map(str::trim);
        if (path.contains("/data/") && path.contains(" files/")) || path.contains("shared/data/") || alias.is_some_and(|a| names.contains(a)) {
            let from = if rest[..at].ends_with('!') { at - 1 } else { at };
            out.push_str(&rest[..from]);
            out.push_str("(file removed)");
        } else {
            out.push_str(&rest[..at + 2 + end + 2]);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// The names of the attachments that the blocks of a note list (`attachments: [a.pdf, b.png]`).
fn attachment_names(layout: &NoteLayout, e: &Existing) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let fence = layout.fence();
    for s in &e.sections {
        let mut in_block = false;
        for line in s.text.lines() {
            if line.starts_with(&fence) {
                in_block = true;
            } else if in_block && line.starts_with("```") {
                in_block = false;
            } else if in_block && layout.is_volatile_line(line) {
                let list = line.split_once(':').map_or("", |(_, l)| l);
                names.extend(list.trim().trim_start_matches('[').trim_end_matches(']').split(',').map(|n| unquote(n).to_string()).filter(|n| !n.is_empty()));
            }
        }
    }
    names
}

/// The note as the person left it, without the people (ZAM-048): the links to notes of the add-on's families (below `dirs`, EXT-117) become
/// their labels first, then the pairs are applied to the front matter, the title, every section, the person's part and the text between, the
/// volatile lines of the blocks (the names of the files) and the note's own links to files go.
fn anonymize(layout: &NoteLayout, e: &mut Existing, pairs: &[[String; 2]], dirs: &[String]) {
    let names = attachment_names(layout, e);
    let fence = layout.fence();
    let replace_all = |text: &str, pairs: &[[String; 2]]| replace_all(&link::unlink(text, dirs), pairs);
    let lines = |v: &mut Vec<String>, links: bool| {
        for l in v.iter_mut() {
            let replaced = replace_all(l, pairs);
            *l = if links { drop_file_links(&replaced, &names) } else { replaced };
        }
    };
    for en in &mut e.front {
        lines(&mut en.lines, false);
    }
    // (the lists the merge keeps, such as the people of a ticket, are read from these values and not from the lines)
    e.map_values(|v| replace_all(v, pairs));
    lines(&mut e.head, true);
    e.title = replace_all(&e.title, pairs);
    lines(&mut e.intro, true);
    lines(&mut e.tail, true);
    for s in &mut e.sections {
        let (mut out, mut in_block) = (Vec::new(), false);
        for line in s.text.split('\n') {
            if line.starts_with(&fence) {
                in_block = true;
            } else if in_block && line.starts_with("```") {
                in_block = false;
            } else if in_block {
                if !layout.is_volatile_line(line) {
                    out.push(replace_all(line, pairs));
                }
                continue;
            }
            let replaced = replace_all(line, pairs);
            out.push(if in_block { replaced } else { drop_file_links(&replaced, &names) });
        }
        s.text = out.join("\n");
    }
    // the person's blocks are their text too, and the run exists to take personal data out (OWN-016); they are the one text of the person's a writer changes
    for b in e.sections.iter_mut().flat_map(|s| s.blocks.iter_mut()).chain(e.title_blocks.iter_mut()) {
        let mut v: Vec<String> = b.split('\n').map(String::from).collect();
        lines(&mut v, true);
        *b = v.join("\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::zammad_layout;

    fn pair(a: &str, b: &str) -> [String; 2] {
        [a.to_string(), b.to_string()]
    }

    // spec: EXT-102, ZAM-048
    #[test]
    fn ext_102_the_pairs_are_applied_to_every_part_and_the_notes_own_links_to_files_go() {
        let layout = zammad_layout();
        let note = "---\ntype: zammad-ticket\nzammad-id: 1\ncustomer: Max Mustermann\nrating: Max Mustermann liked it\nzammad-hash: abc\n---\n\n# Max Mustermann has a problem\n\n## 1. Max Mustermann, 2026-10-14 08:00, mail\n\n```zammad-article\nid: 11\nfrom: Max Mustermann <max@kunde.de>\nattachments: [plan.pdf, \"b c.png\"]\n```\n\nHello from max@kunde.de\n\n- [[addons/Zammad/data/2026/10/2026 files/11-plan.pdf]]\n- ![[addons/shared/data/2026/12/abc.png]]\n- [[z_media/2026/10/other.pdf|plan.pdf]]\n- [[Notes/keep.md]]\n\n## My notes\nMax Mustermann called; see [[Max Mustermann]] and ![[addons/Zammad/data/2026/10/2026 files/x.png]]\n";
        let mut e = Existing::parse(&layout, note).unwrap();
        anonymize(&layout, &mut e, &[pair("Max Mustermann", "Person-1a2b3c"), pair("max@kunde.de", "Person-9f9f9f"), pair("Max", "Person-aaaaaa")], &[]);
        let merged = merge(&layout, &LayoutProposal::default(), Some(&e), &Resolved::default(), &Options { replace: Some("2026-12-04".into()), ..Options::default() }).text;
        assert!(merged.contains("customer: Person-1a2b3c\n") && merged.contains("rating: Person-1a2b3c liked it\n"), "{merged}");
        assert!(merged.contains("from: Person-1a2b3c <Person-9f9f9f>\n") && !merged.contains("attachments:"), "{merged}");
        assert!(merged.contains("Hello from Person-9f9f9f\n\n- (file removed)\n- (file removed)\n- (file removed)\n- [[Notes/keep.md]]\n"), "{merged}");
        assert!(merged.contains("## My notes\nPerson-1a2b3c called; see Person-1a2b3c and (file removed)\n"), "a link to a person that was replaced is plain text: {merged}");
        assert!(merged.contains("zammad-anonymized: 2026-12-04\n") && !merged.contains("zammad-hash"), "{merged}");
        assert!(!merged.contains("Mustermann") && !merged.contains("kunde.de"), "{merged}");
    }

    // ------------------------------------------------------------ the vault

    use crate::addons::layout_note::write::Change;
    use crate::addons::layout_note::zammad_fixture::{item, section};
    use crate::extension::services::propose::{Grant, Outcome, Propose};
    use shale_source_protocol::{KeyValue, LayoutKey};
    use std::sync::Arc;

    struct World {
        dir: test_dir::TestDir,
        propose: Arc<Propose>,
        vault: Vault,
    }

    impl World {
        fn new(tag: &str) -> World {
            let dir = test_dir::TestDir::new(&format!("addons-retire-{tag}"));
            let vault = Vault::open(&dir).unwrap();
            let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), None, 1000).unwrap();
            propose.set_grant(Grant { folders: vec!["addons".into()] });
            World { dir, propose, vault }
        }

        /// The note an item makes: its path, vault-relative.
        fn add(&mut self, account: &str, id: u64, title: &str) -> PathBuf {
            let mut p = item(id, title);
            p.keys.iter_mut().find(|k| k.key == "zammad-account").unwrap().value = KeyValue::Text(account.into());
            self.propose.propose(&serde_json::json!({"account": account, "id": id.to_string(), "layout": p})).unwrap();
            match &self.propose.apply(&mut self.vault, "addons")[..] {
                [Outcome::Layout { path, change: Change::New, .. }] => path.clone(),
                other => panic!("one new note: {other:?}"),
            }
        }

        fn retirer(&self) -> Retirer {
            Retirer::new(&self.dir, "addons", "Zammad", zammad_layout())
        }

        fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
            let abs = self.dir.join(rel);
            std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
            std::fs::write(&abs, bytes).unwrap();
            abs
        }
    }

    fn retire(account: &str, id: &str, mode: RetireMode, text: Option<LayoutProposal>, pairs: Vec<[String; 2]>) -> VaultRetire {
        VaultRetire { account: account.into(), id: id.into(), family: None, mode, text, replace_pairs: pairs }
    }

    /// Whether the vault's trash holds a file with this name.
    fn trashed(root: &Path, name: &str) -> bool {
        files_below(&root.join(".trash")).iter().any(|p| p.file_name().is_some_and(|n| n == name))
    }

    // spec: EXT-102
    #[test]
    fn ext_102_a_listing_answers_identity_and_list_keys_and_dates_in_pages_for_one_account_and_never_text() {
        let mut w = World::new("list");
        for id in 1..=3 {
            w.add("Work", id, &format!("Printer {id}"));
        }
        w.add("Other", 9, "Foreign");
        // the copy of an edited note is not a note
        let copy = w.add("Work", 4, "Four");
        std::fs::copy(w.dir.join(&copy), w.dir.join(copy.with_file_name("Copy (my edit 2026-12-01 1000).md"))).unwrap();
        std::fs::remove_file(w.dir.join(&copy)).unwrap();
        let r = w.retirer();
        let list = |cursor: Option<String>| r.list_page(&VaultList { account: "Work".into(), family: None, cursor }, 2).unwrap();
        let first = list(None);
        assert_eq!(first.notes.len(), 2);
        let next = first.next.clone().expect("another page follows");
        let second = list(Some(next));
        assert_eq!((second.notes.len(), second.next.clone()), (1, None), "the last page has no cursor");
        let mut ids: Vec<String> = first
            .notes
            .iter()
            .chain(&second.notes)
            .map(|n| match &n.keys[1].value {
                KeyValue::Text(t) => t.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        ids.sort();
        assert_eq!(ids, ["1", "2", "3"], "the foreign account and the copy are not listed");
        let note = &first.notes[0];
        let names: Vec<&str> = note.keys.iter().map(|k| k.key.as_str()).collect();
        assert_eq!(names, ["zammad-account", "zammad-id", "zammad-updated-at", "zammad-queries"], "the identity keys, then the list keys that the note has");
        assert_eq!(note.keys[3].value, KeyValue::List(vec!["a".into(), "b".into()]));
        assert!(note.modified.is_some(), "the date of the file");
        let wire = serde_json::to_string(&(&first, &second)).unwrap();
        assert!(!wire.contains("The printer is broken") && !wire.contains("hash"), "never any text: {wire}");
    }

    // spec: EXT-102, ZAM-047
    #[test]
    fn ext_102_trash_moves_the_note_and_its_files_folder_to_the_vault_trash_and_an_unknown_item_is_not_found() {
        let mut w = World::new("trash");
        let note = w.add("Work", 1, "Printer");
        w.add("Work", 2, "Keep");
        let files = w.file("addons/Zammad/data/2026/10/20260001 Printer files/shot.png", b"png bytes");
        w.file("addons/Zammad/data/2026/10/20260002 Keep files/other.png", b"other");
        let mut r = w.retirer();
        let go = |r: &mut Retirer, id: &str| r.retire(crate::git::TreeGuard::shared_test(), &retire("Work", id, RetireMode::Trash, None, vec![])).unwrap();
        assert!(go(&mut r, "1").found);
        assert!(!w.dir.join(&note).exists() && !files.exists() && !files.parent().unwrap().exists(), "the note and its files folder are gone");
        assert!(trashed(&w.dir, "20260001 Printer.md") && trashed(&w.dir, "shot.png"), "they are in the trash");
        assert!(w.dir.join("addons/Zammad/data/2026/10/20260002 Keep files/other.png").exists(), "another item's files stay");
        assert!(!go(&mut r, "1").found, "nothing is an error");
        assert!(!r.retire(crate::git::TreeGuard::shared_test(), &retire("Other", "2", RetireMode::Trash, None, vec![])).unwrap().found, "another account's item is not this one");
        assert!(go(&mut r, "2").found);
    }

    /// The hidden file that a save of `note` leaves when it is interrupted, with the bytes of the note: it sorts before the note.
    fn left_by_a_save(w: &World, note: &Path) -> PathBuf {
        let hidden = note.with_file_name(format!(".shale-swap-1-1-0-0000000000000000-{}", note.file_name().unwrap().to_string_lossy()));
        std::fs::copy(w.dir.join(note), w.dir.join(&hidden)).unwrap();
        w.dir.join(hidden)
    }

    // spec: EXT-102, EXT-099, DATA-022
    // the break: in `find::notes_below` delete the look at `is_save_leftover`: the item is listed twice, and the hidden file goes to the trash while the note stays
    #[test]
    fn ext_102_a_listing_and_the_trash_take_the_note_and_not_the_hidden_file_of_an_interrupted_save() {
        let mut w = World::new("hidden-trash");
        let note = w.add("Work", 1, "Printer");
        let hidden = left_by_a_save(&w, &note);
        let mut r = w.retirer();
        assert_eq!(r.list_page(&VaultList { account: "Work".into(), family: None, cursor: None }, 10).unwrap().notes.len(), 1, "one item is one note");
        assert!(r.retire(crate::git::TreeGuard::shared_test(), &retire("Work", "1", RetireMode::Trash, None, vec![])).unwrap().found);
        assert!(!w.dir.join(&note).exists() && trashed(&w.dir, "20260001 Printer.md"), "the note itself is in the trash");
        assert!(hidden.exists(), "what the save left is settled by its own step");
    }

    // spec: EXT-102, EXT-099, ZAM-048, DATA-022
    // the break: as above: the hidden file is anonymized and the note keeps the name
    #[test]
    fn ext_102_an_anonymization_goes_into_the_note_and_not_into_the_hidden_file_of_an_interrupted_save() {
        let mut w = World::new("hidden-replace");
        let note = w.add("Work", 2, "Printer of Max");
        left_by_a_save(&w, &note);
        let mut parts = item(2, "Printer of Person-1");
        parts.keys = vec![LayoutKey { key: "title".into(), value: KeyValue::Text("Printer of Person-1".into()) }];
        parts.sections = vec![section("1", "Person-1 wrote this")];
        let pairs = vec![["Max".to_string(), "Person-1".to_string()]];
        assert!(w.retirer().retire(crate::git::TreeGuard::shared_test(), &retire("Work", "2", RetireMode::Replace, Some(parts), pairs)).unwrap().found);
        let after = std::fs::read_to_string(w.dir.join(&note)).unwrap();
        assert!(after.contains("title: Printer of Person-1\n") && after.contains("zammad-anonymized: ") && !after.contains("Max"), "{after}");
    }

    // spec: EXT-102, ZAM-119, ZAM-120, ADDON-032, ADDON-033
    #[test]
    fn ext_102_a_file_that_another_note_links_to_goes_to_the_shared_folder_and_the_link_follows() {
        let mut w = World::new("shared");
        let note = w.add("Work", 1, "Printer");
        let rel = "addons/Zammad/data/2026/10/20260001 Printer files/shot.png";
        w.file(rel, b"png bytes");
        w.file("Own.md", format!("# Own\n\n![[{rel}]]\n").as_bytes());
        let mut r = w.retirer();
        assert!(r.retire(crate::git::TreeGuard::shared_test(), &retire("Work", "1", RetireMode::Trash, None, vec![])).unwrap().found);
        assert!(!w.dir.join(&note).exists());
        let hash = crate::digest::sha256_hex(b"png bytes");
        let shared_rel = crate::addons::shared::shared_dir(Path::new("addons"), super::super::layout::current_month()).join(crate::addons::shared::shared_name(&hash, Path::new("shot.png")));
        assert_eq!(std::fs::read(w.dir.join(&shared_rel)).unwrap(), b"png bytes", "the file is in addons/shared/");
        let own = std::fs::read_to_string(w.dir.join("Own.md")).unwrap();
        assert!(own.contains(&crate::vault::rel_to_string(&shared_rel)) && !own.contains("Printer files"), "the other note's link follows the file: {own}");
        assert!(!w.dir.join("addons/Zammad/data/2026/10/20260001 Printer files").exists(), "what is left of the folder was the item's");
    }

    // spec: EXT-102, ZAM-048
    #[test]
    fn ext_102_replace_merges_the_anonymized_parts_applies_the_pairs_to_the_persons_text_and_freezes_the_note() {
        let mut w = World::new("replace");
        let note = w.add("Work", 2, "Printer of Max");
        let abs = w.dir.join(&note);
        let text = std::fs::read_to_string(&abs).unwrap();
        std::fs::write(&abs, crate::own::line::typed_at_end(&text, "Max Mustermann called. See [[Max Mustermann]] and ![[addons/Zammad/data/2026/10/20260002 Printer of Max files/shot.png]]\n")).unwrap();
        w.file("addons/Zammad/data/2026/10/20260002 Printer of Max files/shot.png", b"png bytes");
        let mut parts = item(2, "Printer of Person-1");
        parts.keys = vec![LayoutKey { key: "title".into(), value: KeyValue::Text("Printer of Person-1".into()) }];
        parts.sections = vec![section("1", "Person-1 wrote this")];
        let mut r = w.retirer();
        let pairs = vec![["Max Mustermann".to_string(), "Person-1".to_string()], ["Max".to_string(), "Person-1".to_string()]];
        assert!(r.retire(crate::git::TreeGuard::shared_test(), &retire("Work", "2", RetireMode::Replace, Some(parts), pairs)).unwrap().found);
        let after = std::fs::read_to_string(&abs).unwrap();
        assert!(after.contains("title: Printer of Person-1\n") && after.contains("\n# Printer of Person-1\n") && after.contains("Person-1 wrote this") && !after.contains("The printer is broken"), "{after}");
        assert!(after.contains(&format!("zammad-anonymized: {}\n", crate::today::today_string())) && !after.contains("zammad-hash"), "{after}");
        assert!(crate::own::line::without_line(&after).ends_with("## My notes\nPerson-1 called. See Person-1 and (file removed)\n"), "the person's part is anonymized too: {after}");
        assert!(!after.contains("Max"), "{after}");
        assert!(!w.dir.join("addons/Zammad/data/2026/10/20260002 Printer of Max files").exists(), "the files went to the trash");
        // a later proposal for the item leaves the frozen note alone
        w.propose.propose(&serde_json::json!({"account": "Work", "id": "2", "layout": item(2, "Printer of Max")})).unwrap();
        let out = w.propose.apply(&mut w.vault, "addons");
        assert!(matches!(&out[..], [Outcome::Layout { change: Change::Frozen, .. }]), "{out:?}");
        assert_eq!(std::fs::read_to_string(&abs).unwrap(), after);
    }

    // spec: EXT-102, ZAM-036, ZAM-122, ADDON-034
    #[test]
    fn ext_102_no_other_code_of_the_host_services_removes_or_moves_a_note_or_a_file_of_an_add_on() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        // the services an add-on reaches (layout notes, proposals, state, the spool of its blobs) and the net service
        let mut stack: Vec<PathBuf> = ["addons/layout_note", "extension/services", "extension/net.rs"].iter().map(|p| src.join(p)).collect();
        let mut scanned = 0;
        while let Some(p) = stack.pop() {
            if p.is_dir() {
                stack.extend(std::fs::read_dir(&p).unwrap().flatten().map(|e| e.path()));
                continue;
            }
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            // the tests clean up after themselves; the spool removes the blobs it made (they are no note and no file of the vault); the device
            // state removes its own documents and the old files it took over, all in Shale's data folder (EXT-487, EXT-489)
            if !name.ends_with(".rs") || name.ends_with("_tests.rs") || name == "zammad_fixture.rs" || name == "spool.rs" || name.starts_with("device_state") {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap();
            for bad in ["remove_file", "remove_dir", "fs::rename", "rename_noreplace", "rename_replace", "move_to_trash", "move_to_shared", ".trash(", "fs::copy"] {
                assert!(!code.contains(bad), "{} calls {bad}: the host removes or moves only in addons/retire.rs and addons/shared.rs (EXT-102)", p.display());
            }
            scanned += 1;
        }
        assert!(scanned >= 15, "the scan looked at the services: {scanned}");
    }

    // spec: EXT-102
    #[test]
    fn ext_102_a_layout_with_other_than_one_or_two_identity_keys_cannot_be_asked_for_by_account_and_id() {
        let w = World::new("identity");
        let mut layout = zammad_layout();
        layout.identity_keys.push("zammad-extra".into());
        let mut r = Retirer::new(&w.dir, "addons", "Zammad", layout);
        assert!(r.retire(crate::git::TreeGuard::shared_test(), &retire("Work", "1", RetireMode::Trash, None, vec![])).unwrap_err().contains("identity keys"));
        // a mode this version does not know is refused
        let mut ok = w.retirer();
        w.file("addons/Zammad/x.md", b"---\nzammad-account: Work\nzammad-id: 1\n---\n# x\n");
        assert!(ok.retire(crate::git::TreeGuard::shared_test(), &retire("Work", "1", RetireMode::Other("shred".into()), None, vec![])).unwrap_err().contains("not a mode"));
    }

    // spec: EXT-117, ZAM-048
    #[test]
    fn ext_117_replace_turns_every_link_to_a_note_of_a_family_of_the_add_on_into_its_replaced_label_and_no_link_or_path_stays() {
        let mut w = World::new("unlink");
        let note = w.add("Work", 7, "Printer of Julia");
        let abs = w.dir.join(&note);
        let person = "[[addons/Zammad-Kontakte/2026/12/Julia Agent|Julia Agent]]";
        let text = std::fs::read_to_string(&abs).unwrap().replace("zammad-hash:", &format!("customer: \"{person}\"\npeople: [\"{person}\", \"[[addons/Zammad-Kontakte/2026/12/Max.md]]\"]\nzammad-hash:"));
        std::fs::write(&abs, format!("{text}Julia talked to {person} and to [[Notes/Other|my friend]].\n")).unwrap();
        let mut parts = item(7, "Printer of Person-1");
        parts.keys = vec![LayoutKey { key: "title".into(), value: KeyValue::Text("Printer of Person-1".into()) }];
        let mut r = w.retirer();
        r.set_others(vec!["Zammad-Kontakte".into()]);
        let pairs = vec![["Julia Agent".to_string(), "Person-1".to_string()], ["Julia".to_string(), "Person-1".to_string()], ["Max".to_string(), "Person-2".to_string()]];
        assert!(r.retire(crate::git::TreeGuard::shared_test(), &retire("Work", "7", RetireMode::Replace, Some(parts), pairs)).unwrap().found);
        let after = std::fs::read_to_string(&abs).unwrap();
        assert!(!after.contains("Zammad-Kontakte") && !after.contains("Julia") && !after.contains("Max"), "no link, no path and no name stays: {after}");
        assert!(after.contains("customer: \"Person-1\"\n") && after.contains("people: [\"Person-1\", \"Person-2\"]\n"), "{after}");
        assert!(after.contains("Person-1 talked to Person-1 and to [[Notes/Other|my friend]].\n"), "a link to any other note stays: {after}");
    }

    // spec: EXT-117
    #[test]
    fn ext_117_a_link_to_another_note_stays() {
        let mut w = World::new("unlink-other");
        let note = w.add("Work", 8, "Printer");
        let abs = w.dir.join(&note);
        let text = std::fs::read_to_string(&abs).unwrap();
        std::fs::write(&abs, format!("{text}See [[Notes/Max Mustermann|Max Mustermann]] and [[addons/Zammad-Kontakte-old/a|b]] and ![[addons/Zammad-Kontakte/2026/pic.png]].\n")).unwrap();
        let mut parts = item(8, "Printer");
        parts.keys = vec![LayoutKey { key: "title".into(), value: KeyValue::Text("Printer".into()) }];
        let mut r = w.retirer();
        r.set_others(vec!["Zammad-Kontakte".into()]);
        assert!(r.retire(crate::git::TreeGuard::shared_test(), &retire("Work", "8", RetireMode::Replace, Some(parts), vec![["Max".to_string(), "Person-2".to_string()]])).unwrap().found);
        let after = std::fs::read_to_string(&abs).unwrap();
        assert!(after.contains("See [[Notes/Person-2 Mustermann|Person-2 Mustermann]] and [[addons/Zammad-Kontakte-old/a|b]] and "), "the pairs still apply to the person's own links: {after}");
    }

    // spec: EXT-112
    #[test]
    fn ext_112_a_contact_note_is_trashed_by_family_and_has_no_files_folder() {
        use crate::addons::layout_note::contact_layout;
        use crate::addons::layout_note::zammad_fixture::contact_item;
        let dir = test_dir::TestDir::new("addons-retire-contact");
        let mut vault = Vault::open(&dir).unwrap();
        let propose = Propose::with_families("zammad", crate::extension::services::folders::AccountFolders::new("Zammad"), vec![zammad_layout(), contact_layout()], None, 1000).unwrap();
        propose.set_grant(Grant { folders: vec!["addons".into()] });
        propose.propose(&serde_json::json!({"account": "Work", "id": "7", "family": "contact", "layout": contact_item(7, "Julia Agent", &["julia@x.org"])})).unwrap();
        propose.propose(&serde_json::json!({"account": "Work", "id": "7", "layout": item(7, "Printer")})).unwrap();
        let out = propose.apply(&mut vault, "addons");
        let [Outcome::Layout { path: contact, family, .. }, Outcome::Layout { path: ticket, .. }] = &out[..] else { panic!("two notes: {out:?}") };
        assert_eq!((family.as_str(), crate::vault::rel_to_string(contact).as_str()), ("contact", "addons/Zammad-Kontakte/2026/12/Julia Agent.md"));
        // the id 7 is a user of the family `contact` and a ticket of the main family: the family says which one is retired
        let mut r = Retirer::new(&dir, "addons", "Zammad-Kontakte", contact_layout());
        r.set_others(vec!["Zammad".into()]);
        assert!(r.retire(crate::git::TreeGuard::shared_test(), &VaultRetire { family: Some("contact".into()), ..retire("Work", "7", RetireMode::Trash, None, vec![]) }).unwrap().found);
        assert!(!dir.join(contact).exists() && dir.join(ticket).exists(), "the ticket of the same number is not touched");
        assert!(trashed(&dir, "Julia Agent.md"));
        assert!(!r.retire(crate::git::TreeGuard::shared_test(), &retire("Work", "7", RetireMode::Trash, None, vec![])).unwrap().found, "gone");
        // a listing of the family names its identity keys, and the scan of the ticket's family skips the contact folder
        let mut tickets = Retirer::new(&dir, "addons", "Zammad", zammad_layout());
        tickets.set_others(vec!["Zammad-Kontakte".into()]);
        let listed = tickets.list(&VaultList { account: "Work".into(), family: None, cursor: None }).unwrap();
        assert_eq!(listed.notes.len(), 1);
    }
}
