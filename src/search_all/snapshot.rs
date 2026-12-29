//! What a search reads of the vault's notes, taken once per query (QUERY-015): the files in the
//! vault's order and, for each note, the `Arc` of its index. A snapshot copies pointers to the
//! texts, not the texts, so it is cheap to make on the window's thread and can go to the search
//! worker. An edit of a note replaces the vault's `Arc` of that note (`Arc::make_mut`: a copy
//! while a snapshot still holds the old one), so the worker goes on reading the text as it was
//! when the query was asked.

use crate::linkage::Linkage;
use crate::math::svg::FormulaSvg;
use crate::vault::{Embed, FileEntry, NoteIndex, Vault};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// One file of the snapshot: its entry and, for a note, the index that holds its text; for a
/// formula SVG, the formula and the notes that embed it (NAV-075).
#[derive(Clone)]
pub struct SnapNote {
    pub file: FileEntry,
    pub note: Option<Arc<NoteIndex>>,
    /// The lines of a diagram of an add-on's file format (EXT-363). **Never a note**: lanes, query blocks, tables, the vocabulary and every
    /// reader of `note` see a diagram as the file of the kind `Other` it is; only the search panel reads this, through `Run::diagrams`.
    pub diagram: Option<Arc<NoteIndex>>,
    pub formula: Option<Arc<FormulaSvg>>,
    /// the embeds of this formula SVG in notes, in the order of the notes and of the text
    pub embedded_by: Vec<Embed>,
}

impl SnapNote {
    /// The index whose lines a text search reads: the note's, or, when `diagrams` is set (the search panel, never a lane or a block), the diagram's.
    pub fn text_note(&self, diagrams: bool) -> Option<&Arc<NoteIndex>> {
        self.note.as_ref().or(if diagrams { self.diagram.as_ref() } else { None })
    }
}

/// The notes of a vault at one moment.
#[derive(Default)]
pub struct Snapshot {
    /// the files in the order of the vault's list, without the conflict copies that have an original
    pub notes: Vec<SnapNote>,
    /// the files each drawing links to (resolved links only; a drawing has no `NoteIndex` here)
    drawing_links: Vec<(PathBuf, Vec<PathBuf>)>,
    /// who links and who is linked, made at the first query that asks (QUERY-031)
    linkage: OnceLock<Linkage>,
    /// the vault's source folders (NAV-076): `orphan` and `no-backlinks` leave the files below them out
    source_folders: Vec<PathBuf>,
}

#[cfg(test)]
thread_local! {
    /// how many snapshots this thread made (tests, PERF-033)
    pub(crate) static MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Snapshot {
    pub fn of(vault: &Vault) -> Snapshot {
        #[cfg(test)]
        MADE.with(|m| m.set(m.get() + 1));
        // (nothing is read when the vault holds no formula SVG)
        let mut embeds = if vault.formulas.values().any(|f| f.svg.is_some()) { vault.embeds_where(|t| vault.formulas.get(t).is_some_and(|e| e.svg.is_some())) } else { HashMap::new() };
        let notes = vault
            .files
            .iter()
            .filter(|f| !vault.is_shadow_copy(&f.rel))
            .map(|f| {
                let formula = vault.formulas.get(&f.rel).and_then(|e| e.svg.clone());
                let embedded_by = if formula.is_some() { embeds.remove(&f.rel).unwrap_or_default() } else { Vec::new() };
                SnapNote { file: f.clone(), note: vault.notes.get(&f.rel).cloned(), diagram: vault.diagram_note(&f.rel), formula, embedded_by }
            })
            .collect();
        // (a diagram counts like a drawing: a note that only a diagram links to is no orphan; the diagram is never a note)
        let drawing_links = vault.drawings.iter().filter(|(rel, _)| !vault.is_shadow_copy(rel)).map(|(rel, d)| (rel.clone(), d.resolved.iter().flatten().cloned().collect())).chain(vault.diagram_links()).collect();
        Snapshot { notes, drawing_links, linkage: OnceLock::new(), source_folders: vault.source_folders().to_vec() }
    }

    /// The notes of this snapshot that `keep` takes, in the same order (EXT-282): what a search of one add-on's notes reads. The links of
    /// drawings are left out; the linkage is made again from the notes that stay.
    pub fn restricted(&self, keep: impl Fn(&SnapNote) -> bool) -> Snapshot {
        Snapshot { notes: self.notes.iter().filter(|n| keep(n)).cloned().collect(), drawing_links: Vec::new(), linkage: OnceLock::new(), source_folders: self.source_folders.clone() }
    }

    /// Whether `rel` is below one of the vault's source folders (NAV-076), where the notes come from an outside source.
    pub fn in_source_folder(&self, rel: &Path) -> bool {
        self.source_folders.iter().any(|f| rel.starts_with(f))
    }

    /// Whether a file is left out of the linkage checks (QUERY-031, NAV-072): source data (NAV-076) or below a template folder
    /// ([`crate::vault::in_template_folder`]), which is never meant to be linked. The one rule of the words `orphan` and `no-backlinks`
    /// and of the Unlinked notes view.
    pub fn is_left_out_of_linkage(&self, n: &SnapNote) -> bool {
        crate::vault::in_template_folder(&n.file.rel) || self.is_source_data(n)
    }

    /// Whether a file is source data (NAV-076): below a source folder, or an imported note
    /// ([`crate::source_folders::is_imported`], read from the text the snapshot already holds).
    pub fn is_source_data(&self, n: &SnapNote) -> bool {
        self.in_source_folder(&n.file.rel) || n.note.as_ref().is_some_and(|i| crate::source_folders::is_imported(&i.text))
    }

    /// Whether [`Snapshot::linkage`] was made already.
    pub fn linkage_made(&self) -> bool {
        self.linkage.get().is_some()
    }

    /// Who links and who is linked in this state of the vault (QUERY-031): the notes' resolved
    /// links and the drawings', made once per snapshot. This is the one rule of `orphan` and
    /// `no-backlinks`; a view of unlinked notes asks it too (`vault.search_snapshot().linkage()`).
    pub fn linkage(&self) -> &Linkage {
        self.linkage.get_or_init(|| {
            // (only a link to a note or a drawing is a link: not one to an image, a PDF or another file)
            let kept: HashSet<&Path> = self.notes.iter().filter(|s| s.file.kind.is_note_or_drawing()).map(|s| s.file.rel.as_path()).collect();
            let notes = self.notes.iter().filter_map(|s| s.note.as_ref().map(|n| (s.file.rel.as_path(), n))).flat_map(|(rel, n)| n.resolved.iter().flatten().map(move |to| (rel, to.as_path())));
            let drawings = self.drawing_links.iter().flat_map(|(rel, links)| links.iter().map(move |to| (rel.as_path(), to.as_path())));
            Linkage::of_links(notes.chain(drawings).filter(|(_, to)| kept.contains(to)))
        })
    }
}

/// The snapshot of a vault, kept for the state of the vault it was made at ([`Vault::search_snapshot`]).
/// The vault empties it before every change of its notes or files (so that an edit does not copy a
/// note the cache still holds); the stamp is a second check for a change that did not.
#[derive(Default)]
pub struct SnapCache(Mutex<Option<Kept>>);

/// A snapshot and the state of the vault (scans merged, generation) it was made at.
type Kept = ((u64, u64), Arc<Snapshot>);

impl SnapCache {
    pub fn get(&self, vault: &Vault) -> Arc<Snapshot> {
        let stamp = (vault.tree_state().1, vault.generation);
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match &*held {
            Some((at, snap)) if *at == stamp => snap.clone(),
            _ => {
                let snap = Arc::new(Snapshot::of(vault));
                *held = Some((stamp, snap.clone()));
                snap
            }
        }
    }

    pub fn clear(&mut self) {
        *self.0.get_mut().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("snapshot-{tag}"));
        std::fs::write(d.join("A.md"), "alpha\n").unwrap();
        std::fs::write(d.join("B.md"), "beta\n").unwrap();
        (Vault::open(&d).unwrap(), d)
    }

    fn note<'a>(s: &'a Snapshot, rel: &str) -> &'a Arc<NoteIndex> {
        s.notes.iter().find(|n| n.file.rel == Path::new(rel)).and_then(|n| n.note.as_ref()).unwrap()
    }

    // spec: QUERY-015
    #[test]
    fn a_snapshot_shares_the_notes_and_an_edit_does_not_reach_it() {
        let (mut v, _d) = vault("share");
        let snap = Snapshot::of(&v);
        assert!(Arc::ptr_eq(note(&snap, "A.md"), &v.notes[Path::new("A.md")]), "pointers are copied, not texts");
        v.set_note_text(Path::new("A.md"), "alpha edited\n");
        assert_eq!(note(&snap, "A.md").text, "alpha\n", "the snapshot keeps the text of the query");
        assert_eq!(v.notes[Path::new("A.md")].text, "alpha edited\n");
        assert!(Arc::ptr_eq(note(&snap, "B.md"), &v.notes[Path::new("B.md")]), "a note that was not edited is still shared");
        // a snapshot taken after the edit sees it, and a note made later is not in the old one
        v.set_note_text(Path::new("C.md"), "gamma\n");
        assert_eq!(note(&Snapshot::of(&v), "A.md").text, "alpha edited\n");
        assert!(v.notes.contains_key(Path::new("C.md")) && snap.notes.iter().all(|n| n.file.rel != Path::new("C.md")));
    }

    // spec: QUERY-015
    #[test]
    fn a_snapshot_leaves_out_the_conflict_copies_that_have_an_original() {
        let d = test_dir::TestDir::new("snapshot-shadow");
        std::fs::write(d.join("Plan.md"), "zebrafish original\n").unwrap();
        std::fs::write(d.join("Plan.sync-conflict-20261121-142440-7JJWLPP.md"), "zebrafish copy\n").unwrap();
        let v = Vault::open(&d).unwrap();
        let rels: Vec<String> = Snapshot::of(&v).notes.iter().map(|n| n.file.rel.to_string_lossy().into_owned()).collect();
        assert_eq!(rels, ["Plan.md"]);
    }

    // spec: QUERY-015
    #[test]
    fn a_search_of_an_unchanged_vault_reuses_the_snapshot_and_every_change_makes_a_new_one() {
        let (mut v, d) = vault("cache");
        let first = v.search_snapshot();
        assert!(Arc::ptr_eq(&first, &v.search_snapshot()), "nothing changed: the same snapshot");
        v.set_note_text(Path::new("A.md"), "alpha edited\n");
        let second = v.search_snapshot();
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(note(&second, "A.md").text, "alpha edited\n");
        assert_eq!(note(&first, "A.md").text, "alpha\n", "the old snapshot keeps its text");
        // the cache does not hold the note, so the next edit of it is not a copy
        let held = Arc::strong_count(&v.notes[Path::new("A.md")]);
        assert_eq!(held, 2, "the vault and the snapshot the test holds");
        drop(second);
        v.set_note_text(Path::new("A.md"), "alpha again\n");
        assert_eq!(note(&v.search_snapshot(), "A.md").text, "alpha again\n");
        // a rescan that finds a new file
        std::fs::write(d.join("C.md"), "gamma\n").unwrap();
        v.rescan();
        assert!(v.search_snapshot().notes.iter().any(|n| n.file.rel == Path::new("C.md")));
    }

    #[test]
    fn a_change_the_vault_did_not_clear_is_caught_by_the_stamp() {
        let (mut v, _d) = vault("stamp");
        let first = v.search_snapshot();
        v.generation += 1;
        assert!(!Arc::ptr_eq(&first, &v.search_snapshot()));
    }
}
