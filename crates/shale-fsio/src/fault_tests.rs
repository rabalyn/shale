//! The fault table (#1398, DATA-021): every step of every entry point fails in every way, or stops as a crash would; afterwards the old
//! or the new content is whole, nothing else in the folder changed, and only a crash leaves a hidden temporary file behind.

use super::fault::{self, Fault, Step};
use super::*;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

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
    /// the file is made in place (#1423): a crash may leave a half-written file under the final name, a failure that is no crash never does
    in_place: bool,
}

/// `Ok` only when the new content is in place: a "changed" answer is a failure of the table's own, nothing else writes there.
fn done(r: io::Result<Replaced>) -> io::Result<()> {
    match r? {
        Replaced::Done => Ok(()),
        other => Err(io::Error::other(format!("not done: {other:?}"))),
    }
}

fn entries() -> Vec<Entry> {
    fn e(name: &'static str, old: Option<&'static [u8]>, source: bool, run: fn(&Path) -> io::Result<()>) -> Entry {
        Entry { name, old, source, run, in_place: false }
    }
    fn ip(name: &'static str, old: Option<&'static [u8]>, source: bool, run: fn(&Path) -> io::Result<()>) -> Entry {
        Entry { name, old, source, run, in_place: true }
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
        e("copy_new_plain_from", None, true, |d| copy_new_plain_from(&mut std::fs::File::open(d.join("src.bin"))?, &d.join(TARGET))),
        e("copy_new_scratch", None, true, |d| copy_new_scratch(&d.join("src.bin"), &d.join(TARGET))),
        e("replace_if_unchanged_in", Some(OLD), false, |d| done(replace_if_unchanged_in(d, &d.join(TARGET), Some(OLD), NEW))),
        e("replace_if_unchanged_in (no file)", None, false, |d| done(replace_if_unchanged_in(d, &d.join(TARGET), None, NEW))),
        e("replace_if_unchanged_private", Some(OLD), false, |d| done(replace_if_unchanged_private(&d.join(TARGET), Some(OLD), NEW))),
        e("replace_if_unchanged_private (no file)", None, false, |d| done(replace_if_unchanged_private(&d.join(TARGET), None, NEW))),
        e("replace_existing_if_unchanged_in", Some(OLD), false, |d| done(replace_existing_if_unchanged_in(d, &d.join(TARGET), OLD, NEW))),
        // a file system that has neither a rename that never replaces nor a link (an rclone mount): the file is made in place (#1423)
        ip("create_new (in place)", None, false, |d| {
            fault::also(Step::ProbeNoReplace, 0, Fault::Unsupported);
            create_new(&d.join(TARGET), NEW)
        }),
        ip("create_new_private (in place)", None, false, |d| {
            fault::also(Step::ProbeNoReplace, 0, Fault::Unsupported);
            create_new_private(&d.join(TARGET), NEW)
        }),
        ip("copy_new (in place)", None, true, |d| {
            fault::also(Step::ProbeNoReplace, 0, Fault::Unsupported);
            copy_new(&d.join("src.bin"), &d.join(TARGET))
        }),
        ip("replace_if_unchanged_in (no file, in place)", None, false, |d| {
            fault::also(Step::ProbeNoReplace, 0, Fault::Unsupported);
            done(replace_if_unchanged_in(d, &d.join(TARGET), None, NEW))
        }),
        // a file system that says "no exchange" when the folder is asked (#1421): one rename, no swap name
        e("replace_if_unchanged_in (no exchange)", Some(OLD), false, |d| {
            fault::also(Step::ProbeExchange, 0, Fault::Unsupported);
            done(replace_if_unchanged_in(d, &d.join(TARGET), Some(OLD), NEW))
        }),
        e("replace_existing_if_unchanged_in (no exchange)", Some(OLD), false, |d| {
            fault::also(Step::ProbeExchange, 0, Fault::Unsupported);
            done(replace_existing_if_unchanged_in(d, &d.join(TARGET), OLD, NEW))
        }),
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

// spec: DATA-021, DATA-004
#[test]
fn data_021_every_step_of_every_entry_point_fails_or_crashes_and_leaves_old_or_new_whole() {
    for e in entries() {
        let steps = steps_of(&e);
        // the steps that must be there: a missing hook is a step the table does not test
        let durable = !e.name.contains("scratch");
        for must in [Step::OpenTemp, Step::Write, Step::ShortWrite].into_iter().chain((!e.in_place).then_some(Step::Rename)) {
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
            if matches!(step, Step::SyncFile | Step::SyncDir | Step::CopyAttrs | Step::Exchange | Step::ProbeExchange | Step::ProbeNoReplace) {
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
    // made in place, a crash leaves the start of the new content under the final name (and nothing else): the one price of #1423
    let half = e.in_place && crashed && target.is_some_and(|t| NEW.starts_with(t));
    assert!(ok_states.contains(&target) || half, "{what}: the target is {target:?}, neither old nor new");
    if matches!(kind, Kind::Unsupported) {
        assert!(result.is_ok(), "{what}: a file system that cannot do this is no reason to fail the save: {result:?}");
    }
    match result {
        Ok(()) => assert_eq!(target, Some(NEW), "{what}: reported done, but the new content is not there"),
        Err(_) if !crashed => assert_eq!(target, e.old, "{what}: failed, but the target changed"),
        Err(_) => {}
    }
}

fn quiet_dir(tag: &str) -> test_dir::TestDir {
    test_dir::TestDir::new(&format!("fsio-fault-{tag}"))
}

// spec: DATA-013, DATA-021
#[test]
fn data_013_the_fallback_takes_the_name_first_so_no_program_can_slip_in_and_be_replaced() {
    let d = quiet_dir("reserve-file");
    let (from, to) = (d.join("from.md"), d.join("to.md"));
    fs::write(&from, b"mine").unwrap();
    // another program that makes the file with create_new in the moment between our check and our rename finds the name taken
    let other = Rc::new(Cell::new(None));
    let seen = other.clone();
    let to2 = to.clone();
    let armed = fault::arm(
        Step::Reserve,
        0,
        Fault::Run(Box::new(move || {
            seen.set(Some(OpenOptions::new().write(true).create_new(true).open(&to2).map(|_| ()).unwrap_err().kind()));
        })),
    );
    rename_noreplace_reserving(&from, &to).unwrap();
    drop(armed);
    assert_eq!(other.get(), Some(io::ErrorKind::AlreadyExists), "the name was free in the middle of the move");
    assert_eq!(fs::read(&to).unwrap(), b"mine");
    assert!(!from.exists());
}

// spec: DATA-013, DATA-021
#[test]
fn data_013_a_file_that_replaces_the_reserved_name_is_kept_and_nothing_is_moved_over_it() {
    let d = quiet_dir("reserve-replaced");
    let (from, to) = (d.join("from.md"), d.join("to.md"));
    fs::write(&from, b"mine").unwrap();
    let to2 = to.clone();
    let armed = fault::arm(
        Step::Reserve,
        0,
        Fault::Run(Box::new(move || {
            fs::remove_file(&to2).unwrap();
            fs::write(&to2, b"theirs").unwrap();
        })),
    );
    let err = rename_noreplace_reserving(&from, &to).unwrap_err();
    drop(armed);
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&to).unwrap(), b"theirs", "their file is not replaced");
    assert_eq!(fs::read(&from).unwrap(), b"mine", "mine is still where it was");
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_folder_that_got_content_while_it_was_reserved_is_not_replaced() {
    let d = quiet_dir("reserve-dir");
    let (from, to) = (d.join("from"), d.join("to"));
    fs::create_dir(&from).unwrap();
    fs::write(from.join("a.md"), b"A").unwrap();
    let to2 = to.clone();
    let armed = fault::arm(Step::Reserve, 0, Fault::Run(Box::new(move || fs::write(to2.join("theirs.md"), b"T").unwrap())));
    let err = rename_noreplace_reserving(&from, &to).unwrap_err();
    drop(armed);
    assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(to.join("theirs.md")).unwrap(), b"T");
    assert_eq!(fs::read(from.join("a.md")).unwrap(), b"A");
    // without a program in between it is a plain move
    let (from2, to2) = (d.join("from2"), d.join("to2"));
    fs::create_dir(&from2).unwrap();
    fs::write(from2.join("b.md"), b"B").unwrap();
    rename_noreplace_reserving(&from2, &to2).unwrap();
    assert_eq!(fs::read(to2.join("b.md")).unwrap(), b"B");
    assert!(!from2.exists());
}

// spec: DATA-013, DATA-021
#[test]
fn data_013_a_crash_after_the_name_was_taken_loses_nothing() {
    let d = quiet_dir("reserve-crash");
    let (from, to) = (d.join("from.md"), d.join("to.md"));
    fs::write(&from, b"mine").unwrap();
    let armed = fault::arm(Step::Reserve, 0, Fault::Crash);
    assert!(rename_noreplace_reserving(&from, &to).is_err());
    assert!(fault::crashed());
    drop(armed);
    assert_eq!(fs::read(&from).unwrap(), b"mine");
    assert_eq!(fs::read(&to).unwrap(), b"", "an empty placeholder, nothing of the person's");
}

/// Whether this system can exchange two files in one step (the tests of the exchange only mean something where it can).
fn can_exchange(d: &Path) -> bool {
    // (the product's own look: it also takes away the file that Windows' exchange leaves under a backup name)
    let before = fs::read_dir(d).unwrap().count();
    let ok = crate::exchange_supported(d);
    assert_eq!(fs::read_dir(d).unwrap().count(), before, "the look leaves nothing behind");
    ok
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_003_a_file_that_is_changed_before_the_exchange_stays_and_the_new_text_is_not_written_over_it() {
    let d = quiet_dir("replace-race");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    // another program saves in the moment between the caller's look and the exchange
    let p2 = p.clone();
    let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::write(&p2, b"theirs").unwrap())));
    let r = replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap();
    drop(armed);
    assert_eq!(r, Replaced::Changed { kept: None });
    assert_eq!(fs::read(&p).unwrap(), b"theirs", "their version is where it was");
    assert_eq!(names(&d), vec![TARGET], "nothing of ours is left behind");
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_003_the_plain_way_without_an_exchange_still_notices_a_change_it_can_see() {
    let d = quiet_dir("replace-noexchange");
    let p = d.join(TARGET);
    fs::write(&p, b"theirs").unwrap();
    let armed = fault::arm(Step::Exchange, 0, Fault::Unsupported);
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap(), Replaced::Changed { kept: None });
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), b"theirs");
    fs::write(&p, OLD).unwrap();
    let armed = fault::arm(Step::Exchange, 0, Fault::Unsupported);
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap(), Replaced::Done);
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), NEW);
    assert_eq!(names(&d), vec![TARGET]);
}

// spec: DATA-022, DATA-021
#[test]
fn data_022_where_the_file_system_cannot_exchange_the_new_file_is_renamed_once_and_never_gets_a_swap_name() {
    let d = quiet_dir("replace-one-rename");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    // what a file system without an exchange answers when the folder is asked; the second fault is what the old code ran into, which never asked
    let armed = fault::arm(Step::ProbeExchange, 0, Fault::Unsupported);
    fault::also(Step::Exchange, 0, Fault::Unsupported);
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap(), Replaced::Done);
    let steps = fault::seen();
    drop(armed);
    // the break: in `replace_if_unchanged_in` make the line `let exchange = expected.is_none() || folder_exchanges(dir);` read `let exchange = true;` (the
    // file is then renamed to a swap name first and over the note after that): two renames and a refused exchange are seen, and both asserts fail
    assert_eq!(steps.iter().filter(|s| **s == Step::Rename).count(), 1, "one rename, not two: {steps:?}");
    assert!(!steps.contains(&Step::Exchange), "no exchange is tried where the folder said it cannot: {steps:?}");
    assert_eq!(fs::read(&p).unwrap(), NEW);
    assert_eq!(names(&d), vec![TARGET]);
}

// spec: DATA-022, DATA-021
#[test]
fn data_022_a_checked_save_without_an_exchange_still_sees_a_change_and_a_deleted_note() {
    let d = quiet_dir("replace-one-rename-changed");
    let p = d.join(TARGET);
    fs::write(&p, b"theirs").unwrap();
    let armed = fault::arm(Step::ProbeExchange, 0, Fault::Unsupported);
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap(), Replaced::Changed { kept: None });
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), b"theirs", "their version stays, and no temporary file is left");
    assert_eq!(names(&d), vec![TARGET]);
    fs::remove_file(&p).unwrap();
    let armed = fault::arm(Step::ProbeExchange, 0, Fault::Unsupported);
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap(), Replaced::Done);
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), NEW, "a note that was deleted meanwhile is written again");
    assert_eq!(names(&d), vec![TARGET]);
}

// spec: DATA-022, DATA-021
#[test]
fn data_022_a_crash_on_the_one_rename_way_leaves_the_old_or_the_new_note_and_never_a_swap_name() {
    for (step, new_is_there) in [(Step::ReadBack, false), (Step::Rename, false), (Step::SyncDir, true)] {
        let d = quiet_dir("replace-one-rename-crash");
        let p = d.join(TARGET);
        fs::write(&p, OLD).unwrap();
        let armed = fault::arm(step, 0, Fault::Crash);
        fault::also(Step::ProbeExchange, 0, Fault::Unsupported);
        let r = replace_if_unchanged_in(&d, &p, Some(OLD), NEW);
        assert!(fault::crashed(), "{step:?}");
        drop(armed);
        assert_eq!(r.is_ok(), new_is_there, "{step:?}: {r:?}");
        assert_eq!(fs::read(&p).unwrap(), if new_is_there { NEW } else { OLD }, "{step:?}: the note is whole");
        let rest: Vec<String> = names(&d).into_iter().filter(|n| n != TARGET).collect();
        // before the rename the new text is a file the sweep may delete (the old note is whole and the new text is in the editor); never a
        // name the sweep spares, which would show the person a file that is no one's copy
        assert!(rest.iter().all(|n| n.starts_with(TMP_PREFIX)), "{step:?}: {rest:?}");
        assert_eq!(rest.len(), usize::from(!new_is_there), "{step:?}: {rest:?}");
    }
}

// spec: DATA-022, DATA-021
#[test]
fn data_022_a_temporary_file_that_does_not_read_back_as_written_fails_the_save_and_the_note_stays() {
    let d = quiet_dir("replace-readback");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    // the file system stores something else than it was given
    let dir = d.path().to_path_buf();
    let armed = fault::arm(
        Step::ReadBack,
        0,
        Fault::Run(Box::new(move || {
            for e in fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(TMP_PREFIX)) {
                fs::write(e.path(), b"garbage").unwrap();
            }
        })),
    );
    let r = replace_if_unchanged_in(&d, &p, Some(OLD), NEW);
    drop(armed);
    // taking out the comparison in `read_back` (the arm `Ok(b) if b == bytes`) lets the garbage be put in place and fails here
    assert!(r.is_err(), "{r:?}");
    assert_eq!(fs::read(&p).unwrap(), OLD);
    assert_eq!(names(&d), vec![TARGET], "the temporary file is removed");
}

// spec: DATA-022
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn data_022_the_answer_whether_a_folder_can_exchange_is_found_once_per_folder_and_leaves_no_file() {
    let (a, b) = (quiet_dir("probe-a"), quiet_dir("probe-b"));
    if !can_exchange(&a) {
        return;
    }
    let p = a.join(TARGET);
    fs::write(&p, OLD).unwrap();
    fault::reset();
    assert_eq!(replace_if_unchanged_in(&a, &p, Some(OLD), NEW).unwrap(), Replaced::Done);
    assert_eq!(replace_if_unchanged_in(&a, &p, Some(NEW), OLD).unwrap(), Replaced::Done);
    let in_a = fault::seen().iter().filter(|s| **s == Step::ProbeExchange).count();
    assert_eq!(in_a, 1, "the second save of the folder does not ask again");
    let q = b.join(TARGET);
    fs::write(&q, OLD).unwrap();
    assert_eq!(replace_if_unchanged_in(&b, &q, Some(OLD), NEW).unwrap(), Replaced::Done);
    let in_both = fault::seen().iter().filter(|s| **s == Step::ProbeExchange).count();
    assert_eq!(in_both, 2, "another folder is asked for itself");
    fault::reset();
    assert_eq!(names(&a), vec![TARGET]);
    assert_eq!(names(&b), vec![TARGET]);
    // a fault that says "no" is the test's answer, not the file system's: it is not remembered
    let c = quiet_dir("probe-c");
    let armed = fault::arm(Step::ProbeExchange, 0, Fault::Unsupported);
    assert!(!folder_exchanges(&c), "the armed answer");
    drop(armed);
    assert!(folder_exchanges(&c), "the answer of the file system");
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_where_the_file_system_has_neither_a_noreplace_rename_nor_a_link_a_new_file_is_made_in_place_without_any_rename() {
    let d = quiet_dir("in-place");
    let armed = fault::arm(Step::ProbeNoReplace, 0, Fault::Unsupported);
    create_new(&d.join(TARGET), NEW).unwrap();
    let steps = fault::seen();
    drop(armed);
    // the break: delete the block `if !folder_renames_noreplace(…) { return create_in_place(…) }` of `create_new_with`; the file then goes through a
    // temporary name, a rename and (here) the placeholder of the fallback, and the steps below show it
    for step in [Step::Rename, Step::Link, Step::Reserve] {
        assert!(!steps.contains(&step), "{step:?} in {steps:?}: the new file must be made where it stays");
    }
    assert_eq!(fs::read(d.join(TARGET)).unwrap(), NEW);
    assert_eq!(names(&d), vec![TARGET]);
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_file_made_in_place_never_replaces_a_file_that_is_there_and_a_failed_write_removes_only_its_own_file() {
    let d = quiet_dir("in-place-own");
    let p = d.join(TARGET);
    // another program makes the name between our look and our creation: its file stays, with its content
    let p2 = p.clone();
    let armed = fault::arm(Step::ProbeNoReplace, 0, Fault::Unsupported);
    fault::also(Step::OpenTemp, 0, Fault::Run(Box::new(move || fs::write(&p2, b"theirs").unwrap())));
    let e = create_new(&p, NEW).unwrap_err();
    drop(armed);
    assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
    assert_eq!(fs::read(&p).unwrap(), b"theirs");
    fs::remove_file(&p).unwrap();
    // a write that fails removes the file this call made
    let armed = fault::arm(Step::ProbeNoReplace, 0, Fault::Unsupported);
    fault::also(Step::SyncFile, 0, Fault::Error);
    assert!(create_new(&p, NEW).is_err());
    drop(armed);
    assert_eq!(names(&d), Vec::<String>::new());
    // ... but not a file that another program put there meanwhile (a different file under the same name)
    let p3 = p.clone();
    let armed = fault::arm(Step::ProbeNoReplace, 0, Fault::Unsupported);
    fault::also(
        Step::SyncFile,
        0,
        Fault::RunThenError(Box::new(move || {
            fs::remove_file(&p3).unwrap();
            fs::write(&p3, b"theirs").unwrap();
        })),
    );
    assert!(create_new(&p, NEW).is_err());
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), b"theirs", "a file of another program is never removed");
}

// spec: DATA-013
#[cfg(unix)]
#[test]
fn data_013_the_answer_whether_a_folder_renames_without_replacing_is_found_once_per_folder() {
    let (a, b) = (quiet_dir("noreplace-a"), quiet_dir("noreplace-b"));
    fault::reset();
    assert!(folder_renames_noreplace(&a), "a local folder has the call");
    assert!(folder_renames_noreplace(&a));
    assert_eq!(fault::seen().iter().filter(|s| **s == Step::ProbeNoReplace).count(), 1, "asked once for the folder");
    assert!(folder_renames_noreplace(&b));
    assert_eq!(fault::seen().iter().filter(|s| **s == Step::ProbeNoReplace).count(), 2, "another folder is asked for itself");
    fault::reset();
    assert_eq!(names(&a), Vec::<String>::new(), "no probe file is left");
    // the answer of a test is not remembered
    let c = quiet_dir("noreplace-c");
    let armed = fault::arm(Step::ProbeNoReplace, 0, Fault::Unsupported);
    assert!(!folder_renames_noreplace(&c));
    drop(armed);
    assert!(folder_renames_noreplace(&c));
}

// spec: DATA-004, DATA-021
#[test]
fn data_004_every_replacing_write_reads_its_file_back_and_a_copy_that_streams_does_not() {
    let d = quiet_dir("readback-plain");
    let p = d.join(TARGET);
    fault::reset();
    write_atomic(&p, OLD).unwrap();
    // the break: remove the `if let (true, Some(bytes)) = (durable, expect)` block of `finish_file`; the step is not seen then
    assert!(fault::seen().contains(&Step::ReadBack));
    fault::reset();
    create_new_scratch(&d.join("scratch.bin"), NEW).unwrap();
    fs::write(d.join("src.bin"), NEW).unwrap();
    copy_new(&d.join("src.bin"), &d.join("copy.bin")).unwrap();
    assert!(!fault::seen().contains(&Step::ReadBack), "a scratch file and a streamed copy are not read back");
    // what comes back differently fails the save, and the old file is untouched
    let dir = d.path().to_path_buf();
    let armed = fault::arm(
        Step::ReadBack,
        0,
        Fault::Run(Box::new(move || {
            for e in fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(TMP_PREFIX)) {
                fs::write(e.path(), b"garbage").unwrap();
            }
        })),
    );
    assert!(write_atomic(&p, NEW).is_err());
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), OLD);
}

/// A folder with the file `from.md` (`OLD`) and the faults that make the file system refuse both `RENAME_NOREPLACE` and the hard link, as an
/// rclone mount does. The probe of the folder says "yes" (it is a local folder: the answer that is remembered for a mount that came later).
#[cfg(unix)]
fn refusing(tag: &str) -> (test_dir::TestDir, fault::Armed) {
    let d = quiet_dir(tag);
    fs::write(d.join("from.md"), OLD).unwrap();
    let armed = fault::arm(Step::NoReplace, 0, Fault::Unsupported);
    fault::also(Step::Link, 0, Fault::Unsupported);
    (d, armed)
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_file_is_moved_by_copy_when_both_the_rename_and_the_link_are_refused_and_no_placeholder_is_made() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let (d, armed) = refusing("move-copy");
    fs::set_permissions(d.join("from.md"), fs::Permissions::from_mode(0o640)).unwrap();
    let old_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    File::options().write(true).open(d.join("from.md")).unwrap().set_modified(old_time).unwrap();
    // the answer remembered for this folder is "yes" (a stale one, as after a mount over the folder): the move must not rely on it
    assert!(folder_renames_noreplace(&d));
    rename_noreplace(&d.join("from.md"), &d.join("to.md")).unwrap();
    let steps = fault::seen();
    drop(armed);
    // the break: in `rename_noreplace_fallback` answer `Err(_) => return move_by_copy(from, to)` with `Err(_) => {}` (the placeholder way again)
    assert!(!steps.contains(&Step::Reserve), "no placeholder is made for a file: {steps:?}");
    assert_eq!(fs::read(d.join("to.md")).unwrap(), OLD);
    assert_eq!(names(&d), vec!["to.md"]);
    let m = fs::metadata(d.join("to.md")).unwrap();
    assert_eq!(m.mode() & 0o777, 0o640, "the permissions go along");
    assert_eq!(m.modified().unwrap(), old_time, "the modification time goes along");
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_new_file_after_a_stale_yes_is_made_without_a_placeholder_too() {
    let (d, armed) = refusing("move-stale-new");
    assert!(folder_renames_noreplace(&d));
    create_new(&d.join(TARGET), NEW).unwrap();
    let steps = fault::seen();
    drop(armed);
    assert!(!steps.contains(&Step::Reserve), "{steps:?}");
    assert_eq!(fs::read(d.join(TARGET)).unwrap(), NEW);
    assert_eq!(names(&d), vec!["from.md", TARGET]);
}

/// Make the next no-replace rename meet a file system that refuses the call and the link (the plans fire once each).
#[cfg(unix)]
fn refuse_next() {
    fault::also(Step::NoReplace, 0, Fault::Unsupported);
    fault::also(Step::Link, 0, Fault::Unsupported);
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_move_by_copy_never_replaces_and_a_changed_source_or_a_different_copy_or_a_source_that_stays_leaves_one_note() {
    let (d, armed) = refusing("move-copy-fail");
    // a file at the new name: it stays, the source stays
    fs::write(d.join("to.md"), b"theirs").unwrap();
    assert_eq!(rename_noreplace(&d.join("from.md"), &d.join("to.md")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!((fs::read(d.join("to.md")).unwrap(), fs::read(d.join("from.md")).unwrap()), (b"theirs".to_vec(), OLD.to_vec()));
    fs::remove_file(d.join("to.md")).unwrap();
    // the source is written after the copy was compared: it stays as it is now, and our copy is removed
    // (the break: delete the comparison of length and modification time in `move_by_copy`; the changed source is then removed)
    let from = d.join("from.md");
    refuse_next();
    fault::also(Step::MoveRecheck, 0, Fault::Run(Box::new(move || fs::write(&from, b"changed meanwhile, and longer").unwrap())));
    assert!(rename_noreplace(&d.join("from.md"), &d.join("to.md")).is_err());
    assert_eq!(fs::read(d.join("from.md")).unwrap(), b"changed meanwhile, and longer");
    assert_eq!(names(&d), vec!["from.md"], "our own copy is removed");
    fs::write(d.join("from.md"), OLD).unwrap();
    // the copy is not what the source holds (the break: make `same_bytes` answer `Ok(true)`): the copy goes, the source stays
    let to = d.join("to.md");
    refuse_next();
    fault::also(Step::MoveCompare, 0, Fault::Run(Box::new(move || fs::write(&to, b"garbled").unwrap())));
    assert!(rename_noreplace(&d.join("from.md"), &d.join("to.md")).is_err());
    assert_eq!(fs::read(d.join("from.md")).unwrap(), OLD);
    assert_eq!(names(&d), vec!["from.md"]);
    // the removal of the source fails: it may have been done on the server, so the copy STAYS and the error says so (two notes are harmless,
    // none is a loss); never `AlreadyExists`, which a caller would answer with the next free name and a second move
    // (the break: set `own.done = true` after the removal instead of before it)
    refuse_next();
    fault::also(Step::MoveRemove, 0, Fault::Error);
    let e = rename_noreplace(&d.join("from.md"), &d.join("to.md")).unwrap_err();
    assert_ne!(e.kind(), io::ErrorKind::AlreadyExists);
    assert!(e.to_string().contains("under both names"), "{e}");
    assert_eq!((fs::read(d.join("from.md")).unwrap(), fs::read(d.join("to.md")).unwrap()), (OLD.to_vec(), OLD.to_vec()));
    assert_eq!(names(&d), vec!["from.md", "to.md"]);
    drop(armed);
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_source_that_was_removed_on_the_server_or_cannot_be_seen_any_more_never_costs_the_copy() {
    // the removal was done (a broken connection answers an error after the server did it): the copy is the only file, and it stays
    // (the break: set `own.done = true` after the removal in `move_by_copy`)
    let (d, armed) = refusing("move-copy-gone");
    let from = d.join("from.md");
    fault::also(Step::MoveRemove, 0, Fault::RunThenError(Box::new(move || fs::remove_file(&from).unwrap())));
    assert!(rename_noreplace(&d.join("from.md"), &d.join("to.md")).is_err());
    assert_eq!(fs::read(d.join("to.md")).unwrap(), OLD, "the copy is all that is left, whole");
    assert_eq!(names(&d), vec!["to.md"]);
    drop(armed);
    // the source is gone when it is looked at again (the break: `?` instead of `own.done = true; return Err(..)` at the `symlink_metadata` of the recheck)
    let (d, armed) = refusing("move-copy-gone2");
    let from = d.join("from.md");
    fault::also(Step::MoveRecheck, 0, Fault::Run(Box::new(move || fs::remove_file(&from).unwrap())));
    assert!(rename_noreplace(&d.join("from.md"), &d.join("to.md")).is_err());
    assert_eq!(fs::read(d.join("to.md")).unwrap(), OLD);
    drop(armed);
    // the source cannot be opened for the comparison (the break: remove `own.done = true` from the `Cmp::Source` arm)
    let (d, armed) = refusing("move-copy-gone3");
    let from = d.join("from.md");
    fault::also(Step::MoveCompare, 0, Fault::Run(Box::new(move || fs::remove_file(&from).unwrap())));
    let e = rename_noreplace(&d.join("from.md"), &d.join("to.md")).unwrap_err();
    assert!(e.to_string().contains("under both names"), "{e}");
    assert_eq!(fs::read(d.join("to.md")).unwrap(), OLD);
    drop(armed);
    // only a source that was SEEN changed removes the copy (the other test); a mode or time that the file system refuses is no failure
    assert!(tolerated(&io::Error::from_raw_os_error(libc::EPERM)) && tolerated(&io::Error::from_raw_os_error(libc::ENOTSUP)));
    assert!(!tolerated(&io::Error::from_raw_os_error(libc::EIO)));
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_folder_is_moved_after_its_recent_files_were_read_and_one_that_cannot_be_read_fails_before_anything_changed() {
    let d = quiet_dir("folder-settle");
    fs::create_dir_all(d.join("f/sub")).unwrap();
    fs::write(d.join("f/new.md"), OLD).unwrap();
    fs::write(d.join("f/sub/newer.md"), NEW).unwrap();
    fs::write(d.join("f/old.md"), b"settled long ago").unwrap();
    File::options().write(true).open(d.join("f/old.md")).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)).unwrap();
    std::os::unix::fs::symlink("new.md", d.join("f/link.md")).unwrap();
    let armed = fault::arm(Step::NoReplace, 0, Fault::Unsupported);
    rename_noreplace(&d.join("f"), &d.join("g")).unwrap();
    let steps = fault::seen();
    drop(armed);
    // the break: delete the call `settle_folder(from, 0)?` in `rename_noreplace_fallback`; no file is read then
    assert_eq!(steps.iter().filter(|s| **s == Step::SettleRead).count(), 2, "the two recent files, not the old one and not the link: {steps:?}");
    assert_eq!(fs::read(d.join("g/sub/newer.md")).unwrap(), NEW);
    assert_eq!(names(&d), vec!["g"]);
    // a file that cannot be read: nothing is changed, no placeholder is made
    let armed = fault::arm(Step::NoReplace, 0, Fault::Unsupported);
    fault::also(Step::SettleRead, 1, Fault::Error);
    assert!(rename_noreplace(&d.join("g"), &d.join("h")).is_err());
    drop(armed);
    assert_eq!(names(&d), vec!["g"], "the folder stays where it is and no `h` was made");
    // a rename of the folder that fails after the placeholder: the error says what is where, and nothing that holds something is removed
    let armed = fault::arm(Step::NoReplace, 0, Fault::Unsupported);
    fault::also(Step::Reserve, 0, Fault::Error);
    let e = rename_noreplace(&d.join("g"), &d.join("h")).unwrap_err();
    drop(armed);
    assert!(e.to_string().contains("nothing was removed"), "{e}");
    assert_eq!(fs::read(d.join("g/sub/newer.md")).unwrap(), NEW);
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_source_whose_attributes_changed_but_whose_bytes_did_not_is_still_moved() {
    // a file system that caches attributes says the old length and time for a file that was written a moment ago (rclone, a note just emptied):
    // the bytes decide, not the attributes (the break: make `unchanged` the only condition, without the `same_bytes` of the recheck)
    let (d, armed) = refusing("move-copy-attrs");
    let from = d.join("from.md");
    fault::also(
        Step::MoveRecheck,
        0,
        Fault::Run(Box::new(move || {
            File::options().write(true).open(&from).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000)).unwrap();
        })),
    );
    rename_noreplace(&d.join("from.md"), &d.join("to.md")).unwrap();
    drop(armed);
    assert_eq!(fs::read(d.join("to.md")).unwrap(), OLD);
    assert_eq!(names(&d), vec!["to.md"]);
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_crash_in_a_move_by_copy_leaves_the_source_whole_and_the_copy_whole_or_half() {
    for step in [Step::Write, Step::SyncFile, Step::MoveCompare, Step::MoveRemove] {
        let (d, armed) = refusing("move-copy-crash");
        fault::also(step, 0, Fault::Crash);
        assert!(rename_noreplace(&d.join("from.md"), &d.join("to.md")).is_err(), "{step:?}");
        assert!(fault::crashed(), "{step:?}");
        drop(armed);
        assert_eq!(fs::read(d.join("from.md")).unwrap(), OLD, "{step:?}: the source is whole");
        if let Ok(copy) = fs::read(d.join("to.md")) {
            assert!(OLD.starts_with(&copy) || copy == OLD, "{step:?}: the copy is whole or the start of the file");
        }
    }
}

// spec: DATA-013
#[cfg(unix)]
#[test]
fn data_013_a_link_is_renamed_as_a_link_and_never_copied_through() {
    let (d, armed) = refusing("move-link");
    std::os::unix::fs::symlink("from.md", d.join("ln.md")).unwrap();
    rename_noreplace(&d.join("ln.md"), &d.join("ln2.md")).unwrap();
    drop(armed);
    assert!(fs::symlink_metadata(d.join("ln2.md")).unwrap().file_type().is_symlink(), "still a link, not a copy of what it points at");
    assert_eq!(fs::read(d.join("from.md")).unwrap(), OLD);
}

// spec: DATA-013
#[cfg(unix)]
#[test]
fn data_013_the_answers_about_a_folder_are_kept_for_its_path_and_its_device() {
    use std::os::unix::fs::MetadataExt;
    let d = quiet_dir("remembered");
    // the break: let `dir_key` answer `0` for the device
    assert_eq!(dir_key(&d).1, fs::metadata(&d).unwrap().dev());
    let known = Remembered::new();
    let (a, b) = ((d.path().to_path_buf(), 1), (d.path().to_path_buf(), 2));
    assert_eq!(known.get(&a), None);
    known.put(a.clone(), true);
    assert_eq!(known.get(&a), Some(true));
    assert_eq!(known.get(&b), None, "a file system mounted over the same folder is asked again");
}

/// A folder whose file system has neither a rename that never replaces nor an exchange (an rclone mount), for the tests of an empty text.
#[cfg(unix)]
fn no_rename_folder(tag: &str) -> (test_dir::TestDir, fault::Armed) {
    let d = quiet_dir(tag);
    fs::write(d.join(TARGET), OLD).unwrap();
    let armed = fault::arm(Step::ProbeNoReplace, 0, Fault::Unsupported);
    fault::also(Step::ProbeExchange, 0, Fault::Unsupported);
    (d, armed)
}

// spec: DATA-004, DATA-022, DATA-021
#[cfg(unix)]
#[test]
fn data_004_an_empty_text_where_the_folder_has_no_exclusive_rename_is_made_in_place_with_no_temporary_file_and_no_rename() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let (d, armed) = no_rename_folder("empty-in-place");
    fs::set_permissions(d.join(TARGET), fs::Permissions::from_mode(0o640)).unwrap();
    let inode = fs::metadata(d.join(TARGET)).unwrap().ino();
    write_atomic(&d.join(TARGET), b"").unwrap();
    let steps = fault::seen();
    drop(armed);
    // the break: delete the block `if bytes.is_empty() && !folder_renames_noreplace(…) { return empty_in_place(…) }` of `write_atomic_with`; the
    // rename of an empty temporary file is then seen
    assert!(!steps.contains(&Step::Rename) && !steps.contains(&Step::OpenTemp), "{steps:?}");
    assert!(fs::read(d.join(TARGET)).unwrap().is_empty());
    let m = fs::metadata(d.join(TARGET)).unwrap();
    assert_eq!((m.ino(), m.mode() & 0o777), (inode, 0o640), "the same file, with its mode");
    assert_eq!(names(&d), vec![TARGET]);
    // a file that is not there is made, in place
    let armed = fault::arm(Step::ProbeNoReplace, 0, Fault::Unsupported);
    write_atomic(&d.join("new.md"), b"").unwrap();
    assert!(!fault::seen().contains(&Step::Rename));
    drop(armed);
    assert_eq!(fs::read(d.join("new.md")).unwrap(), b"");
    // a private file is owner only afterwards
    let armed = fault::arm(Step::ProbeNoReplace, 0, Fault::Unsupported);
    write_atomic_private(&d.join(TARGET), b"").unwrap();
    drop(armed);
    assert_eq!(fs::metadata(d.join(TARGET)).unwrap().mode() & 0o777, 0o600);
    // a text that is not empty keeps the temporary file and the rename, and a local folder keeps its way for the empty one
    fault::reset();
    write_atomic(&d.join(TARGET), b"x").unwrap();
    assert!(fault::seen().contains(&Step::Rename));
    fault::reset();
    write_atomic(&d.join(TARGET), b"").unwrap();
    assert!(fault::seen().contains(&Step::Rename), "a local disk is not asked to do anything new");
}

// spec: DATA-004, DATA-021
#[cfg(unix)]
#[test]
fn data_004_an_empty_text_in_place_leaves_the_old_text_when_it_fails_before_and_refuses_what_the_rename_refuses() {
    let (d, armed) = no_rename_folder("empty-in-place-fail");
    // nothing is changed before the truncation (the break: truncate before `hit!(Truncate)` in `truncate_in_place`)
    fault::also(Step::Truncate, 0, Fault::Error);
    assert!(write_atomic(&d.join(TARGET), b"").is_err());
    assert_eq!(fs::read(d.join(TARGET)).unwrap(), OLD);
    // the answer of a test is not remembered, and the plan of the first write is used up: say it again before each write
    fault::also(Step::ProbeNoReplace, 0, Fault::Unsupported);
    fault::also(Step::Truncate, 0, Fault::Crash);
    assert!(write_atomic(&d.join(TARGET), b"").is_err());
    assert_eq!(fs::read(d.join(TARGET)).unwrap(), OLD);
    drop(armed);
    // a link is refused by `write_atomic`, and followed (the link stays a link) by `write_atomic_follow`
    let (d, armed) = no_rename_folder("empty-in-place-link");
    std::os::unix::fs::symlink(TARGET, d.join("ln.md")).unwrap();
    assert!(write_atomic(&d.join("ln.md"), b"").is_err());
    assert_eq!(fs::read(d.join(TARGET)).unwrap(), OLD);
    fault::also(Step::ProbeNoReplace, 0, Fault::Unsupported);
    write_atomic_follow(&d.join("ln.md"), b"").unwrap();
    drop(armed);
    assert!(fs::symlink_metadata(d.join("ln.md")).unwrap().file_type().is_symlink());
    assert!(fs::read(d.join(TARGET)).unwrap().is_empty());
    // a read-only file is refused, as before
    let (d, armed) = no_rename_folder("empty-in-place-ro");
    fs::set_permissions(d.join(TARGET), std::os::unix::fs::PermissionsExt::from_mode(0o444)).unwrap();
    assert!(write_atomic(&d.join(TARGET), b"").is_err());
    drop(armed);
    assert_eq!(fs::read(d.join(TARGET)).unwrap(), OLD);
}

// spec: DATA-003, DATA-022, DATA-021
#[cfg(unix)]
#[test]
fn data_022_a_checked_save_of_an_empty_text_truncates_in_place_only_what_it_checked() {
    let (d, armed) = no_rename_folder("empty-checked");
    let p = d.join(TARGET);
    // another program changed the note: it stays (the break: truncate without the `fs::read` comparison in `replace_empty_in_place`)
    fs::write(&p, b"theirs").unwrap();
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), b"").unwrap(), Replaced::Changed { kept: None });
    assert_eq!(fs::read(&p).unwrap(), b"theirs");
    fs::write(&p, OLD).unwrap();
    fault::also(Step::ProbeNoReplace, 0, Fault::Unsupported);
    fault::also(Step::ProbeExchange, 0, Fault::Unsupported);
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), b"").unwrap(), Replaced::Done);
    let steps = fault::seen();
    assert!(!steps.contains(&Step::Rename) && !steps.contains(&Step::OpenTemp), "{steps:?}");
    assert!(fs::read(&p).unwrap().is_empty());
    // deleted meanwhile: made anew
    fs::remove_file(&p).unwrap();
    fault::also(Step::ProbeNoReplace, 0, Fault::Unsupported);
    fault::also(Step::ProbeExchange, 0, Fault::Unsupported);
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), b"").unwrap(), Replaced::Done);
    drop(armed);
    assert_eq!(names(&d), vec![TARGET]);
}

// spec: DATA-013, DATA-022
#[cfg(unix)]
#[test]
fn data_022_a_probe_file_holds_a_byte_so_that_removing_it_at_once_leaves_nothing_on_a_mount_that_keeps_empty_files() {
    let d = quiet_dir("probe-byte");
    // the break: delete `f.write_all(b"x")?;` in `make_probe_file`; the probes of the folder are then empty files that are made and removed at once
    let f = make_probe_file(&d.join("probe-a"), None).unwrap();
    assert_eq!(f.metadata().unwrap().len(), 1);
    drop(f);
    fs::remove_file(d.join("probe-a")).unwrap();
    // the probes themselves leave nothing behind, and the one of the mode probe too
    let _ = folder_exchanges(&d);
    let _ = folder_renames_noreplace(&d);
    let _ = new_file_mode(&d);
    assert_eq!(names(&d), Vec::<String>::new());
}

// spec: DATA-013, DATA-022, DATA-004
#[cfg(unix)]
#[test]
fn data_022_a_probe_file_whose_byte_cannot_be_written_is_removed_and_says_nothing() {
    let d = quiet_dir("probe-full");
    // a full disk at the byte of a probe file: the file is removed again (the break: delete `cleanup_remove(path)` in the error arm of `make_probe_file`)
    let armed = fault::arm(Step::ProbeWrite, 0, Fault::NoSpace);
    assert!(make_probe_file(&d.join("probe-a"), None).is_err());
    drop(armed);
    assert_eq!(names(&d), Vec::<String>::new());
    // every probe of a folder treats it as "says nothing": the usual answer, nothing remembered, no file left behind
    let armed = fault::arm(Step::ProbeWrite, 0, Fault::NoSpace);
    fault::also(Step::ProbeWrite, 1, Fault::NoSpace);
    fault::also(Step::ProbeWrite, 2, Fault::NoSpace);
    assert!(folder_exchanges(&d), "an exchange is tried for real then");
    assert!(folder_renames_noreplace(&d), "so is a rename that never replaces");
    assert_eq!(new_file_mode(&d), PRIVATE_MODE, "the safe mode");
    drop(armed);
    assert_eq!(names(&d), Vec::<String>::new());
    // nothing was remembered: the next look asks again, and the one after that does not
    fault::reset();
    let (a, b, c) = (folder_exchanges(&d), folder_renames_noreplace(&d), new_file_mode(&d));
    let asked = |step| fault::seen().iter().filter(|s| **s == step).count();
    assert_eq!((asked(Step::ProbeExchange), asked(Step::ProbeNoReplace)), (1, 1));
    assert_eq!((folder_exchanges(&d), folder_renames_noreplace(&d), new_file_mode(&d)), (a, b, c));
    assert_eq!((asked(Step::ProbeExchange), asked(Step::ProbeNoReplace)), (1, 1), "now it is remembered");
    assert_eq!(names(&d), Vec::<String>::new());
}

// spec: DATA-004
#[cfg(unix)]
#[test]
fn data_004_the_mode_of_new_files_is_kept_for_a_folder_and_its_device() {
    let d = quiet_dir("mode-device");
    fault::reset();
    let key = |dev| (d.path().to_path_buf(), dev);
    let asked = || fault::seen().iter().filter(|s| **s == Step::ProbeWrite).count();
    let usual = mode_for(key(1), &d);
    assert_eq!((mode_for(key(1), &d), asked()), (usual, 1), "the same folder on the same device is asked once");
    // the break: let `mode_for` look the answer up under `(key.0.clone(), 0)`
    assert_eq!((mode_for(key(2), &d), asked()), (usual, 2), "a file system mounted over the folder is asked again");
    // and `new_file_mode` takes the device the folder is on
    assert_eq!(new_file_mode(&d), usual);
}

/// Whether the disk of the tests holds one file for `Plan.md` and `plan.md` (the usual disk of a Mac).
#[cfg(unix)]
fn ignores_letter_case(dir: &Path) -> bool {
    fs::write(dir.join("Case-probe"), b"x").unwrap();
    let one = fs::symlink_metadata(dir.join("case-probe")).is_ok();
    fs::remove_file(dir.join("Case-probe")).unwrap();
    one
}

/// Say again that the folder has neither a rename that never replaces nor a link (the plans of a test fire once, and the answer is not remembered).
#[cfg(unix)]
fn direct_again() {
    fault::also(Step::ProbeNoReplace, 0, Fault::Unsupported);
    fault::also(Step::NoReplace, 0, Fault::Unsupported);
    fault::also(Step::Link, 0, Fault::Unsupported);
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_where_the_folder_has_no_exclusive_rename_another_spelling_of_a_new_name_is_a_name_that_is_taken() {
    // A server that ignores letter case holds one file for `Plan.md` and `plan.md`: here the two are different files, so what stays tells whether the
    // other spelling was refused (the old note whole, nothing made) or taken as an own file. On a disk that ignores letter case itself (a Mac's)
    // the name is found before any of that: it is refused all the same, the message says only that the file is there, and a plain
    // `write_atomic` is a save of that very file, so it is not tried here.
    let d = quiet_dir("spelling-taken");
    let one_name = ignores_letter_case(&d);
    let (other, mine) = (d.join("Plan.md"), d.join("plan.md"));
    fs::write(&other, b"the other note").unwrap();
    let armed = fault::arm(Step::OpenTemp, 99, Fault::Error);
    let refused = |what: &str, r: io::Result<()>| {
        let e = r.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{what}: {e}");
        assert!(one_name || e.to_string().contains("Plan.md"), "{what}: the error names the file that is there: {e}");
        assert_eq!(fs::read(&other).unwrap(), b"the other note", "{what}");
        assert_eq!(names(&d), vec!["Plan.md"], "{what}: nothing was made");
    };
    // the break for each line: delete `refuse_other_spelling(path)?;` in `create_in_place`, the block with `refuse_other_spelling(&target)?` in
    // `write_atomic_with`, the call `case_twin_move(from, to)` in `rename_noreplace_fallback`
    direct_again();
    refused("create_new", create_new(&mine, b"mine"));
    direct_again();
    refused("create_new_private", create_new_private(&mine, b"mine"));
    fs::write(d.join("src.bin"), b"copied").unwrap();
    direct_again();
    let r = copy_new(&d.join("src.bin"), &mine);
    assert_eq!(r.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(names(&d), vec!["Plan.md", "src.bin"]);
    fs::remove_file(d.join("src.bin")).unwrap();
    if !one_name {
        direct_again();
        refused("write_atomic to a missing file", write_atomic(&mine, b"mine"));
        direct_again();
        refused("write_atomic of an empty text", write_atomic(&mine, b""));
    }
    direct_again();
    // a checked save of a file that is not there: the other spelling is "another program made it", so it is a conflict (the caller keeps its text
    // as a conflict copy), and nothing is written over the other note
    assert_eq!(replace_if_unchanged_in(&d, &mine, None, b"mine").unwrap(), Replaced::Changed { kept: None });
    assert_eq!(fs::read(&other).unwrap(), b"the other note");
    assert_eq!(names(&d), vec!["Plan.md"]);
    // another note moved onto the other spelling
    fs::write(d.join("src.md"), b"a third note").unwrap();
    direct_again();
    let e = rename_noreplace(&d.join("src.md"), &mine).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
    assert_eq!((fs::read(&other).unwrap(), fs::read(d.join("src.md")).unwrap()), (b"the other note".to_vec(), b"a third note".to_vec()));
    assert_eq!(names(&d), vec!["Plan.md", "src.md"]);
    drop(armed);
    // a local disk that tells the two apart has two files there, and is not asked anything new; one that does not keeps the note that is there,
    // with its own calls too
    if one_name {
        assert_eq!(create_new(&mine, b"mine").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(rename_noreplace(&d.join("src.md"), &mine).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(names(&d), vec!["Plan.md", "src.md"]);
    } else {
        create_new(&mine, b"mine").unwrap();
    }
    assert_eq!(fs::read(&other).unwrap(), b"the other note");
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_move_that_only_changes_the_letter_case_goes_through_a_temporary_name_so_the_old_spelling_is_gone_before_the_new_one_is_made() {
    let d = quiet_dir("spelling-order");
    fs::write(d.join("Plan.md"), b"plan").unwrap();
    // at the moment the copy is written, which names are in the folder? On a server that ignores letter case `Plan.md` and `PLAN.md` are one
    // file, and a copy made while the old spelling is still there writes into the file that is then removed (the break: delete the
    // `from.file_name() == Some(..)` branch of `case_twin_move`, the old order)
    let seen: std::rc::Rc<std::cell::RefCell<Vec<Vec<String>>>> = Default::default();
    let armed = fault::arm(Step::OpenTemp, 99, Fault::Error);
    // the rename itself and its two steps are three calls of the no-replace rename: all are told that the file system has neither call
    direct_again();
    direct_again();
    direct_again();
    let (dir, log) = (d.path().to_path_buf(), seen.clone());
    fault::also(Step::Write, 1, Fault::Run(Box::new(move || log.borrow_mut().push(names(&dir)))));
    rename_noreplace(&d.join("Plan.md"), &d.join("PLAN.md")).unwrap();
    drop(armed);
    assert_eq!(names(&d), vec!["PLAN.md"]);
    assert_eq!(fs::read(d.join("PLAN.md")).unwrap(), b"plan");
    let at_the_second_write = seen.borrow().last().cloned().unwrap();
    assert!(!at_the_second_write.iter().any(|n| n == "Plan.md"), "the old spelling is still there when the new one is made: {at_the_second_write:?}");
    assert!(at_the_second_write.iter().any(|n| n.starts_with(CASE_PREFIX)) && at_the_second_write.iter().any(|n| n == "PLAN.md"), "{at_the_second_write:?}");
}

/// A folder `f` with two recent notes and one of the probe files of this crate, and the answer of a file system with no rename that never replaces.
#[cfg(unix)]
fn folder_with_probe(tag: &str) -> (test_dir::TestDir, fault::Armed) {
    let d = quiet_dir(tag);
    fs::create_dir_all(d.join("f/sub")).unwrap();
    fs::write(d.join("f/a.md"), b"recent").unwrap();
    fs::write(d.join("f/sub/b.md"), b"recent").unwrap();
    fs::write(d.join(format!("f/{TMP_PREFIX}probe-1-1-a")), b"x").unwrap();
    let armed = fault::arm(Step::NoReplace, 0, Fault::Unsupported);
    (d, armed)
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_probe_file_of_the_crate_that_the_listing_shows_and_is_gone_is_skipped_when_a_folder_is_moved() {
    let (d, armed) = folder_with_probe("folder-probe-gone");
    // the probe file is removed after the listing and before it is read (rclone keeps a listing for a moment); the notes are there
    // (the break: delete the `is_probe_name(path)` arm of `listed`; the move then waits and fails on the probe name)
    let probe = d.join(format!("f/{TMP_PREFIX}probe-1-1-a"));
    fault::also(Step::SettleRead, 0, Fault::Run(Box::new(move || fs::remove_file(&probe).unwrap())));
    rename_noreplace(&d.join("f"), &d.join("g")).unwrap();
    drop(armed);
    assert_eq!(names(&d), vec!["g"]);
    assert_eq!(fs::read(d.join("g/a.md")).unwrap(), b"recent");
}

/// A folder `f` with ONE recent note `a.md` and an empty folder below it, and the answer of a file system with no rename that never replaces.
#[cfg(unix)]
fn folder_with_one_note(tag: &str) -> (test_dir::TestDir, fault::Armed) {
    let d = quiet_dir(tag);
    fs::create_dir_all(d.join("f/sub")).unwrap();
    fs::write(d.join("f/a.md"), b"recent").unwrap();
    let armed = fault::arm(Step::NoReplace, 0, Fault::Unsupported);
    (d, armed)
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_note_that_the_listing_shows_and_that_is_not_found_refuses_the_move_and_changes_nothing() {
    let (d, armed) = folder_with_one_note("folder-note-gone");
    // a note that cannot be read after the wait (it was deleted by another device, or the mount is far behind): the move is refused, naming it
    // (the break: make the arm `Err(e) if e.kind() == NotFound` of `listed` skip like the probe name; the folder is then renamed under the note)
    let a = d.join("f/a.md");
    fault::also(Step::SettleRead, 0, Fault::Run(Box::new(move || fs::remove_file(&a).unwrap())));
    let e = rename_noreplace(&d.join("f"), &d.join("g")).unwrap_err();
    drop(armed);
    assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
    assert!(e.to_string().contains("a.md") && e.to_string().contains("try again in a moment"), "{e}");
    // nothing was changed: the folder is where it was, and there is no target and no placeholder
    assert_eq!(names(&d), vec!["f"]);
    assert!(d.join("f/sub").is_dir());
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_note_that_is_not_visible_at_the_first_look_and_is_at_the_second_is_read_and_the_folder_moves_with_it() {
    let (d, armed) = folder_with_one_note("folder-note-late");
    // not found at the first look, there at the second (a mount that catches up): it is waited for, then read, and the folder moves
    // (the break: let `listed` fail at the first "not found", without the wait: delete the `waited.used`/`sleep` lines)
    let (a, hidden) = (d.join("f/a.md"), d.join("hidden.md"));
    let (a1, h1) = (a.clone(), hidden.clone());
    fault::also(Step::SettleRead, 0, Fault::Run(Box::new(move || fs::rename(&a1, &h1).unwrap())));
    let (a2, h2) = (a.clone(), hidden.clone());
    fault::also(Step::SettleWait, 0, Fault::Run(Box::new(move || fs::rename(&h2, &a2).unwrap())));
    rename_noreplace(&d.join("f"), &d.join("g")).unwrap();
    let steps = fault::seen();
    drop(armed);
    assert!(steps.contains(&Step::SettleWait), "the note was waited for: {steps:?}");
    assert_eq!(names(&d), vec!["g"]);
    assert_eq!(fs::read(d.join("g/a.md")).unwrap(), b"recent");
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_new_file_that_is_not_visible_for_a_moment_is_waited_for_and_not_reported_as_not_made() {
    let d = quiet_dir("not-visible");
    let (p, hidden) = (d.join("n.md"), d.join("hidden"));
    // the name is not there at the first look of the read-back and is there at the second (a mount whose listing is behind)
    // (the break: delete the `reread_until_visible` call in `finish_file`; the save then reports "not found" for a file that is there)
    let armed = fault::arm(Step::ProbeNoReplace, 0, Fault::Unsupported);
    let (a, b) = (p.clone(), hidden.clone());
    fault::also(Step::ReadBack, 0, Fault::Run(Box::new(move || fs::rename(&a, &b).unwrap())));
    let (a, b) = (p.clone(), hidden.clone());
    fault::also(Step::ReadBack, 1, Fault::Run(Box::new(move || fs::rename(&b, &a).unwrap())));
    create_new(&p, b"the new note").unwrap();
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), b"the new note");
    assert_eq!(names(&d), vec!["n.md"]);
    // a name that never shows up is an error after the bounded wait, and the error says "not found" for that file
    let armed = fault::arm(Step::ProbeNoReplace, 0, Fault::Unsupported);
    let (a, b) = (d.join("m.md"), d.join("hidden2"));
    fault::also(Step::ReadBack, 0, Fault::Run(Box::new(move || fs::rename(&a, &b).unwrap())));
    let e = create_new(&d.join("m.md"), b"x").unwrap_err();
    drop(armed);
    assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_folder_that_only_changes_its_letter_case_goes_through_a_temporary_name_and_another_spelling_is_taken() {
    let d = quiet_dir("spelling-folder");
    fs::create_dir(d.join("Foo")).unwrap();
    fs::write(d.join("Foo/a.md"), b"plan").unwrap();
    let armed = fault::arm(Step::OpenTemp, 99, Fault::Error);
    direct_again();
    direct_again();
    direct_again();
    rename_noreplace(&d.join("Foo"), &d.join("foo")).unwrap();
    assert_eq!(names(&d), vec!["foo"]);
    assert_eq!(fs::read(d.join("foo/a.md")).unwrap(), b"plan");
    // another folder onto another spelling of a folder that is there
    fs::create_dir(d.join("bar")).unwrap();
    direct_again();
    let e = rename_noreplace(&d.join("bar"), &d.join("FOO")).unwrap_err();
    drop(armed);
    assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
    assert_eq!(names(&d), vec!["bar", "foo"]);
    assert_eq!(fs::read(d.join("foo/a.md")).unwrap(), b"plan");
}

// spec: DATA-013, DATA-021
#[cfg(unix)]
#[test]
fn data_013_a_folder_with_another_spelling_above_a_new_name_makes_the_name_a_name_that_is_taken() {
    // `mkdir foo` next to `Foo` succeeded on the mount (the server holds ONE folder): here they are two folders, so what stays tells whether a new
    // `foo/a.md` or a move into `foo` was refused (`Foo/a.md` whole, nothing made in `foo`) or taken as an own file. A disk that ignores letter
    // case itself (a Mac's) has the one folder `Foo` under both names: nothing new may be in it, and `write_atomic` is a save of `Foo/a.md`
    let d = quiet_dir("spelling-above");
    let one_name = ignores_letter_case(&d);
    fs::create_dir_all(d.join("Foo/sub")).unwrap();
    fs::write(d.join("Foo/a.md"), b"the other note").unwrap();
    if !one_name {
        fs::create_dir(d.join("foo")).unwrap();
    }
    let untouched = if one_name { vec!["a.md", "sub"] } else { Vec::new() };
    let armed = fault::arm(Step::OpenTemp, 99, Fault::Error);
    let refused = |what: &str, r: io::Result<()>| {
        let e = r.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{what}: {e}");
        assert!((one_name && what == "create_new") || e.to_string().contains("Foo"), "{what}: the error names the folder that is there: {e}");
        assert_eq!(fs::read(d.join("Foo/a.md")).unwrap(), b"the other note", "{what}");
        assert_eq!(names(&d.join("foo")), untouched, "{what}: nothing was made in the new spelling");
    };
    // the break: delete the `folder_twin` block in `refuse_other_spelling` and in `case_twin_move`
    direct_again();
    refused("create_new", create_new(&d.join("foo/a.md"), b"mine"));
    direct_again();
    refused("create_new of another name", create_new(&d.join("foo/b.md"), b"mine"));
    if !one_name {
        direct_again();
        refused("write_atomic", write_atomic(&d.join("foo/a.md"), b"mine"));
        direct_again();
        refused("an empty text", write_atomic(&d.join("foo/a.md"), b""));
    }
    direct_again();
    // a checked save of a file that is not there: "another program made it", a conflict, nothing written
    assert_eq!(replace_if_unchanged_in(&d, &d.join("foo/a.md"), None, b"mine").unwrap(), Replaced::Changed { kept: None });
    assert_eq!((fs::read(d.join("Foo/a.md")).unwrap(), names(&d.join("foo"))), (b"the other note".to_vec(), untouched.iter().map(|n| n.to_string()).collect()));
    direct_again();
    refused("a move into the folder", rename_noreplace(&d.join("Foo/a.md"), &d.join("foo/a.md")));
    assert_eq!(fs::read(d.join("Foo/a.md")).unwrap(), b"the other note");
    // a name deeper below, where the folder above both is the one that differs
    direct_again();
    refused("a name two folders down", create_new(&d.join("foo/sub/x.md"), b"mine"));
    // a folder that is not made at all (the mkdir failed on the mount) is looked at the same way
    if !one_name {
        fs::remove_dir(d.join("foo")).unwrap();
    }
    direct_again();
    let e = create_new(&d.join("foo/a.md"), b"mine").unwrap_err();
    drop(armed);
    assert_eq!(e.kind(), io::ErrorKind::AlreadyExists, "{e}");
    assert_eq!(fs::read(d.join("Foo/a.md")).unwrap(), b"the other note");
    // the folder itself keeps its name and its notes where only its own letter case changes (see the folder test above), and a name in a folder with
    // the same spelling is not looked at twice
    create_new(&d.join("Foo/b.md"), b"in its own folder").unwrap();
    assert_eq!(fs::read(d.join("Foo/b.md")).unwrap(), b"in its own folder");
}

// spec: DATA-004, DATA-022, DATA-021
#[cfg(unix)]
#[test]
fn data_004_a_note_that_was_emptied_but_still_reads_as_its_old_text_is_an_error_and_not_a_done() {
    let (d, armed) = no_rename_folder("empty-old-text");
    let p = d.join(TARGET);
    // the file system answers the old text at every look of the bounded wait (a mount that did not catch up)
    for k in 0..3 {
        let again = p.clone();
        fault::also(Step::EmptyCheck, k, Fault::Run(Box::new(move || fs::write(&again, OLD).unwrap())));
    }
    // the break: delete the call `wait_until_empty(target)` at the end of `truncate_in_place`; the save then reports "done" over the old text
    let e = write_atomic(&p, b"").unwrap_err();
    assert!(e.to_string().contains("still shows its old text") && e.to_string().contains(TARGET), "{e}");
    assert_eq!(fs::read(&p).unwrap(), OLD);
    // the same for the checked save, which must not say `Done`
    fault::also(Step::ProbeNoReplace, 0, Fault::Unsupported);
    fault::also(Step::ProbeExchange, 0, Fault::Unsupported);
    for k in 0..3 {
        let again = p.clone();
        fault::also(Step::EmptyCheck, k, Fault::Run(Box::new(move || fs::write(&again, OLD).unwrap())));
    }
    assert!(replace_if_unchanged_in(&d, &p, Some(OLD), b"").is_err());
    drop(armed);
    // and plainly: with nothing in the way the note is empty when `Ok` comes back
    let (d, armed) = no_rename_folder("empty-old-text-ok");
    write_atomic(&d.join(TARGET), b"").unwrap();
    drop(armed);
    assert!(fs::read(d.join(TARGET)).unwrap().is_empty());
}

/// The number of looks that the wait for an emptied note made.
#[cfg(unix)]
fn empty_looks() -> usize {
    fault::seen().iter().filter(|s| **s == Step::EmptyCheck).count()
}

// spec: DATA-004, DATA-022, DATA-021
#[cfg(unix)]
#[test]
fn data_004_an_eio_at_a_look_at_an_emptied_note_is_waited_out_and_nothing_else_is() {
    // rclone with no cache answers EIO to the first read of a file that was just emptied: the next look is fine, and it is the empty file that counts
    let (d, armed) = no_rename_folder("empty-eio-once");
    let p = d.join(TARGET);
    fault::also(Step::EmptyCheck, 0, Fault::Eio);
    write_atomic(&p, b"").unwrap();
    assert_eq!((fs::read(&p).unwrap().len(), empty_looks()), (0, 2), "one EIO, then the empty file");
    drop(armed);
    // EIO at every look of the bounded wait: an error that is that EIO and names the file, never a "done"
    let (d, armed) = no_rename_folder("empty-eio-always");
    let p = d.join(TARGET);
    for k in 0..3 {
        fault::also(Step::EmptyCheck, k, Fault::Eio);
    }
    // the break: make the arm `Err(e) if e.raw_os_error() == Some(libc::EIO)` of `wait_until_empty` answer `Err(named(target, e))` (the EIO is fatal at once)
    let e = write_atomic(&p, b"").unwrap_err();
    // (the error names the file, so it is a wrapped one: its words are those of the EIO, and it is not the error of an old text)
    assert_eq!(empty_looks(), 3, "{e}");
    let (said, eio) = (e.to_string(), io::Error::from_raw_os_error(libc::EIO).to_string());
    assert!(said.contains(&eio) && said.contains(TARGET) && !said.contains("still shows its old text"), "{e}");
    drop(armed);
    // an EIO, then the old text at every later look: an error, and never an `Ok` over the old text
    // the break: make the EIO arm of `wait_until_empty` answer `Ok(())` (an EIO taken for an empty file)
    let (d, armed) = no_rename_folder("empty-eio-then-old");
    let p = d.join(TARGET);
    fault::also(Step::EmptyCheck, 0, Fault::Eio);
    for k in 1..3 {
        let again = p.clone();
        fault::also(Step::EmptyCheck, k, Fault::Run(Box::new(move || fs::write(&again, OLD).unwrap())));
    }
    let e = write_atomic(&p, b"").unwrap_err();
    assert!(e.to_string().contains("still shows its old text") && e.to_string().contains(TARGET), "{e}");
    assert_eq!(fs::read(&p).unwrap(), OLD);
    drop(armed);
    // the same for the checked save
    let (d, armed) = no_rename_folder("empty-eio-checked");
    let p = d.join(TARGET);
    fault::also(Step::EmptyCheck, 0, Fault::Eio);
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), b"").unwrap(), Replaced::Done);
    assert!(fs::read(&p).unwrap().is_empty());
    drop(armed);
    // every other error ends the wait at the first look: a full disk, and the crash of a test
    for (tag, fault_kind) in [("empty-enospc", Fault::NoSpace), ("empty-crash", Fault::Crash)] {
        let (d, armed) = no_rename_folder(tag);
        let p = d.join(TARGET);
        fault::also(Step::EmptyCheck, 0, fault_kind);
        write_atomic(&p, b"").unwrap_err();
        assert_eq!(empty_looks(), 1, "{tag}: no second look");
        drop(armed);
    }
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_003_a_file_that_appears_where_none_was_is_not_replaced() {
    let d = quiet_dir("replace-appears");
    let p = d.join(TARGET);
    let p2 = p.clone();
    let armed = fault::arm(Step::Rename, 0, Fault::Run(Box::new(move || fs::write(&p2, b"theirs").unwrap())));
    assert_eq!(replace_if_unchanged_in(&d, &p, None, NEW).unwrap(), Replaced::Changed { kept: None });
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), b"theirs");
    assert_eq!(names(&d), vec![TARGET]);
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_003_a_file_deleted_meanwhile_is_written_again() {
    let d = quiet_dir("replace-deleted");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let p2 = p.clone();
    let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::remove_file(&p2).unwrap())));
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap(), Replaced::Done);
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), NEW);
    assert_eq!(names(&d), vec![TARGET]);
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_003_a_crash_between_the_exchange_and_the_look_keeps_the_swapped_out_file_where_no_sweep_deletes_it() {
    let d = quiet_dir("replace-crash");
    if !can_exchange(&d) {
        return;
    }
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let armed = fault::arm(Step::Verify, 0, Fault::Crash);
    assert!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).is_err());
    assert!(fault::crashed());
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), NEW, "the new text is in place");
    let kept: Vec<String> = names(&d).into_iter().filter(|n| n != TARGET).collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(kept[0].starts_with(SWAP_PREFIX), "{kept:?}: not the name the sweep of old temporary files leaves alone");
    assert!(!kept[0].starts_with(".shale-tmp-"));
    assert_eq!(fs::read(d.join(&kept[0])).unwrap(), OLD, "what was swapped out is whole");
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_003_a_failure_to_look_at_the_swapped_out_file_puts_it_back() {
    let d = quiet_dir("replace-noverify");
    if !can_exchange(&d) {
        return;
    }
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let armed = fault::arm(Step::Verify, 0, Fault::Error);
    assert!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).is_err());
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), OLD);
    assert_eq!(names(&d), vec![TARGET]);
}

/// The names in a folder, sorted.
fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

// spec: DATA-013, DATA-021
#[test]
fn data_013_a_crash_between_the_two_renames_of_a_case_change_is_repaired_and_the_name_is_not_swept() {
    let d = quiet_dir("case-crash");
    let (from, to) = (d.join("plan.md"), d.join("Plan.md"));
    fs::write(&from, b"my plan").unwrap();
    // the process dies after the first rename
    let armed = fault::arm(Step::Rename, 1, Fault::Crash);
    assert!(rename_through_temp_name(&from, &to).is_err());
    assert!(fault::crashed());
    drop(armed);
    let left = names(&d);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with(CASE_PREFIX), "{left:?}");
    assert!(!left[0].starts_with(".shale-tmp-"), "the sweep of old temporary files would delete it");
    assert!(left[0].ends_with("plan.md"), "the old name is part of the name: {left:?}");
    // a rename that may be running right now (another Shale on a shared folder) is left alone; an old one is given back
    let now = std::time::SystemTime::now();
    assert_eq!(recover_interrupted_renames(&d, now, STRANDED_MIN_AGE), Recovered { running: 1, ..Recovered::default() });
    assert_eq!(names(&d), left);
    let later = now + STRANDED_MIN_AGE + std::time::Duration::from_secs(1);
    assert_eq!(recover_interrupted_renames(&d, later, STRANDED_MIN_AGE), Recovered { given_back: 1, ..Recovered::default() });
    assert_eq!(names(&d), vec!["plan.md"]);
    assert_eq!(fs::read(&from).unwrap(), b"my plan");
}

// spec: DATA-013, DATA-021
#[test]
fn data_013_a_case_change_that_fails_is_undone_at_once_and_a_taken_old_name_is_never_overwritten() {
    let d = quiet_dir("case-undo");
    let (from, to) = (d.join("plan.md"), d.join("Plan.md"));
    fs::write(&from, b"my plan").unwrap();
    let armed = fault::arm(Step::Rename, 1, Fault::Error);
    assert!(rename_through_temp_name(&from, &to).is_err());
    drop(armed);
    assert_eq!(names(&d), vec!["plan.md"], "undone");
    // a stranded file whose old name is taken again stays as it is
    fs::write(d.join(format!("{CASE_PREFIX}1-2-0-plan.md")), b"stranded").unwrap();
    let r = recover_interrupted_renames(&d, std::time::SystemTime::now(), STRANDED_MIN_AGE);
    assert_eq!((r.given_back, r.taken.len(), r.stuck.len()), (0, 1, 0), "reported, not given back: {r:?}");
    assert_eq!(fs::read(d.join(format!("{CASE_PREFIX}1-2-0-plan.md"))).unwrap(), b"stranded");
    assert_eq!(fs::read(&from).unwrap(), b"my plan");
}

/// The permission bits of a file.
#[cfg(unix)]
fn mode_of(p: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p).unwrap().permissions().mode() & 0o777
}

// spec: DATA-004, DATA-021
#[cfg(unix)]
#[test]
fn data_004_a_temporary_file_is_owner_only_until_it_is_complete_and_gets_the_usual_mode_then() {
    let d = quiet_dir("temp-mode");
    fs::write(d.join("like-fs-write"), b"x").unwrap();
    let usual = mode_of(&d.join("like-fs-write"));
    let seen = Rc::new(Cell::new(0u32));
    let seen2 = seen.clone();
    let tmp_path = d.join("note.md");
    create_new_scratch_with(&tmp_path, |f| {
        use std::os::unix::fs::PermissionsExt;
        seen2.set(f.metadata().unwrap().permissions().mode() & 0o777);
        f.write_all(b"text")
    })
    .unwrap();
    assert_eq!(seen.get(), 0o600, "while it is written nobody else can read it");
    assert_eq!(mode_of(&tmp_path), usual, "complete: the mode a new file gets");
}

// spec: DATA-004, SEC-049, DATA-021
#[cfg(unix)]
#[test]
fn data_004_a_crash_before_the_mode_is_set_leaves_a_temporary_file_that_others_cannot_read_and_a_copy_is_private_as_its_source() {
    use std::os::unix::fs::PermissionsExt;
    let d = quiet_dir("temp-mode-crash");
    let armed = fault::arm(Step::SetMode, 0, Fault::Crash);
    assert!(write_atomic(&d.join("n.md"), b"secret text").is_err());
    drop(armed);
    let left = names(&d);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with(".shale-tmp-"));
    assert_eq!(mode_of(&d.join(&left[0])), 0o600);
    // a copy of a private file: the mode is the source's from the moment the copy has its name
    let src = d.join("private.txt");
    fs::write(&src, b"private").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o600)).unwrap();
    copy_new(&src, &d.join("copy.txt")).unwrap();
    assert_eq!(mode_of(&d.join("copy.txt")), 0o600);
    // and when setting the mode fails there is no copy at all
    let armed = fault::arm(Step::SetMode, 0, Fault::Error);
    assert!(copy_new(&src, &d.join("copy2.txt")).is_err());
    drop(armed);
    assert!(!d.join("copy2.txt").exists());
}

/// Set the extended attribute `name` of `p`; false where this system or file system has none.
#[cfg(target_os = "linux")]
fn set_xattr(p: &Path, name: &str, value: &[u8]) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let (path, name) = (CString::new(p.as_os_str().as_bytes()).unwrap(), CString::new(name).unwrap());
    // SAFETY: both are NUL-terminated strings and the value is `value.len()` readable bytes.
    unsafe { libc::setxattr(path.as_ptr(), name.as_ptr(), value.as_ptr() as *const libc::c_void, value.len(), 0) == 0 }
}

#[cfg(target_os = "linux")]
fn get_xattr(p: &Path, name: &str) -> Option<Vec<u8>> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let (path, name) = (CString::new(p.as_os_str().as_bytes()).unwrap(), CString::new(name).unwrap());
    let mut buf = vec![0u8; 256];
    // SAFETY: both are NUL-terminated strings and `buf` is 256 writable bytes.
    let n = unsafe { libc::getxattr(path.as_ptr(), name.as_ptr(), buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
    (n >= 0).then(|| buf[..n as usize].to_vec())
}

// spec: DATA-023, DATA-021
#[cfg(target_os = "linux")]
#[test]
fn data_023_the_extended_attributes_of_the_old_file_go_to_the_new_one_and_a_failure_to_copy_them_does_not_fail_the_save() {
    let d = quiet_dir("xattr");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    if !set_xattr(&p, "user.shale.test", b"a tag") {
        return; // this file system keeps no user attributes
    }
    write_atomic(&p, NEW).unwrap();
    assert_eq!(fs::read(&p).unwrap(), NEW);
    assert_eq!(get_xattr(&p, "user.shale.test").as_deref(), Some(&b"a tag"[..]), "the tag is kept");
    // the copy fails: the text is saved all the same, without the tag
    let armed = fault::arm(Step::CopyAttrs, 0, Fault::Error);
    write_atomic(&p, OLD).unwrap();
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), OLD);
    assert_eq!(get_xattr(&p, "user.shale.test"), None);
    // the checked save keeps it too
    assert!(set_xattr(&p, "user.shale.test", b"again"));
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap(), Replaced::Done);
    assert_eq!(get_xattr(&p, "user.shale.test").as_deref(), Some(&b"again"[..]));
}

// spec: DATA-024, DATA-021
#[test]
fn data_024_a_read_only_file_is_refused_by_every_function_that_replaces_and_nothing_is_made() {
    let d = quiet_dir("readonly");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let mut perms = fs::metadata(&p).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&p, perms).unwrap();
    for (what, r) in [
        ("write_atomic", write_atomic(&p, NEW)),
        ("write_atomic_follow", write_atomic_follow(&p, NEW)),
        ("write_atomic_in", write_atomic_in(&d, &p, NEW)),
        ("replace_if_unchanged_in", replace_if_unchanged_in(&d, &p, Some(OLD), NEW).map(|_| ())),
        ("replace_existing_if_unchanged_in", replace_existing_if_unchanged_in(&d, &p, OLD, NEW).map(|_| ())),
    ] {
        let e = r.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{what}: {e}");
        assert!(e.to_string().contains("read-only"), "{what}: {e}");
    }
    assert_eq!(fs::read(&p).unwrap(), OLD);
    assert_eq!(names(&d), vec![TARGET]);
    // the person removes the mark: the save works
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
    }
    #[cfg(windows)]
    {
        // SAFETY: the buffer is a NUL-terminated UTF-16 string that outlives the call (FILE_ATTRIBUTE_NORMAL clears the read-only mark).
        assert_ne!(unsafe { windows_sys::Win32::Storage::FileSystem::SetFileAttributesW(win32_path(&p).as_ptr(), 0x80) }, 0);
    }
    write_atomic(&p, NEW).unwrap();
}

// spec: DATA-025, DATA-021
#[test]
fn data_025_a_file_system_that_cannot_sync_does_not_fail_the_save_but_a_real_error_does_and_the_program_can_learn_it() {
    let d = quiet_dir("sync");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    // not supported here: the save goes on
    let armed = fault::arm(Step::SyncFile, 0, Fault::Unsupported);
    write_atomic(&p, NEW).unwrap();
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), NEW);
    assert!(durability_gaps_in(&d).file_sync_unsupported);
    assert_eq!(durability_gaps_in(&quiet_dir("sync-other")), Durability::default(), "another folder has no gap");
    let armed = fault::arm(Step::SyncDir, 0, Fault::Unsupported);
    write_atomic(&p, OLD).unwrap();
    drop(armed);
    assert!(durability_gaps_in(&d).folder_sync_gap);
    // a real error of the disk fails it, and the old text stays
    for kind in [Fault::Error, Fault::NoSpace] {
        let armed = fault::arm(Step::SyncFile, 0, kind);
        assert!(write_atomic(&p, NEW).is_err());
        drop(armed);
        assert_eq!(fs::read(&p).unwrap(), OLD);
        assert_eq!(names(&d), vec![TARGET]);
    }
    #[cfg(unix)]
    let not_supported = libc::ENOSYS;
    #[cfg(not(unix))]
    let not_supported = 50;
    assert!(is_unsupported(&io::Error::from_raw_os_error(not_supported)));
    assert!(!is_unsupported(&io::Error::other("EIO")));
}

// spec: DATA-022, DATA-021
#[test]
fn data_022_a_swap_file_knows_its_target_and_its_age_and_a_young_one_is_not_stranded_yet() {
    let d = quiet_dir("swap-name");
    let long = format!("{}.md", "n".repeat(240));
    for name in [TARGET.to_string(), "ü ünï.md".to_string(), long] {
        let p = d.join(&name);
        fs::write(&p, OLD).unwrap();
        let swap = swap_name(&p).unwrap();
        let file = swap.file_name().unwrap().to_string_lossy().into_owned();
        assert!(file.starts_with(SWAP_PREFIX) && file.len() <= MAX_NAME_BYTES, "{file}: {}", file.len());
        fs::write(&swap, NEW).unwrap();
        let now = std::time::SystemTime::now();
        let young = stranded_swaps(&d, now, STRANDED_MIN_AGE);
        assert_eq!((young.ready.len(), young.young), (0, 1), "too young: a save may be running");
        let found = stranded_swaps(&d, now + STRANDED_MIN_AGE + std::time::Duration::from_secs(1), STRANDED_MIN_AGE).ready;
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].swap, swap);
        assert_eq!(found[0].target.as_deref(), Some(p.as_path()), "the target is found by the hash of its whole name");
        fs::remove_file(&swap).unwrap();
        fs::remove_file(&p).unwrap();
    }
    assert!(names(&d).is_empty());
}

// spec: DATA-021
#[test]
fn data_021_the_one_list_of_hidden_names_matches_every_name_the_crate_makes() {
    let d = quiet_dir("hidden-list");
    let swap = swap_name(&d.join(TARGET)).unwrap();
    for name in [swap.file_name().unwrap().to_string_lossy().into_owned(), format!("{CASE_PREFIX}1-2-0-x.md"), format!("{TMP_PREFIX}1-2-3")] {
        assert!(is_hidden_name(&name), "{name}");
        assert!(HIDDEN_GLOBS.iter().any(|g| name.starts_with(g.trim_end_matches('*'))), "{name}");
    }
    assert!(!is_hidden_name("note.md") && !is_hidden_name(".shale-tmpfile"));
    assert!(is_save_leftover(".shale-tmp-1") && is_save_leftover(".shale-swap-1") && !is_save_leftover(".shale-case-1") && !is_save_leftover("note.md"));
}

// spec: DATA-004
#[cfg(unix)]
#[test]
fn data_004_the_mode_of_new_files_is_found_for_each_folder_and_never_taken_from_another() {
    use std::os::unix::fs::PermissionsExt;
    let (a, b) = (quiet_dir("mode-a"), quiet_dir("mode-b"));
    let usual = new_file_mode(&a);
    // a folder where no file can be made says 0600, the safe side, though another folder said otherwise before
    fs::set_permissions(&b, fs::Permissions::from_mode(0o555)).unwrap();
    let closed = File::create(b.join("probe")).is_err();
    let in_b = new_file_mode(&b);
    fs::set_permissions(&b, fs::Permissions::from_mode(0o755)).unwrap();
    if closed {
        assert_eq!(in_b, PRIVATE_MODE);
    }
    assert_eq!(new_file_mode(&a), usual);
}

// spec: DATA-022
#[test]
fn data_022_a_replace_that_failed_after_the_old_file_moved_puts_it_back_but_never_over_another_file() {
    let d = quiet_dir("backup-back");
    let (path, backup) = (d.join(TARGET), d.join("backup.md"));
    fs::write(&backup, OLD).unwrap();
    let e = put_backup_back(&path, &backup, io::Error::other("1177"));
    assert_eq!(e.to_string(), "1177");
    assert_eq!(fs::read(&path).unwrap(), OLD);
    assert!(!backup.exists());
    // something is at the path now: it stays, the old file stays under the backup name, and the error says where it is
    fs::write(&backup, b"older").unwrap();
    let e = put_backup_back(&path, &backup, io::Error::other("1177"));
    assert!(e.to_string().contains("backup.md"), "{e}");
    assert_eq!(fs::read(&path).unwrap(), OLD);
    assert_eq!(fs::read(&backup).unwrap(), b"older");
}

// spec: DATA-013, DATA-022
#[test]
fn data_013_a_time_far_in_the_future_in_a_name_is_stranded_not_running_and_a_small_lead_is_young() {
    let d = quiet_dir("future");
    let now = std::time::SystemTime::now();
    let secs = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    // a clock that was set back: the name says an hour ahead
    fs::write(d.join(format!("{CASE_PREFIX}1-2-{}-plan.md", secs + 3600)), b"a").unwrap();
    // a clock a few seconds ahead
    fs::write(d.join(format!("{CASE_PREFIX}1-3-{}-near.md", secs + 5)), b"b").unwrap();
    let r = recover_interrupted_renames(&d, now, STRANDED_MIN_AGE);
    assert_eq!((r.given_back, r.running), (1, 1), "{r:?}");
    assert!(d.join("plan.md").exists());
    // the same for a swap file
    let swap_at = |secs: u64, n: u32| fs::write(d.join(format!("{SWAP_PREFIX}1-{n}-{secs}-{:016x}-x.md", 0)), b"s").unwrap();
    swap_at(secs + 3600, 4);
    swap_at(secs + 5, 5);
    let found = stranded_swaps(&d, now, STRANDED_MIN_AGE);
    assert_eq!((found.ready.len(), found.young), (1, 1), "{found:?}");
}

// spec: DATA-013, DATA-022
#[test]
fn data_013_a_name_that_cannot_be_given_back_is_counted_and_an_unreadable_folder_is_not_nothing_found() {
    let d = quiet_dir("stuck");
    let old = std::time::SystemTime::now();
    // the old name is taken by another file
    fs::write(d.join(format!("{CASE_PREFIX}1-2-0-plan.md")), b"mine").unwrap();
    fs::write(d.join("plan.md"), b"theirs").unwrap();
    let r = recover_interrupted_renames(&d, old, STRANDED_MIN_AGE);
    assert_eq!(r.given_back, 0);
    assert_eq!(r.taken, vec![Taken { hidden: d.join(format!("{CASE_PREFIX}1-2-0-plan.md")), wanted: d.join("plan.md") }]);
    assert!(r.stuck.is_empty());
    assert_eq!(fs::read(d.join("plan.md")).unwrap(), b"theirs");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // a folder that cannot be read may hold anything
        let sub = d.join("closed");
        fs::create_dir(&sub).unwrap();
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o000)).unwrap();
        let closed = fs::read_dir(&sub).is_err();
        let r = recover_interrupted_renames(&d, old, STRANDED_MIN_AGE);
        let s = stranded_swaps(&d, old, STRANDED_MIN_AGE);
        fs::set_permissions(&sub, fs::Permissions::from_mode(0o755)).unwrap();
        if closed {
            assert_eq!(r.unreadable, vec![sub.clone()]);
            assert_eq!(s.unreadable, vec![sub]);
        }
        // a name that cannot be renamed (a folder that cannot be written) is stuck
        let ro = d.join("ro");
        fs::create_dir(&ro).unwrap();
        fs::write(ro.join(format!("{CASE_PREFIX}1-3-0-note.md")), b"n").unwrap();
        fs::set_permissions(&ro, fs::Permissions::from_mode(0o555)).unwrap();
        let cannot = File::create(ro.join("probe")).is_err();
        let r = recover_interrupted_renames(&d, old, STRANDED_MIN_AGE);
        fs::set_permissions(&ro, fs::Permissions::from_mode(0o755)).unwrap();
        if cannot {
            assert_eq!(r.stuck, vec![ro.join(format!("{CASE_PREFIX}1-3-0-note.md"))]);
        }
    }
}

// spec: DATA-022, DATA-021
#[test]
fn data_022_a_third_version_that_comes_out_of_the_second_exchange_is_kept_and_a_failed_second_exchange_keeps_theirs() {
    let d = quiet_dir("replace-third");
    if !can_exchange(&d) {
        return;
    }
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    // another program writes before the first exchange, and a third one in the moment before the second
    let (p1, p2) = (p.clone(), p.clone());
    let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::write(&p1, b"theirs").unwrap())));
    fault::also(Step::Exchange, 1, Fault::Run(Box::new(move || fs::write(&p2, b"third").unwrap())));
    let r = replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap();
    drop(armed);
    let Replaced::Changed { kept: Some(third) } = r else { panic!("{r:?}") };
    assert_eq!(fs::read(&third).unwrap(), b"third", "the third version is kept");
    assert!(third.file_name().unwrap().to_string_lossy().starts_with(SWAP_PREFIX));
    assert_eq!(fs::read(&p).unwrap(), b"theirs", "their version is back at the path");

    // the second exchange fails: ours is at the path and theirs is kept hidden
    let d = quiet_dir("replace-swapped");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let p1 = p.clone();
    let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::write(&p1, b"theirs").unwrap())));
    fault::also(Step::Exchange, 1, Fault::Error);
    let r = replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap();
    drop(armed);
    let Replaced::Swapped { theirs } = r else { panic!("{r:?}") };
    assert_eq!(fs::read(&theirs).unwrap(), b"theirs");
    assert_eq!(fs::read(&p).unwrap(), NEW);
}

// spec: DATA-022, DATA-021
#[test]
fn data_022_the_old_file_is_removed_only_after_the_folder_is_synced() {
    let d = quiet_dir("replace-order");
    if !can_exchange(&d) {
        return;
    }
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    // at the moment of the folder sync the swapped-out file must still be there: a power cut can then never leave only its removal
    let (seen, d2) = (Rc::new(Cell::new(usize::MAX)), d.to_path_buf());
    let seen_in = seen.clone();
    let armed = fault::arm(Step::SyncDir, 0, Fault::Run(Box::new(move || seen_in.set(names(&d2).iter().filter(|n| n.starts_with(SWAP_PREFIX)).count()))));
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap(), Replaced::Done);
    drop(armed);
    assert_eq!(seen.get(), 1, "the old file was gone before the folder was synced");
    assert_eq!(names(&d), vec![TARGET]);
}

/// A deleted note that [`replace_existing_if_unchanged_in`] was asked about: `NotFound` naming the path, the note not made again, and no
/// temporary or swap file left (#1430).
fn assert_refused_and_gone(r: io::Result<Replaced>, d: &Path, p: &Path) {
    let e = r.expect_err("a note that was deleted meanwhile is not written again");
    assert_eq!(e.kind(), io::ErrorKind::NotFound, "{e}");
    assert!(e.to_string().contains(&p.display().to_string()), "the error names the file: {e}");
    assert!(!p.exists(), "the deleted note was made again");
    assert_eq!(names(d), Vec::<String>::new(), "nothing hidden is left");
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_003_a_note_that_is_deleted_between_the_look_and_the_exchange_is_not_made_again_by_the_existing_replace() {
    let d = quiet_dir("existing-exchange-gone");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let p2 = p.clone();
    // the break: in `replace_by_exchange` delete the arm `Some(Err(e)) if gone == Gone::Refuse && ...`; the note is then written anew
    let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::remove_file(&p2).unwrap())));
    let r = replace_existing_if_unchanged_in(&d, &p, OLD, NEW);
    drop(armed);
    assert_refused_and_gone(r, &d, &p);
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_003_a_note_that_is_deleted_before_the_second_look_of_the_plain_way_is_not_made_again_by_the_existing_replace() {
    let d = quiet_dir("existing-plain-gone");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let p2 = p.clone();
    // a file system without an exchange; the note goes while the temporary file is read back, before the second look
    // the break: in `replace_without_exchange` delete the arm `Err(e) if gone == Gone::Refuse && ...`
    let armed = fault::arm(Step::ProbeExchange, 0, Fault::Unsupported);
    fault::also(Step::ReadBack, 0, Fault::Run(Box::new(move || fs::remove_file(&p2).unwrap())));
    let r = replace_existing_if_unchanged_in(&d, &p, OLD, NEW);
    drop(armed);
    assert_refused_and_gone(r, &d, &p);
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_003_the_existing_replace_refuses_a_note_that_is_not_there_and_writes_nothing() {
    let d = quiet_dir("existing-missing");
    let p = d.join(TARGET);
    // the break: delete the arm `Err(e) if gone == Gone::Refuse && ...` of the metadata look in `replace_checked`: the later arms (after the exchange) still answer
    // `NotFound`, but only after a temporary file was made and written, which the steps seen show
    fault::reset();
    let r = replace_existing_if_unchanged_in(&d, &p, OLD, NEW);
    let seen = fault::seen();
    fault::reset();
    assert!(!seen.contains(&Step::OpenTemp) && !seen.contains(&Step::Write), "nothing was written for a note that is not there: {seen:?}");
    assert_refused_and_gone(r, &d, &p);
    // and the plain one still makes it (its behaviour is unchanged)
    assert_eq!(replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap(), Replaced::Done);
    assert_eq!(fs::read(&p).unwrap(), NEW);
}

// spec: DATA-003, DATA-022, DATA-021
#[cfg(unix)]
#[test]
fn data_003_an_empty_text_in_place_does_not_make_a_deleted_note_again_by_the_existing_replace() {
    let d = quiet_dir("existing-empty-gone");
    let p = d.join(TARGET);
    // no step of the crate lies between the look at the note's metadata and the read of `replace_empty_in_place`, so the way is called as it is: the
    // note is gone when it reads (the break: delete the arm `Err(e) if gone == Gone::Refuse && ...` in `replace_empty_in_place`)
    assert_refused_and_gone(replace_empty_in_place(&p, OLD, Gone::Refuse, Perms::Normal), &d, &p);
    // the plain one makes it anew, as before
    assert_eq!(replace_empty_in_place(&p, OLD, Gone::Renew, Perms::Normal).unwrap(), Replaced::Done);
    assert!(fs::read(&p).unwrap().is_empty());
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_003_the_existing_replace_still_replaces_and_still_notices_a_change() {
    let d = quiet_dir("existing-normal");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    assert_eq!(replace_existing_if_unchanged_in(&d, &p, OLD, NEW).unwrap(), Replaced::Done);
    assert_eq!(fs::read(&p).unwrap(), NEW);
    assert_eq!(replace_existing_if_unchanged_in(&d, &p, OLD, b"again").unwrap(), Replaced::Changed { kept: None });
    assert_eq!(fs::read(&p).unwrap(), NEW);
    assert_eq!(names(&d), vec![TARGET]);
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_022_a_look_that_fails_and_an_exchange_back_that_fails_name_the_place_where_the_replaced_version_is_kept() {
    let d = quiet_dir("verify-noundo");
    if !can_exchange(&d) {
        return;
    }
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    // the break: in `replace_by_exchange` make the last arm of the `Err(e)` match answer `Err(named(path, e))` (the place is not named)
    let armed = fault::arm(Step::Verify, 0, Fault::Error);
    fault::also(Step::Exchange, 1, Fault::Error);
    let e = replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap_err();
    drop(armed);
    let hidden: Vec<String> = names(&d).into_iter().filter(|n| n.starts_with(SWAP_PREFIX)).collect();
    assert_eq!(hidden.len(), 1, "the replaced version is hidden: {:?}", names(&d));
    assert!(e.to_string().contains(&hidden[0]), "the error names the file: {e}");
    assert_eq!(fs::read(d.join(&hidden[0])).unwrap(), OLD, "it holds the version that was replaced");
}

// spec: DATA-003, DATA-022, DATA-021
#[test]
fn data_022_a_third_version_that_comes_out_of_the_exchange_back_after_a_failed_look_is_kept_and_named() {
    let d = quiet_dir("verify-third");
    if !can_exchange(&d) {
        return;
    }
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let p2 = p.clone();
    // the break: in `replace_by_exchange` remove the `fs::read(&ours_at).is_ok_and(|b| b == bytes)` guard of the first arm (`cleanup_remove` then deletes the third version)
    let armed = fault::arm(Step::Verify, 0, Fault::Error);
    fault::also(Step::Exchange, 1, Fault::Run(Box::new(move || fs::write(&p2, b"third").unwrap())));
    let e = replace_if_unchanged_in(&d, &p, Some(OLD), NEW).unwrap_err();
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), OLD, "theirs is back at the path");
    let hidden: Vec<String> = names(&d).into_iter().filter(|n| n.starts_with(SWAP_PREFIX)).collect();
    assert_eq!(hidden.len(), 1, "{:?}", names(&d));
    assert_eq!(fs::read(d.join(&hidden[0])).unwrap(), b"third");
    assert!(e.to_string().contains(&hidden[0]), "the error names the file: {e}");
}

// spec: DATA-003, DATA-022
#[test]
fn data_003_a_file_saved_while_a_streamed_replace_is_on_its_way_stays() {
    let d = quiet_dir("replace-stream-race");
    if !can_exchange(&d) {
        return;
    }
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let p2 = p.clone();
    // (the first rename of either way comes after the look at the file and before it is replaced)
    let armed = fault::arm(Step::Rename, 0, Fault::Run(Box::new(move || fs::write(&p2, b"theirs").unwrap())));
    let big = vec![b'n'; 200_000];
    let done = replace_unchanged_with(&d, &p, OLD, |f| f.write_all(&big)).unwrap();
    drop(armed);
    assert!(!done);
    assert_eq!(fs::read(&p).unwrap(), b"theirs", "their version is where it was");
    assert_eq!(names(&d), vec![TARGET], "nothing of ours is left behind");
    assert!(replace_unchanged_with(&d, &p, b"theirs", |f| f.write_all(&big)).unwrap());
    assert_eq!(fs::read(&p).unwrap(), big);
    assert_eq!(names(&d), vec![TARGET]);
}

// spec: DATA-003, DATA-022
#[test]
fn data_003_a_file_saved_after_the_look_is_not_removed() {
    let d = quiet_dir("remove-race");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let p2 = p.clone();
    let armed = fault::arm(Step::Rename, 0, Fault::Run(Box::new(move || fs::write(&p2, b"theirs").unwrap())));
    assert!(!remove_if_unchanged_in(&d, &p, OLD).unwrap());
    drop(armed);
    assert_eq!(fs::read(&p).unwrap(), b"theirs");
    assert_eq!(names(&d), vec![TARGET]);
    assert!(remove_if_unchanged_in(&d, &p, b"theirs").unwrap());
    assert!(!remove_if_unchanged_in(&d, &p, b"theirs").unwrap(), "gone already");
    assert_eq!(names(&d), Vec::<String>::new());
}

// spec: DATA-003, DATA-022
#[test]
fn data_003_a_file_that_cannot_be_looked_at_before_its_removal_is_back_where_it_was() {
    let d = quiet_dir("remove-look");
    let p = d.join(TARGET);
    fs::write(&p, OLD).unwrap();
    let err = remove_if_in(&d, &p, |_| Err(io::Error::other("no look"))).unwrap_err();
    assert!(err.to_string().contains("no look"), "{err}");
    assert!(!remove_if_in(&d, &p, |now| Ok(fs::read(now)? != OLD)).unwrap());
    assert_eq!((fs::read(&p).unwrap(), names(&d)), (OLD.to_vec(), vec![TARGET.to_string()]));
    assert!(remove_if_in(&d, &p, |now| Ok(fs::read(now)? == OLD)).unwrap());
    assert_eq!(names(&d), Vec::<String>::new());
}

// spec: EXT-484
#[cfg(unix)]
#[test]
fn ext_484_a_plain_copy_of_an_executable_file_is_not_executable() {
    use std::os::unix::fs::PermissionsExt;
    let d = test_dir::TestDir::new("fsio-plain-copy");
    let src = d.join("src.bin");
    fs::write(&src, b"bytes").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o755)).unwrap();
    copy_new_plain_from(&mut File::open(&src).unwrap(), &d.join("copy.bin")).unwrap();
    assert_eq!(fs::read(d.join("copy.bin")).unwrap(), b"bytes");
    assert_eq!(fs::metadata(d.join("copy.bin")).unwrap().permissions().mode() & 0o111, 0);
}
