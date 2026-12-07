//! What the window works out from the whole vault and keeps while the vault does not change
//! (PERF-001): the backlinks and unlinked mentions of the open note, the task list and the number
//! of open tasks. Each is worked out when it is first asked for and again only when the vault's
//! `generation` (which every change of the index bumps), the vault itself or the note is another,
//! never for the next frame of the same state. The backlinks and unlinked mentions leave out the note
//! itself, so typing in it or saving it does not make them again (PERF-012, `Vault::generation_without`).

use crate::vault::Vault;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The notes that mention a note: (source, [(line number, line text)]).
pub type Mentions = Vec<(PathBuf, Vec<(usize, String)>)>;
/// Every task of the vault, sorted by note and line.
pub type Tasks = Vec<(PathBuf, crate::markdown::Task)>;

/// One vault in one state: which vault, which generation of it.
type State = (u64, u64);

fn state(v: &Vault) -> State {
    (v.uid, v.generation)
}

/// The state of the lists of `rel`, which do not depend on the text or times of `rel` itself (PERF-012).
fn state_for(v: &Vault, rel: &Path) -> State {
    (v.uid, v.generation_without(rel))
}

#[derive(Default)]
pub struct VaultCache {
    backlinks: Option<(State, PathBuf, Arc<Mentions>)>,
    unlinked: Option<(State, PathBuf, Arc<Mentions>)>,
    tasks: Option<(State, Arc<Tasks>, usize)>,
}

impl VaultCache {
    /// Something is kept (tests).
    #[cfg(test)]
    pub(crate) fn holds_anything(&self) -> bool {
        self.backlinks.is_some() || self.unlinked.is_some() || self.tasks.is_some()
    }

    /// The notes and drawings that link to `rel` ([`Vault::backlinks`]).
    pub fn backlinks(&mut self, v: &Vault, rel: &Path) -> Arc<Mentions> {
        match &self.backlinks {
            Some((s, r, m)) if *s == state_for(v, rel) && r == rel => m.clone(),
            _ => {
                let m = Arc::new(v.backlinks(rel));
                self.backlinks = Some((state_for(v, rel), rel.to_path_buf(), m.clone()));
                m
            }
        }
    }

    /// The notes that mention the name of `rel` without a link ([`Vault::unlinked_mentions`]).
    pub fn unlinked(&mut self, v: &Vault, rel: &Path) -> Arc<Mentions> {
        match &self.unlinked {
            Some((s, r, m)) if *s == state_for(v, rel) && r == rel => m.clone(),
            _ => {
                let m = Arc::new(v.unlinked_mentions(rel));
                self.unlinked = Some((state_for(v, rel), rel.to_path_buf(), m.clone()));
                m
            }
        }
    }

    /// Every task of the vault ([`Vault::all_tasks`]).
    pub fn tasks(&mut self, v: &Vault) -> Arc<Tasks> {
        self.tasks_and_open(v).0
    }

    /// How many tasks of the vault are open.
    pub fn open_tasks(&mut self, v: &Vault) -> usize {
        self.tasks_and_open(v).1
    }

    fn tasks_and_open(&mut self, v: &Vault) -> (Arc<Tasks>, usize) {
        match &self.tasks {
            Some((s, t, open)) if *s == state(v) => (t.clone(), *open),
            _ => {
                let t = Arc::new(v.all_tasks());
                let open = t.iter().filter(|(_, t)| t.open()).count();
                self.tasks = Some((state(v), t.clone(), open));
                (t, open)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(tag: &str, files: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
        let dir = test_dir::TestDir::new(&format!("vcache-{tag}"));
        for (p, t) in files {
            std::fs::write(dir.join(p), t).unwrap();
        }
        (Vault::open(&dir).unwrap(), dir)
    }

    // spec: PERF-001, EDIT-107
    #[test]
    fn perf_001_the_lists_are_made_once_per_vault_state_and_follow_every_change() {
        let (mut v, dir) = vault("once", &[("Alpha.md", "# Alpha\n- [ ] one\n"), ("B.md", "# B\nsee [[Alpha]]\n"), ("C.md", "I like a thing\n")]);
        let mut c = VaultCache::default();
        let a = Path::new("Alpha.md");
        let (b1, t1, u1) = (c.backlinks(&v, a), c.tasks(&v), c.unlinked(&v, a));
        assert!(Arc::ptr_eq(&b1, &c.backlinks(&v, a)) && Arc::ptr_eq(&t1, &c.tasks(&v)) && Arc::ptr_eq(&u1, &c.unlinked(&v, a)), "the next frame gets the same lists");
        assert_eq!((b1.len(), c.open_tasks(&v), u1.len()), (1, 1, 0));
        // another note is another list
        assert!(!Arc::ptr_eq(&b1, &c.backlinks(&v, Path::new("B.md"))));
        let b1 = c.backlinks(&v, a);
        // an edit of the vault is seen by all three
        std::fs::write(dir.join("C.md"), "# C\n[[Alpha]]\n- [ ] two\n- [x] done\nand a mention of Alpha in text\n").unwrap();
        v.rescan();
        let (b2, t2) = (c.backlinks(&v, a), c.tasks(&v));
        assert!(!Arc::ptr_eq(&b1, &b2) && !Arc::ptr_eq(&t1, &t2));
        assert_eq!((b2.len(), c.open_tasks(&v), t2.len()), (2, 2, 3));
        assert_eq!(c.unlinked(&v, a).iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), [PathBuf::from("C.md")]);
        // a change on disk, found by the rescan
        std::fs::write(dir.join("B.md"), "# B\nnothing\n- [ ] three\n").unwrap();
        v.rescan();
        assert_eq!((c.backlinks(&v, a).len(), c.open_tasks(&v)), (1, 3));
        // a rename that rewrites the links, and a deletion
        v.rename(a, Path::new("Z.md"), true).unwrap();
        assert_eq!(c.backlinks(&v, Path::new("Z.md")).len(), 1);
        assert_eq!(c.backlinks(&v, a).len(), 0);
        v.trash(Path::new("C.md")).unwrap();
        assert_eq!((c.backlinks(&v, Path::new("Z.md")).len(), c.open_tasks(&v)), (0, 2));
        // another vault with the same generation is not the same state
        let (v2, _dir2) = vault("other", &[("Alpha.md", "# Alpha\n- [ ] x\n- [ ] y\n- [ ] z\n")]);
        let mut c2 = VaultCache::default();
        assert_eq!(c2.open_tasks(&v), 2);
        v.generation = v2.generation;
        assert_eq!(c2.open_tasks(&v2), 3, "the same generation of another vault");
    }

    fn files3() -> [(&'static str, &'static str); 4] {
        [("Alpha.md", "# Alpha\nbody\n"), ("B.md", "# B\nsee [[Alpha]]\n"), ("C.md", "talks of Alpha here\n"), ("D.md", "# D\nnothing\n")]
    }

    // spec: PERF-012
    #[test]
    fn perf_012_typing_in_the_note_keeps_its_lists_also_for_a_link_a_tag_and_a_save() {
        let (mut v, dir) = vault("own", &files3());
        let (mut c, a) = (VaultCache::default(), Path::new("Alpha.md"));
        let (b0, u0) = (c.backlinks(&v, a), c.unlinked(&v, a));
        assert_eq!((b0.len(), u0.len()), (1, 1));
        for text in ["# Alpha\nbody x\n", "# Alpha\nbody xy [[D]]\n", "# Alpha\nbody xy [[D]] #tag\n", "# Alpha\n- [ ] task [[Nowhere]]\n"] {
            v.set_note_text(a, text);
            let (b, u) = (c.backlinks(&v, a), c.unlinked(&v, a));
            assert!(Arc::ptr_eq(&b0, &b) && Arc::ptr_eq(&u0, &u), "no search ran for {text:?}");
        }
        // the real save path, with the times it refreshes
        let base = crate::vault::Stamp::of(&std::fs::read_to_string(dir.join(a)).unwrap());
        v.save_checked(a, "# Alpha\nsaved\n", base).unwrap();
        assert!(Arc::ptr_eq(&b0, &c.backlinks(&v, a)) && Arc::ptr_eq(&u0, &c.unlinked(&v, a)), "a save searches nothing");
        // the tasks follow every key as before
        let t = c.tasks(&v);
        v.set_note_text(a, "# Alpha\n- [ ] more\n");
        assert!(!Arc::ptr_eq(&t, &c.tasks(&v)));
    }

    // spec: PERF-012
    #[test]
    fn perf_012_a_change_of_another_note_or_of_the_vault_makes_the_lists_again() {
        let (mut v, dir) = vault("other", &files3());
        let (mut c, a) = (VaultCache::default(), Path::new("Alpha.md"));
        v.set_note_text(a, "# Alpha\nx\n");
        let (b0, u0) = (c.backlinks(&v, a), c.unlinked(&v, a));
        // typing in another note: the list is made again and is right
        v.edit_note(Path::new("D.md"), |_| Some("# D\nAlpha is mentioned and [[Alpha]]\n".into())).unwrap();
        let (b1, u1) = (c.backlinks(&v, a), c.unlinked(&v, a));
        assert!(!Arc::ptr_eq(&b0, &b1) && !Arc::ptr_eq(&u0, &u1));
        assert_eq!((b1.len(), u1.len()), (2, 2));
        // typing in A afterwards keeps those lists
        v.set_note_text(a, "# Alpha\nxy\n");
        assert!(Arc::ptr_eq(&b1, &c.backlinks(&v, a)) && Arc::ptr_eq(&u1, &c.unlinked(&v, a)));
        // a plain key in another note that adds a mention
        v.edit_note(Path::new("B.md"), |_| Some("# B\nsee [[Alpha]] and Alpha\n".into())).unwrap();
        assert_eq!(c.unlinked(&v, a).len(), 3);
        // a new note, a deleted note, a renamed note
        v.create_file(Path::new("N.md"), "[[Alpha]]\n").unwrap();
        assert_eq!(c.backlinks(&v, a).len(), 3);
        v.trash(Path::new("N.md")).unwrap();
        assert_eq!(c.backlinks(&v, a).len(), 2);
        v.rename(Path::new("D.md"), Path::new("E.md"), true).unwrap();
        assert!(c.backlinks(&v, a).iter().any(|(p, _)| p == Path::new("E.md")));
        v.rename(a, Path::new("Zeta.md"), true).unwrap();
        assert_eq!(c.backlinks(&v, Path::new("Zeta.md")).len(), 2);
        assert!(c.backlinks(&v, a).is_empty());
        // a change on disk found by a scan, as the file watcher's rescan does
        std::fs::write(dir.join("C.md"), "nothing\n").unwrap();
        let scan = v.scan_input().run();
        v.apply_scan(scan).unwrap();
        let before = c.unlinked(&v, Path::new("Zeta.md")).len();
        std::fs::write(dir.join("C.md"), "talks of Zeta here\n").unwrap();
        v.rescan();
        assert_eq!(c.unlinked(&v, Path::new("Zeta.md")).len(), before + 1);
    }

    // spec: PERF-012
    #[test]
    fn perf_012_alternating_between_notes_never_reuses_a_list_from_before_the_other_edit() {
        let (mut v, _dir) = vault("alt", &files3());
        let (mut c, a, d) = (VaultCache::default(), Path::new("Alpha.md"), Path::new("D.md"));
        v.set_note_text(a, "# Alpha\n1\n");
        let ba = c.backlinks(&v, a);
        v.set_note_text(a, "# Alpha\n12\n"); // a list made in the run is kept later in it
        assert!(Arc::ptr_eq(&ba, &c.backlinks(&v, a)));
        // D edits to link A, then A again
        v.set_note_text(d, "# D\n[[Alpha]]\n");
        v.set_note_text(a, "# Alpha\n123\n");
        let after = c.backlinks(&v, a);
        assert!(!Arc::ptr_eq(&ba, &after) && after.len() == 2, "the list from before D's edit is not reused");
        v.set_note_text(d, "# D\n[[Alpha]] again\n");
        v.set_note_text(a, "# Alpha\n1234\n");
        v.set_note_text(d, "# D\nno link\n");
        v.set_note_text(a, "# Alpha\n12345\n");
        assert_eq!(c.backlinks(&v, a).len(), 1);
        // switching between the notes: each list is its own
        assert_eq!(c.backlinks(&v, d).len(), 0);
        assert_eq!(c.backlinks(&v, a).len(), 1);
    }

    // spec: PERF-012
    #[test]
    fn perf_012_a_changed_alias_of_the_note_makes_its_lists_again_and_a_title_keeps_them() {
        let (mut v, _dir) = vault("alias", &[("Alpha.md", "# Alpha\n"), ("B.md", "the Beta thing and Gamma\n")]);
        let (mut c, a) = (VaultCache::default(), Path::new("Alpha.md"));
        assert_eq!(c.unlinked(&v, a).len(), 0);
        v.set_note_text(a, "---\naliases: [Beta]\n---\n# Alpha\n");
        assert_eq!(c.unlinked(&v, a).len(), 1, "the alias is found");
        v.set_note_text(a, "---\naliases: [Beta]\n---\n# Alpha typed\n");
        let kept = c.unlinked(&v, a);
        assert!(Arc::ptr_eq(&kept, &c.unlinked(&v, a)));
        v.set_note_text(a, "---\naliases: [Gamma]\n---\n# Alpha typed\n");
        assert_eq!(c.unlinked(&v, a).len(), 1);
        assert!(!Arc::ptr_eq(&kept, &c.unlinked(&v, a)));
        // the title is shown, never matched: a title that equals a word in B changes neither list
        let (b, u) = (c.backlinks(&v, a), c.unlinked(&v, a));
        v.set_note_text(a, "---\naliases: [Gamma]\ntitle: Beta\n---\n# Alpha typed\n");
        assert_eq!(v.title_property_of(a), Some("Beta"));
        assert!(Arc::ptr_eq(&b, &c.backlinks(&v, a)) && Arc::ptr_eq(&u, &c.unlinked(&v, a)) && u.len() == 1);
    }
}
