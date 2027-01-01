//! The diagrams of the add-ons' file formats in the vault's link index (EXT-363, DRAW-016, #1439). **Nothing here reads a diagram file, and nothing here writes, moves or removes one** (a diagram is written by the editor's save, `app::diagram_save`).
//! The texts and links of a diagram come from the add-on's `diagram/index` (`extension::diagram`), through the window, as plain lines ([`crate::diagram_links`]); the vault only keeps them
//! like the lines of a drawing: a [`NoteIndex`] with links and what they resolve to, so that backlinks, the graph, the Outgoing panel and the search read a diagram like a drawing.
//!
//! **What stays apart from drawings.** A diagram is a file of the kind `Other`: `kind_of` is untouched. Its entries are in their own map, **not** in `Vault::drawings`, and the pairs
//! `linkers`/`plan_rewrites`/`repair_moved` never see them, so no routine that rewrites links can ever reach a diagram file (the links in diagrams are not rewritten on a rename; the message
//! names the diagrams that still point at the old name, [`Vault::diagram_plan`] and [`Vault::diagram_broken`]).
//!
//! **Which files are candidates.** The window tells the vault the suffixes the formats claim ([`Vault::set_diagram_suffixes`]); a scan then notes the candidates and their times as one number
//! ([`Vault::diagram_epoch`] moves when it changes), and drops the entry of a file that is gone. Nothing is hashed or read here, and a vault with no suffix does nothing at all.
//!
//! **An entry that is off** (the add-on is switched off, removed or its helper lacks the feature) is kept, if its last index is known, for the rename message only; it is in no backlink, no
//! graph, no list of links and no search.

use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};

/// A diagram as the index holds it.
#[derive(Clone, Debug, Default)]
pub struct DiagramEntry {
    /// The lines of the diagram with the links found in them and what they resolve to (`tasks`, `tags` and the rest stay empty).
    pub index: Arc<NoteIndex>,
    /// The id of the page of each line of `index.text`, so that a result opens the diagram at its page.
    pub pages: Vec<String>,
    /// The add-on of its format is on and usable: the entry counts everywhere. Off: it is kept for the rename message only.
    pub on: bool,
}

/// What the window knows of one diagram: its path, the lines of its index ([`crate::diagram_links::index_text`]) and whether its add-on is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub rel: PathBuf,
    pub text: String,
    /// The id of the page of each line of `text` ([`crate::diagram_links::PageLines`]).
    pub pages: Vec<String>,
    pub on: bool,
}

/// For each diagram with a link to a file that moves: its path after the move and which of its links (by number) must resolve to which path after it.
pub(super) type PointPlan = Vec<(PathBuf, Vec<(usize, PathBuf)>)>;

impl Vault {
    /// The suffixes the file formats claim (lower case): a file whose name ends with one is a diagram candidate. Called when the installed or switched-on add-ons change.
    pub fn set_diagram_suffixes(&mut self, mut suffixes: Vec<String>) {
        suffixes.sort();
        suffixes.dedup();
        if suffixes == self.diagram_suffixes {
            return;
        }
        self.diagram_suffixes = suffixes;
        let (print, present) = self.diagram_print_of(&self.files);
        self.diagram_print = print;
        self.diagram_epoch += 1;
        if self.prune_diagrams(&present) {
            self.bump_diagrams();
        }
    }

    /// A number that moves when a diagram candidate came, went or changed its time, or the suffixes changed: what the window looks at to know that its diagrams must be looked at again.
    pub fn diagram_epoch(&self) -> u64 {
        self.diagram_epoch
    }

    /// The candidates, in the order of the vault's files.
    pub fn diagram_candidates(&self) -> Vec<PathBuf> {
        self.files.iter().filter(|f| self.is_candidate(&f.rel)).map(|f| f.rel.clone()).collect()
    }

    /// The second wall of EXT-363: the writers of a note's text by path (`edit_note`, `write_rewrite`, `save_checked`, which every write of a note goes through) refuse the path of a diagram
    /// of an add-on's file format, whatever list the path came from (a lane, a query block, a task, a property, a mention). A diagram is only read.
    pub(super) fn refuse_diagram(&self, rel: &Path) -> io::Result<()> {
        if self.is_candidate(rel) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "a diagram is only read: Shale does not write it"));
        }
        Ok(())
    }

    /// Whether the name of `rel` ends with a suffix a file format claims (and is longer than it).
    pub(crate) fn is_candidate(&self, rel: &Path) -> bool {
        if self.diagram_suffixes.is_empty() {
            return false;
        }
        // (only a file of the kind `Text` or `Other`, the kinds `ShaleApp::open` asks the registry about: a note, drawing or base whose name ends with a claimed longer suffix, `x.plan.md`, is
        // none, so that candidates, the print and the guard of the writers agree, and the edits of a note always reach the disk)
        if !matches!(kind_of(rel), FileKind::Text | FileKind::Other) {
            return false;
        }
        let Some(name) = rel.file_name() else { return false };
        let name = name.to_string_lossy().to_ascii_lowercase();
        self.diagram_suffixes.iter().any(|s| name.len() > s.len() && name.ends_with(s.as_str()))
    }

    /// The candidates of `files` and their times as one number, and the set of them.
    fn diagram_print_of(&self, files: &[FileEntry]) -> (u64, HashSet<PathBuf>) {
        let mut hasher = DefaultHasher::new();
        let mut present = HashSet::new();
        for f in files.iter().filter(|f| self.is_candidate(&f.rel)) {
            (&f.rel, f.modified).hash(&mut hasher);
            present.insert(f.rel.clone());
        }
        (hasher.finish(), present)
    }

    /// A scan is merged and `files` is the new list: the epoch moves when the candidates or their times are not what they were, and the entry of a file that is gone is dropped (an entry
    /// of a file that only changed stays until the new index arrives, so nothing flickers). Whether an entry was dropped.
    pub(super) fn track_diagrams(&mut self, files: &[FileEntry]) -> bool {
        if self.diagram_suffixes.is_empty() {
            return false;
        }
        let (print, present) = self.diagram_print_of(files);
        if print != self.diagram_print {
            self.diagram_print = print;
            self.diagram_epoch += 1;
        }
        self.prune_diagrams(&present)
    }

    /// Forgets the entries of the paths that are not in `present`; whether there were any.
    fn prune_diagrams(&mut self, present: &HashSet<PathBuf>) -> bool {
        let before = self.diagrams.len();
        self.diagrams.retain(|k, _| present.contains(k));
        before != self.diagrams.len()
    }

    /// Something a list is made from changed: the search snapshot and the lists of the window are made again.
    fn bump_diagrams(&mut self) {
        self.snapshot.clear();
        self.generation += 1;
    }

    /// Puts what the window knows of some diagrams into the vault: a diagram whose lines and state are as they were stays as it is (nothing is parsed again), the others are made.
    /// A text that [`crate::diagram_links::check_text`] refuses and a path that is no candidate of the vault is no entry (and takes the entry it had away). Whether anything changed.
    pub fn put_diagrams(&mut self, found: Vec<Found>) -> bool {
        let mut changed = false;
        let mut fresh = Vec::new();
        for f in found {
            let valid = self.file_pos.contains_key(&f.rel) && self.is_candidate(&f.rel) && crate::diagram_links::check_lines(&crate::diagram_links::PageLines { text: f.text.clone(), pages: f.pages.clone() });
            if !valid {
                changed |= self.diagrams.remove(&f.rel).is_some();
            } else if !self.diagrams.get(&f.rel).is_some_and(|e| e.index.text == f.text && e.pages == f.pages && e.on == f.on) {
                let index = NoteIndex { text: f.text, ..NoteIndex::default() };
                self.diagrams.insert(f.rel.clone(), DiagramEntry { index: Arc::new(index), pages: f.pages, on: f.on });
                fresh.push(f.rel);
            }
        }
        for rel in &fresh {
            self.reparse_diagram(rel);
        }
        changed |= !fresh.is_empty();
        if changed {
            self.bump_diagrams();
        }
        changed
    }

    /// Sets whether the add-on of the diagram `rel` is on, keeping its entry as it is. Whether that changed anything.
    pub fn set_diagram_on(&mut self, rel: &Path, on: bool) -> bool {
        let changed = self.diagrams.get_mut(rel).is_some_and(|e| std::mem::replace(&mut e.on, on) != on);
        if changed {
            self.bump_diagrams();
        }
        changed
    }

    /// Takes the entries of these diagrams away (their index is not known any more). Whether there were any.
    pub fn forget_diagrams(&mut self, rels: &[PathBuf]) -> bool {
        let before = self.diagrams.len();
        for rel in rels {
            self.diagrams.remove(rel);
        }
        let changed = before != self.diagrams.len();
        if changed {
            self.bump_diagrams();
        }
        changed
    }

    /// Keeps the entries of the paths in `keep` and takes the rest away (an add-on was removed). Whether any went.
    pub fn retain_diagrams(&mut self, keep: &HashSet<PathBuf>) -> bool {
        let gone = self.prune_diagrams(keep);
        if gone {
            self.bump_diagrams();
        }
        gone
    }

    /// The links of one diagram and what they resolve to, read from its lines again.
    fn reparse_diagram(&mut self, rel: &Path) {
        let Some(e) = self.diagrams.get(rel) else { return };
        let links = markdown::find_links(&e.index.text);
        let resolved: Vec<Option<PathBuf>> = links.iter().map(|l| self.resolve(&l.target, Some(rel))).collect();
        if let Some(e) = self.diagrams.get_mut(rel) {
            let index = Arc::make_mut(&mut e.index);
            index.links = links;
            index.resolved = resolved;
        }
    }

    /// Every diagram again, after the names of the vault changed.
    pub(super) fn reparse_diagrams(&mut self) {
        let keys: Vec<PathBuf> = self.diagrams.keys().cloned().collect();
        for k in keys {
            self.reparse_diagram(&k);
        }
    }

    /// The index of a diagram that is on, to read like the one of a drawing.
    pub(super) fn diagram_index(&self, rel: &Path) -> Option<&NoteIndex> {
        self.diagrams.get(rel).filter(|e| e.on).map(|e| &*e.index)
    }

    /// The index of a diagram that is on, shared with a search snapshot (QUERY-015).
    pub fn diagram_note(&self, rel: &Path) -> Option<Arc<NoteIndex>> {
        self.diagrams.get(rel).filter(|e| e.on).map(|e| Arc::clone(&e.index))
    }

    /// The files each diagram that is on links to (resolved links only), for the linkage of a search snapshot: a diagram counts like a drawing.
    pub fn diagram_links(&self) -> impl Iterator<Item = (PathBuf, Vec<PathBuf>)> + '_ {
        self.diagrams.iter().filter(|(_, e)| e.on).map(|(rel, e)| (rel.clone(), e.index.resolved.iter().flatten().cloned().collect()))
    }

    /// Whether the last index of the diagram `rel` has a link to `file`, its add-on on or off (SEC-033).
    pub(crate) fn diagram_links_to(&self, rel: &Path, file: &Path) -> bool {
        self.diagrams.get(rel).is_some_and(|e| e.index.resolved.iter().flatten().any(|r| r == file))
    }

    /// The id of the page the line `line` (as the backlinks and the search count them) of the diagram `rel` belongs to, when the diagram is on: where a result opens the diagram.
    pub fn diagram_page_of_line(&self, rel: &Path, line: usize) -> Option<&str> {
        self.diagrams.get(rel).filter(|e| e.on).and_then(|e| e.pages.get(line)).map(String::as_str)
    }

    /// Whether the index holds the diagram `rel`, its add-on on or off: such a file is never edited from a panel.
    pub fn has_diagram(&self, rel: &Path) -> bool {
        self.diagrams.contains_key(rel)
    }

    /// Notes, drawings and the diagrams that are on, with their link index: what backlinks and the graph read. Not what a rename rewrites ([`Vault::linkers`] does not have the diagrams).
    pub(super) fn visible_readers(&self) -> impl Iterator<Item = (&PathBuf, &NoteIndex)> {
        let diagrams = self.diagrams.iter().filter(|(p, e)| e.on && !self.is_shadow_copy(p)).map(|(p, e)| (p, &*e.index));
        self.visible_linkers().chain(diagrams)
    }

    /// [`Vault::backlinks`] with the diagrams: the files that link to `rel`, each with the lines that do (for a diagram the line is `(page) text of the item`).
    pub fn backlinks_shown(&self, rel: &Path) -> Vec<(PathBuf, Vec<(usize, String)>)> {
        self.backlinks_among(rel, self.visible_readers())
    }

    /// The diagrams that are on and that `keep` chooses are nodes of the graph, in the order of the files; the edges come from their links like those of a drawing.
    pub(super) fn add_diagram_nodes(&self, nodes: &mut Vec<GraphNode>, idx: &mut HashMap<String, usize>, keep: &dyn Fn(&Path) -> bool) {
        for f in self.files.iter().filter(|f| self.diagrams.get(&f.rel).is_some_and(|e| e.on) && keep(&f.rel)) {
            idx.insert(rel_to_string(&f.rel), nodes.len());
            let file_time = f.modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
            nodes.push(GraphNode {
                key: rel_to_string(&f.rel),
                label: f.display_name(),
                rel: Some(f.rel.clone()),
                kind: FileKind::Drawing,
                day: crate::note_props::created_day(&f.rel, ""),
                modified_day: crate::note_props::modified_day("", file_time),
                ty: String::new(),
            });
        }
    }

    /// Before a move: for each diagram (on or off) the links whose target `moved` moves, with the path each must resolve to after it.
    pub(super) fn diagram_plan(&self, moved: &dyn Fn(&Path) -> Option<PathBuf>) -> PointPlan {
        let mut out = Vec::new();
        for (src, e) in &self.diagrams {
            let wanted: Vec<(usize, PathBuf)> = e.index.resolved.iter().enumerate().filter_map(|(i, r)| moved(r.as_ref()?).map(|new| (i, new))).collect();
            if !wanted.is_empty() {
                out.push((moved(src).unwrap_or_else(|| src.clone()), wanted));
            }
        }
        out
    }

    /// After a move (the entries of the moved diagrams are back, [`Vault::restore_diagrams`]): the diagrams of `plan` with a link that does not resolve to what it must now, by path order.
    /// Their links are not rewritten; they point at the old name.
    pub(super) fn diagram_broken(&self, plan: PointPlan) -> Vec<PathBuf> {
        let still = |src: &PathBuf, wanted: &[(usize, PathBuf)]| self.diagrams.get(src).is_some_and(|e| wanted.iter().any(|(i, new)| e.index.resolved.get(*i).and_then(|r| r.as_ref()) != Some(new)));
        let mut out: Vec<PathBuf> = plan.into_iter().filter(|(src, wanted)| still(src, wanted)).map(|(src, _)| src).collect();
        out.sort_by_cached_key(|p| sort_key(p));
        out
    }

    /// Before a move: the entries of the diagrams that move, by their new paths.
    pub(super) fn carry_diagrams(&self, moved: &dyn Fn(&Path) -> Option<PathBuf>) -> Vec<(PathBuf, DiagramEntry)> {
        self.diagrams.iter().filter_map(|(p, e)| moved(p).map(|to| (to, e.clone()))).collect()
    }

    /// After a move: the entries of the diagrams that moved are at their new paths (their links are resolved again), so nothing has to be read or asked of an add-on for a diagram that
    /// only has another name or place.
    pub(super) fn restore_diagrams(&mut self, carried: Vec<(PathBuf, DiagramEntry)>) {
        let mut any = false;
        for (to, entry) in carried {
            if self.file_pos.contains_key(&to) && self.is_candidate(&to) && !self.diagrams.contains_key(&to) {
                self.diagrams.insert(to.clone(), entry);
                self.reparse_diagram(&to);
                any = true;
            }
        }
        if any {
            self.bump_diagrams();
        }
    }
}

#[cfg(test)]
mod diagram_tests;
