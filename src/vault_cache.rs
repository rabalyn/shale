//! What the window works out from the whole vault and keeps while the vault does not change
//! (PERF-001): the backlinks and unlinked mentions of the open note, the task list and the number
//! of open tasks. Each is worked out when it is first asked for and again only when the vault's
//! `generation` (which every change of the index bumps), the vault itself or the note is another,
//! never for the next frame of the same state. The backlinks and unlinked mentions leave out the note
//! itself, so typing in it or saving it does not make them again (PERF-012, `Vault::generation_without`).
//! The unlinked mentions read the text of every note, so they are searched on a thread (PERF-088).

use crate::properties::{external_links, ExternalLink};
use crate::vault::{MentionSearch, Vault};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

/// The notes that mention a note: (source, [(line number, line text)]).
pub type Mentions = Vec<(PathBuf, Vec<(usize, String)>)>;
/// Every task of the vault, sorted by note and line.
pub type Tasks = Vec<(PathBuf, crate::markdown::Task)>;

/// The links of a note as the Links panel shows them (PERF-062): the notes the links go to, the links to notes that are not there with
/// the files that have the name they point at, and the links to files outside the vault.
#[derive(Default)]
pub struct Outgoing {
    /// (the text shown, the note it goes to)
    pub linked: Vec<(String, PathBuf)>,
    pub missing: Vec<Missing>,
    /// (the text shown, the target)
    pub outside: Vec<(String, String)>,
    /// the web and mail addresses of the note's text (LINK-095)
    pub external: Vec<ExternalLink>,
}

/// A link to a note that is not there.
pub struct Missing {
    pub display: String,
    pub target: String,
    /// the files of the vault that have the name a path link points at (LINK-012)
    pub candidates: Vec<PathBuf>,
}

/// One vault in one state: which vault, which generation of it.
type State = (u64, u64);

fn state(v: &Vault) -> State {
    (v.uid, v.generation)
}

/// The state of the lists of `rel`, which do not depend on the text or times of `rel` itself (PERF-012).
fn state_for(v: &Vault, rel: &Path) -> State {
    (v.uid, v.generation_without(rel))
}

/// The unlinked mentions of one note in one state of the vault: found, or being searched.
struct Unlinked {
    state: State,
    rel: PathBuf,
    search: Search,
}

enum Search {
    Running(Running),
    Found(Arc<Mentions>),
}

/// A search on its thread. Dropping it, for another note or state or with the vault, ends it.
struct Running {
    result: Receiver<Result<Result<Mentions, String>, String>>,
    cancel: Arc<AtomicBool>,
}

impl Running {
    fn start(search: MentionSearch) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let result = crate::jobs::spawn(move || crate::jobs::catch_job(crate::job_failure::Job::Search, || search.run(&flag)), crate::jobs::wake_window);
        Running { result, cancel }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct VaultCache {
    backlinks: Option<(State, PathBuf, Arc<Mentions>)>,
    unlinked: Option<Unlinked>,
    /// how many mention searches were started (tests, PERF-088)
    #[cfg(test)]
    searches: usize,
    tasks: Option<(State, Arc<Tasks>, usize)>,
    /// the open tasks of every note but one (or of all, with none), for the state of the lists of that note (PERF-032)
    open_outside: Option<(State, Option<PathBuf>, usize)>,
    /// the open tasks of the open note, for the vault, the note and the `epoch` of the panels that read its text (PERF-062)
    open_in: Option<(u64, PathBuf, u64, usize)>,
    /// the links of the open note, for the same key
    outgoing: Option<(u64, PathBuf, u64, Arc<Outgoing>)>,
}

impl VaultCache {
    /// Something is kept (tests).
    #[cfg(test)]
    pub(crate) fn holds_anything(&self) -> bool {
        self.backlinks.is_some() || self.unlinked.is_some() || self.tasks.is_some() || self.open_outside.is_some() || self.open_in.is_some() || self.outgoing.is_some()
    }

    /// The notes, drawings and diagrams that link to `rel` ([`Vault::backlinks_shown`]).
    pub fn backlinks(&mut self, v: &Vault, rel: &Path) -> Arc<Mentions> {
        match &self.backlinks {
            Some((s, r, m)) if *s == state_for(v, rel) && r == rel => m.clone(),
            _ => {
                let m = Arc::new(v.backlinks_shown(rel));
                self.backlinks = Some((state_for(v, rel), rel.to_path_buf(), m.clone()));
                m
            }
        }
    }

    /// The links of `rel` as the Links panel shows them, made again when the panels' `epoch` moves, not at every key (PERF-062,
    /// `panel_settle`).
    pub fn outgoing(&mut self, v: &Vault, rel: &Path, epoch: u64) -> Arc<Outgoing> {
        match &self.outgoing {
            Some((uid, r, e, o)) if *uid == v.uid && r == rel && *e == epoch => o.clone(),
            _ => {
                let (linked, missing): (Vec<_>, Vec<_>) = v.outgoing(rel).into_iter().partition(|o| o.2.is_some());
                let linked = linked.into_iter().filter_map(|(display, _, r)| r.map(|r| (display, r))).collect();
                let missing = missing.into_iter().map(|(display, target, _)| Missing { candidates: v.fix_candidates(&target, Some(rel)), display, target }).collect();
                let external = v.notes.get(rel).map(|n| external_links(&n.text)).unwrap_or_default();
                let o = Arc::new(Outgoing { linked, missing, outside: v.outgoing_outside(rel), external });
                self.outgoing = Some((v.uid, rel.to_path_buf(), epoch, o.clone()));
                o
            }
        }
    }

    /// The notes that mention the name of `rel` without a link ([`Vault::mention_search`]); `None` while they are searched.
    /// A search starts when the note or the state of the vault is another, and ends the one before (PERF-088).
    pub fn unlinked(&mut self, v: &Vault, rel: &Path) -> Option<Arc<Mentions>> {
        let state = state_for(v, rel);
        if self.unlinked.as_ref().is_some_and(|u| u.state == state && u.rel == rel) {
            self.poll();
        } else {
            let search = match v.mention_search(rel) {
                Some(s) => {
                    #[cfg(test)]
                    {
                        self.searches += 1;
                    }
                    Search::Running(Running::start(s))
                }
                None => Search::Found(Arc::default()),
            };
            self.unlinked = Some(Unlinked { state, rel: rel.to_path_buf(), search });
        }
        match &self.unlinked {
            Some(Unlinked { search: Search::Found(m), .. }) => Some(m.clone()),
            _ => None,
        }
    }

    /// Takes in the result of the search, if it is there. A search that failed found nothing (`jobs::catch_job` reports it).
    pub fn poll(&mut self) {
        let Some(u) = self.unlinked.as_mut() else { return };
        let Search::Running(r) = &u.search else { return };
        let found = match r.result.try_recv() {
            Ok(result) => result.and_then(|found| found).unwrap_or_default(),
            Err(TryRecvError::Disconnected) => Vec::new(),
            Err(TryRecvError::Empty) => return,
        };
        u.search = Search::Found(Arc::new(found));
    }

    /// A mention search whose result was not taken in yet.
    #[cfg(test)]
    pub(crate) fn searching(&self) -> bool {
        matches!(self.unlinked, Some(Unlinked { search: Search::Running(_), .. }))
    }

    /// Every task of the vault ([`Vault::all_tasks`]).
    pub fn tasks(&mut self, v: &Vault) -> Arc<Tasks> {
        self.tasks_and_open(v).0
    }

    /// Every task of the vault and how many are open: for the task view, which shows the list.
    pub fn tasks_with_open(&mut self, v: &Vault) -> (Arc<Tasks>, usize) {
        self.tasks_and_open(v)
    }

    /// How many tasks of the vault are open, for the status bar (PERF-032): counted without making the list. The tasks of every
    /// note but `current` are kept for the state in which only the text and times of `current` change ([`state_for`]), so a key typed
    /// into it reads the tasks of that one note and no other; a task ticked, added or removed there is counted at once, and a change
    /// of any other note, a new, deleted or renamed note and a change from disk make the count again. The tasks of `current` itself are
    /// read when the panels' `epoch` moves (PERF-062, `panel_settle`), not at every key.
    pub fn open_tasks(&mut self, v: &Vault, current: Option<&Path>, epoch: u64) -> usize {
        let state = current.map_or_else(|| self::state(v), |rel| state_for(v, rel));
        let outside = match &self.open_outside {
            Some((s, c, n)) if *s == state && c.as_deref() == current => *n,
            _ => {
                let n = v.open_tasks_outside(current);
                self.open_outside = Some((state, current.map(Path::to_path_buf), n));
                n
            }
        };
        outside + current.map_or(0, |rel| self.open_in_note(v, rel, epoch))
    }

    fn open_in_note(&mut self, v: &Vault, rel: &Path, epoch: u64) -> usize {
        match &self.open_in {
            Some((uid, r, e, n)) if *uid == v.uid && r == rel && *e == epoch => *n,
            _ => {
                let n = v.open_tasks_in(rel);
                self.open_in = Some((v.uid, rel.to_path_buf(), epoch, n));
                n
            }
        }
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

    /// The unlinked mentions once their search has ended.
    fn found(c: &mut VaultCache, v: &Vault, rel: &Path) -> Arc<Mentions> {
        let mut out = None;
        crate::ui_test_support::poll_until("the mention search", || {
            out = c.unlinked(v, rel);
            out.is_some()
        });
        out.expect("poll_until returns when it is there")
    }

    // spec: PERF-001, EDIT-107
    #[test]
    fn perf_001_the_lists_are_made_once_per_vault_state_and_follow_every_change() {
        let (mut v, dir) = vault("once", &[("Alpha.md", "# Alpha\n- [ ] one\n"), ("B.md", "# B\nsee [[Alpha]]\n"), ("C.md", "I like a thing\n")]);
        let mut c = VaultCache::default();
        let a = Path::new("Alpha.md");
        let (b1, t1, u1) = (c.backlinks(&v, a), c.tasks(&v), found(&mut c, &v, a));
        assert!(Arc::ptr_eq(&b1, &c.backlinks(&v, a)) && Arc::ptr_eq(&t1, &c.tasks(&v)) && Arc::ptr_eq(&u1, &found(&mut c, &v, a)), "the next frame gets the same lists");
        assert_eq!((b1.len(), c.open_tasks(&v, None, v.generation), u1.len()), (1, 1, 0));
        // another note is another list
        assert!(!Arc::ptr_eq(&b1, &c.backlinks(&v, Path::new("B.md"))));
        let b1 = c.backlinks(&v, a);
        // an edit of the vault is seen by all three
        std::fs::write(dir.join("C.md"), "# C\n[[Alpha]]\n- [ ] two\n- [x] done\nand a mention of Alpha in text\n").unwrap();
        v.rescan();
        let (b2, t2) = (c.backlinks(&v, a), c.tasks(&v));
        assert!(!Arc::ptr_eq(&b1, &b2) && !Arc::ptr_eq(&t1, &t2));
        assert_eq!((b2.len(), c.open_tasks(&v, None, v.generation), t2.len()), (2, 2, 3));
        assert_eq!(found(&mut c, &v, a).iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), [PathBuf::from("C.md")]);
        // a change on disk, found by the rescan
        std::fs::write(dir.join("B.md"), "# B\nnothing\n- [ ] three\n").unwrap();
        v.rescan();
        assert_eq!((c.backlinks(&v, a).len(), c.open_tasks(&v, None, v.generation)), (1, 3));
        // a rename that rewrites the links, and a deletion
        v.rename(crate::git::TreeGuard::shared_test(), a, Path::new("Z.md"), true).unwrap();
        assert_eq!(c.backlinks(&v, Path::new("Z.md")).len(), 1);
        assert_eq!(c.backlinks(&v, a).len(), 0);
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("C.md")).unwrap();
        assert_eq!((c.backlinks(&v, Path::new("Z.md")).len(), c.open_tasks(&v, None, v.generation)), (0, 2));
        // another vault with the same generation is not the same state
        let (v2, _dir2) = vault("other", &[("Alpha.md", "# Alpha\n- [ ] x\n- [ ] y\n- [ ] z\n")]);
        let mut c2 = VaultCache::default();
        assert_eq!(c2.open_tasks(&v, None, v.generation), 2);
        v.generation = v2.generation;
        assert_eq!(c2.open_tasks(&v2, None, v2.generation), 3, "the same generation of another vault");
    }

    fn files3() -> [(&'static str, &'static str); 4] {
        [("Alpha.md", "# Alpha\nbody\n"), ("B.md", "# B\nsee [[Alpha]]\n"), ("C.md", "talks of Alpha here\n"), ("D.md", "# D\nnothing\n")]
    }

    // spec: PERF-012
    #[test]
    fn perf_012_typing_in_the_note_keeps_its_lists_also_for_a_link_a_tag_and_a_save() {
        let (mut v, dir) = vault("own", &files3());
        let (mut c, a) = (VaultCache::default(), Path::new("Alpha.md"));
        let (b0, u0) = (c.backlinks(&v, a), found(&mut c, &v, a));
        assert_eq!((b0.len(), u0.len()), (1, 1));
        for text in ["# Alpha\nbody x\n", "# Alpha\nbody xy [[D]]\n", "# Alpha\nbody xy [[D]] #tag\n", "# Alpha\n- [ ] task [[Nowhere]]\n"] {
            v.set_note_text(a, text);
            let (b, u) = (c.backlinks(&v, a), found(&mut c, &v, a));
            assert!(Arc::ptr_eq(&b0, &b) && Arc::ptr_eq(&u0, &u), "no search ran for {text:?}");
        }
        // the real save path, with the times it refreshes
        let base = crate::vault::Stamp::of(&std::fs::read_to_string(dir.join(a)).unwrap());
        v.save_checked(crate::git::TreeGuard::shared_test(), a, "# Alpha\nsaved\n", base).unwrap();
        assert!(Arc::ptr_eq(&b0, &c.backlinks(&v, a)) && Arc::ptr_eq(&u0, &found(&mut c, &v, a)), "a save searches nothing");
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
        let (b0, u0) = (c.backlinks(&v, a), found(&mut c, &v, a));
        // typing in another note: the list is made again and is right
        v.edit_note(crate::git::TreeGuard::shared_test(), Path::new("D.md"), |_| Some("# D\nAlpha is mentioned and [[Alpha]]\n".into())).unwrap();
        let (b1, u1) = (c.backlinks(&v, a), found(&mut c, &v, a));
        assert!(!Arc::ptr_eq(&b0, &b1) && !Arc::ptr_eq(&u0, &u1));
        assert_eq!((b1.len(), u1.len()), (2, 2));
        // typing in A afterwards keeps those lists
        v.set_note_text(a, "# Alpha\nxy\n");
        assert!(Arc::ptr_eq(&b1, &c.backlinks(&v, a)) && Arc::ptr_eq(&u1, &found(&mut c, &v, a)));
        // a plain key in another note that adds a mention
        v.edit_note(crate::git::TreeGuard::shared_test(), Path::new("B.md"), |_| Some("# B\nsee [[Alpha]] and Alpha\n".into())).unwrap();
        assert_eq!(found(&mut c, &v, a).len(), 3);
        // a new note, a deleted note, a renamed note
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("N.md"), "[[Alpha]]\n").unwrap();
        assert_eq!(c.backlinks(&v, a).len(), 3);
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("N.md")).unwrap();
        assert_eq!(c.backlinks(&v, a).len(), 2);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("D.md"), Path::new("E.md"), true).unwrap();
        assert!(c.backlinks(&v, a).iter().any(|(p, _)| p == Path::new("E.md")));
        v.rename(crate::git::TreeGuard::shared_test(), a, Path::new("Zeta.md"), true).unwrap();
        assert_eq!(c.backlinks(&v, Path::new("Zeta.md")).len(), 2);
        assert!(c.backlinks(&v, a).is_empty());
        // a change on disk found by a scan, as the file watcher's rescan does
        std::fs::write(dir.join("C.md"), "nothing\n").unwrap();
        let scan = v.scan_input().run();
        v.apply_scan(scan).unwrap();
        let before = found(&mut c, &v, Path::new("Zeta.md")).len();
        std::fs::write(dir.join("C.md"), "talks of Zeta here\n").unwrap();
        v.rescan();
        assert_eq!(found(&mut c, &v, Path::new("Zeta.md")).len(), before + 1);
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
        assert_eq!(found(&mut c, &v, a).len(), 0);
        v.set_note_text(a, "---\naliases: [Beta]\n---\n# Alpha\n");
        assert_eq!(found(&mut c, &v, a).len(), 1, "the alias is found");
        v.set_note_text(a, "---\naliases: [Beta]\n---\n# Alpha typed\n");
        let kept = found(&mut c, &v, a);
        assert!(Arc::ptr_eq(&kept, &found(&mut c, &v, a)));
        v.set_note_text(a, "---\naliases: [Gamma]\n---\n# Alpha typed\n");
        assert_eq!(found(&mut c, &v, a).len(), 1);
        assert!(!Arc::ptr_eq(&kept, &found(&mut c, &v, a)));
        // the title is shown, never matched: a title that equals a word in B changes neither list
        let (b, u) = (c.backlinks(&v, a), found(&mut c, &v, a));
        v.set_note_text(a, "---\naliases: [Gamma]\ntitle: Beta\n---\n# Alpha typed\n");
        assert_eq!(v.title_property_of(a), Some("Beta"));
        assert!(Arc::ptr_eq(&b, &c.backlinks(&v, a)) && Arc::ptr_eq(&u, &found(&mut c, &v, a)) && u.len() == 1);
    }
    fn paths(m: &Mentions) -> Vec<&Path> {
        m.iter().map(|(p, _)| p.as_path()).collect()
    }

    // spec: PERF-088
    #[test]
    fn perf_088_the_search_runs_off_the_window_and_starts_once_however_many_frames_ask() {
        let (v, _dir) = vault("frames", &files3());
        let (mut c, a) = (VaultCache::default(), Path::new("Alpha.md"));
        assert!(c.unlinked(&v, a).is_none(), "the asking frame does not wait for the search");
        assert!(c.searching());
        assert_eq!(paths(&found(&mut c, &v, a)), [Path::new("C.md")]);
        assert!(!c.searching());
        for _ in 0..50 {
            assert!(c.unlinked(&v, a).is_some());
        }
        assert_eq!(c.searches, 1);
    }

    // spec: PERF-088
    #[test]
    fn perf_088_the_result_for_another_note_or_an_older_state_is_thrown_away() {
        let (mut v, _dir) = vault(
            "stale",
            &[
                (
                    "Alpha.md", "# Alpha
",
                ),
                (
                    "Beta.md", "# Beta
",
                ),
                (
                    "C.md",
                    "talks of Alpha
",
                ),
                (
                    "D.md",
                    "talks of Beta
",
                ),
            ],
        );
        let (mut c, a, b) = (VaultCache::default(), Path::new("Alpha.md"), Path::new("Beta.md"));
        // another note is opened before the first result is taken in
        assert!(c.unlinked(&v, a).is_none());
        assert!(c.unlinked(&v, b).is_none());
        assert_eq!(paths(&found(&mut c, &v, b)), [Path::new("D.md")]);
        // another note changes before the result is taken in
        assert!(c.unlinked(&v, a).is_none());
        v.set_note_text(
            Path::new("D.md"),
            "talks of Beta and Alpha
",
        );
        assert!(c.unlinked(&v, a).is_none(), "the search of the older state is not shown");
        assert_eq!(paths(&found(&mut c, &v, a)), [Path::new("C.md"), Path::new("D.md")]);
        assert_eq!(c.searches, 4);
    }

    // spec: PERF-088, PERF-012
    #[test]
    fn perf_088_typing_in_the_open_note_starts_no_search_however_large_the_vault() {
        for notes in [10usize, 200] {
            let (mut v, _dir) = vault(
                "typing",
                &[(
                    "Alpha.md", "# Alpha
",
                )],
            );
            for i in 0..notes {
                v.create_file(crate::git::TreeGuard::shared_test(), Path::new(&format!("n{i}.md")), "Übung\n").unwrap();
            }
            let (mut c, a) = (VaultCache::default(), Path::new("Alpha.md"));
            found(&mut c, &v, a);
            for key in 0..30 {
                v.set_note_text(a, &format!("# Alpha\n{key}\n"));
                assert!(c.unlinked(&v, a).is_some());
            }
            assert_eq!(c.searches, 1, "{notes} notes");
        }
    }

    /// The open tasks the way the task list counts them.
    fn listed_open(v: &Vault) -> usize {
        v.all_tasks().iter().filter(|(_, t)| t.open()).count()
    }

    fn counted() -> usize {
        crate::vault::TASK_NOTES_COUNTED.with(std::cell::Cell::get)
    }

    const OPEN: &str = "# Open\nprose here\n- [ ] a\n- [ ] b\n- [/] c\n- [-] d\n- [x] e\n";

    fn many_notes(tag: &str) -> (Vault, test_dir::TestDir) {
        let dir = test_dir::TestDir::new(&format!("vcache-{tag}"));
        std::fs::write(dir.join("Open.md"), OPEN).unwrap();
        for n in 0..30 {
            std::fs::write(dir.join(format!("Note {n:02}.md")), format!("# Note {n}\n- [ ] one\n- [x] two\n- [ ] three\n")).unwrap();
        }
        (Vault::open(&dir).unwrap(), dir)
    }

    // spec: PERF-032
    #[test]
    fn perf_032_a_key_in_the_open_note_reads_the_tasks_of_that_note_only() {
        let (mut v, _dir) = many_notes("keys");
        let (mut c, open) = (VaultCache::default(), Path::new("Open.md"));
        assert_eq!(c.open_tasks(&v, Some(open), v.generation), 3 + 60, "in progress and plain open tasks count, a cancelled and a done one do not");
        assert_eq!(c.open_tasks(&v, Some(open), v.generation), listed_open(&v));
        for k in 0..6 {
            v.set_note_text(open, &format!("{OPEN}and typed {}\n", "x".repeat(k + 1)));
            let before = counted();
            assert_eq!(c.open_tasks(&v, Some(open), v.generation), 63);
            assert_eq!(c.open_tasks(&v, Some(open), v.generation), 63);
            assert_eq!(counted() - before, 1, "a count reads the open note and no other, and not again for the same epoch (key {k})");
        }
        // a save
        let base = crate::vault::Stamp::of(&std::fs::read_to_string(v.abs(open)).unwrap());
        v.save_checked(crate::git::TreeGuard::shared_test(), open, OPEN, base).unwrap();
        let before = counted();
        assert_eq!(c.open_tasks(&v, Some(open), v.generation), 63);
        assert_eq!(counted() - before, 1, "a save reads the open note only");
        // without an open note every note is read, once for the state
        let before = counted();
        assert_eq!((c.open_tasks(&v, None, v.generation), c.open_tasks(&v, None, v.generation)), (63, 63));
        assert_eq!(counted() - before, 31, "the notes with tasks, once");
    }

    // spec: PERF-032
    #[test]
    fn perf_032_a_ticked_added_or_removed_task_changes_the_count_at_once() {
        let (mut v, _dir) = many_notes("tick");
        let (mut c, open) = (VaultCache::default(), Path::new("Open.md"));
        assert_eq!(c.open_tasks(&v, Some(open), v.generation), 63);
        for (text, want) in [
            ("# Open\n- [x] a\n- [ ] b\n", 61),
            ("# Open\n- [x] a\n- [ ] b\n- [ ] new\n- [ ] newer\n", 63),
            ("# Open\n- [ ] b\n", 61),
            ("# Open\nno tasks left\n", 60),
            ("# Open\n- [-] cancelled\n", 60),
            ("# Open\n- [/] started\n- [ ] x [[Note 00]] #tag\n", 62),
        ] {
            v.set_note_text(open, text);
            assert_eq!(c.open_tasks(&v, Some(open), v.generation), want, "{text:?}");
            assert_eq!(want, listed_open(&v));
        }
    }

    // spec: PERF-032
    #[test]
    fn perf_032_another_note_a_rename_a_new_and_a_deleted_note_a_change_from_disk_and_a_vault_switch_count_again() {
        let (mut v, dir) = many_notes("changes");
        let (mut c, open) = (VaultCache::default(), Path::new("Open.md"));
        let mut check = |v: &Vault, what: &str| {
            let want = listed_open(v);
            assert_eq!((c.open_tasks(v, Some(open), v.generation), c.open_tasks(v, None, v.generation), c.open_tasks(v, Some(Path::new("Note 03.md")), v.generation)), (want, want, want), "{what}");
            want
        };
        assert_eq!(check(&v, "first"), 63);
        v.set_note_text(open, "# Open\n- [ ] typed\n");
        assert_eq!(check(&v, "typing"), 61);
        // typing in another note while the first stays open
        v.set_note_text(Path::new("Note 05.md"), "# Note 5\n- [ ] changed\n");
        assert_eq!(check(&v, "another note"), 60);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Note 06.md"), Path::new("Renamed.md"), true).unwrap();
        assert_eq!(check(&v, "renamed"), 60);
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Fresh.md"), "- [ ] 1\n- [ ] 2\n").unwrap();
        assert_eq!(check(&v, "new"), 62);
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("Note 07.md")).unwrap();
        assert_eq!(check(&v, "deleted"), 60);
        std::fs::write(dir.join("Note 08.md"), "no task now\n").unwrap();
        v.rescan();
        assert_eq!(check(&v, "changed on disk"), 58);
        std::fs::write(dir.join("Open.md"), "- [ ] from disk\n- [ ] too\n- [ ] and this\n").unwrap();
        v.rescan();
        assert_eq!(check(&v, "the open note changed on disk"), 60);
        // another vault: the count of the first is not given for it, whatever the counters
        let (v2, _dir2) = vault("switch", &[("Open.md", "- [ ] only\n")]);
        assert_eq!(c.open_tasks(&v2, Some(open), v2.generation), 1);
        assert_eq!(c.open_tasks(&v2, None, v2.generation), 1);
    }

    // spec: LINK-095, PERF-062
    #[test]
    fn link_095_the_addresses_are_worked_out_once_per_epoch() {
        let (mut v, _dir) = vault("external", &[("Open.md", "https://one.example\n")]);
        let (open, mut c) = (Path::new("Open.md"), VaultCache::default());
        let first = c.outgoing(&v, open, 1);
        v.set_note_text(open, "https://one.example https://two.example\n");
        // the break: in `outgoing` leave the `epoch` out of the key check (the second is never made), or work the addresses out on every call
        assert!(Arc::ptr_eq(&first, &c.outgoing(&v, open, 1)));
        assert_eq!(first.external.len(), 1);
        assert_eq!(c.outgoing(&v, open, 2).external.len(), 2);
    }

    // spec: PERF-062
    #[test]
    fn perf_062_the_links_and_the_open_notes_tasks_are_kept_per_epoch() {
        let (mut v, _dir) = vault("epoch", &[("Open.md", "[[B]] [[Ghost]] \n- [ ] one\n"), ("B.md", "# B\n")]);
        let (open, mut c) = (Path::new("Open.md"), VaultCache::default());
        let first = c.outgoing(&v, open, 1);
        assert_eq!((first.linked.len(), first.missing.len()), (1, 1), "a note and a link to a note that is not there");
        assert_eq!(first.missing[0].target, "Ghost");
        assert_eq!(c.open_tasks(&v, Some(open), 1), 1);
        // keys typed: the vault changes at every key, the epoch of the panels does not
        v.set_note_text(open, "[[B]] [[Ghost]] [[Ghost two]] \n- [ ] one\n- [ ] two\n");
        assert!(Arc::ptr_eq(&first, &c.outgoing(&v, open, 1)), "the links of the epoch are the links that were made");
        assert_eq!(c.open_tasks(&v, Some(open), 1), 1, "and so is the count of the open note's tasks");
        // the panels update
        let second = c.outgoing(&v, open, 2);
        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(second.missing.iter().map(|m| m.target.as_str()).collect::<Vec<_>>(), ["Ghost", "Ghost two"]);
        assert_eq!(c.open_tasks(&v, Some(open), 2), 2);
        // another note and another vault are not given the links of this one
        assert!(!Arc::ptr_eq(&second, &c.outgoing(&v, Path::new("B.md"), 2)));
        let (v2, _dir2) = vault("epoch-other", &[("Open.md", "[[Nowhere]]\n")]);
        assert_eq!(c.outgoing(&v2, open, 2).missing.len(), 1, "another vault, the same epoch");
        assert_eq!(c.outgoing(&v2, open, 2).linked.len(), 0);
    }
}
