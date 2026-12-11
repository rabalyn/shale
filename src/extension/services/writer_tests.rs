//! The background writer of the add-ons' layout notes (EXT-118, #1058): the call of the frame hands over and takes, the writer writes. The tests
//! wait for the writer with a condition variable (`Propose::wait_for_writer`), never with a sleep (DEV-041).

use super::propose::{Grant, Outcome, Propose, Pumped};
use crate::addons::layout_note::files::Fetch;
use crate::addons::layout_note::write::Change;
use crate::addons::layout_note::zammad_fixture::item;
use crate::addons::layout_note::zammad_layout;
use crate::vault::Vault;
use serde_json::{json, Value};
use shale_source_protocol::{FileRequest, HttpRequest};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use test_dir::TestDir;

const LIMIT: Duration = Duration::from_secs(120);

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

fn params_with_file(id: u64) -> Value {
    let mut p = item(id, &format!("Ticket {id}"));
    p.files = vec![FileRequest {
        key: "f".into(),
        section: "1".into(),
        name: "a.txt".into(),
        display: None,
        picture: false,
        content_id: None,
        url_tail: None,
        size: None,
        skip_repeat_below: None,
        request: HttpRequest { account: "Work".into(), method: "GET".into(), url: format!("https://z.example/f/{id}"), headers: vec![], body: None, follow: true, to_blob: true, from_input: None, from_output: None },
    }];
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
    let start = Instant::now();
    let first = propose.pump(&mut v, "addons");
    let took = start.elapsed();
    assert!(took < Duration::from_millis(250), "the frame of Allow hands 1000 proposals over in {took:?}");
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

// spec: EXT-118, DATA-002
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
