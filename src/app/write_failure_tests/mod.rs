//! Failure tests for the app's own writes (DATA-035, #1392, first part): what every operation that writes a file does when a step of
//! the write fails, runs out of disk, or stops as a crash would, when the folder is read-only, and when another program saves in between.
//!
//! The steps are never listed by hand. [`seen_of`] runs the operation once on a fresh folder with a fault that never fires and reads
//! `fault::seen()` of `shale_fsio`; every (step, n-th hit of that step) of that list is then failed in a run of its own, on a fresh folder,
//! with an error, with a full disk and as a crash. The hook is per thread, so the operation runs on the thread of the test, and the list
//! must hold a rename or an exchange: a write that went to another thread would leave it empty and fail the test instead of passing it.
//!
//! After a failure ([`after_failure`]) five things hold, whichever step it was (not every failing step is a failed save: a failed copy of
//! the attributes or sync of the folder is no error of the save, so the checks compare what the window says with what is on disk and do
//! not name the steps that must fail):
//! 1. the file is byte for byte the old text or the new text, whole (a note: without the stamps `created:` and `modified:`);
//! 2. the person's unsaved text is in the buffer or whole in a file (the file itself, a conflict copy, the trash, the recovery folder);
//! 3. the window does not claim what is not so: a buffer that is not saved is dirty and says why, one that is clean has its text in a file;
//! 4. no temporary file is left, and the same save again, with the fault gone, writes the new text and leaves the buffer clean;
//! 5. after a crash ([`after_crash`]) the app is dropped without `on_exit`, a new one is built on the folder, and the file opens as the old
//!    or the new text.

use super::data_fuzz_tests::all_files;
use super::data_tests::{locked, locks_do_not_hold, toasted};
use super::*;
use shale_fsio::fault::{self, Fault, Step};

/// What fails at the step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Error,
    NoSpace,
    Crash,
}

impl Kind {
    pub(super) fn fault(self) -> Fault {
        match self {
            Kind::Error => Fault::Error,
            Kind::NoSpace => Fault::NoSpace,
            Kind::Crash => Fault::Crash,
        }
    }
}

/// One test of one operation and one kind of failure: a test function for each of the three, from the names given.
macro_rules! three_kinds {
    ($error:ident, $nospace:ident, $crash:ident, $make:path, $act:path) => {
        #[test]
        fn $error() {
            crate::app::write_failure_tests::every_step(crate::app::write_failure_tests::Kind::Error, &$make, &$act);
        }
        #[test]
        fn $nospace() {
            crate::app::write_failure_tests::every_step(crate::app::write_failure_tests::Kind::NoSpace, &$make, &$act);
        }
        #[test]
        fn $crash() {
            crate::app::write_failure_tests::every_step(crate::app::write_failure_tests::Kind::Crash, &$make, &$act);
        }
    };
}

pub(super) use three_kinds;

mod boards;
mod drawings;
mod drive;
mod edits;
mod fuzz;
mod gone;
mod leave;
mod settings;
mod templates;
mod texts;

pub(super) use texts::text_expect;

/// The window on a vault folder, and the folder of the rescued texts of its own (nothing is written to a real data folder).
pub(super) struct World {
    pub app: ShaleApp,
    pub dir: test_dir::TestDir,
    pub rec: test_dir::TestDir,
}

/// A vault with these files (name, bytes) and the window on it.
pub(super) fn world(tag: &str, files: &[(&str, &[u8])]) -> World {
    let (mut app, dir) = super::data_tests::app_in(&format!("wf-{tag}"), files);
    let rec = test_dir::TestDir::new(&format!("wf-rec-{tag}"));
    app.recovery.root = rec.join("recovery");
    World { app, dir, rec }
}

/// A vault opens its first note in a tab when it is opened with no saved tabs: a test of a note that is **not** open closes that tab and drops the
/// buffer, so that no note of the world has one.
pub(super) fn close_all(w: &mut World) {
    while !w.app.tabbar.tabs.is_empty() {
        w.app.close_tab(0);
    }
    w.app.clear_buffers();
}

/// What the window says about one buffer.
pub(super) struct Window {
    pub dirty: bool,
    pub error: bool,
    /// the buffer holds the person's text
    pub holds: bool,
}

/// A rule about the files of the vault (the vault folder is given; the error says what is wrong).
pub(super) type VaultRule = fn(&Path) -> Result<(), String>;

/// What an operation is expected to do, built together with the world it runs in.
pub(super) struct Expect {
    /// names the operation in every message
    pub what: String,
    /// the file the operation writes, vault-relative
    pub file: String,
    /// every content the file may hold after a failure, whole: the old text, the new text (`norm`ed)
    pub ok: Vec<Vec<u8>>,
    /// the person's text (`norm`ed): it must always be somewhere
    pub mine: Vec<u8>,
    /// what another program writes (bytes as written), for the tests with another program
    pub theirs: Vec<u8>,
    /// the bytes of a file as they are compared: a note without the stamps of VAULT-045
    pub norm: fn(&[u8]) -> Vec<u8>,
    /// the buffer of the file
    pub window: fn(&ShaleApp, &Expect) -> Window,
    /// open the file in a new window; what it shows (`None`: it cannot be read)
    pub reopen: fn(&mut ShaleApp, &Path) -> Option<String>,
    /// what the new window may show after a crash: the old or the new text
    pub reopened: Vec<String>,
    /// the save writes the file itself (not a copy of it): the save that is tried again leaves `mine` at `file`
    pub in_place: bool,
    /// words of a message that claim success: a message with one of them means the text is in a file
    pub claims: Vec<&'static str>,
    /// a buffer holds the person's text while the operation runs (a note, drawing or text file that is open); false: a change of a note
    /// that has no buffer, or a new file, where a failure is told and nothing else is kept
    pub buffered: bool,
    /// the file is made by the operation: before it, it is not there (and its old content is `Vec::new()` in `ok`)
    pub created: bool,
    /// other files the operation writes: each holds one of these contents (`norm`ed) whole, whatever happens
    pub also: Vec<(String, Vec<Vec<u8>>)>,
    /// what is done to try the same save again when the operation edits a buffer (its text is already in the buffer: only the save is repeated);
    /// `None`: the operation itself is run again
    pub redo: Option<fn(&mut World)>,
    /// a rule about the files of the vault that must hold at every moment (the vault folder is given; the error says what is wrong)
    pub check: Option<VaultRule>,
    /// the bytes of the file that the operation replaces and that must then be kept whole in another file (the trash): whenever the file holds
    /// `mine`, they are somewhere (a conversion of the encoding puts the original in the trash first)
    pub replaced: Option<Vec<u8>>,
}

pub(super) type Make<'a> = &'a dyn Fn() -> (World, Expect);
pub(super) type Act<'a> = &'a dyn Fn(&mut World);

/// A note's bytes without `created:` and `modified:` (another file's bytes as they are).
pub(super) fn plain(b: &[u8]) -> Vec<u8> {
    match std::str::from_utf8(b) {
        Ok(t) => crate::note_props::unstamped(t).into_bytes(),
        Err(_) => b.to_vec(),
    }
}

/// A note's bytes for a vault with notes in Windows-1252 and in UTF-8: UTF-8 without the stamps, other bytes decoded as Windows-1252 first.
pub(super) fn plain_any(b: &[u8]) -> Vec<u8> {
    match std::str::from_utf8(b) {
        Ok(_) => plain(b),
        Err(_) => plain(crate::encoding::Charset::Windows1252.decode_single(b).as_bytes()),
    }
}

/// The bytes as they are.
pub(super) fn exact(b: &[u8]) -> Vec<u8> {
    b.to_vec()
}

fn note_window(app: &ShaleApp, x: &Expect) -> Window {
    match app.notes.get(Path::new(&x.file)) {
        Some(d) => Window { dirty: d.dirty, error: d.save_error.is_some(), holds: plain(d.text.as_bytes()) == x.mine },
        None => Window { dirty: false, error: false, holds: false },
    }
}

fn note_reopen(app: &mut ShaleApp, rel: &Path) -> Option<String> {
    app.open(rel, false);
    app.notes.get(rel).filter(|d| d.unreadable.is_none()).map(|d| crate::note_props::unstamped(d.text.as_str()))
}

/// The expectation for a note `file` that holds `old` and is saved with `new` (both as the person sees them, without stamps).
pub(super) fn note_expect(what: &str, file: &str, old: &str, new: &str) -> Expect {
    Expect {
        what: what.to_string(),
        file: file.to_string(),
        ok: vec![plain(old.as_bytes()), plain(new.as_bytes())],
        mine: plain(new.as_bytes()),
        theirs: Vec::new(),
        norm: plain,
        window: note_window,
        reopen: note_reopen,
        reopened: vec![crate::note_props::unstamped(old), crate::note_props::unstamped(new)],
        in_place: true,
        claims: vec![],
        buffered: true,
        created: false,
        also: vec![],
        redo: None,
        check: None,
        replaced: None,
    }
}

fn drawing_window(app: &ShaleApp, x: &Expect) -> Window {
    match app.drawings.get(Path::new(&x.file)) {
        Some(d) => Window { dirty: d.dirty, error: d.save_error.is_some(), holds: d.file_text().is_ok_and(|t| t.as_bytes() == x.mine.as_slice()) },
        None => Window { dirty: false, error: false, holds: false },
    }
}

fn drawing_reopen(app: &mut ShaleApp, rel: &Path) -> Option<String> {
    app.open(rel, false);
    app.drawings.get(rel).filter(|d| d.error.is_none()).map(|d| d.scene.elements.len().to_string())
}

/// The expectation for a drawing `file` that holds `old` and is saved with `new` (its file texts), which have `old_n` and `new_n` elements.
pub(super) fn drawing_expect(what: &str, file: &str, old: &str, new: &str, old_n: usize, new_n: usize) -> Expect {
    Expect {
        what: what.to_string(),
        file: file.to_string(),
        ok: vec![old.as_bytes().to_vec(), new.as_bytes().to_vec()],
        mine: new.as_bytes().to_vec(),
        theirs: Vec::new(),
        norm: exact,
        window: drawing_window,
        reopen: drawing_reopen,
        reopened: vec![old_n.to_string(), new_n.to_string()],
        in_place: true,
        claims: vec![],
        buffered: true,
        created: false,
        also: vec![],
        redo: None,
        check: None,
        replaced: None,
    }
}

/// The hidden files a write leaves behind when it is cut off (`.shale-tmp-*`, `.shale-swap-*`, `.shale-case-*`), anywhere below `root`.
pub(super) fn leftovers(root: &Path) -> Vec<PathBuf> {
    let hidden = |p: &PathBuf| p.file_name().is_some_and(|n| [".shale-tmp-", ".shale-swap-", ".shale-case-"].iter().any(|h| n.to_string_lossy().starts_with(h)));
    all_files(root).into_iter().map(|f| f.0).filter(hidden).collect()
}

/// The person's text whole in a file of the vault (the file itself, a conflict copy, the trash) or of the recovery folder.
pub(super) fn whole_somewhere(w: &World, x: &Expect) -> bool {
    [&*w.dir, &*w.rec].into_iter().any(|root| all_files(root).iter().any(|(_, b)| (x.norm)(b) == x.mine))
}

fn disk_of(w: &World, x: &Expect, label: &str) -> Vec<u8> {
    match crate::fsutil::read(w.dir.join(&x.file)) {
        Ok(b) => b,
        Err(e) if x.created && e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => panic!("{label}: the file is gone or cannot be read: {e}"),
    }
}

/// The other files of the operation hold one of their contents whole.
fn also_whole(dir: &Path, x: &Expect, label: &str) {
    for (file, ok) in &x.also {
        let bytes = crate::fsutil::read(dir.join(file)).unwrap_or_else(|e| panic!("{label}: “{file}” is gone or cannot be read: {e}"));
        assert!(ok.contains(&(x.norm)(&bytes)), "{label}: “{file}” holds neither the old nor the new text whole: {:?}", String::from_utf8_lossy(&bytes));
    }
    if let Some(check) = x.check {
        if let Err(why) = check(dir) {
            panic!("{label}: {why}");
        }
    }
}

/// The original that a conversion replaced is whole in a file of the vault (the trash) whenever the new text is at the path.
fn replaced_kept(w_dir: &Path, rec: &Path, x: &Expect, label: &str) {
    let Some(original) = &x.replaced else { return };
    let now = crate::fsutil::read(w_dir.join(&x.file)).unwrap_or_default();
    if (x.norm)(&now) != x.mine {
        return;
    }
    let kept = [w_dir, rec].into_iter().any(|root| all_files(root).iter().any(|(_, b)| b == original));
    assert!(kept, "{label}: the new text is at the path and the original it replaced is in no file (not in the trash)");
}

/// Is the person told that something was not done (a toast of a failed save or change)?
fn told(app: &ShaleApp) -> bool {
    ["Could not", "not saved", "meantime", "not changed", "not converted"].iter().any(|w| toasted(app, w))
}

/// Every (step, n-th hit of it) of one run of `act`, from `fault::seen()`; the run without a fault must save.
pub(super) fn seen_of(make: Make, act: Act) -> Vec<Step> {
    let (mut w, x) = make();
    let armed = fault::arm(Step::OpenTemp, usize::MAX, Fault::Error);
    act(&mut w);
    let seen = fault::seen();
    drop(armed);
    assert!(seen.iter().any(|s| matches!(s, Step::Rename | Step::Exchange)), "{}: no rename or exchange on this thread, so the hook does not see the write: {seen:?}", x.what);
    if x.in_place {
        assert_eq!((x.norm)(&disk_of(&w, &x, &x.what)), x.mine, "{}: the run without a fault does not save", x.what);
        assert!(!(x.window)(&w.app, &x).dirty, "{}: the run without a fault leaves the buffer dirty", x.what);
    }
    seen
}

/// Each step of `seen` with how often the step came before it: (step, n).
pub(super) fn pairs(seen: &[Step]) -> Vec<(Step, usize)> {
    seen.iter().enumerate().map(|(i, s)| (*s, seen[..i].iter().filter(|p| *p == s).count())).collect()
}

/// `act` with a failure of `kind` at every step it goes through, each on a fresh vault.
pub(super) fn every_step(kind: Kind, make: Make, act: Act) {
    let seen = seen_of(make, act);
    for (step, nth) in pairs(&seen) {
        let (mut w, x) = make();
        let label = format!("{}: {step:?} #{nth} {kind:?}", x.what);
        let armed = fault::arm(step, nth, kind.fault());
        act(&mut w);
        assert!(fault::seen().iter().filter(|s| **s == step).count() > nth, "{label}: the step was not reached: the operation does not go the same way twice");
        if kind == Kind::Crash {
            assert!(fault::crashed(), "{label}: the crash did not fire");
            after_crash(w, &x, armed, &label);
        } else {
            drop(armed);
            after_failure(&mut w, &x, &label, act);
        }
    }
}

/// The process is gone: the window is dropped without `on_exit`, a new one is built on the folder.
fn after_crash(w: World, x: &Expect, armed: fault::Armed, label: &str) {
    let World { app, dir, rec } = w;
    drop(app);
    drop(armed);
    let bytes = match crate::fsutil::read(dir.join(&x.file)) {
        Ok(b) => b,
        Err(e) if x.created && e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => panic!("{label}: the file is gone or cannot be read after the crash: {e}"),
    };
    assert!(x.ok.contains(&(x.norm)(&bytes)), "{label}: after the crash the file holds neither the old nor the new text whole: {:?}", String::from_utf8_lossy(&bytes));
    also_whole(&dir, x, label);
    replaced_kept(&dir, &rec, x, label);
    let mut next = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    next.recovery.root = rec.join("recovery");
    let shown = (x.reopen)(&mut next, Path::new(&x.file));
    assert!(shown.as_ref().is_some_and(|s| x.reopened.contains(s)), "{label}: the new window shows {shown:?}, wanted one of {:?}", x.reopened);
}

/// After a failure that is no crash (the fault is gone): the five checks of the module text.
pub(super) fn after_failure(w: &mut World, x: &Expect, label: &str, redo: Act) {
    let bytes = disk_of(w, x, label);
    assert!(x.ok.contains(&(x.norm)(&bytes)), "{label}: the file holds neither the old nor the new text whole: {:?}", String::from_utf8_lossy(&bytes));
    also_whole(&w.dir, x, label);
    replaced_kept(&w.dir, &w.rec, x, label);
    let win = (x.window)(&w.app, x);
    let kept = whole_somewhere(w, x);
    if x.buffered {
        assert!(win.holds || kept, "{label}: the person's text is in no buffer and in no file");
        if win.dirty {
            assert!(win.error || told(&w.app), "{label}: the buffer is not saved and says nothing about it");
        } else {
            assert!(kept, "{label}: the buffer is clean but its text is in no file");
        }
    } else {
        assert!(kept || told(&w.app), "{label}: the change was not made and the person is not told: {:?}", w.app.toasts);
    }
    for claim in &x.claims {
        assert!(!toasted(&w.app, claim) || kept, "{label}: the window says “{claim}” but the text is in no file: {:?}", w.app.toasts);
    }
    let left = leftovers(&w.dir);
    assert!(left.is_empty(), "{label}: a temporary file is left: {left:?}");
    match x.redo {
        Some(save_again) => save_again(w),
        None => redo(w),
    }
    let win = (x.window)(&w.app, x);
    assert!(!win.dirty && !win.error, "{label}: after the fault is gone the same save does not clear the buffer (dirty {}, error {})", win.dirty, win.error);
    if x.in_place {
        assert_eq!((x.norm)(&disk_of(w, x, label)), x.mine, "{label}: after the fault is gone the same save does not write the new text");
    } else {
        assert!(whole_somewhere(w, x), "{label}: after the fault is gone the text is in no file");
    }
    also_whole(&w.dir, x, label);
    replaced_kept(&w.dir, &w.rec, x, label);
    let left = leftovers(&w.dir);
    assert!(left.is_empty(), "{label}: a temporary file is left after the second save: {left:?}");
}

/// The folder `lock` (vault-relative, empty: the vault itself) is read-only while `act` runs.
pub(super) fn read_only_folder(make: Make, act: Act, lock: &str) {
    struct Unlock(PathBuf);
    impl Drop for Unlock {
        fn drop(&mut self) {
            locked(&self.0, false);
        }
    }
    let (mut w, x) = make();
    let folder = w.dir.join(lock);
    if locks_do_not_hold(&folder) {
        return;
    }
    let label = format!("{}: read-only folder “{lock}”", x.what);
    {
        let _unlock = Unlock(folder.clone());
        locked(&folder, true);
        act(&mut w);
    }
    after_failure(&mut w, &x, &label, act);
}

/// After another program saved the file: its text stays at the path. A buffer's text is whole in a copy and the window shows theirs; a
/// change of a note that has no buffer is not made and the person is told.
fn after_other(w: &mut World, x: &Expect, label: &str) {
    assert_eq!((x.norm)(&disk_of(w, x, label)), (x.norm)(&x.theirs), "{label}: the other program's text is not what is at the path");
    if x.buffered {
        assert!(whole_somewhere(w, x), "{label}: the person's text is in no file");
        let win = (x.window)(&w.app, x);
        assert!(!win.dirty && !win.error, "{label}: the buffer takes the other version and is clean (dirty {}, error {})", win.dirty, win.error);
        assert!(toasted(&w.app, "(conflict "), "{label}: the person is not told about the copy: {:?}", w.app.toasts);
    } else {
        assert!(told(&w.app), "{label}: the change was not made and the person is not told: {:?}", w.app.toasts);
    }
    let left = leftovers(&w.dir);
    assert!(left.is_empty(), "{label}: a hidden file is left: {left:?}");
}

/// Another program saves the file at every step before the replace (the renames before the exchange, and the exchange), in a run of its own.
pub(super) fn another_program_at_the_replace(make: Make, act: Act) {
    let seen = seen_of(make, act);
    let Some(first) = seen.iter().position(|s| *s == Step::Exchange) else {
        eprintln!("skipping: the file system of the test folder cannot exchange two files");
        return;
    };
    let at: Vec<(Step, usize)> = pairs(&seen).into_iter().enumerate().filter(|(i, (s, n))| (*s == Step::Exchange && *n == 0) || (*s == Step::Rename && *i < first)).map(|(_, p)| p).collect();
    assert!(!at.is_empty(), "no step to write at");
    for (step, nth) in at {
        let (mut w, x) = make();
        assert!(!x.theirs.is_empty(), "{}: the test has no text of the other program", x.what);
        let label = format!("{}: another program saves at {step:?} #{nth}", x.what);
        let (path, theirs) = (w.dir.join(&x.file), x.theirs.clone());
        let armed = fault::arm(step, nth, Fault::Run(Box::new(move || crate::fsutil::write_atomic(&path, &theirs).unwrap())));
        act(&mut w);
        drop(armed);
        after_other(&mut w, &x, &label);
    }
}

/// Another program saved the file after the window had loaded it and before the save.
pub(super) fn another_program_before_the_save(make: Make, act: Act) {
    let (mut w, x) = make();
    assert!(!x.theirs.is_empty(), "{}: the test has no text of the other program", x.what);
    crate::fsutil::write_atomic(&w.dir.join(&x.file), &x.theirs).unwrap();
    act(&mut w);
    after_other(&mut w, &x, &format!("{}: another program saved before the save", x.what));
}
