//! After a run the access lists of the person's files are what they were, byte for byte (SEC-108), on real files.

use super::*;
use crate::sandbox::container::{access_sid, derived_sid, sweep_locked, OwnedSid};
use std::path::PathBuf;

const READ: u32 = 0x0012_00A9;
const MODIFY: u32 = 0x0013_01FF & !0x000C_0000;

/// The SID of a container of its own for the test `tag`: any well-formed one will do.
fn sid(tag: &str) -> Vec<u8> {
    derived_sid(&format!("Shale.Test.{tag}")).unwrap().bytes().to_vec()
}

/// The whole list of `path` with its marks.
fn list(path: &Path) -> (u16, Option<Vec<Entry>>) {
    let l = List::open(path).unwrap();
    (l.control, l.entries)
}

fn has(path: &Path, sid: &[u8]) -> bool {
    list(path).1.iter().flatten().any(|e| e.is_of(sid))
}

/// A folder with files whose lists do not follow from the folder they are in, each with its name.
fn odd_files(tag: &str) -> (test_dir::TestDir, PathBuf, Vec<PathBuf>) {
    let dir = test_dir::TestDir::new(tag);
    let (private, open) = (dir.join("private"), dir.join("open"));
    for d in [&private, &open] {
        std::fs::create_dir(d).unwrap();
    }
    // what is made in `private` is for the person and the system only
    crate::fsutil::winacl::restrict_to_owner(&private, true).unwrap();
    let write = |p: PathBuf| std::fs::write(&p, "x").map(|()| p).unwrap();
    let plain = write(open.join("plain"));
    // moved: a file keeps the list it was made with
    write(private.join("moved"));
    let moved = open.join("moved");
    std::fs::rename(private.join("moved"), &moved).unwrap();
    // one file with a name in each folder
    write(private.join("linked"));
    let linked = open.join("linked");
    std::fs::hard_link(private.join("linked"), &linked).unwrap();
    // a list that takes nothing from its folder
    let protected = write(open.join("protected"));
    crate::fsutil::winacl::restrict_to_owner(&protected, false).unwrap();
    // an entry that denies: it stays the first one
    let denied = write(open.join("denied"));
    let mut l = List::open(&denied).unwrap();
    let guests = [&[1, 2, 0, 0, 0, 0, 0, 5][..], &32u32.to_le_bytes(), &546u32.to_le_bytes()].concat();
    let mut deny = Entry::allow(&guests, 0x0010_0116, 0);
    deny.0[0] = DENY[0];
    l.add(deny).unwrap();
    assert_ne!(list(&moved), list(&plain), "moved: its list is not the one of a file made here");
    assert_ne!(list(&linked), list(&plain));
    (dir, open, vec![plain, moved, linked, protected, denied])
}

// spec: SEC-108
#[test]
fn sec_108_a_permission_on_a_file_leaves_its_list_as_it_was() {
    let (dir, _, files) = odd_files("dacl-file");
    let sid = sid("file");
    for f in &files {
        let before = list(f);
        give(f, &sid, READ, false).unwrap();
        give(f, &sid, READ, false).unwrap();
        let during = list(f);
        // break: work the inherited entries out anew (`SetNamedSecurityInfoW`)
        let others: Vec<Entry> = during.1.clone().unwrap().into_iter().filter(|e| !e.is_of(&sid)).collect();
        assert_eq!((during.0, Some(others)), before, "{}: every other entry is where it was", f.display());
        assert_eq!(during.1.unwrap().len(), before.1.as_ref().unwrap().len() + 1, "{}: one entry, also when it is given twice", f.display());
        take(f, &sid).unwrap();
        assert_eq!(list(f), before, "{}", f.display());
    }
    assert_eq!(list(&dir.join("private").join("linked")), list(&files[2]), "one file, one list");
}

// spec: SEC-108
#[test]
fn sec_108_a_permission_on_a_folder_leaves_the_lists_in_it_as_they_were() {
    let (_dir, open, mut files) = odd_files("dacl-tree");
    let sub = open.join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("deep"), "x").unwrap();
    // two names, both in the folder
    std::fs::hard_link(sub.join("deep"), open.join("deep too")).unwrap();
    files.extend([open.clone(), sub.clone(), sub.join("deep"), open.join("deep too")]);
    let sid = sid("tree");
    let before: Vec<_> = files.iter().map(|f| list(f)).collect();
    assert_eq!(give(&open, &sid, MODIFY, true).unwrap(), 1, "one file has a name outside");
    for f in &files {
        assert_eq!(has(f, &sid), !f.ends_with("protected") && !f.ends_with("linked"), "{}: a list that takes nothing from its folder gets nothing, nor does a file with a name outside", f.display());
    }
    assert!(covers(&open, &sid, MODIFY).unwrap());
    // made during the run, and gone during it
    std::fs::write(sub.join("new"), "x").unwrap();
    assert!(has(&sub.join("new"), &sid), "what is made in the folder has the permission from the start");
    take(&open, &sid).unwrap();
    assert!(!has(&sub.join("new"), &sid));
    assert_eq!(files.iter().map(|f| list(f)).collect::<Vec<_>>(), before);
}

// spec: SEC-108
#[test]
fn sec_108_a_folder_in_the_folder_that_another_run_was_given_keeps_its_permission() {
    let dir = test_dir::TestDir::new("dacl-nested");
    let sub = dir.join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("f"), "x").unwrap();
    let sid = sid("nested");
    let before = list(&sub.join("f"));
    give(&sub, &sid, READ, true).unwrap();
    give(&dir, &sid, READ, true).unwrap();
    take(&dir, &sid).unwrap();
    assert!(has(&sub, &sid) && has(&sub.join("f"), &sid), "the other run still reads its folder");
    assert!(!has(&dir, &sid));
    take(&sub, &sid).unwrap();
    assert_eq!(list(&sub.join("f")), before);
}

// spec: SEC-108
#[test]
fn sec_108_the_next_run_takes_off_what_a_killed_one_left_and_a_change_made_meanwhile_stays() {
    cleaned_up("dacl-killed", access_sid);
}

// spec: SEC-108
// (a Shale before the capability gave the entries to the container itself)
#[test]
fn sec_108_the_clean_up_takes_off_the_entries_of_both_kinds() {
    cleaned_up("dacl-killed-old", derived_sid);
}

/// A run that was killed held entries of the SID `of` its profile: the next one takes them off.
fn cleaned_up(tag: &str, of: fn(&str) -> Result<OwnedSid, String>) {
    let (dir, open, files) = odd_files(tag);
    let leases = dir.join("leases");
    std::fs::create_dir(&leases).unwrap();
    let profile = "Shale.Test.killed";
    let sid = of(profile).unwrap().bytes().to_vec();
    let before: Vec<_> = files.iter().map(|f| list(f)).collect();
    // (a process id that is never one: they are multiples of four)
    let lease = crate::sandbox::appcontainer::Lease { profile: profile.into(), pid: 0xFFFF_FFFD, started: 1, paths: vec![files[1].clone(), open.clone()] };
    std::fs::write(leases.join(lease.file_name()), lease.render()).unwrap();
    give(&files[1], &sid, READ, false).unwrap();
    give(&open, &sid, MODIFY, true).unwrap();
    // somebody gives the guests something on one of the files meanwhile
    let guests = Entry::allow(&[&[1, 2, 0, 0, 0, 0, 0, 5][..], &32u32.to_le_bytes(), &546u32.to_le_bytes()].concat(), READ, 0);
    List::open(&files[0]).unwrap().add(guests.clone()).unwrap();
    sweep_locked(&leases);
    assert!(std::fs::read_dir(&leases).unwrap().next().is_none(), "the lease is done with");
    for (f, before) in files.iter().zip(before).skip(1) {
        assert_eq!(list(f), before, "{}", f.display());
    }
    assert!(list(&files[0]).1.unwrap().contains(&guests) && !has(&files[0], &sid));
    assert!(!has(&open, &sid));
}

// spec: SEC-108
#[test]
fn sec_108_a_list_that_cannot_be_changed_is_an_error_and_a_path_that_is_gone_is_none_when_it_is_taken_off() {
    let dir = test_dir::TestDir::new("dacl-gone");
    let gone = dir.join("gone");
    let e = give(&gone, &sid("gone"), READ, false).unwrap_err();
    assert!(e.contains("the access list of") && e.contains("gone"), "{e}");
    take(&gone, &sid("gone")).unwrap();
}

// spec: SEC-108
#[test]
fn sec_108_the_low_label_of_a_folder_leaves_the_access_lists_in_it_as_they_were() {
    let (_dir, open, files) = odd_files("dacl-label");
    // (setting a label asks for the right to change the owner, which a temporary folder outside the profile may not give)
    let me = OwnedSid::of_text(crate::fsutil::winacl::user_sid().unwrap()).unwrap();
    give(&open, me.bytes(), windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS, true).unwrap();
    let before: Vec<_> = files.iter().map(|f| list(f)).collect();
    crate::sandbox::windows::label_low(&open).unwrap();
    assert_eq!(files.iter().map(|f| list(f)).collect::<Vec<_>>(), before);
}

// spec: SEC-108
#[test]
fn sec_108_an_owner_only_list_on_a_moved_file_names_the_person_and_the_system_only() {
    let (_dir, open, files) = odd_files("dacl-owner");
    crate::fsutil::winacl::restrict_to_owner(&files[1], false).unwrap();
    crate::fsutil::winacl::assert_only_user_and_system(&files[1], true);
    let before: Vec<_> = files.iter().map(|f| list(f)).collect();
    crate::fsutil::winacl::restrict_to_owner(&open, true).unwrap();
    assert_eq!(files.iter().map(|f| list(f)).collect::<Vec<_>>(), before, "a folder with something in it is left alone");
}

// spec: SEC-108
#[test]
fn sec_108_a_file_the_program_locked_keeps_nothing_else_from_being_taken_off_and_no_later_run_from_starting() {
    let dir = test_dir::TestDir::new("dacl-locked");
    let (leases, work) = (dir.join("leases"), dir.join("work"));
    for d in [&leases, &work, &work.join("a"), &work.join("z")] {
        std::fs::create_dir(d).unwrap();
    }
    let profile = "Shale.Test.locked";
    let sid = derived_sid(profile).unwrap().bytes().to_vec();
    let lease = crate::sandbox::appcontainer::Lease { profile: profile.into(), pid: 0xFFFF_FFFD, started: 1, paths: vec![work.clone()] };
    std::fs::write(leases.join(lease.file_name()), lease.render()).unwrap();
    give(&work, &sid, MODIFY, true).unwrap();
    // what the program makes: the owner may read the list and delete the file, and nobody may change the list
    let files = ["a/1", "a/2", "locked", "z/1"].map(|f| work.join(f));
    for f in &files {
        std::fs::write(f, "x").unwrap();
    }
    let icacls = crate::program::unconfined("icacls", crate::program::Why::TestOnly).arg(&files[2]).args(["/inheritance:r", "/grant:r", "*S-1-3-4:(RC,D)", "/deny", "*S-1-1-0:(WDAC)"]).output().unwrap();
    assert!(icacls.status.success(), "{icacls:?}");
    // (a token whose backup and restore privileges are switched on, as in a shell of the msys runtime, opens it all the same)
    let locked = List::open(&files[2]).is_err();
    println!("note: locked: {locked}");
    for _ in 0..2 {
        // break: end at the first file that cannot be opened
        sweep_locked(&leases);
        for f in [&work, &work.join("a"), &work.join("z"), &files[0], &files[1], &files[3]] {
            assert!(!has(f, &sid), "{}", f.display());
        }
        assert_eq!(leases.join(lease.file_name()).exists(), locked, "the lease stays as long as something is left");
    }
    // a later run with a folder of its own is not held up, and with the file gone the lease goes too
    let next = dir.join("next");
    std::fs::create_dir(&next).unwrap();
    give(&next, &sid, MODIFY, true).unwrap();
    take(&next, &sid).unwrap();
    std::fs::remove_dir_all(&work).unwrap();
    sweep_locked(&leases);
    assert!(!leases.join(lease.file_name()).exists());
}
