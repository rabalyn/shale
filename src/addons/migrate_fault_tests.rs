//! Every write of the move, failed once with an error and once as a crash, at every place it happens (ADDON-042, ADDON-043, #1401, #1398).
//! The fault hook of `shale_fsio` (per thread, so the run is called directly on the test's thread) fails the `skip`-th hit of a step of
//! the write functions: opening the temporary file, the write, the sync, the rename, the sync of the folder. Which write that is (a
//! journal line, the rename of a note or file, the copy across a mount, the rewrite of a note, the list of open links, the list of files left
//! over) is told by `skip`, and the loop goes on until a run passes untouched. After each fault: the state on disk names what is open (a
//! journal that stays, or an entry for every note with a red link), and a run without a fault ends in exactly the vault a run without a fault
//! from the start ends in: no byte lost, none twice, every link resolving, no journal and no open entry left.
//!
//! Not reached by the hook (they do not go through `shale_fsio`): the lines of the journal (`Journal::line`: `write` and `sync_data` of an open
//! file), the removal of an original, of the journal and of the lists (`fs::remove_file`), and making folders (`fs::create_dir_all`).

use super::migrate::{self, journal, open_links};
use super::migrate_tests::{bytes_of, go, go_while_editing, inputs, old_vault, put, there, CANVAS};
use crate::busy::Cancel;
use crate::vault::Vault;
use shale_fsio::fault::{self, Fault, Step};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const STEPS: [Step; 9] = [Step::OpenTemp, Step::Write, Step::ShortWrite, Step::SetMode, Step::SyncFile, Step::Rename, Step::SyncDir, Step::Link, Step::Reserve];

/// What a scenario does to the vault while the run goes on.
#[derive(Clone, Copy)]
struct Scenario {
    /// Every file crosses a mount (copy, check, remove the original).
    cross_mount: bool,
    /// The person edits `Home.md` while the move runs, so a note stays open.
    edit_home: bool,
}

/// The edit keeps the embed of `h2.png`: whether that file is copied or moved (ADDON-021) is told by who embeds it when the plan is made, and a run after a
/// fault plans again after the edit. With the embed gone the untouched run and the resumed one would rightly differ.
const EDITED: &str = "# Home\n\n[mail](Mail/2026-12-01 Hello.md)\n\n![[z_media/2026/09/h2.png]]\n\nedited meanwhile\n";

fn run_once(d: &Path, sc: Scenario) -> Result<migrate::Report, String> {
    migrate::FORCE_COPY_FALLBACK.with(|f| f.set(sc.cross_mount));
    let r = if sc.edit_home { go_while_editing(d, "Home.md", EDITED, &inputs()) } else { migrate::run(crate::git::TreeGuard::shared_test(), d, &inputs(), &HashSet::new(), &Cancel::default(), &|_, _| {}) };
    migrate::FORCE_COPY_FALLBACK.with(|f| f.set(false));
    r
}

/// The vault of the other tests, and a canvas that names a note that moves: its links have to follow as well.
fn fault_vault(tag: &str) -> test_dir::TestDir {
    let d = old_vault(tag);
    put(&d, "Plan.canvas", CANVAS);
    d
}

/// The name of the note that a hidden swap file of a checked replace was made for (`.shale-swap-<process>-<count>-<time>-<hash>-<name>`): the file that
/// holds the replaced text after the exchange and is kept on purpose when a crash comes before it is removed (DATA-022).
fn swapped_note(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    name.strip_prefix(shale_fsio::SWAP_PREFIX)?.splitn(5, '-').nth(4).map(str::to_string)
}

/// The files of the vault with their bytes, without Shale's own folder, without the hidden temporary names a crash leaves and without the swap files
/// (`swap_files` looks at those).
fn files_of(d: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    bytes_of(d).into_iter().filter_map(|(p, b)| b.map(|b| (p, b))).filter(|(p, _)| !p.starts_with(".shale") && !p.to_string_lossy().contains(".shale-tmp-") && swapped_note(p).is_none()).collect()
}

/// The swap files that are in the vault: the name of the note each was made for, and its bytes.
fn swap_files(d: &Path) -> Vec<(String, Vec<u8>)> {
    bytes_of(d).into_iter().filter_map(|(p, b)| Some((swapped_note(&p)?, b?))).collect()
}

/// The texts that each note name has, in order, in a run of the scenario without any fault: the vault before the run, the vault after every write that ends
/// in a sync of its folder, and the vault at the end (a text that stays the same is listed once). A note that the move writes twice (the link of each
/// of its images is changed in a write of its own) has three of them.
fn untouched_versions(sc: Scenario) -> BTreeMap<String, Vec<Vec<u8>>> {
    fn add(seen: &mut BTreeMap<String, Vec<Vec<u8>>>, d: &Path) {
        for (p, b) in files_of(d) {
            let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let list = seen.entry(name).or_default();
            if list.last() != Some(&b) {
                list.push(b);
            }
        }
    }
    let d = fault_vault("addons-versions");
    let seen: std::rc::Rc<std::cell::RefCell<BTreeMap<String, Vec<Vec<u8>>>>> = Default::default();
    add(&mut seen.borrow_mut(), &d);
    // no fault fires: a step that no write reaches never is (the plans only run a look at the vault)
    let armed = fault::arm(Step::SyncDir, usize::MAX, Fault::Error);
    for k in 0..200 {
        let (at, seen) = (d.to_path_buf(), seen.clone());
        fault::also(Step::SyncDir, k, Fault::Run(Box::new(move || add(&mut seen.borrow_mut(), &at))));
    }
    run_once(&d, sc).expect("an untouched run");
    drop(armed);
    add(&mut seen.borrow_mut(), &d);
    let versions = seen.borrow().clone();
    versions
}

/// Whether the swap file of a checked replace of the note `note`, stranded by a crash, holds the text that the note had directly before the one it has
/// now (`on_disk`: the notes of that name in the vault): the replace had put the new text in place, and the crash came before the old one was removed.
/// Nothing else is accepted: not an older text, not a text of any other moment, not a cut-off one.
fn swap_is_previous(versions: &BTreeMap<String, Vec<Vec<u8>>>, note: &str, swap: &[u8], on_disk: &[Vec<u8>]) -> bool {
    let Some(seq) = versions.get(note) else { return false };
    on_disk.iter().any(|now| seq.windows(2).any(|w| &w[1] == now && w[0] == swap))
}

/// The bytes of the notes of this name that are in the vault now.
fn notes_named(d: &Path, name: &str) -> Vec<Vec<u8>> {
    files_of(d).into_iter().filter(|(p, _)| p.file_name().is_some_and(|n| n.to_string_lossy() == name)).map(|(_, b)| b).collect()
}

/// The vault a run without any fault ends in (the same steps, up to three runs).
fn settle(d: &Path, sc: Scenario) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut first = true;
    for _ in 0..4 {
        let r = if first { run_once(d, sc).unwrap() } else { go(d, &inputs()) };
        first = false;
        if r.is_idle() {
            return files_of(d);
        }
    }
    panic!("the move did not settle in {}", d.display());
}

fn every_write_fails(sc: Scenario, crash: bool) {
    let golden_dir = fault_vault("addons-fault-golden");
    let golden = settle(&golden_dir, sc);
    let versions = untouched_versions(sc);
    let mut fired_somewhere = 0;
    for step in STEPS {
        for skip in 0.. {
            let d = fault_vault("addons-fault-run");
            let armed = fault::arm(step, skip, if crash { Fault::Crash } else { Fault::Error });
            let first = run_once(&d, sc);
            let hits = fault::seen().iter().filter(|s| **s == step).count();
            drop(armed);
            if hits <= skip {
                break;
            }
            fired_somewhere += 1;
            let what = format!("{step:?} #{skip} {}", if crash { "crash" } else { "error" });
            // A crash after the exchange of a checked replace strands its swap file on purpose: it holds the text the note had directly before the one it has
            // now, and is the only copy of it if the new one were lost. Nothing else may be in it. After an error nothing is stranded: the file is removed or
            // says where it is kept.
            let stranded = swap_files(&d);
            if crash {
                for (note, bytes) in &stranded {
                    assert!(swap_is_previous(&versions, note, bytes, &notes_named(&d, note)), "{what}: the swap file of “{note}” does not hold the text the note had before the one it has now");
                }
            } else {
                assert!(stranded.is_empty(), "{what}: a swap file is left after an error: {:?}", stranded.iter().map(|(n, _)| n).collect::<Vec<_>>());
            }
            // the state on disk says what is open: a journal that stayed, or an entry for every note whose link is red
            match &first {
                Err(_) => assert!(journal::interrupted(&d), "{what}: the run failed and left no journal"),
                Ok(_) => {
                    let listed: Vec<PathBuf> = open_links::peek(&d).entries.into_iter().map(|e| e.note).collect();
                    let v = Vault::open(&d).unwrap();
                    for (note, n) in v.notes.iter().map(|(p, n)| (p, &**n)).chain(v.drawings.iter()) {
                        if n.resolved.iter().any(Option::is_none) {
                            assert!(listed.contains(note), "{what}: “{}” has a red link and is not listed: {listed:?}", note.display());
                        }
                    }
                }
            }
            // a run without a fault finishes it: the vault is what an untouched run makes
            assert_eq!(settle_again(&d, sc), golden, "{what}: the vault does not end as an untouched run ends it");
            assert!(!journal::interrupted(&d) && open_links::peek(&d).entries.is_empty() && !there(&d, ".shale/addons-move.links"), "{what}: a journal or an open entry is left");
            let v = Vault::open(&d).unwrap();
            assert!(v.notes.values().map(|n| &**n).chain(v.drawings.values()).all(|n| n.resolved.iter().all(Option::is_some)), "{what}: a link of a note or the canvas was left red");
        }
    }
    assert!(fired_somewhere > 10, "the hook reached only {fired_somewhere} writes");
}

/// Runs without a fault after a run that had one, until nothing is left to do.
fn settle_again(d: &Path, sc: Scenario) -> BTreeMap<PathBuf, Vec<u8>> {
    let _ = sc;
    for _ in 0..4 {
        let r = go(d, &inputs());
        if r.is_idle() {
            return files_of(d);
        }
    }
    panic!("the move did not settle after the fault in {}", d.display());
}

// spec: ADDON-042, ADDON-043
#[test]
fn addon_043_every_write_of_the_move_fails_with_an_error_and_a_run_without_a_fault_finishes_it() {
    every_write_fails(Scenario { cross_mount: false, edit_home: false }, false);
}

// spec: ADDON-042, ADDON-043
#[test]
fn addon_043_every_write_of_the_move_stops_as_a_crash_would_and_a_run_without_a_fault_finishes_it() {
    every_write_fails(Scenario { cross_mount: false, edit_home: false }, true);
}

// spec: ADDON-042, ADDON-043
#[test]
fn addon_043_every_write_of_a_move_across_a_mount_fails_with_an_error_and_the_next_run_finishes_it() {
    every_write_fails(Scenario { cross_mount: true, edit_home: false }, false);
}

// spec: ADDON-042, ADDON-043
#[test]
fn addon_043_every_write_of_a_move_across_a_mount_stops_as_a_crash_would_and_the_next_run_finishes_it() {
    every_write_fails(Scenario { cross_mount: true, edit_home: false }, true);
}

// spec: ADDON-042
#[test]
fn addon_042_every_write_fails_while_a_note_is_open_and_the_list_of_open_links_is_kept_or_the_journal_stays() {
    every_write_fails(Scenario { cross_mount: false, edit_home: true }, false);
    every_write_fails(Scenario { cross_mount: false, edit_home: true }, true);
}

// spec: ADDON-042, ADDON-043, DATA-022
#[test]
fn addon_043_a_stranded_swap_file_is_accepted_only_with_the_text_directly_before_the_one_on_disk() {
    let v = |t: &str| t.as_bytes().to_vec();
    let versions: BTreeMap<String, Vec<Vec<u8>>> = BTreeMap::from([("N.md".to_string(), vec![v("one"), v("two"), v("three")])]);
    let ok = |swap: &str, now: &str| swap_is_previous(&versions, "N.md", swap.as_bytes(), &[v(now)]);
    assert!(ok("one", "two") && ok("two", "three"), "the text directly before is accepted");
    // the break: let `swap_is_previous` accept any text that the note ever had (`seq.contains(swap)`)
    assert!(!ok("one", "three"), "an older text is not");
    assert!(!ok("three", "two") && !ok("two", "two"), "a later text, and the same one, are not");
    assert!(!ok("tw", "three") && !ok("two!", "three"), "a cut-off or a changed text is not");
    assert!(!ok("zero", "one"), "a text that the note never had is not");
    assert!(!swap_is_previous(&versions, "Other.md", b"two", &[v("three")]) && !swap_is_previous(&versions, "N.md", b"two", &[]), "another note, and no note on disk, are not");
}
