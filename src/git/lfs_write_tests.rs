//! SYNC-201: a Git LFS download leaves the whole file or the pointer, whatever stops it.

use super::*;
use crate::git::tests::Env;
use crate::git::TreeLock;
use std::path::{Path, PathBuf};

/// Another computer `b` with a pointer at `Big.mp3`, the object already in its store (so that nothing but the writing of the file is left to do).
fn pointer_on_b(env: &Env, bytes: &[u8]) -> (PathBuf, PathBuf) {
    let remote = env.bare();
    let a = env.vault("a", &remote);
    crate::fsutil::write_atomic(&a.join("Big.mp3"), bytes).unwrap();
    assert!(env.sync(&a).pushed);
    let b = env.vault("b", &remote);
    env.sync(&b);
    env.git(&b, &["lfs", "fetch"]);
    assert!(pointer_of(&b.join("Big.mp3")).is_some(), "the other computer has a pointer");
    (remote, b)
}

fn sound() -> Vec<u8> {
    (0..3_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect()
}

// spec: SYNC-201
#[cfg(unix)]
#[test]
fn sync_201_a_download_under_a_size_limit_of_git_leaves_no_cut_off_file_and_another_computer_gets_the_whole_file() {
    let Some(env) = Env::lfs("lfs-cut-off") else { return };
    let whole = sound();
    let (remote, b) = pointer_on_b(&env, &whole);
    // git, and what it starts, can write no file of this size: `git lfs checkout` then leaves a cut-off file and exits with 0
    let script = env.folder("bin").join("small-git");
    crate::test_exec::write_script(&script, "#!/bin/sh\ntrap '' XFSZ\nulimit -f 1000\nexec git \"$@\"\n");
    let mut small = env.git.clone();
    small.program = script;
    let got = lfs_download(&small, &b);
    assert_eq!(crate::fsutil::read(b.join("Big.mp3")).unwrap().len(), whole.len(), "the whole file, not a cut-off one ({got:?})");
    assert_eq!(crate::fsutil::read(b.join("Big.mp3")).unwrap(), whole);
    assert_eq!(env.sync(&b).committed, 0, "the downloaded file is no change");
    let c = env.vault("c", &remote);
    env.sync(&c);
    lfs_download(&env.git, &c).unwrap();
    assert_eq!(crate::fsutil::read(c.join("Big.mp3")).unwrap(), whole);
}

fn lfs_download(git: &Git, vault: &Path) -> Result<(), String> {
    download(git, vault, Path::new("Big.mp3"), &TreeLock::default())
}

// spec: SYNC-201
#[test]
fn sync_201_an_object_that_does_not_match_the_pointer_is_never_put_in_place() {
    let Some(env) = Env::lfs("lfs-damaged") else { return };
    let whole = sound();
    let (remote, b) = pointer_on_b(&env, &whole);
    let pointer = crate::fsutil::read(b.join("Big.mp3")).unwrap();
    let object = object_of(&media_dir(&env.git, &b).unwrap(), &parse_pointer(&pointer).unwrap());
    // damaged in the store, of the same size
    let mut damaged = whole.clone();
    damaged[1_000_000] ^= 1;
    std::fs::remove_file(&object).unwrap();
    crate::fsutil::write_atomic(&object, &damaged).unwrap();
    // and in the remote's store, so that nothing whole can be had
    let there = crate::git::tests::remote_object(&remote, &parse_pointer(&pointer).unwrap().oid);
    std::fs::remove_file(&there).unwrap();
    crate::fsutil::write_atomic(&there, &damaged).unwrap();
    // git-lfs refuses the remote's copy by its hash
    let e = lfs_download(&env.git, &b).unwrap_err();
    assert!(e.contains("Big.mp3") && e.contains("was not downloaded"), "{e}");
    assert_eq!(crate::fsutil::read(b.join("Big.mp3")).unwrap(), pointer, "the pointer stays");
    // and what is damaged in the store all the same is not written by Shale
    crate::fsutil::write_atomic(&object, &damaged).unwrap();
    let media = media_dir(&env.git, &b).unwrap();
    let e = place(&TreeLock::default().hold(), &b, &media, Path::new("Big.mp3")).unwrap_err();
    assert!(e.contains("damaged or cut off"), "{e}");
    assert_eq!(crate::fsutil::read(b.join("Big.mp3")).unwrap(), pointer, "the pointer stays");
    assert_eq!(std::fs::read_dir(&b).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().contains("shale-tmp")).count(), 0);
}

// spec: SYNC-201, SYNC-020
#[test]
fn sync_201_a_download_without_the_lfs_filters_puts_no_file_in_place() {
    let Some(env) = Env::lfs("lfs-no-filters") else { return };
    let (_, b) = pointer_on_b(&env, &sound());
    let pointer = crate::fsutil::read(b.join("Big.mp3")).unwrap();
    env.git(&b, &["config", "--local", "--remove-section", "filter.lfs"]);
    let e = lfs_download(&env.git, &b).unwrap_err();
    assert!(e.contains("filters are not set up"), "{e}");
    assert!(pull_all(&env.git, &b, &TreeLock::default()).unwrap_err().contains("filters are not set up"));
    assert_eq!(crate::fsutil::read(b.join("Big.mp3")).unwrap(), pointer, "the pointer stays");
}
