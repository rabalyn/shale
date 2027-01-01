//! Undo history of the notes for vim-lite (EDIT-021) and its files in the vault (EDIT-022), with
//! no UI.
//!
//! A history belongs to a note (its vault path), not to a tab, so tabs of the same note share it.
//! It stores steps as small edits (a char range, the text that went and the text that came), found
//! by comparing the text at the last checkpoint with the text now; the only full copy is the "last
//! known text". Vim-lite checkpoints before every command of normal and visual mode, so an insert
//! session (and any change from outside vim-lite) becomes one step.

#[cfg(test)]
mod away_tests;
mod disk;

pub use disk::{clear_files, prune_files, stats_of_files};

use crate::vault::outside::OutsideVersions;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

/// How many steps a note keeps.
pub const MAX_STEPS: usize = 200;

/// How long after a change the history is written (EDIT-022), in seconds.
pub const DEBOUNCE: u64 = 3;

/// One step: at char index `at`, `removed` was replaced by `inserted`; `time` is when it was made
/// (unix seconds).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub at: usize,
    pub removed: String,
    pub inserted: String,
    #[serde(default)]
    pub time: u64,
}

/// What a step did to the text when it was undone or redone: at char `at`, `removed` chars were replaced by `inserted`
/// ones; `landing` is where vim puts the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    pub at: usize,
    pub removed: usize,
    pub inserted: usize,
    pub landing: usize,
}

impl Edit {
    /// The edit that turns `old` into `new`, from their common prefix and suffix.
    fn between(old: &str, new: &str, time: u64) -> Edit {
        let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
        let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let max_suffix = a.len().min(b.len()) - prefix;
        let suffix = a.iter().rev().zip(b.iter().rev()).take(max_suffix).take_while(|(x, y)| x == y).count();
        let (mut at, mut removed, mut inserted): (usize, Vec<char>, Vec<char>) = (prefix, a[prefix..a.len() - suffix].to_vec(), b[prefix..b.len() - suffix].to_vec());
        // a pure insertion or deletion is ambiguous when its text repeats the text before it
        // ("one\nt|hree" gaining "wo\nt"): put it as far left as it goes, where a person made it
        let pure = if removed.is_empty() {
            Some(&mut inserted)
        } else if inserted.is_empty() {
            Some(&mut removed)
        } else {
            None
        };
        if let Some(moved) = pure {
            while at > 0 && moved.last() == a.get(at - 1) {
                moved.rotate_right(1);
                at -= 1;
            }
        }
        Edit { at, removed: removed.iter().collect(), inserted: inserted.iter().collect(), time }
    }

    fn reversed(&self) -> Edit {
        Edit { at: self.at, removed: self.inserted.clone(), inserted: self.removed.clone(), time: self.time }
    }

    /// Replace `removed` by `inserted` in `text`, which must have `removed` at `at`.
    fn apply(&self, text: &mut String) {
        let byte = |n: usize| text.char_indices().nth(n).map(|(i, _)| i).unwrap_or(text.len());
        let (a, b) = (byte(self.at), byte(self.at + self.removed.chars().count()));
        text.replace_range(a..b, &self.inserted);
    }

    /// Where the cursor goes after the edit: its start, on the first character of the text that
    /// came when that starts with a line break (so a restored last line is not left behind). A
    /// redone deletion of whole lines puts it on the line that took their place, as vim does;
    /// an undone one (an `o` taken back) leaves it on the line above, where the `o` was typed.
    /// What the edit just applied to `text` did: for the cursor of the editor (EDIT-196).
    fn moved(&self, redo: bool, text: &str) -> Moved {
        Moved { at: self.at, removed: self.removed.chars().count(), inserted: self.inserted.chars().count(), landing: self.landing(redo).min(text.chars().count()) }
    }

    fn landing(&self, redo: bool) -> usize {
        let breaks = |s: &str| s.starts_with('\n') && s.chars().count() > 1;
        let skip = breaks(&self.inserted) || (redo && self.inserted.is_empty() && breaks(&self.removed));
        self.at + usize::from(skip)
    }
}

/// The undo and redo steps of one note.
#[derive(Default, Debug)]
pub struct History {
    undo: VecDeque<Edit>,
    redo: Vec<Edit>,
    /// the text at the last checkpoint (or after the last undo / redo)
    known: Option<String>,
    /// the stamp of `known` as it was read from the file, and whether the file of the history did not say that the note's version of then
    /// is kept, until the first save asks for both (DATA-047)
    started_from: Option<(crate::vault::Stamp, bool)>,
    /// the time of the frame (unix seconds), set by `Histories::of`; stamps new steps
    now: u64,
    /// since when the history differs from its file (EDIT-022); `None`: nothing to write
    dirty: Option<u64>,
    /// the file is from a newer Shale or could not be read: never written
    locked: bool,
    /// the last write failed (and was reported)
    failed: bool,
    /// asked for while the folder of the vault was not there: nothing of its file was read, so it is read before anything is written (DATA-050)
    unread: bool,
}

impl History {
    fn touch(&mut self) {
        self.dirty.get_or_insert(self.now);
    }

    /// Drop the steps older than `keep_days` (`None`: forever, EDIT-022); true when some went.
    fn prune(&mut self, now: u64, keep_days: Option<u32>) -> bool {
        let Some(oldest) = disk::oldest_kept(now, keep_days) else { return false };
        let before = self.undo.len() + self.redo.len();
        self.undo.retain(|e| e.time >= oldest);
        self.redo.retain(|e| e.time >= oldest);
        self.undo.len() + self.redo.len() < before
    }

    fn is_empty(&self) -> bool {
        self.undo.is_empty() && self.redo.is_empty()
    }

    /// How many steps there are to undo and to redo.
    #[cfg(test)]
    pub(crate) fn steps(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// The stamp of the text the history ended with when it was read from its file, and whether that file left it open whether the note
    /// holds a version that is kept: both once. A note that is saved with another base was changed while the history was not looking (by
    /// another program while Shale was closed), and so is one whose version was not known to be kept when Shale was left. The file of the
    /// history can lag behind Shale's own last save, when Shale was closed in the middle of typing: the file history then holds those bytes
    /// already, and with the history off one copy more goes to the trash. That is accepted (DATA-047).
    pub(crate) fn take_start(&mut self) -> Option<(crate::vault::Stamp, bool)> {
        self.started_from.take()
    }

    /// Before the first save asked: the file of the history has to go on saying that the version is not known to be kept. So it does too
    /// when the history has meanwhile taken another text than it ended with when read, which is a change made while Shale was closed.
    fn start_unkept(&self) -> bool {
        self.started_from.is_some_and(|(stamp, unkept)| unkept || self.known.as_deref().map(crate::vault::Stamp::of) != Some(stamp))
    }

    /// The version of the note's file was kept: the file of the history may still say that it is not, so it is written again (DATA-047).
    pub(crate) fn outside_kept(&mut self) {
        self.touch();
    }

    /// Record what changed since the last checkpoint as one step.
    pub fn checkpoint(&mut self, text: &str) {
        match &self.known {
            Some(k) if k == text => return,
            Some(k) => {
                self.undo.push_back(Edit::between(k, text, self.now));
                if self.undo.len() > MAX_STEPS {
                    self.undo.pop_front();
                }
                self.redo.clear();
                self.touch();
            }
            None => {}
        }
        self.known = Some(text.to_string());
    }

    /// The text changed from `old` to `new` without a step of the person's: a save added `created:` and
    /// `modified:` to the front matter (VAULT-045). The steps after the changed place move with the text,
    /// and no step is made for the change, so one undo does not take the properties away.
    ///
    /// A save never ends a step (EDIT-021): when the text typed since the last checkpoint lies wholly behind the changed place, the same
    /// change is made to the text of the checkpoint, so the typing goes on as the same step and, when it ends, holds what was typed and
    /// nothing of the save. Only when the typing touches or comes before the changed place (typing in the front matter itself) the typing
    /// so far is a step first.
    pub fn rebase(&mut self, old: &str, new: &str) {
        let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
        let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let max_suffix = a.len().min(b.len()) - prefix;
        let suffix = a.iter().rev().zip(b.iter().rev()).take(max_suffix).take_while(|(x, y)| x == y).count();
        let (end, delta) = (a.len() - suffix, b.len() as isize - a.len() as isize);
        // the checkpoint holds the old text up to the end of the changed place: what was typed since is behind it
        let behind = self.known.as_deref().filter(|k| *k != old).filter(|k| k.chars().take(end).eq(a[..end].iter().copied()));
        let known_after: String = match behind {
            Some(k) => k.chars().take(prefix).chain(b[prefix..b.len() - suffix].iter().copied()).chain(k.chars().skip(end)).collect(),
            None => {
                self.checkpoint(old);
                new.to_string()
            }
        };
        // what was put in (a pure insertion, as when the properties are new): a step that starts right there takes it along
        let put: String = if end == prefix { b[prefix..b.len() - suffix].iter().collect() } else { String::new() };
        // the last step reaches over the changed place (an edit of the front matter and of the text below it in one step, as a capture makes
        // it): what the save put in is part of what the step inserted, so an undo takes it away with the rest
        if let Some(e) = self.undo.back_mut().filter(|e| e.at < prefix && e.at + e.inserted.chars().count() >= end) {
            let ins: Vec<char> = e.inserted.chars().collect();
            let new: String = ins[..prefix - e.at].iter().chain(&b[prefix..b.len() - suffix]).chain(&ins[end - e.at..]).collect();
            e.inserted = new;
        }
        for e in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if e.at > end || (e.at == end && put.is_empty()) {
                e.at = e.at.saturating_add_signed(delta);
            } else if e.at == end {
                e.inserted.insert_str(0, &put);
            }
        }
        self.known = Some(known_after);
        self.touch();
    }

    /// Undo the last step in `text`; returns the char index for the cursor (never past the end of
    /// the text), `None` when there is nothing to undo.
    pub fn undo(&mut self, text: &mut String) -> Option<usize> {
        self.undo_step(text).map(|m| m.landing)
    }

    /// Redo the last undone step in `text`; returns the char index for the cursor (never past the
    /// end of the text).
    pub fn redo(&mut self, text: &mut String) -> Option<usize> {
        self.redo_step(text).map(|m| m.landing)
    }

    /// [`History::undo`], with what the step did to the text.
    pub fn undo_step(&mut self, text: &mut String) -> Option<Moved> {
        self.checkpoint(text);
        let back = self.undo.pop_back()?.reversed();
        back.apply(text);
        self.known = Some(text.clone());
        let moved = back.moved(false, text);
        self.redo.push(back.reversed());
        self.touch();
        Some(moved)
    }

    /// [`History::redo`], with what the step did to the text.
    pub fn redo_step(&mut self, text: &mut String) -> Option<Moved> {
        self.checkpoint(text);
        let again = self.redo.pop()?;
        again.apply(text);
        self.known = Some(text.clone());
        let moved = again.moved(true, text);
        self.undo.push_back(again);
        self.touch();
        Some(moved)
    }

    /// Take `text` as the text the history goes on from, when it knows none yet: the first typing in a note is a
    /// step of the changes from here (EDIT-196).
    pub fn seed(&mut self, text: &str) {
        if self.known.is_none() {
            self.known = Some(text.to_string());
        }
    }
}

/// Delete the history file of a note of the vault at `root` (tests of the archive, which has no window).
#[cfg(test)]
pub fn forget_on_disk(root: &Path, rel: &Path) {
    disk::remove(root, rel);
}

/// The histories of all notes, by vault path (app-level state). They are read from the vault when
/// a note's editor first asks for its history and written back by `tick` and `flush_all`.
#[derive(Debug)]
pub struct Histories {
    /// the vault folder; empty: nothing is read or written (tests of the editor)
    root: PathBuf,
    now: u64,
    /// how long steps are kept, in days (USE-020); `None`: forever
    keep_days: Option<u32>,
    by_note: HashMap<PathBuf, History>,
    problems: Vec<String>,
    /// the marks of the vault, which the files of the histories keep over a restart (DATA-047)
    outside: OutsideVersions,
}

impl Default for Histories {
    fn default() -> Self {
        Histories { root: PathBuf::new(), now: 0, keep_days: crate::config::CacheRetention::default().undo_days, by_note: HashMap::new(), problems: vec![], outside: OutsideVersions::default() }
    }
}

impl Histories {
    /// Switch to the vault at `root`: the histories of the vault being left are written first.
    /// Old files are not purged here, the cleanup of the caches does it (USE-017).
    pub fn open_vault(&mut self, root: &Path, now: u64) {
        self.flush_all();
        self.root = root.to_path_buf();
        self.now = now;
        self.by_note.clear();
        self.outside = OutsideVersions::default();
    }

    /// The marks of the vault opened with [`Histories::open_vault`].
    pub(crate) fn set_outside(&mut self, outside: OutsideVersions) {
        self.outside = outside;
    }

    /// The vault is closed (VAULT-036): the histories are written, then none is loaded and nothing
    /// is read or written until the next [`Histories::open_vault`].
    pub fn close(&mut self) {
        self.flush_all();
        self.root = PathBuf::new();
        self.by_note.clear();
        self.outside = OutsideVersions::default();
    }

    /// How many histories are loaded (tests).
    #[cfg(test)]
    pub(crate) fn loaded(&self) -> usize {
        self.by_note.len()
    }

    /// Follow the *keep for* setting of the undo histories (USE-020): the loaded histories lose
    /// the steps older than that at once, and what is read and written from now on follows it.
    pub fn set_keep_days(&mut self, days: Option<u32>) {
        if self.keep_days != days {
            self.keep_days = days;
            self.prune_loaded();
        }
    }

    /// Drop the steps older than the setting from the loaded histories (the cleanup, USE-017);
    /// a history that lost steps is written again.
    pub fn prune_loaded(&mut self) {
        let (now, keep) = (self.now, self.keep_days);
        for h in self.by_note.values_mut() {
            h.now = now;
            if h.prune(now, keep) {
                h.touch();
            }
        }
    }

    /// Forget every step of the loaded histories (Clear, USE-017). The files are deleted by the
    /// job; the text at the last checkpoint stays, so the next change is a step as before.
    pub fn clear_loaded(&mut self) {
        for h in self.by_note.values_mut() {
            h.undo.clear();
            h.redo.clear();
            h.dirty = None;
        }
    }

    /// Drop the history of one note, in memory and on disk: a deleted chat message must not come back by an undo (CHAT-444).
    pub fn forget_note(&mut self, rel: &Path) {
        self.by_note.remove(rel);
        if !self.root.as_os_str().is_empty() {
            disk::remove(&self.root, rel);
        }
    }

    /// Write every loaded history that has steps again: after a clear or prune ended, a step
    /// made and written while its job ran may have been deleted by it (USE-017).
    pub fn rewrite_loaded(&mut self) {
        for h in self.by_note.values_mut().filter(|h| !h.is_empty()) {
            h.touch();
        }
    }

    /// The history of the note `rel`: read from the vault the first time, an empty one for a note
    /// that has none yet. Steps made through it carry the time of the last `tick`.
    pub fn of(&mut self, rel: &Path) -> &mut History {
        let (root, now, keep) = (&self.root, self.now, self.keep_days);
        let problems = &mut self.problems;
        let h = self.by_note.entry(rel.to_path_buf()).or_insert_with(|| {
            if root.as_os_str().is_empty() {
                return History::default();
            }
            let (h, problem) = disk::read(root, rel, now, keep);
            problems.extend(problem);
            h
        });
        h.now = now;
        // (not while the last look refused the vault: a frame asks for histories, and only the scan looks at the disk then)
        if h.unread && !crate::vault::place::was_refused(root) {
            problems.extend(disk::read_again(root, rel, h, now, keep));
        }
        h
    }

    /// A frame at `now`: write the histories that changed more than `DEBOUNCE` seconds ago.
    pub fn tick(&mut self, now: u64) {
        self.now = now;
        self.flush(false);
    }

    /// Write every changed history now (a note closed, the app quits, the vault is left).
    pub fn flush_all(&mut self) {
        self.flush(true);
    }

    /// Some history has changes that are not written yet.
    #[cfg(test)]
    pub fn has_pending(&self) -> bool {
        self.by_note.values().any(|h| h.dirty.is_some())
    }

    /// How many seconds from `now` until the first history that waits is written (none: none waits):
    /// the due time the window wakes for (PERF-021).
    pub fn next_flush_in(&self, now: u64) -> Option<u64> {
        self.by_note.values().filter_map(|h| h.dirty).map(|since| (since + DEBOUNCE).saturating_sub(now)).min()
    }

    /// What went wrong since the last call, for the user.
    pub fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }

    fn flush(&mut self, force: bool) {
        if self.root.as_os_str().is_empty() {
            return;
        }
        let (now, keep) = (self.now, self.keep_days);
        for (rel, h) in &mut self.by_note {
            let Some(since) = h.dirty else { continue };
            if h.locked {
                h.dirty = None;
            } else if force || now >= since + DEBOUNCE {
                if h.unread {
                    self.problems.extend(disk::read_again(&self.root, rel, h, now, keep));
                    // (the folder is still away, or the file that is there now is not to be written: looked at again later)
                    if h.unread || h.locked {
                        h.dirty = Some(now);
                        continue;
                    }
                }
                let outside = self.outside.is_marked(rel) || h.start_unkept();
                match disk::write(&self.root, rel, h, outside, (now, keep), force) {
                    Ok(true) => (h.dirty, h.failed) = (None, false),
                    // a cleanup job holds the folder: stays dirty, tried again next frame
                    Ok(false) => {}
                    Err(e) => {
                        // kept in memory and tried again later; said once
                        h.dirty = Some(now);
                        // (a vault that is gone is told by the window, once for everything, DATA-050)
                        if !std::mem::replace(&mut h.failed, true) && !crate::vault::place::is_gone(&e) {
                            self.problems.push(format!("The undo history of “{}” could not be saved: {e}", rel.display()));
                        }
                    }
                }
            }
        }
    }

    /// A note or folder moved: its histories follow, and so do their files, also those of notes
    /// that were not opened this session (`map` gives the new path, if it moves).
    pub fn moved(&mut self, map: impl Fn(&Path) -> Option<PathBuf>) {
        let moving: Vec<(PathBuf, PathBuf)> = self.by_note.keys().filter_map(|k| map(k).map(|n| (k.clone(), n))).collect();
        let has_root = !self.root.as_os_str().is_empty();
        for (from, to) in moving {
            if let Some(mut h) = self.by_note.remove(&from) {
                if has_root {
                    // its file is taken away below: one that was never read is read first (DATA-050)
                    if h.unread {
                        self.problems.extend(disk::read_again(&self.root, &from, &mut h, self.now, self.keep_days));
                    }
                    if !h.unread {
                        disk::remove(&self.root, &from);
                    }
                }
                h.dirty = Some(self.now);
                self.by_note.insert(to, h);
            }
        }
        if has_root {
            disk::move_unloaded(&self.root, &map, &self.by_note);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::Stamp;
    use crate::vault_state::{self, UndoFile};

    /// A history that has seen `first`, then the later texts, one checkpoint each.
    fn after(texts: &[&str]) -> (History, String) {
        let mut h = History::default();
        for t in texts {
            h.checkpoint(t);
        }
        (h, texts.last().unwrap().to_string())
    }

    // spec: EDIT-021
    #[test]
    fn a_step_is_the_difference_between_two_checkpoints() {
        let e = Edit::between("one two three", "one 2 three", 7);
        assert_eq!(e, Edit { at: 4, removed: "two".into(), inserted: "2".into(), time: 7 });
        let e = Edit::between("aaa", "aa", 0);
        assert_eq!((e.at, e.removed.as_str(), e.inserted.as_str()), (0, "a", ""), "a repeat is taken at its first place");
        let e = Edit::between("one\nthree", "one\ntwo\nthree", 0);
        assert_eq!((e.at, e.inserted.as_str()), (3, "\ntwo"));
        let e = Edit::between("é ü ß", "é ü X ß", 0);
        assert_eq!((e.at, e.removed.as_str(), e.inserted.as_str()), (3, "", " X"), "characters, not bytes");
        let mut t = "é ü ß".to_string();
        e.apply(&mut t);
        assert_eq!(t, "é ü X ß");
        e.reversed().apply(&mut t);
        assert_eq!(t, "é ü ß");
    }

    // spec: EDIT-021
    #[test]
    fn undo_and_redo_walk_the_steps() {
        let (mut h, mut t) = after(&["a", "ab", "abc"]);
        assert_eq!(h.undo(&mut t), Some(2));
        assert_eq!(t, "ab");
        assert_eq!(h.undo(&mut t), Some(1));
        assert_eq!(t, "a");
        assert_eq!(h.undo(&mut t), None, "nothing older");
        assert_eq!(h.redo(&mut t), Some(1));
        assert_eq!(h.redo(&mut t), Some(2));
        assert_eq!(t, "abc");
        assert_eq!(h.redo(&mut t), None, "nothing newer");
    }

    // spec: EDIT-021
    #[test]
    fn a_new_change_drops_the_redo_steps() {
        let (mut h, mut t) = after(&["a", "ab", "abc"]);
        h.undo(&mut t);
        t.push('X');
        assert_eq!(h.redo(&mut t), None, "the change after the undo dropped the redo");
        assert_eq!(t, "abX");
        h.undo(&mut t);
        assert_eq!(t, "ab", "the new change is one step");
    }

    // spec: EDIT-021
    #[test]
    fn a_change_from_outside_is_a_step_of_its_own() {
        let (mut h, _) = after(&["one", "one two"]);
        let mut t = "ONE two".to_string(); // moved lines, a reload, another tab
        assert_eq!(h.undo(&mut t), Some(0));
        assert_eq!(t, "one two", "the outside change goes first");
        h.undo(&mut t);
        assert_eq!(t, "one");
    }

    // spec: EDIT-196
    #[test]
    fn edit_196_a_step_says_what_it_changed_and_a_seed_is_only_the_first_text_the_history_goes_on_from() {
        let mut h = History::default();
        // nothing is known: the seed is the text the first typing goes on from, and a later seed changes nothing
        h.seed("one");
        h.seed("other");
        let mut text = String::from("oneabc");
        h.checkpoint(&text);
        let m = h.undo_step(&mut text).expect("the typing is a step");
        assert_eq!((text.as_str(), m.at, m.removed, m.inserted), ("one", 3, 3, 0), "undone: the three characters left at 3");
        let m = h.redo_step(&mut text).expect("and it can be redone");
        assert_eq!((text.as_str(), m.at, m.removed, m.inserted), ("oneabc", 3, 0, 3), "redone: three characters came at 3");
        assert!(h.redo_step(&mut text).is_none());
    }

    // spec: EDIT-021
    #[test]
    fn only_the_last_200_steps_are_kept() {
        let mut h = History::default();
        let mut t = String::new();
        h.checkpoint(&t);
        for _ in 0..(MAX_STEPS + 20) {
            t.push('x');
            h.checkpoint(&t);
        }
        let mut n = 0;
        while h.undo(&mut t).is_some() {
            n += 1;
        }
        assert_eq!((n, t.len()), (MAX_STEPS, 20));
    }

    // spec: EDIT-021
    #[test]
    fn the_cursor_lands_on_a_restored_last_line() {
        let (mut h, mut t) = after(&["a\nb", "a"]);
        assert_eq!(h.undo(&mut t), Some(2), "on the b, not on the line break before it");
        assert_eq!(h.redo(&mut t), Some(1), "the end of the text, not past it (#539)");
        assert_eq!(t, "a");
        // a middle line deleted again: the cursor is on the line that came up
        let (mut h, mut t) = after(&["a\nb\nc", "a\nc"]);
        h.undo(&mut t);
        assert_eq!(h.redo(&mut t), Some(2));
        assert_eq!(t, "a\nc");
    }

    // spec: EDIT-021
    #[test]
    fn the_cursor_never_lands_past_the_end_of_the_text() {
        // found by a property (#539): a redone deletion of "\nü" left nothing to skip the break for
        let (mut h, mut t) = after(&["", "\n\u{fc}", ""]);
        h.undo(&mut t);
        assert_eq!(h.redo(&mut t), Some(0));
        assert_eq!(t, "");
    }

    // spec: EDIT-021
    #[test]
    fn histories_belong_to_the_path_and_follow_a_move() {
        let mut all = Histories::default();
        all.of(Path::new("a.md")).checkpoint("x");
        all.of(Path::new("a.md")).checkpoint("xy");
        assert_eq!(all.of(Path::new("b.md")).undo.len(), 0, "another note has its own");
        all.moved(|p| (p == Path::new("a.md")).then(|| PathBuf::from("c.md")));
        let mut t = "xy".to_string();
        assert_eq!(all.of(Path::new("c.md")).undo(&mut t), Some(1));
        assert_eq!(t, "x");
        assert_eq!(all.of(Path::new("a.md")).undo.len(), 0);
    }

    // --- the history in the vault (EDIT-022) ---

    const T0: u64 = 1_800_000_000;
    const DAY: u64 = 24 * 3600;

    fn vault(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("undo-{tag}"))
    }

    /// An app session on the vault at time `now`.
    fn session(root: &Path, now: u64) -> Histories {
        let mut all = Histories::default();
        all.open_vault(root, now);
        all
    }

    /// The history of `rel` after the texts, one checkpoint each, at `now`.
    fn typed(all: &mut Histories, rel: &str, texts: &[&str]) {
        for t in texts {
            all.of(Path::new(rel)).checkpoint(t);
        }
    }

    /// What the file of the history of `rel` says about a version that is not kept.
    fn flag(root: &Path, rel: &str) -> Option<bool> {
        vault_state::load::<UndoFile>(&disk::file_of(root, Path::new(rel))).value.outside
    }

    // spec: DATA-047, EDIT-022
    // the break: src/undo/disk.rs, write: replace `outside: Some(outside)` by `outside: None` (no file says anything)
    #[test]
    fn data_047_the_entry_goes_through_write_read_move_and_prune() {
        let root = vault("outside-entry");
        let (day, start) = (24 * 3600, 1_800_000_000);
        let marks = OutsideVersions::default();
        let mut a = session(&root, start);
        a.set_outside(marks.clone());
        a.set_keep_days(None);
        typed(&mut a, "a.md", &["x", "xy"]);
        a.tick(start + 40 * day);
        typed(&mut a, "a.md", &["xyz"]);
        a.flush_all();
        assert_eq!(flag(&root, "a.md"), Some(false));
        marks.mark(Path::new("a.md"));
        a.rewrite_loaded();
        a.flush_all();
        assert_eq!(flag(&root, "a.md"), Some(true));
        // read, and moved while nobody has loaded it
        let mut b = session(&root, start + 40 * day);
        b.moved(|p| (p == Path::new("a.md")).then(|| PathBuf::from("b.md")));
        assert_eq!(flag(&root, "b.md"), Some(true));
        disk::prune_files(&root, start + 40 * day, Some(30)).unwrap();
        assert_eq!(flag(&root, "b.md"), Some(true));
        // loaded, moved and written before anything asked
        b.set_keep_days(None);
        b.of(Path::new("b.md"));
        b.moved(|p| (p == Path::new("b.md")).then(|| PathBuf::from("c.md")));
        b.flush_all();
        assert_eq!(flag(&root, "c.md"), Some(true));
        assert_eq!(b.of(Path::new("c.md")).take_start(), Some((Stamp::of("xyz"), true)));
        b.of(Path::new("c.md")).outside_kept();
        b.flush_all();
        assert_eq!(flag(&root, "c.md"), Some(false));
    }

    fn files_in(root: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(root.join(".shale/undo")).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        v.sort();
        v
    }

    // spec: NET-016
    #[test]
    fn the_histories_of_a_synced_vault_are_written_outside_the_vault_and_read_back() {
        let (root, base) = (vault("outside-synced"), vault("outside-synced-base"));
        assert_eq!(crate::device_local::place(Some(crate::git::TreeGuard::shared_test()), &root, true, &base), None);
        let mut a = session(&root, T0);
        typed(&mut a, "n.md", &["a", "ab"]);
        a.flush_all();
        assert!(files_in(&root).is_empty(), "nothing in the vault's .shale/undo");
        let out = crate::device_local::local_dir(&root).join("undo");
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
        let mut t = "ab".to_string();
        assert_eq!(session(&root, T0 + 5).of(Path::new("n.md")).undo(&mut t), Some(1));
        // the cleanup of the cache looks there too
        assert_eq!(super::stats_of_files(&root).entries, 1);
    }

    // spec: EDIT-022, VAULT-004
    #[test]
    fn the_history_is_written_and_read_back_after_a_restart() {
        let root = vault("roundtrip");
        let mut a = session(&root, T0);
        typed(&mut a, "dir/a.md", &["a", "ab", "abc"]);
        let mut t = "abc".to_string();
        a.of(Path::new("dir/a.md")).undo(&mut t);
        a.flush_all();
        let names = files_in(&root);
        assert_eq!(names.len(), 1);
        assert!(names[0].len() == 21 && names[0].ends_with(".json"), "a hash as the name: {names:?}");
        let text = std::fs::read_to_string(root.join(".shale/undo").join(&names[0])).unwrap();
        assert!(text.contains("\"path\": \"dir/a.md\"") && text.contains("\"version\": 1"), "{text}");
        // the app restarts: undo and redo steps are there
        let mut b = session(&root, T0 + 60);
        let h = b.of(Path::new("dir/a.md"));
        assert_eq!(h.undo(&mut t), Some(1));
        assert_eq!(t, "a");
        assert_eq!(h.redo(&mut t), Some(1));
        assert_eq!(h.redo(&mut t), Some(2));
        assert_eq!(t, "abc");
    }

    // spec: EDIT-022
    #[test]
    fn the_hash_of_a_path_is_the_same_on_every_system() {
        assert_eq!(disk::fnv1a(""), 0xcbf2_9ce4_8422_2325, "the FNV-1a offset basis");
        assert_eq!(disk::fnv1a("a"), 0xaf63_dc4c_8601_ec8c, "a known FNV-1a value");
    }

    // spec: EDIT-022
    #[test]
    fn a_note_changed_while_shale_was_closed_gets_that_change_as_a_step() {
        let root = vault("outside");
        let mut a = session(&root, T0);
        typed(&mut a, "a.md", &["one", "one two"]);
        a.flush_all();
        let mut b = session(&root, T0 + 10);
        let mut t = "ONE two".to_string(); // edited in another program
        let h = b.of(Path::new("a.md"));
        assert_eq!(h.undo(&mut t), Some(0));
        assert_eq!(t, "one two", "the outside change is a step of its own");
        h.undo(&mut t);
        assert_eq!(t, "one");
    }

    // spec: EDIT-022
    #[test]
    fn steps_older_than_30_days_by_default_are_dropped_when_read_and_when_written() {
        let root = vault("retention-steps");
        let mut a = session(&root, T0);
        typed(&mut a, "a.md", &["a", "ab"]);
        a.tick(T0 + 20 * DAY);
        typed(&mut a, "a.md", &["abc"]);
        a.flush_all();
        // read 31 days after the first step: only the later one is left
        let mut b = session(&root, T0 + 31 * DAY);
        let mut t = "abc".to_string();
        let h = b.of(Path::new("a.md"));
        assert_eq!(h.undo(&mut t), Some(2));
        assert_eq!(h.undo(&mut t), None, "the step of day 0 is gone");
        // written 31 days after: the file holds no old step either
        let mut c = session(&root, T0 + 25 * DAY);
        typed(&mut c, "a.md", &["abcd"]);
        c.tick(T0 + 51 * DAY);
        c.flush_all();
        let mut d = session(&root, T0 + 51 * DAY);
        let mut t = "abcd".to_string();
        let h = d.of(Path::new("a.md"));
        assert_eq!(h.undo(&mut t), Some(3), "the step made on day 25 is 26 days old");
        assert_eq!(h.undo(&mut t), None, "the step of day 20 is 31 days old");
    }

    // spec: EDIT-022, USE-017
    #[test]
    fn opening_a_vault_deletes_no_file_and_forever_keeps_every_step() {
        let root = vault("retention-forever");
        let mut a = session(&root, T0);
        typed(&mut a, "old.md", &["a", "ab"]);
        a.flush_all();
        // a year later nothing is purged at the open: the cleanup of the caches does that
        let mut b = session(&root, T0 + 365 * DAY);
        assert_eq!(files_in(&root).len(), 1);
        // with 30 days the old steps are dropped on read, with "forever" they stay
        let mut t = "ab".to_string();
        assert_eq!(b.of(Path::new("old.md")).undo(&mut t), None);
        let mut c = Histories::default();
        c.set_keep_days(None);
        c.open_vault(&root, T0 + 365 * DAY);
        assert_eq!(c.of(Path::new("old.md")).undo(&mut t), Some(1), "forever: nothing is dropped");
    }

    // spec: EDIT-022, USE-020
    #[test]
    fn the_loaded_histories_follow_a_changed_keep_for_setting() {
        let root = vault("retention-setting");
        let mut a = Histories::default();
        a.set_keep_days(None);
        a.open_vault(&root, T0);
        typed(&mut a, "a.md", &["a", "ab"]);
        a.tick(T0 + 20 * DAY);
        typed(&mut a, "a.md", &["abc"]);
        a.tick(T0 + 40 * DAY);
        assert_eq!(a.of(Path::new("a.md")).undo.len(), 2, "forever keeps the step of day 0");
        a.set_keep_days(Some(30));
        assert_eq!(a.of(Path::new("a.md")).undo.len(), 1, "30 days: the step of day 0 is dropped from memory at once");
        assert!(a.has_pending(), "and the file is written without it");
        a.flush_all();
        a.set_keep_days(Some(10));
        assert!(a.of(Path::new("a.md")).undo.is_empty());
        a.flush_all();
        assert!(files_in(&root).is_empty(), "a history without steps has no file");
    }

    // spec: USE-017
    #[test]
    fn the_cleanup_helpers_empty_and_rewrite_the_loaded_histories() {
        let root = vault("loaded");
        let mut a = session(&root, T0);
        typed(&mut a, "a.md", &["a", "ab"]);
        a.flush_all();
        a.clear_loaded();
        assert!(!a.has_pending());
        let mut t = "ab".to_string();
        assert_eq!(a.of(Path::new("a.md")).undo(&mut t), None, "nothing to undo after a clear");
        typed(&mut a, "a.md", &["abc"]);
        assert_eq!(a.of(Path::new("a.md")).undo.len(), 1, "the text at the last checkpoint stays: the next change is a step");
        a.flush_all();
        let _ = std::fs::remove_file(super::disk::file_of(&root, Path::new("a.md")));
        a.rewrite_loaded();
        assert!(a.has_pending(), "a step that a running job deleted is written again");
        a.flush_all();
        assert_eq!(files_in(&root).len(), 1);
    }

    // spec: EDIT-022
    #[test]
    fn a_renamed_note_takes_its_file_along_loaded_or_not() {
        let root = vault("rename");
        let mut a = session(&root, T0);
        typed(&mut a, "a.md", &["a", "ab"]);
        typed(&mut a, "d/n.md", &["x", "xy"]);
        a.flush_all();
        // a.md is loaded in the session that renames it, d/n.md is not (its folder moves)
        let mut b = session(&root, T0 + 5);
        b.of(Path::new("a.md"));
        b.moved(|p| (p == Path::new("a.md")).then(|| PathBuf::from("b.md")));
        b.moved(|p| p.strip_prefix("d").ok().map(|r| Path::new("e").join(r)));
        b.flush_all();
        assert_eq!(files_in(&root).len(), 2, "{:?}", files_in(&root));
        assert!(!super::disk::file_of(&root, Path::new("a.md")).exists());
        assert!(!super::disk::file_of(&root, Path::new("d/n.md")).exists());
        let mut c = session(&root, T0 + 10);
        let mut t = "ab".to_string();
        assert_eq!(c.of(Path::new("b.md")).undo(&mut t), Some(1));
        assert_eq!(t, "a");
        let mut t = "xy".to_string();
        assert_eq!(c.of(Path::new("e/n.md")).undo(&mut t), Some(1));
        assert_eq!(c.of(Path::new("a.md")).undo.len(), 0);
        let text = std::fs::read_to_string(super::disk::file_of(&root, Path::new("e/n.md"))).unwrap();
        assert!(text.contains("\"path\": \"e/n.md\""), "{text}");
    }

    // spec: EDIT-022
    #[test]
    fn a_broken_file_is_set_aside_and_a_newer_one_is_never_overwritten() {
        let root = vault("broken");
        let file = super::disk::file_of(&root, Path::new("a.md"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{ not json").unwrap();
        let mut a = session(&root, T0);
        assert!(a.of(Path::new("a.md")).is_empty(), "an empty history");
        let problems = a.take_problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(files_in(&root).iter().any(|n| n.contains(".json.broken-")), "{:?}", files_in(&root));
        typed(&mut a, "a.md", &["a", "ab"]);
        a.flush_all();
        assert!(file.exists(), "the note starts over with a new file");
        // a file of a newer version is used but stays as it is
        let newer = br#"{"version": 99, "path": "n.md", "undo": [{"at": 0, "removed": "", "inserted": "x", "time": 1800000000}], "redo": [], "known": "x", "future": 1}"#;
        let nf = super::disk::file_of(&root, Path::new("n.md"));
        std::fs::write(&nf, newer).unwrap();
        let mut b = session(&root, T0);
        let mut t = "x".to_string();
        assert_eq!(b.of(Path::new("n.md")).undo(&mut t), Some(0), "used as far as understood");
        typed(&mut b, "n.md", &["xy"]);
        b.flush_all();
        assert_eq!(std::fs::read(&nf).unwrap(), newer);
        assert_eq!(b.take_problems().len(), 1);
    }

    // spec: CHAT-444
    #[test]
    fn a_forgotten_note_has_no_step_in_memory_or_on_disk_and_another_note_keeps_its_own() {
        let root = vault("forget");
        let mut a = session(&root, T0);
        typed(&mut a, "chat.md", &["hello", "hello hunter2"]);
        typed(&mut a, "other.md", &["x", "xy"]);
        a.flush_all();
        assert_eq!(files_in(&root).len(), 2);
        a.forget_note(Path::new("chat.md"));
        a.flush_all();
        assert_eq!(files_in(&root).len(), 1, "the file of the note is gone, not the other one");
        let mut text = "hello".to_string();
        assert_eq!(a.of(Path::new("chat.md")).undo(&mut text), None, "no step brings the text back");
        let mut b = session(&root, T0);
        let mut t = "xy".to_string();
        assert!(b.of(Path::new("other.md")).undo(&mut t).is_some(), "the other note keeps its steps");
        super::forget_on_disk(&root, Path::new("other.md"));
        assert!(files_in(&root).is_empty());
    }

    // spec: EDIT-022
    #[test]
    fn a_change_is_written_after_the_delay_and_when_flushed() {
        let root = vault("debounce");
        let mut a = session(&root, T0);
        typed(&mut a, "a.md", &["a", "ab"]);
        assert!(a.has_pending());
        a.tick(T0 + DEBOUNCE - 1);
        assert!(files_in(&root).is_empty(), "not yet");
        a.tick(T0 + DEBOUNCE);
        assert_eq!(files_in(&root).len(), 1, "written after the delay");
        assert!(!a.has_pending());
        // a later change, then the note is closed or the app quits: written at once
        typed(&mut a, "a.md", &["abc"]);
        a.flush_all();
        let mut b = session(&root, T0 + 100);
        assert_eq!(b.of(Path::new("a.md")).undo.len(), 2);
        // looking at a note without changing it writes nothing
        let mut c = session(&root, T0 + 200);
        c.of(Path::new("other.md")).checkpoint("text");
        assert!(!c.has_pending());
    }

    // spec: EDIT-022, USE-023
    #[test]
    fn a_running_cleanup_never_makes_the_window_wait_for_a_write() {
        let root = vault("busy");
        let mut a = session(&root, T0);
        typed(&mut a, "a.md", &["a", "ab"]);
        let job = super::disk::gate(&root);
        a.tick(T0 + DEBOUNCE);
        assert!(files_in(&root).is_empty(), "the job holds the folder: nothing written, no waiting");
        assert!(a.has_pending(), "still to be written");
        // another vault's folder is not held
        let other = vault("busy-other");
        let mut b = session(&other, T0);
        typed(&mut b, "b.md", &["b", "bc"]);
        b.tick(T0 + DEBOUNCE);
        assert_eq!(files_in(&other).len(), 1);
        drop(job);
        a.tick(T0 + DEBOUNCE + 1);
        assert_eq!(files_in(&root).len(), 1, "written once the job is done");
        assert!(!a.has_pending());
    }

    // spec: EDIT-022
    #[test]
    fn a_failed_write_keeps_the_history_in_memory_and_says_so_once() {
        let root = vault("failed");
        let mut a = session(&root, T0);
        typed(&mut a, "a.md", &["a", "ab"]);
        // the folder cannot be made: a file is in its place
        std::fs::create_dir_all(root.join(".shale")).unwrap();
        std::fs::write(root.join(".shale/undo"), "in the way").unwrap();
        a.tick(T0 + DEBOUNCE);
        a.tick(T0 + 2 * DEBOUNCE);
        a.flush_all();
        let problems = a.take_problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(a.has_pending(), "still to be written");
        let mut t = "ab".to_string();
        assert_eq!(a.of(Path::new("a.md")).undo(&mut t), Some(1), "the history is still there");
    }
    // spec: VAULT-045, EDIT-021
    #[test]
    fn properties_added_by_a_save_make_no_step_and_the_steps_move_with_the_text() {
        let mut h = History::default();
        let mut text = "one\ntwo".to_string();
        h.checkpoint(&text);
        text.push_str(" and three");
        h.checkpoint(&text);
        let stamped = format!("---\ncreated: x\n---\n{text}");
        h.rebase(&text, &stamped);
        let mut t = stamped.clone();
        assert_eq!(h.undo(&mut t), Some(stamped.chars().count() - " and three".chars().count()), "the cursor lands where the typing was");
        assert_eq!(t, "---\ncreated: x\n---\none\ntwo", "one undo takes the typing away, not the properties");
        assert_eq!(h.undo(&mut t), None, "and there is no step for the properties");
        h.redo(&mut t);
        assert_eq!(t, stamped);
    }

    // spec: VAULT-045, EDIT-021
    #[test]
    fn a_step_over_the_front_matter_and_the_text_below_takes_the_stamps_of_the_next_save_along() {
        let mut h = History::default();
        let mut text = "---\ntags: [a]\n---\nold\n".to_string();
        h.checkpoint(&text);
        let before = text.clone();
        text = "---\ntags: [a, b]\n---\nold\n\n- x\n".to_string();
        h.checkpoint(&text);
        let stamped = "---\ntags: [a, b]\ncreated: x\nmodified: y\n---\nold\n\n- x\n".to_string();
        h.rebase(&text, &stamped);
        let mut t = stamped.clone();
        h.undo(&mut t);
        assert_eq!(t, before, "one undo takes the whole step away");
        h.redo(&mut t);
        assert_eq!(t, stamped);
    }

    // spec: VAULT-045, EDIT-021
    #[test]
    fn a_step_that_replaced_the_whole_text_takes_the_properties_of_the_next_save_along() {
        let mut h = History::default();
        let mut text = "---\ncreated: x\n---\nold text".to_string();
        h.checkpoint(&text);
        text = "pasted over everything".to_string();
        h.checkpoint(&text);
        let stamped = format!("---\ncreated: y\n---\n{text}");
        h.rebase(&text, &stamped);
        let mut t = stamped;
        h.undo(&mut t);
        assert_eq!(t, "---\ncreated: x\n---\nold text", "no second front matter on top of the old one");
        h.redo(&mut t);
        assert_eq!(t, "---\ncreated: y\n---\npasted over everything");
    }

    /// The text of `h` after `text` is typed, undone once.
    fn undone(h: &mut History, text: &str) -> (String, Option<usize>) {
        let mut t = text.to_string();
        let at = h.undo(&mut t);
        (t, at)
    }

    // spec: EDIT-021, VAULT-045
    #[test]
    fn a_save_in_the_middle_of_typing_makes_no_step_and_the_typing_goes_on_as_one() {
        let mut h = History::default();
        h.checkpoint("one\ntwo");
        // typing since the checkpoint (not a step yet), then a save that adds the properties, then more typing
        let typed = "one\ntwo und drüben";
        let stamped = format!("---\ncreated: x\n---\n{typed}");
        h.rebase(typed, &stamped);
        let more = format!("{stamped} und mehr");
        let (t, _) = undone(&mut h, &more);
        assert_eq!(t, "---\ncreated: x\n---\none\ntwo", "one undo takes all of the typing away, from before and after the save, and leaves the properties");
        assert_eq!(undone(&mut h, &t).1, None, "no step of the save, and no second step of the typing");
        let mut t = t;
        h.redo(&mut t);
        assert_eq!(t, more, "and redo brings it all back");
    }

    // spec: EDIT-021, VAULT-045
    #[test]
    fn a_save_changes_the_checkpoint_the_same_way_as_the_text_so_a_crash_in_the_middle_of_a_step_loads_well() {
        let mut h = History::default();
        h.checkpoint("---\nmodified: a\n---\nbody");
        let typed = "---\nmodified: a\n---\nbody and more";
        let saved = "---\nmodified: bb\n---\nbody and more";
        h.rebase(typed, saved);
        // the stored text of the checkpoint holds the new properties: what the note differs by is only what was typed
        assert_eq!(h.known.as_deref(), Some("---\nmodified: bb\n---\nbody"));
        h.checkpoint(saved);
        assert_eq!(h.undo.back(), Some(&Edit { at: 25, removed: String::new(), inserted: " and more".into(), time: 0 }));
    }

    // spec: EDIT-021, VAULT-045
    #[test]
    fn a_save_with_no_checkpoint_yet_and_a_save_with_nothing_typed_make_no_step() {
        let mut h = History::default();
        h.rebase("typed", "---\nc: x\n---\ntyped");
        assert!(h.undo.is_empty(), "nothing was known: no step");
        assert_eq!(h.known.as_deref(), Some("---\nc: x\n---\ntyped"), "the new text is where the next typing goes on from");
        let (t, at) = undone(&mut h, "---\nc: x\n---\ntyped!");
        assert_eq!((t.as_str(), at), ("---\nc: x\n---\ntyped", Some(18)));
        let mut h = History::default();
        h.checkpoint("a");
        h.rebase("a", "---\nc: x\n---\na");
        assert!(h.undo.is_empty(), "nothing typed since the checkpoint: no step");
    }

    // spec: EDIT-021, VAULT-045
    #[test]
    fn a_save_puts_the_properties_before_the_typing_in_a_new_empty_note() {
        let mut h = History::default();
        h.checkpoint("");
        let stamps = "---\ncreated: x\nmodified: y\n---\n";
        h.rebase("hello", &format!("{stamps}hello"));
        let (t, at) = undone(&mut h, &format!("{stamps}hello world"));
        assert_eq!((t.as_str(), at), (stamps, Some(stamps.chars().count())), "the typing at the start of the note is behind the properties");
        assert_eq!(undone(&mut h, &t).1, None);
    }

    // spec: EDIT-021, VAULT-045
    #[test]
    fn typing_in_the_front_matter_itself_is_a_step_before_the_save_as_it_was() {
        let mut h = History::default();
        h.checkpoint("---\ntags: a\n---\nbody");
        let typed = "---\ntags: ab\n---\nbody";
        let saved = "---\ntags: ab\ncreated: x\n---\nbody";
        h.rebase(typed, saved);
        assert_eq!(h.undo.len(), 1, "the typing so far is a step of its own");
        let (t, _) = undone(&mut h, &format!("{saved}!"));
        assert_eq!(t, saved, "the typing after the save is the next step");
        let (t, _) = undone(&mut h, &t);
        assert_eq!(t, "---\ntags: a\ncreated: x\n---\nbody", "and the first one takes the b away, not the properties");
    }

    // spec: EDIT-021, VAULT-045
    #[test]
    fn a_step_that_reaches_over_the_changed_place_takes_the_stamps_along_while_typing_goes_on_behind_it() {
        let mut h = History::default();
        h.checkpoint("---\ntags: [a]\n---\nold\n");
        let capture = "---\ntags: [a, b]\n---\nold\n\n- x\n";
        h.checkpoint(capture);
        let typed = format!("{capture}more");
        let stamped = "---\ntags: [a, b]\ncreated: x\nmodified: y\n---\nold\n\n- x\nmore".to_string();
        h.rebase(&typed, &stamped);
        let (t, _) = undone(&mut h, &stamped);
        assert_eq!(t, "---\ntags: [a, b]\ncreated: x\nmodified: y\n---\nold\n\n- x\n", "the typing is the last step");
        let (t, _) = undone(&mut h, &t);
        assert_eq!(t, "---\ntags: [a]\n---\nold\n", "and the capture goes with its stamps");
    }

    // spec: EDIT-021, VAULT-045
    #[test]
    fn a_save_after_an_undo_moves_the_redo_steps_with_the_text() {
        let mut h = History::default();
        h.checkpoint("one\ntwo");
        h.checkpoint("one\ntwo and three");
        let (t, _) = undone(&mut h, "one\ntwo and three");
        assert_eq!(t, "one\ntwo");
        let stamped = format!("---\ncreated: x\n---\n{t}");
        h.rebase(&t, &stamped);
        let mut t = stamped.clone();
        h.redo(&mut t);
        assert_eq!(t, format!("{stamped} and three"));
    }
}
