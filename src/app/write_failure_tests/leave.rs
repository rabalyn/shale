//! Area 8 of DATA-035: leaving a vault and quitting with unsaved text. A note, a drawing and a text file are open with typing in them that is
//! not saved; a fault hits each step of the saves that `leave_open_vault`, `close_vault`, the switch to another vault and `on_exit` make.
//!
//! Leaving: the vault stays open with every text still in its buffer, or every text is on disk (a buffer that was saved is clean and its file holds the
//! new text; a buffer that was not is dirty and holds it). Quitting: each text is in its file or whole in the recovery folder, which the test gives
//! a place of its own (nothing is written to the real data folder: the window keeps no settings in a test), and with every save failing and one step
//! of the rescue failing too, the other texts are still rescued.

use super::texts::{open_text, type_into};
use super::*;
use crate::app::vault_close::Remove;

const N_OLD: &str = "old note\n";
const N_NEW: &str = "NOTE-TOKEN typed\n";
const T_OLD: &[u8] = b"old text\n";
const T_NEW: &str = "TEXT-TOKEN typed\n";

/// What the three files hold before and after, as the files' bytes (the note without stamps).
pub(super) struct Want {
    old: [Vec<u8>; 3],
    pub(super) new: [Vec<u8>; 3],
}

pub(super) const NAMES: [&str; 3] = ["N.md", "D.excalidraw", "T.txt"];

fn norm(i: usize, b: &[u8]) -> Vec<u8> {
    if i == 0 {
        plain(b)
    } else {
        b.to_vec()
    }
}

fn scene(n: usize) -> crate::drawing::Scene {
    let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    s.elements.truncate(n);
    s
}

/// A vault with a note, a drawing and a text file, all open and edited, nothing saved.
pub(super) fn three(tag: &str) -> (World, Want) {
    let d_old = scene(3).to_json();
    let mut w = world(tag, &[("N.md", N_OLD.as_bytes()), ("D.excalidraw", d_old.as_bytes()), ("T.txt", T_OLD)]);
    w.app.open(Path::new("N.md"), false);
    w.app.open(Path::new("D.excalidraw"), true);
    open_text(&mut w.app, "T.txt");
    crate::app::data_tests::type_text(&mut w.app, "N.md", N_NEW);
    let doc = w.app.drawings.get_mut(Path::new("D.excalidraw")).unwrap();
    doc.scene.elements.truncate(1);
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
    let d_new = doc.file_text().unwrap();
    let t_new = type_into(&mut w.app, "T.txt", T_NEW);
    let want = Want { old: [plain(N_OLD.as_bytes()), d_old.into_bytes(), T_OLD.to_vec()], new: [plain(N_NEW.as_bytes()), d_new.into_bytes(), t_new] };
    (w, want)
}

/// Is the buffer of file `i` dirty, and does it hold the new text? `None`: there is no buffer (the vault was left).
pub(super) fn buffer(w: &World, want: &Want, i: usize) -> Option<(bool, bool)> {
    let rel = Path::new(NAMES[i]);
    match i {
        0 => w.app.notes.get(rel).map(|d| (d.dirty, plain(d.text.as_bytes()) == want.new[0])),
        1 => w.app.drawings.get(rel).map(|d| (d.dirty, d.file_text().is_ok_and(|t| t.as_bytes() == want.new[1].as_slice()))),
        _ => w.app.text_tabs.get(rel).and_then(|t| t.doc.as_ref()).map(|d| (d.dirty, d.render().is_ok_and(|r| r.bytes == want.new[2]))),
    }
}

fn on_disk(w: &World, i: usize) -> Vec<u8> {
    crate::fsutil::read(w.dir.join(NAMES[i])).unwrap_or_else(|e| panic!("{} cannot be read: {e}", NAMES[i]))
}

/// Each file holds the old or the new text whole. A buffer that is clean was saved (its file holds the new text), a buffer that is not saved still holds it.
/// Which of the files hold the new text.
fn each_file(w: &World, want: &Want, label: &str) -> [bool; 3] {
    let mut saved = [false; 3];
    for (i, flag) in saved.iter_mut().enumerate() {
        let disk = norm(i, &on_disk(w, i));
        assert!(disk == want.old[i] || disk == want.new[i], "{label}: {} holds neither the old nor the new text whole: {:?}", NAMES[i], String::from_utf8_lossy(&disk));
        *flag = disk == want.new[i];
        if let Some((dirty, holds)) = buffer(w, want, i) {
            assert!(*flag || (dirty && holds), "{label}: {} is not saved and its buffer does not hold the text (dirty {dirty}, holds {holds})", NAMES[i]);
            assert!(dirty || *flag, "{label}: the buffer of {} is clean and its file does not hold the text", NAMES[i]);
        }
    }
    saved
}

/// A second vault to switch to.
fn other_vault() -> test_dir::TestDir {
    let d = test_dir::TestDir::new("wf-other-vault");
    crate::fsutil::write_atomic(&d.join("Other.md"), b"other\n").unwrap();
    d
}

/// One way of leaving: what it does, and whether the vault was left afterwards.
struct Leaving {
    what: &'static str,
    act: fn(&mut World, &Path),
    left: fn(&World, &Path) -> bool,
}

fn act_leave(w: &mut World, _: &Path) {
    w.app.leave_open_vault();
}

fn act_close(w: &mut World, _: &Path) {
    let root = w.dir.to_path_buf();
    w.app.close_vault(&root, Remove::default());
}

fn act_switch(w: &mut World, other: &Path) {
    w.app.open_vault(other);
}

fn left_when_closed(w: &World, _: &Path) -> bool {
    w.app.vault.is_none()
}

fn left_when_switched(w: &World, other: &Path) -> bool {
    w.app.vault.as_ref().is_some_and(|v| crate::known_vaults::canonical(&v.root) == crate::known_vaults::canonical(other))
}

/// Every step of the saves of the leaving fails as `kind` says.
fn every_step_of_leaving(kind: Kind, how: &Leaving) {
    let other = other_vault();
    let seen = {
        let (mut w, want) = three("leave-seen");
        let armed = fault::arm(Step::OpenTemp, usize::MAX, Fault::Error);
        (how.act)(&mut w, &other);
        let seen = fault::seen();
        drop(armed);
        assert!((how.left)(&w, &other), "{}: the run without a fault does not leave the vault", how.what);
        for i in 0..3 {
            assert_eq!(norm(i, &on_disk(&w, i)), want.new[i], "{}: {} is not saved by the run without a fault", how.what, NAMES[i]);
        }
        seen
    };
    assert!(seen.iter().filter(|s| matches!(s, Step::Rename | Step::Exchange)).count() >= 3, "{}: the hook does not see the three saves: {seen:?}", how.what);
    for (step, nth) in pairs(&seen) {
        let (mut w, want) = three("leave-run");
        let label = format!("{}: {step:?} #{nth} {kind:?}", how.what);
        let armed = fault::arm(step, nth, kind.fault());
        (how.act)(&mut w, &other);
        assert!(fault::seen().iter().filter(|s| **s == step).count() > nth, "{label}: the step was not reached");
        if kind == Kind::Crash {
            assert!(fault::crashed(), "{label}: the crash did not fire");
            let World { app, dir, rec } = w;
            drop(app);
            drop(armed);
            for i in 0..3 {
                let disk = norm(i, &crate::fsutil::read(dir.join(NAMES[i])).unwrap());
                assert!(disk == want.old[i] || disk == want.new[i], "{label}: after the crash {} holds neither the old nor the new text whole", NAMES[i]);
            }
            let mut next = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
            next.recovery.root = rec.join("recovery");
            for rel in NAMES {
                next.open(Path::new(rel), false);
            }
            assert!(next.notes.get(Path::new("N.md")).is_some_and(|d| d.unreadable.is_none()) && next.drawings.get(Path::new("D.excalidraw")).is_some_and(|d| d.error.is_none()), "{label}: a new window cannot read the files");
            continue;
        }
        drop(armed);
        let left = (how.left)(&w, &other);
        let saved = each_file(&w, &want, &label);
        if left {
            assert_eq!(saved, [true; 3], "{label}: the vault was left and a text is not on disk");
        } else {
            assert!(w.app.vault.is_some(), "{label}: the vault is neither left nor open");
            assert!(!w.app.dirty_buffers().is_empty() || saved == [true; 3], "{label}: the vault was not left and nothing is unsaved");
        }
        let left_over = leftovers(&w.dir);
        assert!(left_over.is_empty(), "{label}: a temporary file is left: {left_over:?}");
        if !left {
            (how.act)(&mut w, &other);
            assert!((how.left)(&w, &other), "{label}: with the fault gone the vault is still not left: {:?}", w.app.toasts);
            for i in 0..3 {
                assert_eq!(norm(i, &on_disk(&w, i)), want.new[i], "{label}: {} is not saved after the second try", NAMES[i]);
            }
        }
    }
}

const LEAVE: Leaving = Leaving { what: "leave_open_vault", act: act_leave, left: left_when_closed };
const CLOSE: Leaving = Leaving { what: "close_vault", act: act_close, left: left_when_closed };
const SWITCH: Leaving = Leaving { what: "the switch to another vault", act: act_switch, left: left_when_switched };

// spec: DATA-035
// the break: src/app.rs, ShaleApp::prepare_vault_switch: return `true` without the `first_dirty_buffer` check (the vault is left with an unsaved buffer, its text goes with it); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
#[test]
fn data_035_leaving_a_vault_with_three_unsaved_texts_fails_at_every_step_with_an_error_and_loses_none() {
    every_step_of_leaving(Kind::Error, &LEAVE);
}

// spec: DATA-035
// the break: src/app.rs, ShaleApp::prepare_vault_switch: return `true` without the `first_dirty_buffer` check
#[test]
fn data_035_leaving_a_vault_with_three_unsaved_texts_fails_at_every_step_with_a_full_disk_and_loses_none() {
    every_step_of_leaving(Kind::NoSpace, &LEAVE);
}

// spec: DATA-035
// the break: crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
#[test]
fn data_035_leaving_a_vault_with_three_unsaved_texts_stops_as_a_crash_would_and_the_files_are_whole() {
    every_step_of_leaving(Kind::Crash, &LEAVE);
}

// spec: DATA-035
// the break: src/app/vault_close.rs, ShaleApp::close_vault: call `self.drop_open_vault();` before `prepare_vault_switch` (the buffers go before they are saved)
#[test]
fn data_035_closing_a_vault_with_three_unsaved_texts_fails_at_every_step_with_an_error_and_loses_none() {
    every_step_of_leaving(Kind::Error, &CLOSE);
}

// spec: DATA-035
// the break: src/app/vault_close.rs, ShaleApp::close_vault: call `self.drop_open_vault();` before `prepare_vault_switch`
#[test]
fn data_035_closing_a_vault_with_three_unsaved_texts_fails_at_every_step_with_a_full_disk_and_loses_none() {
    every_step_of_leaving(Kind::NoSpace, &CLOSE);
}

// spec: DATA-035
// the break: crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
#[test]
fn data_035_closing_a_vault_with_three_unsaved_texts_stops_as_a_crash_would_and_the_files_are_whole() {
    every_step_of_leaving(Kind::Crash, &CLOSE);
}

// spec: DATA-035
// the break: src/app.rs, ShaleApp::open_vault_as: remove the `if !self.prepare_vault_switch() { return; }` check (the other vault replaces the buffers before they are saved)
#[test]
fn data_035_switching_vaults_with_three_unsaved_texts_fails_at_every_step_with_an_error_and_loses_none() {
    every_step_of_leaving(Kind::Error, &SWITCH);
}

// spec: DATA-035
// the break: src/app.rs, ShaleApp::open_vault_as: remove the `if !self.prepare_vault_switch() { return; }` check
#[test]
fn data_035_switching_vaults_with_three_unsaved_texts_fails_at_every_step_with_a_full_disk_and_loses_none() {
    every_step_of_leaving(Kind::NoSpace, &SWITCH);
}

// spec: DATA-035
// the break: crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
#[test]
fn data_035_switching_vaults_with_three_unsaved_texts_stops_as_a_crash_would_and_the_files_are_whole() {
    every_step_of_leaving(Kind::Crash, &SWITCH);
}

/// Every text is in its file or whole in a file of the recovery folder; the number of texts that are in neither is returned.
fn missing_after_exit(w: &World, want: &Want, label: &str) -> usize {
    let mut missing = 0;
    for i in 0..3 {
        let disk = norm(i, &on_disk(w, i));
        assert!(disk == want.old[i] || disk == want.new[i], "{label}: {} holds neither the old nor the new text whole", NAMES[i]);
        let rescued = all_files(&w.rec).iter().any(|(_, b)| norm(i, b) == want.new[i]);
        if disk != want.new[i] && !rescued {
            missing += 1;
        }
    }
    missing
}

/// `on_exit` with a fault at every step of the saves: each text is in its file or whole in the recovery folder.
fn every_step_of_quitting(kind: Kind) {
    let seen = {
        let (mut w, want) = three("exit-seen");
        let armed = fault::arm(Step::OpenTemp, usize::MAX, Fault::Error);
        eframe::App::on_exit(&mut w.app);
        let seen = fault::seen();
        drop(armed);
        assert_eq!(missing_after_exit(&w, &want, "no fault"), 0);
        for i in 0..3 {
            assert_eq!(norm(i, &on_disk(&w, i)), want.new[i], "the run without a fault does not save {}", NAMES[i]);
        }
        seen
    };
    assert!(seen.iter().filter(|s| matches!(s, Step::Rename | Step::Exchange)).count() >= 3, "the hook does not see the three saves: {seen:?}");
    for (step, nth) in pairs(&seen) {
        let (mut w, want) = three("exit-run");
        let label = format!("on_exit: {step:?} #{nth} {kind:?}");
        let armed = fault::arm(step, nth, kind.fault());
        eframe::App::on_exit(&mut w.app);
        if kind == Kind::Crash {
            let World { app, dir, rec: _rec } = w;
            drop(app);
            drop(armed);
            for i in 0..3 {
                let disk = norm(i, &crate::fsutil::read(dir.join(NAMES[i])).unwrap());
                assert!(disk == want.old[i] || disk == want.new[i], "{label}: after the crash {} holds neither the old nor the new text whole", NAMES[i]);
            }
            continue;
        }
        drop(armed);
        assert_eq!(missing_after_exit(&w, &want, &label), 0, "{label}: a text is in neither its file nor the recovery folder");
        let left = leftovers(&w.dir);
        assert!(left.is_empty(), "{label}: a temporary file is left: {left:?}");
    }
}

// spec: DATA-035
// the break: src/app/keep_texts.rs, ShaleApp::rescue_unsaved: return `Vec::new()` at its top (nothing unsaved is rescued at exit)
#[test]
fn data_035_quitting_with_three_unsaved_texts_fails_at_every_step_with_an_error_and_each_text_is_saved_or_rescued() {
    every_step_of_quitting(Kind::Error);
}

// spec: DATA-035
// the break: src/app/keep_texts.rs, ShaleApp::rescue_unsaved: return `Vec::new()` at its top
#[test]
fn data_035_quitting_with_three_unsaved_texts_fails_at_every_step_with_a_full_disk_and_each_text_is_saved_or_rescued() {
    every_step_of_quitting(Kind::NoSpace);
}

// spec: DATA-035
// the break: crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
#[test]
fn data_035_quitting_with_three_unsaved_texts_stops_as_a_crash_would_and_the_files_are_whole() {
    every_step_of_quitting(Kind::Crash);
}

/// The vault folder is read-only, so no save works and every text must be rescued; then each step of the rescue fails in turn: the check of the close
/// (DATA-037, #1533) names that one text, the others are kept, and the end after it keeps them all.
fn every_step_of_the_rescue(kind: Kind) {
    struct Unlock(PathBuf);
    impl Drop for Unlock {
        fn drop(&mut self) {
            locked(&self.0, false);
        }
    }
    let seen = {
        let (mut w, want) = three("rescue-seen");
        if locks_do_not_hold(&w.dir) {
            return;
        }
        let _unlock = Unlock(w.dir.to_path_buf());
        locked(&w.dir, true);
        let armed = fault::arm(Step::OpenTemp, usize::MAX, Fault::Error);
        eframe::App::on_exit(&mut w.app);
        let seen = fault::seen();
        drop(armed);
        locked(&w.dir, false);
        assert_eq!(missing_after_exit(&w, &want, "read-only folder"), 0, "with every save failing each text is rescued");
        seen
    };
    for (step, nth) in pairs(&seen) {
        let (mut w, want) = three("rescue-run");
        let label = format!("a close in a read-only folder: {step:?} #{nth} {kind:?}");
        let _unlock = Unlock(w.dir.to_path_buf());
        locked(&w.dir, true);
        let armed = fault::arm(step, nth, kind.fault());
        // the check of a close (DATA-037): a text that is in no file is named, so the close is held, and the others are kept
        let unkept = w.app.keep_texts(Duration::ZERO);
        drop(armed);
        let missing = missing_after_exit(&w, &want, &label);
        assert!(missing <= unkept.len(), "{label}: {missing} texts are in no file and only {unkept:?} are named");
        assert!(unkept.len() <= 1, "{label}: a failing step of one rescue must not stop the others: {unkept:?}");
        // the fault is over: the end keeps every text
        eframe::App::on_exit(&mut w.app);
        locked(&w.dir, false);
        assert_eq!(missing_after_exit(&w, &want, &label), 0, "{label}: a text is in neither its file nor the recovery folder");
    }
}

// spec: DATA-035
// the break: src/app/keep_texts.rs, ShaleApp::rescue_unsaved: `Err(e) => eprintln!(...)` becomes `Err(e) => { eprintln!(...); return out; }` (one failed rescue stops the others)
#[test]
fn data_035_quitting_in_a_read_only_folder_rescues_every_text_and_one_failing_rescue_step_stops_no_other_with_an_error() {
    every_step_of_the_rescue(Kind::Error);
}

// spec: DATA-035
// the break: src/app/keep_texts.rs, ShaleApp::rescue_unsaved: `Err(e) => eprintln!(...)` becomes `Err(e) => { eprintln!(...); return out; }`
#[test]
fn data_035_quitting_in_a_read_only_folder_rescues_every_text_and_one_failing_rescue_step_stops_no_other_with_a_full_disk() {
    every_step_of_the_rescue(Kind::NoSpace);
}
