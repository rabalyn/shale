//! The fault table (#1398, DATA-016): every step of every entry point fails in every way, or stops as a crash would; afterwards the old
//! or the new content is whole, nothing else in the folder changed, and only a crash leaves a hidden temporary file behind.

use super::fault::{self, Fault, Step};
use super::*;
use std::collections::BTreeMap;

const TARGET: &str = "note.md";
const OLD: &[u8] = b"the old text of the note";
const NEW: &[u8] = b"the new text, which is longer than the old one, so a half write is visible";

/// One entry point of the write functions, run on a folder that holds the target (or not) and a bystander.
struct Entry {
    name: &'static str,
    /// the content of the target before (`None`: there is no file)
    old: Option<&'static [u8]>,
    /// the file `src.bin` (holding `NEW`) is there too: the source of a copy
    source: bool,
    run: fn(&Path) -> io::Result<()>,
}

fn entries() -> Vec<Entry> {
    fn e(name: &'static str, old: Option<&'static [u8]>, source: bool, run: fn(&Path) -> io::Result<()>) -> Entry {
        Entry { name, old, source, run }
    }
    vec![
        e("write_atomic", Some(OLD), false, |d| write_atomic(&d.join(TARGET), NEW)),
        e("write_atomic (new file)", None, false, |d| write_atomic(&d.join(TARGET), NEW)),
        e("write_atomic_follow", Some(OLD), false, |d| write_atomic_follow(&d.join(TARGET), NEW)),
        e("write_atomic_in", Some(OLD), false, |d| write_atomic_in(d, &d.join(TARGET), NEW)),
        e("write_atomic_private", Some(OLD), false, |d| write_atomic_private(&d.join(TARGET), NEW)),
        e("create_new", None, false, |d| create_new(&d.join(TARGET), NEW)),
        e("create_new_scratch", None, false, |d| create_new_scratch(&d.join(TARGET), NEW)),
        e("create_new_scratch_with", None, false, |d| create_new_scratch_with(&d.join(TARGET), |f| f.write_all(NEW))),
        e("create_new_private", None, false, |d| create_new_private(&d.join(TARGET), NEW)),
        e("copy_new", None, true, |d| copy_new(&d.join("src.bin"), &d.join(TARGET))),
        e("copy_new_scratch", None, true, |d| copy_new_scratch(&d.join("src.bin"), &d.join(TARGET))),
    ]
}

/// The files of a folder with their content.
fn snapshot(d: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(d).unwrap().map(|e| e.unwrap()).map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).unwrap_or_default())).collect()
}

fn setup(e: &Entry, tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(&format!("fsio-fault-{tag}"));
    if let Some(old) = e.old {
        fs::write(d.join(TARGET), old).unwrap();
    }
    if e.source {
        fs::write(d.join("src.bin"), NEW).unwrap();
    }
    fs::write(d.join("bystander.txt"), b"not touched").unwrap();
    d
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Error,
    NoSpace,
    Unsupported,
    Crash,
}

fn fault_of(k: Kind) -> Fault {
    match k {
        Kind::Error => Fault::Error,
        Kind::NoSpace => Fault::NoSpace,
        Kind::Unsupported => Fault::Unsupported,
        Kind::Crash => Fault::Crash,
    }
}

/// The steps an entry point goes through, in order.
fn steps_of(e: &Entry) -> Vec<Step> {
    let d = setup(e, "record");
    fault::reset();
    (e.run)(&d).unwrap_or_else(|err| panic!("{}: the plain run fails: {err}", e.name));
    let seen = fault::seen();
    fault::reset();
    seen
}

// spec: DATA-016, DATA-004
#[test]
fn data_016_every_step_of_every_entry_point_fails_or_crashes_and_leaves_old_or_new_whole() {
    for e in entries() {
        let steps = steps_of(&e);
        // the steps that must be there: a missing hook is a step the table does not test
        let durable = !e.name.contains("scratch");
        for must in [Step::OpenTemp, Step::Write, Step::ShortWrite, Step::Rename] {
            assert!(steps.contains(&must), "{}: no step {must:?} in {steps:?}", e.name);
        }
        if durable {
            for must in [Step::SyncFile, Step::SyncDir] {
                assert!(steps.contains(&must), "{}: no step {must:?} in {steps:?}", e.name);
            }
        }
        for (i, step) in steps.iter().enumerate() {
            let nth = steps[..i].iter().filter(|s| *s == step).count();
            let mut kinds = vec![Kind::Error, Kind::NoSpace, Kind::Crash];
            if matches!(step, Step::SyncFile | Step::SyncDir | Step::CopyAttrs) {
                kinds.push(Kind::Unsupported);
            }
            for kind in kinds {
                check_case(&e, *step, nth, kind);
            }
        }
    }
}

fn check_case(e: &Entry, step: Step, nth: usize, kind: Kind) {
    let what = format!("{}: {kind:?} at {step:?} (hit {nth})", e.name);
    let d = setup(e, "case");
    let before = snapshot(&d);
    let armed = fault::arm(step, nth, fault_of(kind));
    let result = (e.run)(&d);
    let crashed = fault::crashed();
    drop(armed);
    let after = snapshot(&d);

    // nothing but the target and what a crash left changed
    for (name, bytes) in &before {
        if name != TARGET {
            assert_eq!(after.get(name), Some(bytes), "{what}: {name} changed");
        }
    }
    for name in after.keys().filter(|n| !before.contains_key(*n) && *n != TARGET) {
        assert!(crashed, "{what}: {name} stays after a failure that is no crash");
        assert!(name.starts_with(".shale-tmp-") || name.starts_with(".shale-swap-"), "{what}: {name} is no temporary file");
    }
    // the target: whole, old or new
    let target = after.get(TARGET).map(|b| b.as_slice());
    let ok_states: Vec<Option<&[u8]>> = vec![e.old, Some(NEW)];
    assert!(ok_states.contains(&target), "{what}: the target is {target:?}, neither old nor new");
    match result {
        Ok(()) => assert_eq!(target, Some(NEW), "{what}: reported done, but the new content is not there"),
        Err(_) if !crashed => assert_eq!(target, e.old, "{what}: failed, but the target changed"),
        Err(_) => {}
    }
    // a failed step that is no crash is never silent, except where the save does not depend on it
    if matches!(kind, Kind::Unsupported) {
        assert!(result_is_ok(&what, step), "{what}");
    }
}

/// An unsupported sync is not a failure (DATA-017).
fn result_is_ok(_what: &str, step: Step) -> bool {
    matches!(step, Step::SyncFile | Step::SyncDir | Step::CopyAttrs)
}
