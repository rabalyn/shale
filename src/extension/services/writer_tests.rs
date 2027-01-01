//! The background writer of the add-ons' layout notes (EXT-118, #1058): the call of the frame hands over and takes, the writer writes. The tests
//! wait for the writer with a condition variable (`Propose::wait_for_writer`), never with a sleep (DEV-041).

use super::folders::AccountFolders;
use super::propose::{Grant, Outcome, Propose, Pumped};
use crate::addons::layout_note::files::Fetch;
use crate::addons::layout_note::write::Change;
use crate::addons::layout_note::zammad_fixture::item;
use crate::addons::layout_note::zammad_layout;
use crate::git::TreeLock;
use crate::vault::Vault;
use serde_json::{json, Value};
use shale_source_protocol::{FileRequest, HttpRequest};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use test_dir::TestDir;

const LIMIT: Duration = test_dir::HANG_GUARD;

fn vault(tag: &str) -> (Vault, TestDir) {
    let d = TestDir::new(&format!("ext-writer-{tag}"));
    (Vault::open(&d).unwrap(), d)
}

fn grant() -> Grant {
    Grant { folders: vec!["addons".into()] }
}

fn layout_propose(fetch: Option<Arc<dyn Fetch>>) -> Arc<Propose> {
    Propose::with_layout("zammad", "Zammad", zammad_layout(), fetch, 1_000_000).unwrap()
}

fn params(id: u64) -> Value {
    json!({"account": "Work", "id": id.to_string(), "layout": item(id, &format!("Ticket {id}"))})
}

fn file_request(id: u64) -> FileRequest {
    FileRequest {
        key: "f".into(),
        section: "1".into(),
        name: "a.txt".into(),
        display: None,
        picture: false,
        content_id: None,
        url_tail: None,
        size: None,
        skip_repeat_below: None,
        request: HttpRequest { account: "Work".into(), method: "GET".into(), url: format!("https://z.example/f/{id}"), headers: vec![], body: None, follow: true, to_blob: true, from_input: None, from_output: None, tail_bytes: None },
    }
}

fn params_with_file(id: u64) -> Value {
    let mut p = item(id, &format!("Ticket {id}"));
    p.files = vec![file_request(id)];
    json!({"account": "Work", "id": id.to_string(), "layout": p})
}

/// Pumps the frame until nothing covered waits, collecting the outcomes and counting the frames.
fn frames(propose: &Propose, v: &mut Vault) -> (Vec<Outcome>, usize) {
    let (mut out, mut n) = (Vec::new(), 0);
    loop {
        let Pumped { outcomes, idle, .. } = propose.pump(v, "addons");
        out.extend(outcomes);
        n += 1;
        if idle {
            return (out, n);
        }
        propose.wait_for_writer(LIMIT);
    }
}

/// A source of files that answers only when it is let to: the writer waits inside the note it writes.
#[derive(Default)]
struct Gate {
    state: Mutex<(usize, usize)>,
    cv: Condvar,
}

impl Gate {
    /// Lets `n` more requests through.
    fn release(&self, n: usize) {
        self.state.lock().unwrap().1 += n;
        self.cv.notify_all();
    }

    /// Waits until `n` requests have come in; false after `limit`.
    fn entered(&self, n: usize, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        let mut s = self.state.lock().unwrap();
        while s.0 < n {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            s = self.cv.wait_timeout(s, left).unwrap().0;
        }
        true
    }

    fn count(&self) -> usize {
        self.state.lock().unwrap().0
    }
}

impl Fetch for Gate {
    fn fetch(&self, _request: &HttpRequest, _max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
        let mut s = self.state.lock().unwrap();
        s.0 += 1;
        self.cv.notify_all();
        while s.1 == 0 {
            s = self.cv.wait(s).unwrap();
        }
        s.1 -= 1;
        Ok(Some(b"DATA".to_vec()))
    }
}

// spec: EXT-118
#[test]
fn ext_118_a_held_backlog_of_1000_proposals_is_handed_over_at_once_after_allow_and_all_notes_are_written_afterwards() {
    let (mut v, dir) = vault("backlog");
    let propose = layout_propose(None);
    for id in 0..1000 {
        propose.propose(&params(id)).unwrap();
    }
    // no grant: everything is held, and looking at it again costs nothing
    let held = propose.pump(&mut v, "addons");
    assert!(held.outcomes.is_empty() && held.idle && !held.batch_done);
    assert_eq!(propose.waiting(), 1000);
    propose.set_grant(grant());
    let first = propose.pump(&mut v, "addons");
    // (that the frame of Allow stays short is counted: it writes only part of the backlog, the rest comes in the next frames)
    assert!(first.outcomes.len() < 1000, "no note of the backlog is written in that frame");
    let (rest, frames) = frames(&propose, &mut v);
    let out: Vec<Outcome> = first.outcomes.into_iter().chain(rest).collect();
    assert!(frames > 1, "the outcomes are taken over several frames");
    assert_eq!(out.len(), 1000);
    for o in &out {
        let Outcome::Layout { path, change: Change::New, .. } = o else { panic!("a new note: {o:?}") };
        assert!(dir.join(path).is_file(), "{}", path.display());
        assert!(v.notes.contains_key(path), "the vault's index has {}", path.display());
    }
    assert_eq!(propose.waiting(), 0);
    assert!(v.rescan().is_empty(), "the vault's index was kept in step: the writes are no outside change (DATA-002)");
}

// spec: EXT-118, DATA-002, DEV-055
#[test]
fn ext_118_the_ui_thread_takes_the_finished_outcomes_and_keeps_the_vault_index_in_step() {
    let (mut v, dir) = vault("index");
    let propose = layout_propose(None);
    propose.set_grant(grant());
    propose.propose(&params(1)).unwrap();
    let (out, _) = frames(&propose, &mut v);
    let Outcome::Layout { path, .. } = &out[0] else { panic!("{out:?}") };
    assert_eq!(v.notes[path].text, std::fs::read_to_string(dir.join(path)).unwrap(), "the index holds what the writer wrote");
    // the same ticket changed: the note is written again and the index follows
    let mut again = item(1, "Ticket 1");
    again.sections[0].body.text = "Fixed.".into();
    propose.propose(&json!({"account": "Work", "id": "1", "layout": again})).unwrap();
    let (out, _) = frames(&propose, &mut v);
    assert!(matches!(&out[..], [Outcome::Layout { change: Change::Changed, .. }]), "{out:?}");
    assert!(v.notes[path].text.contains("Fixed.") && v.notes[path].text == std::fs::read_to_string(dir.join(path)).unwrap());
    assert!(v.rescan().is_empty());
}

// spec: EXT-118
#[test]
fn ext_118_a_batch_asks_for_the_background_rescan_and_never_scans_in_the_frame() {
    let (mut v, _dir) = vault("batch");
    let propose = layout_propose(None);
    propose.set_grant(grant());
    for id in 0..5 {
        propose.propose(&params(id)).unwrap();
    }
    let epoch = v.tree_state().1;
    let (mut done, mut files) = (0, 0);
    loop {
        let p = propose.pump(&mut v, "addons");
        done += usize::from(p.batch_done);
        assert!(!p.batch_done || p.idle, "a batch ends when nothing covered waits");
        assert_eq!(v.tree_state().1, epoch, "the frame scans nothing");
        files = files.max(v.files.len());
        if p.idle {
            break;
        }
        propose.wait_for_writer(LIMIT);
    }
    assert_eq!((done, files), (1, 0), "one request for the background scan for the batch, and the file list is that scan's");
    assert!(!propose.pump(&mut v, "addons").batch_done, "asked for once");
}

// spec: EXT-118
#[test]
fn ext_118_whole_notes_are_written_within_the_frame_budget_and_at_least_one() {
    let (mut v, _dir) = vault("whole");
    let propose = Propose::new("zammad", "Zammad").unwrap();
    propose.set_grant(grant());
    for id in 0..5 {
        propose.propose(&json!({"account": "a", "id": format!("t{id}"), "title": format!("T{id}"), "text": "x"})).unwrap();
    }
    // a budget that is used up at once: one note a frame, in the order they were sent
    let mut ids = Vec::new();
    for left in (0..5).rev() {
        let p = propose.pump_within(&mut v, "addons", Duration::ZERO);
        assert_eq!(p.outcomes.len(), 1, "one whole note in the frame");
        let [Outcome::Written { id, .. }] = &p.outcomes[..] else { panic!("{:?}", p.outcomes) };
        ids.push(id.clone());
        assert_eq!((propose.waiting(), p.idle, p.batch_done), (left, left == 0, left == 0));
    }
    assert_eq!(ids, ["t0", "t1", "t2", "t3", "t4"]);
    // a big budget writes them all in the frame
    for id in 5..10 {
        propose.propose(&json!({"account": "a", "id": format!("t{id}"), "title": format!("T{id}"), "text": "x"})).unwrap();
    }
    assert_eq!(propose.pump_within(&mut v, "addons", Duration::from_secs(60)).outcomes.len(), 5);
}

// spec: EXT-118, EXT-015
#[test]
fn ext_118_the_progress_counts_the_finished_and_the_handed_over_and_ends_with_the_queue() {
    let (mut v, _dir) = vault("progress");
    let gate = Arc::new(Gate::default());
    let propose = layout_propose(Some(gate.clone() as Arc<dyn Fetch>));
    propose.set_grant(grant());
    assert_eq!(propose.progress(), None);
    for id in 0..3 {
        propose.propose(&params_with_file(id)).unwrap();
    }
    propose.pump(&mut v, "addons");
    assert_eq!(propose.progress(), Some((0, 3)), "three handed over, the writer waits in the first");
    assert!(gate.entered(1, LIMIT));
    gate.release(3);
    let (out, _) = frames(&propose, &mut v);
    assert_eq!(out.len(), 3);
    assert_eq!(propose.progress(), None, "the entry goes away when the queue is empty");
}

// spec: EXT-118
#[test]
fn ext_118_closing_the_vault_stops_the_writer_after_the_note_it_writes_and_the_rest_stays_queued() {
    let (mut v, dir) = vault("close");
    let gate = Arc::new(Gate::default());
    let propose = layout_propose(Some(gate.clone() as Arc<dyn Fetch>));
    propose.set_grant(grant());
    for id in 0..3 {
        propose.propose(&params_with_file(id)).unwrap();
    }
    propose.pump(&mut v, "addons");
    assert!(gate.entered(1, LIMIT), "the writer is inside the first note");
    propose.close();
    gate.release(1);
    propose.wait_for_writer(LIMIT);
    assert!(!gate.entered(2, Duration::from_millis(200)), "the writer did not start the second note");
    assert_eq!((gate.count(), propose.waiting()), (1, 3), "one note is finished and not taken, two wait");
    // the same vault again: the next writer takes what was left
    gate.release(10);
    let (out, _) = frames(&propose, &mut v);
    assert_eq!(out.len(), 3, "the finished note is told and the two others are written: {out:?}");
    for o in &out {
        let Outcome::Layout { path, .. } = o else { panic!("{o:?}") };
        assert!(dir.join(path).is_file());
    }
    assert_eq!(propose.waiting(), 0);
}

// spec: EXT-118, EXT-113
#[test]
fn ext_118_the_family_index_is_scanned_once_across_batches_and_again_when_the_folders_changed() {
    let (mut v, dir) = vault("scans");
    let propose = layout_propose(None);
    propose.set_grant(grant());
    for id in 0..3 {
        propose.propose(&params(id)).unwrap();
    }
    let (out, _) = frames(&propose, &mut v);
    assert_eq!((out.len(), propose.scans()), (3, 1));
    for id in 3..6 {
        propose.propose(&params(id)).unwrap();
    }
    let (out, _) = frames(&propose, &mut v);
    assert_eq!((out.len(), propose.scans()), (3, 1), "the second batch does not scan the folder again");
    // a note the person moved is found by a scan of the folder, once, and updated where it is
    let Outcome::Layout { path, .. } = &out[0] else { panic!("{out:?}") };
    let moved = dir.join("addons/Zammad/Archive/Mine.md");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(dir.join(path), &moved).unwrap();
    let mut again = item(3, "Ticket 3");
    again.sections[0].body.text = "Changed.".into();
    propose.propose(&json!({"account": "Work", "id": "3", "layout": again})).unwrap();
    let (out, _) = frames(&propose, &mut v);
    assert!(matches!(&out[..], [Outcome::Layout { change: Change::Changed, path, .. }] if path.ends_with("Mine.md")), "{out:?}");
    assert_eq!(propose.scans(), 2);
}

/// A source whose download edits the note meanwhile, as a person or a sync would, and sees that the vault's lock is free (SYNC-013).
struct EditsWhileFetching {
    dir: std::path::PathBuf,
    tree: TreeLock,
}

impl Fetch for EditsWhileFetching {
    fn fetch(&self, _request: &HttpRequest, _max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
        assert!(self.tree.try_hold().is_some(), "the lock is not held during a download");
        let mut notes = Vec::new();
        crate::addons::layout_note::find::notes_below(&self.dir.join("addons/Zammad"), true, 0, &[], &mut notes);
        let note = notes.first().expect("the note is there");
        let mut text = std::fs::read_to_string(note).unwrap();
        text.push_str("\nTyped while the file came.\n");
        std::fs::write(note, text).unwrap();
        Ok(Some(b"DATA".to_vec()))
    }
}

fn changed_with_file(id: u64, body: &str) -> Value {
    let mut p = item(id, &format!("Ticket {id}"));
    p.sections[0].body.text = body.into();
    p.files = vec![file_request(id)];
    json!({"account": "Work", "id": id.to_string(), "layout": p})
}

// spec: EXT-097, SYNC-013, EXT-118, EXT-287
#[test]
fn ext_097_an_edit_made_while_the_files_download_is_merged_and_not_overwritten_and_no_lock_is_held_during_the_download() {
    let (mut v, dir) = vault("fetch-edit");
    let tree = TreeLock::default();
    let fake = Arc::new(EditsWhileFetching { dir: dir.to_path_buf(), tree: tree.clone() });
    let propose = Propose::with_tree("zammad", AccountFolders::new("Zammad"), vec![zammad_layout()], Some(fake as Arc<dyn Fetch>), 1_000_000, tree).unwrap();
    propose.set_grant(grant());
    propose.propose(&params(1)).unwrap();
    let (out, _) = frames(&propose, &mut v);
    let Outcome::Layout { path, .. } = &out[0] else { panic!("{out:?}") };
    assert!(std::fs::read_to_string(dir.join(path)).unwrap().contains(zammad_layout().person_heading.trim_end()), "the note has the person's heading");
    propose.propose(&changed_with_file(1, "Fixed.")).unwrap();
    let (out, _) = frames(&propose, &mut v);
    assert!(matches!(&out[..], [Outcome::Layout { change: Change::Changed, conflicts: 0, .. }]), "{out:?}");
    let text = std::fs::read_to_string(dir.join(path)).unwrap();
    assert!(text.contains("Typed while the file came.") && text.contains("Fixed."), "{text}");
}

// spec: SYNC-013, EXT-118
#[test]
fn sync_013_a_held_lock_means_no_note_is_written_and_it_is_written_when_the_lock_is_free() {
    let (mut v, dir) = vault("held");
    let gate = Arc::new(Gate::default());
    let tree = TreeLock::default();
    let propose = Propose::with_tree("zammad", AccountFolders::new("Zammad"), vec![zammad_layout()], Some(gate.clone() as Arc<dyn Fetch>), 1_000_000, tree.clone()).unwrap();
    propose.set_grant(grant());
    let held = tree.hold();
    propose.propose(&params_with_file(1)).unwrap();
    propose.pump(&mut v, "addons");
    assert!(gate.entered(1, LIMIT), "the download runs without the lock");
    gate.release(1);
    assert!(propose.wait_for_the_lock_or_a_note(LIMIT), "the writer waits for the lock that is held elsewhere");
    assert!(!dir.join("addons").exists(), "nothing is written while the lock is held");
    drop(held);
    let (out, _) = frames(&propose, &mut v);
    let [Outcome::Layout { path, change: Change::New, .. }] = &out[..] else { panic!("{out:?}") };
    assert!(dir.join(path).is_file());
}

// spec: EXT-099, EXT-098, #1390
#[test]
fn ext_099_a_note_whose_front_matter_the_person_removed_is_left_as_it_is_and_the_update_makes_a_new_note() {
    let (mut v, dir) = vault("broken-front");
    let propose = layout_propose(None);
    propose.set_grant(grant());
    propose.propose(&params(1)).unwrap();
    let (out, _) = frames(&propose, &mut v);
    let Outcome::Layout { path: old, .. } = &out[0] else { panic!("{out:?}") };
    std::fs::write(dir.join(old), "My own words, no front matter.\n").unwrap();
    let mut again = item(1, "Ticket 1");
    again.sections[0].body.text = "Fixed.".into();
    propose.propose(&json!({"account": "Work", "id": "1", "layout": again})).unwrap();
    let (out, _) = frames(&propose, &mut v);
    let [Outcome::Layout { path, change: Change::New, .. }] = &out[..] else { panic!("a new note: {out:?}") };
    assert_ne!(path, old);
    assert_eq!(std::fs::read_to_string(dir.join(old)).unwrap(), "My own words, no front matter.\n", "what the person wrote stays as it is");
}

// spec: EXT-057, ADDON-012
#[test]
fn ext_057_a_whole_note_is_found_again_after_a_restart_and_a_note_that_is_not_it_is_never_overwritten() {
    let (mut v, dir) = vault("whole-find");
    let make = || {
        let p = Propose::new("zammad", "Zammad").unwrap();
        p.set_grant(grant());
        p
    };
    let whole = |text: &str| json!({"account": "a", "id": "t1", "title": "One", "text": text});
    let first = make();
    first.propose(&whole("first")).unwrap();
    let Outcome::Written { path, .. } = first.apply(&mut v, "addons").remove(0) else { panic!("written") };
    // a new host process knows nothing of the note and finds it by what it says of itself: no second note
    let second = make();
    second.propose(&whole("second")).unwrap();
    let out = second.apply(&mut v, "addons");
    assert_eq!(out, vec![Outcome::Written { id: "t1".into(), path: path.clone(), replaced: true }]);
    assert!(std::fs::read_to_string(dir.join(&path)).unwrap().contains("second"));
    // the person moved the note and put another file where it was: the other file is not the note and is left alone
    let moved = path.parent().unwrap().join("Moved.md");
    std::fs::rename(dir.join(&path), dir.join(&moved)).unwrap();
    std::fs::write(dir.join(&path), "---\ntitle: another note\n---\n\nnot the add-on's\n").unwrap();
    first.propose(&whole("third")).unwrap();
    let out = first.apply(&mut v, "addons");
    assert!(matches!(&out[..], [Outcome::Written { replaced: true, path: p, .. }] if *p == moved), "{out:?}");
    assert_eq!(std::fs::read_to_string(dir.join(&path)).unwrap(), "---\ntitle: another note\n---\n\nnot the add-on's\n");
    // the person duplicated the note: the first by path is updated, the other stays as it is
    let copy = path.parent().unwrap().join("Zzz copy.md");
    std::fs::copy(dir.join(&moved), dir.join(&copy)).unwrap();
    let before = std::fs::read_to_string(dir.join(&copy)).unwrap();
    second.propose(&whole("fourth")).unwrap();
    let out = second.apply(&mut v, "addons");
    assert!(matches!(&out[..], [Outcome::Written { path: p, .. }] if *p == moved), "{out:?}");
    assert_eq!(std::fs::read_to_string(dir.join(&copy)).unwrap(), before, "the other note is untouched");
    // a change made between the write and the next proposal is an edit, not a note that the host left as it is
    let mut edited = std::fs::read_to_string(dir.join(&moved)).unwrap();
    edited = edited.replace("fourth", "fourth, and mine");
    std::fs::write(dir.join(&moved), &edited).unwrap();
    first.propose(&whole("fifth")).unwrap();
    first.apply(&mut v, "addons");
    let t = std::fs::read_to_string(dir.join(&moved)).unwrap();
    assert!(t.contains("fifth") && t.contains("fourth, and mine") && t.contains("<!-- shale: mine -->"), "{t}");
}

// spec: EXT-057, OWN-009, OWN-026
#[test]
fn ext_057_a_whole_note_the_person_added_to_gets_the_new_version_and_their_text_in_a_block_and_waits_for_a_held_lock() {
    let (mut v, dir) = vault("whole-edit");
    let tree = TreeLock::default();
    let propose = Propose::new("zammad", "Zammad").unwrap();
    propose.set_tree(tree.clone());
    propose.set_grant(grant());
    let whole = |text: &str| json!({"account": "a", "id": "t1", "title": "One", "text": text});
    propose.propose(&whole("first")).unwrap();
    let Outcome::Written { path, .. } = propose.apply(&mut v, "addons").remove(0) else { panic!("written") };
    let mut typed = std::fs::read_to_string(dir.join(&path)).unwrap();
    typed.push_str("\nTyped by the person.\n");
    std::fs::write(dir.join(&path), &typed).unwrap();
    // a held lock: the note waits, nothing changes, the window does not block
    propose.propose(&whole("second")).unwrap();
    let held = tree.hold();
    assert!(propose.pump(&mut v, "addons").outcomes.is_empty() && propose.waiting() == 1);
    assert_eq!(std::fs::read_to_string(dir.join(&path)).unwrap(), typed);
    drop(held);
    let out = propose.apply(&mut v, "addons");
    assert!(matches!(&out[..], [Outcome::Written { replaced: true, .. }]), "{out:?}");
    let t = std::fs::read_to_string(dir.join(&path)).unwrap();
    assert!(t.contains("second") && !t.contains("first") && t.contains("<!-- shale: mine -->\nTyped by the person.\n<!-- /shale: mine -->"), "{t}");
    let copies = std::fs::read_dir(dir.join(path.parent().unwrap())).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("(conflict ")).count();
    assert_eq!(copies, 0, "a note whose line is known is not copied whole");
    // the note moved and renamed by the person is found again by what it says of itself, and updated where it is
    let moved = path.parent().unwrap().join("Moved by me.md");
    std::fs::rename(dir.join(&path), dir.join(&moved)).unwrap();
    propose.propose(&whole("third")).unwrap();
    let out = propose.apply(&mut v, "addons");
    assert!(matches!(&out[..], [Outcome::Written { replaced: true, path: p, .. }] if *p == moved), "{out:?}");
    assert!(std::fs::read_to_string(dir.join(&moved)).unwrap().contains("third"));
}

// spec: ADDON-028, ADDON-023, ADDON-040
#[test]
fn addon_028_proposals_wait_while_the_source_folders_move_and_are_written_when_that_is_over() {
    let (mut v, dir) = vault("paused");
    let propose = layout_propose(None);
    propose.set_grant(grant());
    propose.set_paused(true);
    propose.propose(&params(1)).unwrap();
    propose.propose(&json!({"account": "a", "id": "w", "title": "W", "text": "x"})).unwrap();
    let paused = propose.pump(&mut v, "addons");
    assert!(paused.outcomes.is_empty() && !paused.idle, "nothing is refused and nothing is written");
    assert_eq!(propose.waiting(), 2);
    assert!(!dir.join("addons").exists());
    propose.set_paused(false);
    let (out, _) = frames(&propose, &mut v);
    assert_eq!(out.len(), 2, "{out:?}");
    assert!(out.iter().all(|o| !matches!(o, Outcome::Refused { .. })), "{out:?}");
}

// spec: EXT-097, SYNC-013
#[test]
fn ext_097_the_downloads_wait_in_a_folder_outside_the_vault_that_is_empty_when_the_write_ends() {
    let (mut v, dir) = vault("scratch");
    let scratch = TestDir::new("ext-writer-scratch");
    let gate = Arc::new(Gate::default());
    let propose = layout_propose(Some(gate.clone() as Arc<dyn Fetch>));
    propose.set_scratch(scratch.to_path_buf());
    propose.set_grant(grant());
    propose.propose(&params_with_file(1)).unwrap();
    propose.pump(&mut v, "addons");
    assert!(gate.entered(1, LIMIT));
    gate.release(1);
    let (out, _) = frames(&propose, &mut v);
    assert!(matches!(&out[..], [Outcome::Layout { change: Change::New, .. }]), "{out:?}");
    let left = std::fs::read_dir(&*scratch).unwrap().flatten().count();
    assert_eq!(left, 0, "the folder of the write is removed");
    assert!(dir.join("addons").is_dir());
}

/// A source of files that counts how often it was asked.
#[derive(Default)]
struct Counting(Mutex<usize>);

impl Fetch for Counting {
    fn fetch(&self, _request: &HttpRequest, _max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
        *self.0.lock().unwrap() += 1;
        Ok(Some(b"file bytes".to_vec()))
    }
}

/// Every file below `dir`, sorted.
fn files_below(dir: &Path) -> Vec<PathBuf> {
    let (mut all, mut stack) = (Vec::new(), vec![dir.to_path_buf()]);
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            match e.file_type().unwrap().is_dir() {
                true => stack.push(e.path()),
                false => all.push(e.path()),
            }
        }
    }
    all.sort();
    all
}

// spec: DATA-034, EXT-289, EXT-118
#[test]
fn data_034_the_writer_refuses_a_note_whose_text_failed_to_read_and_writes_it_when_it_reads_again() {
    let (mut v, dir) = vault("read-failed");
    let counting = Arc::new(Counting::default());
    let propose = layout_propose(Some(counting.clone() as Arc<dyn Fetch>));
    propose.set_grant(grant());
    let ledger = Arc::new(super::ledger::Ledger::open(&dir.join("local").join("addon-ledger").join("zammad.jsonl")));
    propose.set_ledger(Arc::clone(&ledger));
    propose.propose(&params(1)).unwrap();
    let (out, _) = frames(&propose, &mut v);
    let Outcome::Layout { path, .. } = &out[0] else { panic!("{out:?}") };
    let good = std::fs::read_to_string(dir.join(path)).unwrap();
    // the person (or another program) changes the note to a text that Shale's reading fails on
    let bad = format!("{good}\n{}\n", crate::vault::PANIC_MARKER);
    std::fs::write(dir.join(path), &bad).unwrap();
    v.rescan();
    assert!(v.read_failed(path), "the vault knows the text failed");
    let before = files_below(&dir.join("addons"));
    assert!(!before.is_empty());
    propose.propose(&params_with_file(1)).unwrap();
    let (out, _) = frames(&propose, &mut v);
    assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.contains("error in Shale")), "{out:?}");
    assert_eq!(std::fs::read_to_string(dir.join(path)).unwrap(), bad, "the bytes are the same");
    assert_eq!(files_below(&dir.join("addons")), before, "no conflict copy and no file was placed");
    assert_eq!(*counting.0.lock().unwrap(), 0, "nothing was downloaded for it");
    assert_eq!(ledger.entries().len(), 1, "the proposal stays in the ledger");
    // the file changes to a text that reads: the same proposal is written
    std::fs::write(dir.join(path), &good).unwrap();
    v.rescan();
    propose.propose(&params_with_file(1)).unwrap();
    let (out, _) = frames(&propose, &mut v);
    assert!(matches!(&out[..], [Outcome::Layout { .. }]), "{out:?}");
    // the note is written: its entry goes, also though the same proposal was refused earlier in the run (EXT-289 (b))
    assert_eq!(ledger.entries().len(), 0, "the written note leaves the ledger");
}

/// A source of files during whose download another program saves a note: the file and the text it gets.
struct SavesMeanwhile {
    asked: Counting,
    note: PathBuf,
    text: String,
}

impl Fetch for SavesMeanwhile {
    fn fetch(&self, request: &HttpRequest, max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
        std::fs::write(&self.note, &self.text).unwrap();
        self.asked.fetch(request, max_bytes)
    }
}

// spec: DATA-034, EXT-097, EXT-289
#[test]
fn data_034_a_note_that_gets_a_text_that_failed_to_read_during_the_download_is_refused_under_the_lock() {
    let (mut v, dir) = vault("read-failed-meanwhile");
    let propose = layout_propose(None);
    propose.set_grant(grant());
    propose.propose(&params(1)).unwrap();
    let (out, _) = frames(&propose, &mut v);
    let Outcome::Layout { path, .. } = &out[0] else { panic!("{out:?}") };
    let note = dir.join(path);
    let good = std::fs::read_to_string(&note).unwrap();
    // Shale's reading failed on this text before, so the vault knows it; now the note holds a text that reads
    let bad = format!("{good}\n{}\n", crate::vault::PANIC_MARKER);
    std::fs::write(&note, &bad).unwrap();
    v.rescan();
    assert!(v.read_failed(path));
    std::fs::write(&note, &good).unwrap();
    v.rescan();
    assert!(!v.read_failed(path));
    let before = files_below(&dir.join("addons"));
    // the same ticket changed and has a file: while it is downloaded, the failing text comes back
    let source = Arc::new(SavesMeanwhile { asked: Counting::default(), note: note.clone(), text: bad.clone() });
    let propose = layout_propose(Some(source.clone() as Arc<dyn Fetch>));
    propose.set_grant(grant());
    let ledger = Arc::new(super::ledger::Ledger::open(&dir.join("local").join("addon-ledger").join("zammad.jsonl")));
    propose.set_ledger(Arc::clone(&ledger));
    let mut again = item(1, "Ticket 1");
    again.sections[0].body.text = "Fixed.".into();
    again.files = vec![file_request(1)];
    propose.propose(&json!({"account": "Work", "id": "1", "layout": again})).unwrap();
    // the break: in `layout_note::write::commit` take out `refuse_failed`: the note is merged and written over, and the file is placed
    let (out, _) = frames(&propose, &mut v);
    assert_eq!(*source.asked.0.lock().unwrap(), 1, "the note read well before the download, so the file was fetched");
    assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.contains("error in Shale")), "{out:?}");
    assert_eq!(std::fs::read_to_string(&note).unwrap(), bad, "the bytes are the same");
    assert_eq!(files_below(&dir.join("addons")), before, "no conflict copy and no file was placed");
    assert_eq!(ledger.entries().len(), 1, "the proposal stays in the ledger");
}

// spec: EXT-099, EXT-098, DATA-026
#[test]
fn data_026_a_layout_note_that_starts_with_a_byte_order_mark_is_found_by_its_identity_updated_and_keeps_its_mark() {
    let (mut v, dir) = vault("mark");
    let propose = layout_propose(None);
    propose.set_grant(grant());
    propose.propose(&params(1)).unwrap();
    let (out, _) = frames(&propose, &mut v);
    let Outcome::Layout { path: old, .. } = &out[0] else { panic!("{out:?}") };
    let text = std::fs::read_to_string(dir.join(old)).unwrap();
    std::fs::write(dir.join(old), format!("\u{feff}{text}")).unwrap();
    let mut again = item(1, "Ticket 1");
    again.sections[0].body.text = "Fixed.".into();
    propose.propose(&json!({"account": "Work", "id": "1", "layout": again})).unwrap();
    // the break: in `layout_note::write::locate` read the note with `fsutil::read_to_string` instead of `read_note_file`: `carries` finds no identity behind the mark, the note is forgotten (the rescan finds it again, `find::read_head` strips the mark, but `locate` rejects it again) and a second note is made
    let (out, _) = frames(&propose, &mut v);
    let [Outcome::Layout { path, change: Change::Changed, .. }] = &out[..] else { panic!("the same note, changed: {out:?}") };
    assert_eq!(path, old);
    let bytes = std::fs::read(dir.join(old)).unwrap();
    assert!(bytes.starts_with("\u{feff}".as_bytes()) && !bytes[3..].starts_with("\u{feff}".as_bytes()), "one mark");
    let now = String::from_utf8(bytes[3..].to_vec()).unwrap();
    assert!(now.starts_with("---\n") && now.contains("Fixed."), "{now}");
    let notes = std::fs::read_dir(dir.join(old).parent().unwrap()).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".md")).count();
    assert_eq!(notes, 1, "not doubled");
}

// spec: SYNC-145, EXT-118
#[test]
fn sync_145_a_note_whose_folder_was_renamed_while_the_writer_waited_for_the_lock_is_written_at_the_new_place_and_nothing_at_the_old_one() {
    let (mut v, dir) = vault("moved-while-waiting");
    let gate = Arc::new(Gate::default());
    let (tree, folders) = (TreeLock::default(), AccountFolders::new("Zammad"));
    let propose = Propose::with_tree("zammad", Arc::clone(&folders), vec![zammad_layout()], Some(gate.clone() as Arc<dyn Fetch>), 1_000_000, tree.clone()).unwrap();
    propose.set_grant(grant());
    let held = tree.hold();
    propose.propose(&params_with_file(1)).unwrap();
    propose.pump(&mut v, "addons");
    assert!(gate.entered(1, LIMIT), "the download runs without the lock, with the folder as it was worked out");
    // two answers: the note is worked out again after the move, and its file is asked for again
    gate.release(2);
    assert!(propose.wait_for_the_lock_or_a_note(LIMIT), "the writer waits for the lock that is held elsewhere");
    // the person (or a move of the source folders) renames the folder of the account while the writer waits, and says so
    folders.set(std::collections::HashMap::from([("Work".to_string(), "Tickets".to_string())]));
    // the break: in `write_once` leave out the comparison `guard.moves() != tries.noted` (the note is then written into the folder that was worked out before)
    held.moved();
    drop(held);
    let (out, _) = frames(&propose, &mut v);
    let [Outcome::Layout { path, change: Change::New, .. }] = &out[..] else { panic!("{out:?}") };
    assert!(path.starts_with("addons/Tickets"), "the note is at the new place: {path:?}");
    assert!(dir.join(path).is_file());
    assert!(!dir.join("addons/Zammad").exists(), "nothing was made at the old place");
}

// spec: DATA-064, EXT-118
#[test]
fn data_064_an_add_on_writes_no_note_to_a_drive_that_is_away() {
    // the break: the writer's notes written without `write_path`
    let (mut v, _dir) = vault("drive");
    crate::git::drives::testing::away_drive(&v.root, "addons");
    let propose = layout_propose(None);
    propose.set_grant(grant());
    propose.propose(&params(1)).unwrap();
    let (out, _) = frames(&propose, &mut v);
    assert!(matches!(&out[..], [Outcome::Refused { .. }]), "{out:?}");
    assert_eq!(std::fs::read_dir(v.root.join("addons")).unwrap().count(), 0);
}
