//! The limit of the autosave (DATA-001, PERF-021, PERF-025, #1452): a buffer is saved 0.8 s after the last edit, or at the latest 5 s after the
//! first edit that is not saved. Every test holds the clock of the due times (`HeldClock`) and moves it with `scheduler::advance`, so no real
//! time passes and a loaded machine changes nothing (DEV-130). Held, the rest and the limit are both an hour long; the tests are written
//! in terms of `autosave_wait()` and `autosave_limit()` (a key every tenth of the limit, as every half second is to 5 s).

use super::idle_tests::W;
use super::*;
use crate::scheduler;
use crate::ui_test_support::HeldClock;

/// One kind of buffer: how a test edits it (sets `dirty` and `last_edit` and nothing else, as a place of the program does), whether it has unsaved
/// edits, and how many edits the file on disk holds.
struct Kind {
    rel: PathBuf,
    edit: fn(&mut ShaleApp, &Path),
    dirty: fn(&ShaleApp, &Path) -> bool,
    on_disk: fn(&W, &Path) -> usize,
    base: usize,
}

fn marks(text: &str) -> usize {
    text.matches('◆').count()
}

fn edit_note(app: &mut ShaleApp, rel: &Path) {
    let doc = app.notes.get_mut(rel).unwrap();
    doc.text.push('◆');
    doc.dirty = true;
    doc.last_edit = scheduler::now();
    let text = doc.text.clone();
    app.vault.as_mut().unwrap().set_note_text(rel, &text);
}

fn edit_drawing(app: &mut ShaleApp, rel: &Path) {
    let d = app.drawings.get_mut(rel).unwrap();
    let mut e = d.scene.elements[0].clone();
    e.id = format!("more-{}", d.scene.elements.len());
    d.scene.elements.push(e);
    d.dirty = true;
    d.last_edit = scheduler::now();
}

fn edit_text(app: &mut ShaleApp, rel: &Path) {
    let t = app.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut()).expect("the text file is edited");
    t.text.push('◆');
    t.dirty = true;
    t.last_edit = scheduler::now();
}

/// A window with a note, a drawing and a text file open, in this order.
fn kinds(w: &mut W) -> Vec<Kind> {
    let scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    crate::fsutil::write_atomic(&w.dir.join("D.excalidraw"), scene.to_json().as_bytes()).unwrap();
    crate::fsutil::write_atomic(&w.dir.join("script.rs"), b"fn f1() {}\n").unwrap();
    w.app.rescan();
    w.quiet();
    let (note, drawing, text) = (PathBuf::from("Start here.md"), PathBuf::from("D.excalidraw"), PathBuf::from("script.rs"));
    w.app.open(&note, false);
    w.app.open(&drawing, true);
    w.app.open(&text, true);
    w.hl.frames(&mut w.app, 3);
    let mut kinds = vec![
        Kind { rel: note, edit: edit_note, dirty: |a, r| a.notes[r].dirty, on_disk: |w, r| marks(&w.on_disk(r)), base: 0 },
        Kind { rel: drawing, edit: edit_drawing, dirty: |a, r| a.drawings[r].dirty, on_disk: |w, r| crate::drawing::Scene::parse(&w.on_disk(r)).unwrap().elements.len(), base: 0 },
        Kind { rel: text, edit: edit_text, dirty: |a, r| a.text_tabs.get(r).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.dirty), on_disk: |w, r| marks(&w.on_disk(r)), base: 0 },
    ];
    for k in &mut kinds {
        k.base = (k.on_disk)(w, &k.rel);
    }
    kinds
}

/// Move the clock of the due times to `to`.
fn go_to(to: Instant) {
    scheduler::advance(to.saturating_duration_since(scheduler::now()));
}

/// Type into `k` every `step` for `edits` keys. Between two keys the frame that `autosave_due` asks for runs at its time, as in the window. Returns
/// each save as (the key it came before, the edits the file holds). After every frame the first edit that is not saved is at most the limit old.
fn steady(w: &mut W, k: &Kind, edits: usize, step: Duration) -> Vec<(usize, usize)> {
    /// A frame at `to`, key number `i`: the saves it made are noted, and the first edit that is not saved is looked at.
    fn frame(w: &mut W, k: &Kind, (saves, first_unsaved): (&mut Vec<(usize, usize)>, &mut Option<Instant>), i: usize, to: Instant) {
        go_to(to);
        let was = (k.dirty)(&w.app, &k.rel);
        w.app.autosave();
        if was && !(k.dirty)(&w.app, &k.rel) {
            saves.push((i, (k.on_disk)(w, &k.rel) - k.base));
            *first_unsaved = None;
        }
        if let Some(f) = *first_unsaved {
            assert!(scheduler::now().saturating_duration_since(f) <= autosave_limit(), "key {i}: the first edit that is not saved is older than the limit");
        }
    }
    let (mut saves, mut first_unsaved) = (vec![], None::<Instant>);
    let start = scheduler::now();
    for i in 0..edits {
        let at = start + step * i as u32;
        if let Some(due) = w.app.autosave_due().filter(|d| *d <= at) {
            frame(w, k, (&mut saves, &mut first_unsaved), i, due);
        }
        frame(w, k, (&mut saves, &mut first_unsaved), i, at);
        (k.edit)(&mut w.app, &k.rel);
        first_unsaved.get_or_insert(scheduler::now());
    }
    saves
}

fn steady_typing_is_saved_at_the_limit(which: usize) {
    let _held = HeldClock::new();
    let mut w = W::new(&format!("limit-steady-{which}"));
    let k = kinds(&mut w).swap_remove(which);
    let (wait, limit) = (autosave_wait(), autosave_limit());
    let step = limit / 10;
    assert!(step < wait, "a key comes before the rest is over");
    // 24 keys: the limit is over after the tenth key, and again 10 keys after the first one that came after the save
    let saves = steady(&mut w, &k, 24, step);
    assert_eq!(saves, [(10, 10), (20, 20)], "a save at the limit, with every edit before it, and the count starts again after it");
    assert!((k.dirty)(&w.app, &k.rel), "the last keys are not saved yet");
}

// spec: DATA-001, PERF-021
#[test]
fn data_001_steady_typing_in_a_note_is_saved_at_the_limit_and_never_more_than_the_limit_behind() {
    steady_typing_is_saved_at_the_limit(0);
}

// spec: DATA-001, PERF-021
#[test]
fn data_001_steady_work_in_a_drawing_is_saved_at_the_limit_and_never_more_than_the_limit_behind() {
    steady_typing_is_saved_at_the_limit(1);
}

// spec: DATA-001, PERF-021
#[test]
fn data_001_steady_typing_in_a_text_file_is_saved_at_the_limit_and_never_more_than_the_limit_behind() {
    steady_typing_is_saved_at_the_limit(2);
}

// spec: DATA-001
#[test]
fn data_001_the_wait_is_eight_tenths_of_a_second_and_the_limit_five_seconds() {
    assert_eq!((autosave_wait(), autosave_limit()), (Duration::from_millis(800), Duration::from_secs(5)));
}

// spec: PERF-021
#[test]
fn perf_021_autosave_due_names_the_rest_before_a_buffer_was_looked_at_and_the_limit_after_it() {
    let _held = HeldClock::new();
    let mut w = W::new("limit-due");
    let (wait, limit) = (autosave_wait(), autosave_limit());
    for k in kinds(&mut w) {
        (k.edit)(&mut w.app, &k.rel);
        let first = scheduler::now();
        assert_eq!(w.app.autosave_due(), Some(first + wait.min(limit)), "not looked at yet: the last edit is the first");
        w.app.autosave();
        // a key at nine tenths of the limit: the rest would be after the limit, the limit is what is named
        scheduler::advance(limit * 9 / 10);
        (k.edit)(&mut w.app, &k.rel);
        assert_eq!(w.app.autosave_due(), Some(first + limit), "the limit counts from the first edit");
        let _ = w.app.flush_all();
    }
}

// spec: DATA-001, PERF-021
#[test]
fn data_001_a_save_and_a_key_in_the_same_frame_give_a_new_limit() {
    let _held = HeldClock::new();
    let mut w = W::new("limit-same-frame");
    let (wait, limit) = (autosave_wait(), autosave_limit());
    for k in kinds(&mut w) {
        (k.edit)(&mut w.app, &k.rel);
        w.app.autosave();
        scheduler::advance(limit);
        w.app.autosave();
        assert!(!(k.dirty)(&w.app, &k.rel), "saved at the limit");
        // the key that follows in the same frame
        (k.edit)(&mut w.app, &k.rel);
        let key = scheduler::now();
        w.app.autosave();
        assert!((k.dirty)(&w.app, &k.rel), "the new edit is not saved at once: its limit counts from itself");
        assert_eq!(w.app.autosave_due(), Some(key + wait.min(limit)));
        scheduler::advance(limit);
        w.app.autosave();
        assert!(!(k.dirty)(&w.app, &k.rel));
    }
}

/// The start note with its keys typed into it.
fn note_window(tag: &str) -> (W, Kind) {
    let mut w = W::new(tag);
    let k = kinds(&mut w).swap_remove(0);
    (w, k)
}

// spec: PERF-025, DATA-009
#[test]
fn perf_025_failing_saves_during_steady_typing_are_tried_after_1_2_4_8_16_and_30_s_and_start_again_after_a_save_that_worked() {
    let _held = HeldClock::new();
    let (mut w, k) = note_window("limit-failing");
    w.app.notes.get_mut(&k.rel).unwrap().unreadable = Some("test: cannot be written".into());
    let (step, start) = (Duration::from_secs(10), scheduler::now());
    let (mut tries, mut typed) = (vec![], 0u32);
    while tries.len() < 8 {
        let at = start + step * typed;
        let before = w.app.autosave_due();
        if let Some(due) = before.filter(|d| *d <= at) {
            go_to(due);
            w.app.autosave();
            assert_ne!(w.app.autosave_due(), before, "a try that failed moved the next one");
            tries.push(due.duration_since(start).as_secs());
        } else {
            go_to(at);
            w.app.autosave();
            assert_eq!(w.app.autosave_due(), before, "a frame that is not due tries nothing");
            (k.edit)(&mut w.app, &k.rel);
            typed += 1;
        }
    }
    let limit = autosave_limit().as_secs();
    assert_eq!(tries, [limit, limit + 1, limit + 3, limit + 7, limit + 15, limit + 31, limit + 61, limit + 91], "the limit, then 1, 2, 4, 8, 16, 30 and 30 s later, over all the edits in between");
    // the cause is gone: the next try saves it all, and the count of failures starts again
    w.app.notes.get_mut(&k.rel).unwrap().unreadable = None;
    go_to(w.app.autosave_due().unwrap());
    w.app.autosave();
    assert!(!(k.dirty)(&w.app, &k.rel) && (k.on_disk)(&w, &k.rel) - k.base == typed as usize, "everything typed is on disk");
    (k.edit)(&mut w.app, &k.rel);
    w.app.autosave();
    w.app.notes.get_mut(&k.rel).unwrap().unreadable = Some("test: cannot be written".into());
    scheduler::advance(autosave_limit());
    w.app.autosave();
    assert_eq!(w.app.autosave_due(), Some(scheduler::now() + Duration::from_secs(1)), "a first failure again waits a second");
}

// spec: SYNC-013, PERF-027, DATA-001
#[test]
fn sync_013_a_held_tree_during_steady_typing_past_the_limit_writes_nothing_and_the_next_frame_after_the_release_saves() {
    let _held = HeldClock::new();
    let (mut w, k) = note_window("limit-held");
    w.app.ctx = Some(w.hl.ctx().clone());
    let tree = w.app.sync.tree.try_hold().expect("the tree is free");
    let (limit, step, start) = (autosave_limit(), autosave_limit() / 10, scheduler::now());
    for i in 0..15 {
        go_to(start + step * i);
        w.app.autosave();
        (k.edit)(&mut w.app, &k.rel);
    }
    w.app.autosave();
    assert!((k.dirty)(&w.app, &k.rel) && (k.on_disk)(&w, &k.rel) == k.base, "a sync holds the tree: nothing is written, the edits are in memory");
    assert_eq!(w.app.autosave_due(), Some(start + limit), "the first edit was looked at although the tree was held");
    drop(tree);
    w.app.autosave();
    assert!(!(k.dirty)(&w.app, &k.rel) && (k.on_disk)(&w, &k.rel) - k.base == 15, "saved by the first frame after the release, with every key");
}

// spec: DATA-003, DATA-001
#[test]
fn data_003_another_program_changing_the_file_during_steady_typing_makes_a_conflict_copy_at_the_limit_and_both_versions_are_whole() {
    let _held = HeldClock::new();
    let (mut w, k) = note_window("limit-conflict");
    let (limit, step, start) = (autosave_limit(), autosave_limit() / 10, scheduler::now());
    for i in 0..9 {
        go_to(start + step * i);
        w.app.autosave();
        (k.edit)(&mut w.app, &k.rel);
        if i == 3 {
            crate::fsutil::write_atomic(&w.dir.join(&k.rel), b"# The other program\n").unwrap();
        }
    }
    go_to(start + limit);
    w.app.autosave();
    assert_eq!(w.on_disk(&k.rel), "# The other program\n", "the other version stays in the note");
    let copies: Vec<String> = std::fs::read_dir(&*w.dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("Start here (conflict ")).collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(marks(&w.on_disk(Path::new(&copies[0]))) - k.base, 9, "our version, with every key typed so far, is whole in the copy");
    let doc = &w.app.notes[&k.rel];
    assert!(!doc.dirty && doc.text == "# The other program\n", "the buffer takes the other version");
}

// spec: EDIT-021, VAULT-045
#[test]
fn edit_021_saves_in_the_middle_of_typing_make_no_step_and_one_undo_takes_all_the_typing_back_and_leaves_the_properties() {
    let _held = HeldClock::new();
    let (mut w, k) = note_window("limit-undo");
    let before = w.app.notes[&k.rel].text.to_string();
    w.app.undo.of(&k.rel).checkpoint(&before);
    let saves = steady(&mut w, &k, 24, autosave_limit() / 10);
    assert_eq!(saves.len(), 2, "two saves in the middle of the typing");
    let mut text = w.app.notes[&k.rel].text.to_string();
    assert!(text.contains("created:"), "the saves put the properties in");
    assert!(w.app.undo.of(&k.rel).undo(&mut text).is_some());
    assert_eq!(marks(&text), 0, "one undo takes the typing of all 24 keys back");
    assert!(text.contains("created:"), "and leaves the properties");
    assert_eq!(w.app.undo.of(&k.rel).undo(&mut text), None, "no step of a save");
}

// spec: VAULT-045, EDIT-021
#[test]
fn vault_045_an_autosave_leaves_a_block_being_typed_and_an_undo_keeps_it() {
    let _held = HeldClock::new();
    let mut w = W::new("limit-typed-block");
    let rel = PathBuf::from("Typed.md");
    crate::fsutil::write_atomic(&w.dir.join(&rel), b"Words.\n").unwrap();
    w.app.rescan();
    w.quiet();
    w.app.open(&rel, false);
    w.hl.frames(&mut w.app, 3);
    let type_and_save = |w: &mut W, text: &str| {
        let doc = w.app.notes.get_mut(&rel).unwrap();
        doc.text = text.to_string().into();
        doc.dirty = true;
        doc.last_edit = scheduler::now();
        w.app.vault.as_mut().unwrap().set_note_text(&rel, text);
        scheduler::advance(autosave_limit());
        w.app.autosave();
        assert!(!w.app.notes[&rel].dirty, "saved");
    };
    // the block typed above the words, with a save after every step
    for typed in ["---\nWords.\n", "---\nstatus: open\nWords.\n"] {
        type_and_save(&mut w, typed);
        assert_eq!(w.on_disk(&rel), typed);
        assert_eq!(w.app.notes[&rel].text.to_string(), typed);
    }
    w.app.undo.of(&rel).checkpoint("---\nstatus: open\nWords.\n");
    type_and_save(&mut w, "---\nstatus: open\n---\nWords.\n");
    let mut text = w.app.notes[&rel].text.to_string();
    assert!(text.starts_with("---\nstatus: open\ncreated: ") && text.ends_with("---\nWords.\n"), "{text:?}");
    assert_eq!(w.on_disk(&rel), text);
    assert!(w.app.undo.of(&rel).undo(&mut text).is_some(), "the closing line is taken back");
    assert!(text.starts_with("---\nstatus: open\n") && !text["---".len()..].contains("\n---\ncreated"), "{text:?}");
    assert_eq!(text.matches("---").count(), 1, "one opening line and no block in front of it: {text:?}");
}

fn gesture(w: &mut W, rel: &Path, g: Option<bool>) {
    w.app.drawings.get_mut(rel).unwrap().set_test_gesture(g);
}

// spec: DATA-001, PERF-021
#[test]
fn data_001_a_gesture_that_changes_a_drawing_holds_the_limit_back_and_the_next_frame_after_its_end_saves_the_whole_shape() {
    let _held = HeldClock::new();
    let mut w = W::new("limit-gesture");
    let k = kinds(&mut w).swap_remove(1);
    let (step, start) = (autosave_limit() / 10, scheduler::now());
    gesture(&mut w, &k.rel, Some(false));
    // the shape grows for one and a half limits; nothing is written, and the due time is not in the past (no loop of frames)
    for i in 0..15 {
        go_to(start + step * i);
        w.app.autosave();
        (k.edit)(&mut w.app, &k.rel);
        let due = w.app.autosave_due().unwrap();
        assert!(due > scheduler::now(), "key {i}: a due time that autosave does not act on");
    }
    go_to(start + step * 14 + step / 2);
    w.app.autosave();
    assert!((k.dirty)(&w.app, &k.rel) && (k.on_disk)(&w, &k.rel) == k.base, "nothing is written while the gesture goes on past the limit");
    // the gesture ends: the limit is over, the next frame saves every edit
    gesture(&mut w, &k.rel, None);
    assert!(w.app.autosave_due().unwrap() <= scheduler::now(), "due at once, counted from the first edit");
    w.app.autosave();
    assert!(!(k.dirty)(&w.app, &k.rel) && (k.on_disk)(&w, &k.rel) - k.base == 15, "the whole shape is written");
}

// spec: DATA-001, DATA-003
#[test]
fn data_003_a_conflict_on_disk_does_not_replace_a_drawing_before_its_gesture_ends() {
    let _held = HeldClock::new();
    let mut w = W::new("limit-gesture-conflict");
    let k = kinds(&mut w).swap_remove(1);
    let (limit, start) = (autosave_limit(), scheduler::now());
    (k.edit)(&mut w.app, &k.rel);
    w.app.autosave();
    gesture(&mut w, &k.rel, Some(false));
    let mut other = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    other.elements.truncate(1);
    crate::fsutil::write_atomic(&w.dir.join(&k.rel), other.to_json().as_bytes()).unwrap();
    // the shape still changes shortly before the limit: at the limit only the limit is over, not the rest
    go_to(start + limit * 9 / 10);
    (k.edit)(&mut w.app, &k.rel);
    go_to(start + limit * 11 / 10);
    w.app.autosave();
    let d = &w.app.drawings[&k.rel];
    assert!(d.dirty && d.gesture_running(), "the drawing under the pointer is still the one being drawn");
    gesture(&mut w, &k.rel, None);
    w.app.autosave();
    assert!(!w.app.drawings[&k.rel].dirty, "after the gesture the save finds the conflict and handles it");
}

// spec: DATA-001
#[test]
fn data_001_panning_a_drawing_does_not_hold_the_limit_back() {
    let _held = HeldClock::new();
    let mut w = W::new("limit-pan");
    let k = kinds(&mut w).swap_remove(1);
    (k.edit)(&mut w.app, &k.rel);
    w.app.autosave();
    gesture(&mut w, &k.rel, Some(true));
    scheduler::advance(autosave_limit());
    w.app.autosave();
    assert!(!(k.dirty)(&w.app, &k.rel), "saved at the limit during a pan");
}
