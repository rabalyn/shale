//! Shale's storage on network shares and cloud-synced folders (NET-*, rabalyn/shale#470).
//!
//! One set of checks ([`storage_checks`]) runs Shale's real code (the atomic save, the vault scan,
//! the save-time conflict check, the fingerprints, the lock file, the vault state) in a folder and
//! reports what that folder's file system did:
//!
//! - on a local folder, always (`net_001_…`: the baseline);
//! - on the Samba share mounted rootless through rclone FUSE (`smb_fuse_env_*`, ignored unless asked for, run by the `smb_fuse_env`
//!   suite of `.forgejo/scripts/env-tests.sh`; rclone's client, NOT the kernel CIFS client, so its observations say so);
//! - on a share or export mounted by the kernel (`smb_env_*`, `nfs_env_*`, ignored: `tests/smb-env/`, `tests/nfs-env/`; a kernel
//!   mount needs root, so the owner runs them by hand, `docs/storage-on-shares.md`);
//! - between two devices that keep a folder in sync, through the Syncthing pair of
//!   `tests/syncthing-env/` (rootless):
//!
//! ```text
//! tests/syncthing-env/syncthing-env.sh up
//! cargo test -- --ignored syncthing_env --test-threads=1
//! tests/syncthing-env/syncthing-env.sh down
//! ```
//!
//! What a check observes about the file system and cannot be a rule (a lock that does not exclude
//! on NFS, names that are folded together) is printed as `NET observation:` lines (`--nocapture`),
//! and `docs/storage-on-shares.md` quotes them.
#![cfg(test)]

use crate::fsutil;
use crate::vault::{Saved, Stamp, Vault};
use crate::vault_state::NothingPrivate;
use crate::vault_state::VaultData;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn env_dir(stack: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(stack)
}

/// A fresh, empty folder inside `base`, removed with its content when dropped.
struct Work(test_dir::TestDir);

impl Work {
    fn new(base: &Path, tag: &str) -> Work {
        Work(test_dir::TestDir::new_in(base, &format!("net-{tag}")))
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn note(i: usize) -> String {
    format!("# Note\n\nversion {i}\n{}", "line of text\n".repeat(200))
}

fn observe(label: &str, what: &str) {
    eprintln!("NET observation [{label}]: {what}");
}

/// Wait until `f` is true (polled every 50 ms); the panic names `what`.
fn wait_until(secs: u64, what: &str, mut f: impl FnMut() -> bool) -> Duration {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(secs), "timed out after {secs} s waiting for: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
    start.elapsed()
}

/// What the Samba server itself holds in the folder `dir` of the share that is mounted at `root` (#1421): the names (hidden ones too, sorted)
/// and the bytes, read inside the server's container, not through the mount. A mount that shows a text the server does not hold is a lost save
/// that only a restart of the mount would show. `Server::None` for every stack that has no such server (the label says which one has). For the rclone
/// stack a container engine that cannot be run **fails the test**: an unchecked server is no proof.
fn server_side(label: &str, root: &Path, dir: &Path) -> Server {
    if label != SMB_FUSE_LABEL {
        return Server::None;
    }
    let rel: Vec<String> = dir.strip_prefix(root).expect("the folder is below the mount").components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let folder = format!("/share/{}", rel.join("/"));
    let engine = std::env::var("SHALE_SMB_ENV_ENGINE").unwrap_or_else(|_| "podman".to_string());
    let run = |args: &[&str]| {
        let out = Command::new(&engine).args(["exec", "shale-smb-env"]).args(args).output().unwrap_or_else(|e| panic!("{label}: cannot run `{engine} exec`, so the server was not checked (an unchecked server is no proof): {e}"));
        (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned(), out.stdout)
    };
    let (ok, why, listed) = run(&["ls", "-1A", &folder]);
    assert!(ok, "{label}: `{engine} exec shale-smb-env ls {folder}` failed, so the server was not checked: {why}");
    let mut out = Vec::new();
    for name in String::from_utf8_lossy(&listed).lines().filter(|n| !n.is_empty()) {
        let (ok, why, bytes) = run(&["cat", &format!("{folder}/{name}")]);
        if !ok && why.contains("No such file or directory") {
            // the server renamed or removed the name between the listing and the read (rclone's `.partial` names while it uploads): this look
            // proves nothing, and is never counted as "held"; the caller looks again
            return Server::Unstable;
        }
        assert!(ok, "{label}: `{engine} exec shale-smb-env cat {name}` failed, so the server was not checked: {why}");
        out.push((name.to_string(), bytes));
    }
    out.sort();
    Server::Files(out)
}

/// What one look at the server's folder showed.
enum Server {
    /// there is no server side on this stack
    None,
    /// a name disappeared between the listing and the read: look again
    Unstable,
    Files(Vec<(String, Vec<u8>)>),
}

/// How long the client gets to finish its uploads before a difference counts: rclone's default `--vfs-write-back` is 5 s, and a vault of
/// 40 files and more is uploaded one after the other (#1421).
const SERVER_WAIT: Duration = Duration::from_secs(25);

/// The server holds exactly `expect` (names and bytes) in `dir`, once the client had [`SERVER_WAIT`] to finish its uploads (#1421). A leftover or an
/// older text still fails after that wait, and so does a listing that never settles. A stack with no server side passes.
fn assert_server_holds(label: &str, root: &Path, dir: &Path, mut expect: Vec<(String, Vec<u8>)>, what: &str) {
    expect.sort();
    let start = Instant::now();
    let mut held = loop {
        match server_side(label, root, dir) {
            Server::None => return,
            Server::Files(held) if held == expect => break Some(held),
            Server::Files(held) if start.elapsed() >= SERVER_WAIT => break Some(held),
            Server::Unstable if start.elapsed() >= SERVER_WAIT => break None,
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    let held = held.take().unwrap_or_else(|| panic!("{label}: the server's listing never settled in {} s ({what})", SERVER_WAIT.as_secs()));
    let show = |v: &[(String, Vec<u8>)]| v.iter().map(|(n, b)| format!("{n} ({} bytes)", b.len())).collect::<Vec<_>>();
    assert_eq!(show(&held), show(&expect), "{label}: the server's own folder holds what the mount shows ({what})");
    assert!(held == expect, "{label}: the server holds the right bytes ({what}), not older ones");
    observe(label, &format!("{what}: the server holds it after {} ms", start.elapsed().as_millis()));
}

/// NET-001: an atomic save leaves no temporary file, and the vault scan never lists one.
fn check_atomic_save(label: &str, root: &Path) {
    let w = Work::new(root, "atomic");
    let mut vault = Vault::open(&w.0).unwrap();
    let mut base = Stamp::of("");
    fsutil::write_atomic(&w.0.join("N.md"), b"").unwrap();
    for i in 0..40 {
        let text = note(i);
        let Saved::Written(s) = vault.save_checked(crate::git::TreeGuard::shared_test(), Path::new("N.md"), &text, base).unwrap() else { panic!("{label}: a save of our own text is no conflict") };
        base = s;
        assert_eq!(crate::note_props::unstamped(&fsutil::read_to_string(w.0.join("N.md")).unwrap()), text, "{label}: what was saved is what is read back");
    }
    // A client that caches directory listings (rclone's FUSE mount, `--dir-cache-time 1s`) may still show the temporary name of the
    // last save's rename for a moment: the listing gets a few seconds to catch up (#1070). A file that really stayed behind is
    // still listed after them and fails the check, as on a local folder, where the first listing is the right one.
    let mut listed = names(&w.0);
    let start = Instant::now();
    while listed != ["N.md"] && start.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(50));
        listed = names(&w.0);
    }
    if start.elapsed() >= Duration::from_millis(50) && listed == ["N.md"] {
        observe(label, &format!("the folder listing showed a temporary file for {} ms after the last save", start.elapsed().as_millis()));
    }
    assert_eq!(listed, ["N.md"], "{label}: no temporary file is left in the folder");
    // What the SERVER holds is what the next start of the mount shows, whatever the mount showed meanwhile (#1421): the last text, in the
    // note and nowhere else. The client may still be uploading the last save, so the server gets a few seconds to catch up like the listing.
    let last = fs::read(w.0.join("N.md")).unwrap();
    assert_eq!(crate::note_props::unstamped(&String::from_utf8_lossy(&last)), note(39), "{label}");
    assert_server_holds(label, root, &w.0, vec![("N.md".to_string(), last)], "40 checked saves");
    // a temporary file that a crashed save left behind is in the folder but not in the vault
    fsutil::create_new(&w.0.join(".shale-tmp-1-1-abc"), b"half a note").unwrap();
    vault.rescan();
    assert_eq!(vault.files.iter().map(|f| f.rel.to_string_lossy().into_owned()).collect::<Vec<_>>(), ["N.md"], "{label}: the scan does not list .shale-tmp-* files");
}

/// NET-001, DATA-004, DATA-013 (#1423): plain replacing writes and new files are whole and complete on the server too: no hidden file, no empty
/// file, no older text than the mount shows.
fn check_server_writes(label: &str, root: &Path) {
    let w = Work::new(root, "server-writes");
    // a plain atomic write, over and over (settings, indexes): the last text
    for i in 0..40 {
        fsutil::write_atomic(&w.0.join("plain.json"), note(i).as_bytes()).unwrap();
    }
    let mut expect = vec![("plain.json".to_string(), note(39).into_bytes())];
    assert_server_holds(label, root, &w.0, expect.clone(), "40 plain atomic writes");
    // new files, one after the other, through `create_new`, `copy_new` and the checked save of a note that is not there
    for i in 0..40 {
        fsutil::create_new(&w.0.join(format!("new{i}.md")), note(i).as_bytes()).unwrap();
        expect.push((format!("new{i}.md"), note(i).into_bytes()));
    }
    fsutil::copy_new(&w.0.join("new7.md"), &w.0.join("copy.md")).unwrap();
    expect.push(("copy.md".to_string(), note(7).into_bytes()));
    let mut vault = Vault::open(&w.0).unwrap();
    let Saved::Written(_) = vault.save_checked(crate::git::TreeGuard::shared_test(), Path::new("fresh.md"), "# Fresh\n", Stamp::of("")).unwrap() else { panic!("{label}: a new note is no conflict") };
    let fresh = fs::read(w.0.join("fresh.md")).unwrap();
    expect.push(("fresh.md".to_string(), fresh));
    assert_server_holds(label, root, &w.0, expect, "40 new files, a copy and a new note");
}

/// DATA-004, DATA-022 (#1421): an existing note that is emptied (a plain write and a checked save of an empty text) is empty on the server too: not the
/// old text that the mount no longer shows, and no hidden file. A read of nothing does not wait for an upload, so this is the case a read-back cannot settle.
fn check_server_empty(label: &str, root: &Path) {
    let w = Work::new(root, "server-empty");
    let mut expect = Vec::new();
    for i in 0..20 {
        let p = w.0.join(format!("e{i}.md"));
        fsutil::create_new(&p, note(i).as_bytes()).unwrap();
        // half of them settle first, half are emptied right after they were saved
        if i % 2 == 0 {
            std::thread::sleep(Duration::from_millis(300));
        }
        if i % 4 < 2 {
            fsutil::write_atomic(&p, b"").unwrap();
        } else {
            let done = fsutil::replace_if_unchanged_in(&w.0, &p, Some(note(i).as_bytes()), b"").unwrap();
            assert!(matches!(done, fsutil::Replaced::Done), "{label}: {done:?}");
        }
        assert!(fs::read(&p).unwrap().is_empty(), "{label}: the mount shows an empty note");
        expect.push((format!("e{i}.md"), Vec::new()));
    }
    // a new empty file
    for i in 0..10 {
        fsutil::write_atomic(&w.0.join(format!("n{i}.md")), b"").unwrap();
        expect.push((format!("n{i}.md"), Vec::new()));
    }
    assert_server_holds(label, root, &w.0, expect, "20 notes emptied (plain and checked) and 10 new empty files");
}

/// DATA-013 (#1425): the Samba server ignores letter case and the rclone mount does not, so `plan.md` next to `Plan.md` is the same file there. Another
/// spelling of a new name is a name that is taken, whatever way makes the file; the other note is whole on the server afterwards, and a folder that only
/// changes its letter case arrives under its new spelling with its note. Only where the server ignores case (the label says which stack).
fn check_server_spellings(label: &str, root: &Path) {
    if label != SMB_FUSE_LABEL {
        return;
    }
    let w = Work::new(root, "server-spelling");
    let mut expect = Vec::new();
    for i in 0..4 {
        let (other, mine) = (w.0.join(format!("Plan{i}.md")), w.0.join(format!("plan{i}.md")));
        fsutil::create_new(&other, b"the other note").unwrap();
        expect.push((format!("Plan{i}.md"), b"the other note".to_vec()));
        let made = match i {
            0 => fsutil::create_new(&mine, b"mine"),
            1 => fsutil::write_atomic(&mine, b"mine"),
            2 => fsutil::write_atomic(&mine, b""),
            _ => {
                fsutil::create_new(&w.0.join("src.md"), b"a third note").unwrap();
                expect.push(("src.md".to_string(), b"a third note".to_vec()));
                fsutil::rename_noreplace(&w.0.join("src.md"), &mine)
            }
        };
        let e = made.expect_err("another spelling of a name that is there is taken");
        assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{label}: {e}");
    }
    assert_server_holds(label, root, &w.0, expect, "another spelling of a name that is there: every other note is whole");
    // a folder that only changes its letter case
    fs::create_dir(w.0.join("Foo")).unwrap();
    fsutil::create_new(&w.0.join("Foo/a.md"), b"plan").unwrap();
    fsutil::rename_noreplace(&w.0.join("Foo"), &w.0.join("foo")).unwrap();
    assert_server_holds(label, root, &w.0.join("foo"), vec![("a.md".to_string(), b"plan".to_vec())], "a folder renamed in its letter case keeps its note");
    // a folder made with another spelling, by the standard library as the callers do: at the default write-back it is "made" (the server holds ONE
    // folder), at write-back 0s the mkdir fails; either way a note made or moved into it is refused and the note in the existing folder is whole
    fs::create_dir(w.0.join("Bar")).unwrap();
    fsutil::create_new(&w.0.join("Bar/a.md"), b"the other note").unwrap();
    let _ = fs::create_dir(w.0.join("bar"));
    let e = fsutil::create_new(&w.0.join("bar/a.md"), b"mine").expect_err("a name in a folder with another spelling is taken");
    assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{label}: {e}");
    let e = fsutil::write_atomic(&w.0.join("bar/b.md"), b"mine").expect_err("so is a write there");
    assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{label}: {e}");
    let e = fsutil::rename_noreplace(&w.0.join("Bar/a.md"), &w.0.join("bar/a.md")).expect_err("so is a move there");
    assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{label}: {e}");
    assert_server_holds(label, root, &w.0.join("Bar"), vec![("a.md".to_string(), b"the other note".to_vec())], "the note in the existing folder is whole");
}

/// DATA-013 (#1424): a move of an existing file or folder (a user rename, a case-only rename) leaves the whole text at the new name on the server and
/// nothing at the old one, for a note saved just before and for notes that settled a few seconds ago.
fn check_server_moves(label: &str, root: &Path) {
    let w = Work::new(root, "server-moves");
    let mut expect = Vec::new();
    // saved just before the move
    for i in 0..20 {
        fsutil::create_new(&w.0.join(format!("old{i}.md")), note(i).as_bytes()).unwrap();
        fsutil::rename_noreplace(&w.0.join(format!("old{i}.md")), &w.0.join(format!("moved{i}.md"))).unwrap();
        expect.push((format!("moved{i}.md"), note(i).into_bytes()));
    }
    // settled
    for i in 20..30 {
        fsutil::create_new(&w.0.join(format!("old{i}.md")), note(i).as_bytes()).unwrap();
    }
    std::thread::sleep(Duration::from_secs(3));
    for i in 20..30 {
        fsutil::rename_noreplace(&w.0.join(format!("old{i}.md")), &w.0.join(format!("moved{i}.md"))).unwrap();
        expect.push((format!("moved{i}.md"), note(i).into_bytes()));
    }
    // a rename that only changes the letter case, which goes through a temporary name where letter case is ignored
    fsutil::create_new(&w.0.join("Plan.md"), b"plan").unwrap();
    fsutil::rename_noreplace(&w.0.join("Plan.md"), &w.0.join("PLAN.md")).unwrap();
    expect.push(("PLAN.md".to_string(), b"plan".to_vec()));
    // it never replaces: a file at the new name stays, the source stays
    fsutil::create_new(&w.0.join("src.md"), b"mine").unwrap();
    fsutil::create_new(&w.0.join("taken.md"), b"theirs").unwrap();
    assert_eq!(fsutil::rename_noreplace(&w.0.join("src.md"), &w.0.join("taken.md")).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists, "{label}");
    expect.push(("src.md".to_string(), b"mine".to_vec()));
    expect.push(("taken.md".to_string(), b"theirs".to_vec()));
    assert_server_holds(label, root, &w.0, expect, "30 moves, a case-only rename and a refused move");
    // folders moved right after their notes were saved: every note arrives in the new folder (a folder is read before it is renamed)
    for k in 0..10 {
        fs::create_dir(w.0.join(format!("f{k}"))).unwrap();
        for i in 0..3 {
            fsutil::create_new(&w.0.join(format!("f{k}/n{i}.md")), note(k * 3 + i).as_bytes()).unwrap();
        }
        fsutil::rename_noreplace(&w.0.join(format!("f{k}")), &w.0.join(format!("g{k}"))).unwrap();
        let notes = (0..3).map(|i| (format!("n{i}.md"), note(k * 3 + i).into_bytes())).collect();
        assert_server_holds(label, root, &w.0.join(format!("g{k}")), notes, "a folder moved right after its notes were saved");
    }
}

/// The cache mode of the rclone mount of the Samba stack (`SHALE_SMB_ENV_CACHE_MODE`, as `smb-env.sh fuse-mount` takes it; `writes` when unset).
fn cache_mode() -> String {
    std::env::var("SHALE_SMB_ENV_CACHE_MODE").unwrap_or_else(|_| "writes".to_string())
}

/// Whether the test may write into an existing file itself: not on the rclone mount with `minimal` or `off`.
fn in_place_write_supported(label: &str) -> bool {
    label != SMB_FUSE_LABEL || matches!(cache_mode().as_str(), "writes" | "full")
}

/// NET-002: a change made by another program, inside one timestamp tick, is seen by the next scan.
fn check_outside_change(label: &str, root: &Path) {
    let w = Work::new(root, "outside");
    let mut vault = Vault::open(&w.0).unwrap();
    let rel = Path::new("N.md");
    let Saved::Written(_) = vault.save_checked(crate::git::TreeGuard::shared_test(), rel, "aaaa\n", Stamp::of("")).unwrap() else { panic!() };
    assert!(vault.rescan().is_empty(), "{label}: nothing changed");
    // in place, the same length, right now: the modification time may be the same
    let len = fs::metadata(w.0.join("N.md")).unwrap().len() as usize;
    let same_len = |c: &str| format!("{}\n", c.repeat(len - 1));
    if in_place_write_supported(label) {
        let mut f = OpenOptions::new().write(true).open(w.0.join("N.md")).unwrap();
        f.write_all(same_len("b").as_bytes()).unwrap();
        f.sync_all().unwrap();
        drop(f);
        assert_eq!(vault.rescan(), [rel.to_path_buf()], "{label}: an in-place change of the same length is detected");
        assert_eq!(vault.notes[rel].text, same_len("b"));
    } else {
        // not a check of the fixes: the test itself writes into an existing file at an offset, which an rclone mount without a write cache cannot do
        eprintln!("SKIPPED [{label}]: the in-place change of the same length (the test writes into the file itself), because the mount's cache mode is {}: rclone's `minimal` and `off` cannot write into an existing file; every other check of this test runs", cache_mode());
    }
    // another device's atomic replace: a new inode, the same length
    fsutil::write_atomic(&w.0.join("N.md"), same_len("c").as_bytes()).unwrap();
    // The mount keeps the old modification time of the replaced file until its upload is done (measured: 13 of 40 replaces on rclone with the default
    // write-back of 5 s showed the old time at once, and it was right after about the write-back time, 5 s; with 1 s after 1.2 s; with 0s never old). The
    // size and the inode do not tell a replace of the same length either, so the scan finds it when the time is right, and not before: it is waited for,
    // for a bound, and it must be found (#1425). The read gives the new bytes at once (see the checked save below).
    let mut found = vault.rescan() == [rel.to_path_buf()];
    if !found && label == SMB_FUSE_LABEL {
        let waited = wait_until(20, "the scan finds the atomic replace of the same length", || {
            found = vault.rescan() == [rel.to_path_buf()];
            found
        });
        observe(label, &format!("the scan found the atomic replace of the same length after {} ms", waited.as_millis()));
    }
    assert!(found, "{label}: an atomic replace of the same length is detected");
    // A checked save in exactly that window, whatever the scan has seen: it compares the BYTES with what it was based on, not the attributes of the
    // mount. Another device replaces the note (the same length again), and our save, based on the old text, becomes a conflict copy: the other text
    // stays, ours is in the copy.
    let rel2 = Path::new("N2.md");
    let Saved::Written(base2) = vault.save_checked(crate::git::TreeGuard::shared_test(), rel2, "known text\n", Stamp::of("")).unwrap() else { panic!("{label}") };
    let known2 = fsutil::read_to_string(w.0.join("N2.md")).unwrap();
    let theirs2 = format!("{}\n", "z".repeat(known2.len() - 1));
    assert_eq!(theirs2.len(), known2.len());
    fsutil::write_atomic(&w.0.join("N2.md"), theirs2.as_bytes()).unwrap();
    match vault.save_checked(crate::git::TreeGuard::shared_test(), rel2, "ours, typed meanwhile\n", base2).unwrap() {
        Saved::Conflict { copy, theirs } => {
            assert_eq!(theirs.as_deref(), Ok(theirs2.as_str()), "{label}: the other text is what the file holds");
            assert!(fsutil::read_to_string(w.0.join(&copy)).unwrap().contains("ours, typed meanwhile"), "{label}: ours is in the copy");
        }
        other => panic!("{label}: a checked save over a replace of the same length is a conflict, not {other:?}"),
    }
    assert_eq!(fsutil::read_to_string(w.0.join("N2.md")).unwrap(), theirs2, "{label}: the other text stays");
    // the modification time's granularity of this file system
    let ns: Vec<u32> = (0..3)
        .map(|i| {
            let p = w.0.join(format!("t{i}.md"));
            fsutil::write_atomic(&p, b"x").unwrap();
            let m = fs::metadata(&p).unwrap().modified().unwrap();
            m.duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()
        })
        .collect();
    let coarse = if ns.iter().all(|n| n % 2_000_000_000 == 0) && ns.iter().all(|n| *n == 0) { "whole seconds (2 s on FAT/SMB cannot be told from 1 s here)" } else { "finer than a second" };
    let skew = fs::metadata(w.0.join("t0.md")).unwrap().modified().unwrap().duration_since(std::time::SystemTime::now()).map(|d| d.as_secs_f64()).unwrap_or_else(|e| -e.duration().as_secs_f64());
    observe(label, &format!("modification time is {coarse}; subsecond parts {ns:?}; file time minus local clock {skew:.3} s"));
}

/// NET-003: a save over a file that another device changed is a conflict copy, never an overwrite.
fn check_conflict_copy(label: &str, root: &Path) {
    let w = Work::new(root, "conflict");
    let mut vault = Vault::open(&w.0).unwrap();
    let rel = Path::new("N.md");
    let Saved::Written(base) = vault.save_checked(crate::git::TreeGuard::shared_test(), rel, "ours 1\n", Stamp::of("")).unwrap() else { panic!() };
    fsutil::write_atomic(&w.0.join("N.md"), b"theirs\n").unwrap();
    match vault.save_checked(crate::git::TreeGuard::shared_test(), rel, "ours 2\n", base).unwrap() {
        Saved::Conflict { copy, theirs } => {
            assert_eq!(theirs.as_deref(), Ok("theirs\n"), "{label}");
            assert_eq!(fsutil::read_to_string(w.0.join(&copy)).unwrap(), "ours 2\n", "{label}: our text is in the copy");
        }
        other => panic!("{label}: expected a conflict copy, got {other:?}"),
    }
    assert_eq!(fsutil::read_to_string(w.0.join("N.md")).unwrap(), "theirs\n", "{label}: their version stays");
}

/// What a second process gets when it takes the lock on `path` through `fsutil::try_lock_file`:
/// runs this test binary as a child that executes [`net_004_lock_probe_child`] and reads its
/// answer from stdout. `true`: the lock was GRANTED. Needs no `flock(1)`, so it works on every
/// platform.
fn lock_from_another_process(path: &Path) -> bool {
    let exe = std::env::current_exe().unwrap();
    let out = Command::new(exe).args(["--exact", "netshare_env_tests::net_004_lock_probe_child", "--ignored", "--nocapture", "--test-threads", "1"]).env(LOCK_PROBE_ENV, path).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "the lock probe child failed: {text}{}", String::from_utf8_lossy(&out.stderr));
    if text.contains("lock-probe: granted") {
        true
    } else {
        assert!(text.contains("lock-probe: refused"), "the lock probe child gave no answer: {text}");
        false
    }
}

const LOCK_PROBE_ENV: &str = "SHALE_NET_LOCK_PROBE";

/// Not a test of its own: the child side of [`lock_from_another_process`] (ignored, so a normal run
/// skips it). It takes the lock named by the environment and prints whether it was granted; without
/// the variable it fails, so running it by hand does not pass silently.
#[test]
#[ignore = "child of check_lock (NET-004); needs SHALE_NET_LOCK_PROBE"]
fn net_004_lock_probe_child() {
    let path = std::env::var_os(LOCK_PROBE_ENV).expect("SHALE_NET_LOCK_PROBE names the lock file; this test is run by check_lock");
    let got = fsutil::try_lock_file(Path::new(&path)).unwrap();
    println!("lock-probe: {}", if got.is_some() { "granted" } else { "refused" });
}

/// NET-004: the lock file (DATA-012, SYNC-013, the env lock) and what the file system makes of it.
/// Reports; asserts only that the lock can be taken at all.
fn check_lock(label: &str, root: &Path, expect_exclusive: bool) {
    let w = Work::new(root, "lock");
    let p = w.0.join("x.lock");
    let first = fsutil::try_lock_file(&p).unwrap().expect("the first lock is taken");
    let second = fsutil::try_lock_file(&p).unwrap();
    let across = lock_from_another_process(&p);
    observe(label, &format!("a second flock by the same process is {}; the lock from another process is {}", if second.is_none() { "refused" } else { "GRANTED (no exclusion)" }, if across { "GRANTED (no exclusion)" } else { "refused" }));
    if expect_exclusive {
        assert!(second.is_none(), "{label}: the lock excludes a second open");
        assert!(!across, "{label}: the lock excludes another process");
    }
    drop(first);
}

/// NET-005: names that differ in letter case or in Unicode normalisation: never a lost file.
fn check_names(label: &str, root: &Path) {
    let w = Work::new(root, "names");
    // case
    fsutil::create_new(&w.0.join("Plan.md"), b"upper").unwrap();
    let insensitive = match fsutil::create_new(&w.0.join("plan.md"), b"lower") {
        Ok(()) => {
            assert_eq!(fsutil::read_to_string(w.0.join("Plan.md")).unwrap(), "upper", "{label}: two names, two files");
            false
        }
        Err(e) => {
            assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{label}");
            assert_eq!(fsutil::read_to_string(w.0.join("Plan.md")).unwrap(), "upper", "{label}: the existing file is not replaced");
            true
        }
    };
    // a case-only rename works either way (DATA-013)
    fsutil::create_new(&w.0.join("rename-me.md"), b"r").unwrap();
    fsutil::rename_noreplace(&w.0.join("rename-me.md"), &w.0.join("Rename-Me.md")).unwrap();
    assert!(names(&w.0).contains(&"Rename-Me.md".to_string()) && !names(&w.0).contains(&"rename-me.md".to_string()), "{label}: the case-only rename took effect: {:?}", names(&w.0));
    // Unicode: é as one character (NFC) and as e + combining acute (NFD)
    let (nfc, nfd) = ("Caf\u{e9}.md", "Cafe\u{301}.md");
    fsutil::create_new(&w.0.join(nfc), b"nfc").unwrap();
    let folded = match fsutil::create_new(&w.0.join(nfd), b"nfd") {
        Ok(()) => false,
        Err(e) => {
            assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists, "{label}");
            true
        }
    };
    assert_eq!(fsutil::read_to_string(w.0.join(nfc)).unwrap(), "nfc", "{label}: the first file is intact");
    let mut vault = Vault::open(&w.0).unwrap();
    vault.rescan();
    let cafes = vault.files.iter().filter(|f| f.rel.to_string_lossy().starts_with("Caf")).count();
    observe(label, &format!("letter case is {}; NFC and NFD names are {} ({cafes} note(s) with that name in the vault)", if insensitive { "IGNORED" } else { "kept" }, if folded { "the same file" } else { "two files" }));
}

/// The whole set, in a folder of the file system under test.
fn storage_checks(label: &str, root: &Path, expect_exclusive_lock: bool) {
    check_atomic_save(label, root);
    check_server_writes(label, root);
    check_server_empty(label, root);
    check_server_moves(label, root);
    check_server_spellings(label, root);
    check_outside_change(label, root);
    check_conflict_copy(label, root);
    check_lock(label, root, expect_exclusive_lock);
    check_names(label, root);
}

// spec: NET-001, NET-002, NET-003, NET-004, NET-005
#[test]
fn net_001_the_storage_checks_pass_on_a_local_folder() {
    let base = test_dir::TestDir::new("net-local");
    storage_checks("local", &base, true);
}

/// The folder a mount helper (`smb-env.sh dir`, `smb-env.sh fuse-dir`, `nfs-env.sh dir`) prints.
fn mounted_dir(stack: &str, script: &str, command: &str) -> PathBuf {
    let out = Command::new("sh").arg(env_dir(stack).join(script)).arg(command).output().expect("cannot start the helper script");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
}

// spec: NET-006, NET-011
#[test]
#[ignore = "needs a mounted Samba share: tests/smb-env/smb-env.sh up, then mount"]
fn smb_env_storage_checks() {
    crate::env_lock::hold();
    let dir = mounted_dir("smb-env", "smb-env.sh", "dir");
    storage_checks("smb", &dir, false);
}

/// The label of the rootless stand-in: its observations are rclone's SMB client and VFS layer, not the kernel CIFS client's.
const SMB_FUSE_LABEL: &str = "smb, rclone FUSE, not the kernel CIFS client";

// spec: NET-006, NET-011, NET-018, NET-001, DATA-022
#[test]
#[ignore = "needs the Samba share mounted by rclone: tests/smb-env/smb-env.sh up, then fuse-mount (rootless)"]
fn smb_fuse_env_storage_checks() {
    crate::env_lock::hold();
    let dir = mounted_dir("smb-env", "smb-env.sh", "fuse-dir");
    // The lock EXCLUDES here, unlike the kernel CIFS client's (smb_env_storage_checks, which only reports): a FUSE file system
    // that does not implement `flock` gets the kernel's local lock emulation, so two processes of this machine exclude each
    // other and rclone takes no lock on the server, which no other client would see. Expected per client, not a finding about SMB.
    storage_checks(SMB_FUSE_LABEL, &dir, true);
}

// spec: NET-006, NET-012
#[test]
#[ignore = "kernel mount by hand, no rootless stand-in (rclone has no NFS client, no sound FUSE NFS client exists, and the kernel nfsd server needs root too): sudo tests/nfs-env/nfs-env.sh up, then mount (#477)"]
fn nfs_env_storage_checks() {
    crate::env_lock::hold();
    let dir = mounted_dir("nfs-env", "nfs-env.sh", "dir");
    storage_checks("nfs", &dir, false);
}

/// The detection of SYNC-059 on a mounted share: a network file system, by the mount table.
fn detect_network_on(dir: &Path, fs_names: &[&str]) {
    let found = crate::git::detect::detect_real(dir);
    let net: Vec<_> = found.iter().filter(|f| f.is_network()).collect();
    assert!(net.iter().any(|f| matches!(&f.kind, crate::git::detect::Kind::Network { fs, sure: true } if fs_names.contains(&fs.as_str()))), "no network file system among {found:?} (wanted one of {fs_names:?})");
    observe("detect", &format!("{} is {}", dir.display(), net[0].what()));
}

// spec: SYNC-059, NET-011
#[test]
#[ignore = "needs a mounted Samba share: tests/smb-env/smb-env.sh up, then mount"]
fn smb_env_detect_sees_the_mounted_share_as_a_network_folder() {
    crate::env_lock::hold();
    detect_network_on(&mounted_dir("smb-env", "smb-env.sh", "dir"), &["cifs", "smb3", "smb2", "smbfs"]);
}

// spec: SYNC-059, NET-018
#[test]
#[ignore = "needs the Samba share mounted by rclone: tests/smb-env/smb-env.sh up, then fuse-mount (rootless)"]
fn smb_fuse_env_detect_sees_the_fuse_mounted_share_as_a_network_folder() {
    crate::env_lock::hold();
    detect_network_on(&mounted_dir("smb-env", "smb-env.sh", "fuse-dir"), &["fuse.rclone"]);
}

// spec: SYNC-059, NET-012
#[test]
#[ignore = "needs a mounted NFS export: tests/nfs-env/nfs-env.sh up, then mount"]
fn nfs_env_detect_sees_the_mounted_export_as_a_network_folder() {
    crate::env_lock::hold();
    detect_network_on(&mounted_dir("nfs-env", "nfs-env.sh", "dir"), &["nfs", "nfs4"]);
}

// ---- two devices through Syncthing ----

/// The vault folders of device A and device B of the running pair.
fn pair() -> (PathBuf, PathBuf) {
    let out = Command::new("sh").arg(env_dir("syncthing-env").join("syncthing-env.sh")).arg("dirs").output().expect("cannot start syncthing-env.sh");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut lines = text.lines();
    (PathBuf::from(lines.next().unwrap()), PathBuf::from(lines.next().unwrap()))
}

fn st(cmd: &str) {
    let out = Command::new("sh").arg(env_dir("syncthing-env").join("syncthing-env.sh")).arg(cmd).output().expect("cannot start syncthing-env.sh");
    assert!(out.status.success(), "syncthing-env.sh {cmd}: {}", String::from_utf8_lossy(&out.stderr));
}

fn has_text(p: PathBuf, text: &'static str) -> impl FnMut() -> bool {
    move || fs::read_to_string(&p).map(|t| t == text).unwrap_or(false)
}

/// A synced pair of folders `shale-t-<tag>-<pid>-<n>` (made on A, waited for on B), removed on both sides at the end.
struct Pair {
    a: test_dir::TestDir,
    b: PathBuf,
}

impl Pair {
    fn new(tag: &str) -> Pair {
        let (da, db) = pair();
        // a name of its own per run: a delete of an earlier run that is still on its way must not meet a new folder of the same name
        let a = test_dir::TestDir::new_in(&da, &format!("t-{tag}"));
        let b = db.join(a.file_name().unwrap());
        wait_until(60, "the folder to reach B", || b.is_dir());
        Pair { a, b }
    }
}

impl Drop for Pair {
    fn drop(&mut self) {
        let _ = Command::new("sh").arg(env_dir("syncthing-env").join("syncthing-env.sh")).arg("resume").output();
        let _ = fs::remove_dir_all(&self.b);
    }
}

// spec: NET-001, NET-002, NET-010
#[test]
#[ignore = "needs the Syncthing pair: tests/syncthing-env/syncthing-env.sh up"]
fn syncthing_env_saves_arrive_on_the_other_device_and_no_temp_file_leaks() {
    crate::env_lock::hold();
    let p = Pair::new("atomic");
    let rel = Path::new("N.md");
    let mut va = Vault::open(&p.a).unwrap();
    let mut vb = Vault::open(&p.b).unwrap();
    // B's poller: every name that appears in B's folder, 100 times a second
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = std::sync::Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::<String>::new()));
    let poller = {
        let (stop, seen, dir) = (stop.clone(), seen.clone(), p.b.clone());
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                seen.lock().unwrap().extend(names(&dir));
                std::thread::sleep(Duration::from_millis(10));
            }
        })
    };
    let mut base = Stamp::of("");
    let mut last = String::new();
    for i in 0..30 {
        last = note(i);
        let Saved::Written(s) = va.save_checked(crate::git::TreeGuard::shared_test(), rel, &last, base).unwrap() else { panic!("no conflict on A") };
        base = s;
        std::thread::sleep(Duration::from_millis(150));
    }
    let after = last.clone();
    let took = wait_until(60, "the last version to reach B", || fs::read_to_string(p.b.join(rel)).map(|t| t == after).unwrap_or(false));
    // B's Shale finds the change by its own scan (DATA-002)
    let found = wait_until(10, "B's scan to report the note", || vb.rescan().contains(&rel.to_path_buf()) || vb.notes.get(rel).is_some_and(|n| n.text == after));
    assert_eq!(vb.notes[rel].text, last);
    std::thread::sleep(Duration::from_secs(5));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    poller.join().unwrap();
    let seen: Vec<String> = seen.lock().unwrap().iter().cloned().collect();
    observe("syncthing", &format!("last save reached B {:.1} s later; B's scan found it {:.1} s after that; every name B ever listed: {seen:?}", took.as_secs_f64(), found.as_secs_f64()));
    assert!(seen.iter().all(|n| !n.contains("shale-tmp")), "a Shale temporary file reached the other device: {seen:?}");
    assert_eq!(names(&p.b), ["N.md"], "nothing but the note is in B's folder");
}

// spec: NET-007, NET-015, NET-010
#[test]
#[ignore = "needs the Syncthing pair: tests/syncthing-env/syncthing-env.sh up"]
fn syncthing_env_an_edit_on_both_devices_gives_a_sync_conflict_file_that_shale_lists() {
    crate::env_lock::hold();
    let p = Pair::new("conflict");
    let rel = Path::new("N.md");
    fsutil::create_new(&p.a.join(rel), b"base\n").unwrap();
    wait_until(60, "the note to reach B", has_text(p.b.join(rel), "base\n"));
    st("pause");
    std::thread::sleep(Duration::from_secs(2));
    fsutil::write_atomic(&p.a.join(rel), b"from A\n").unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    fsutil::write_atomic(&p.b.join(rel), b"from B\n").unwrap();
    std::thread::sleep(Duration::from_secs(2));
    st("resume");
    let conflicted = |d: &Path| names(d).into_iter().find(|n| n.contains(".sync-conflict-"));
    wait_until(90, "a .sync-conflict- file on both devices", || conflicted(&p.a).is_some() && conflicted(&p.b).is_some());
    wait_until(60, "both devices to hold the same two files", || names(&p.a) == names(&p.b));
    let name = conflicted(&p.a).unwrap();
    observe("syncthing", &format!("files after the conflict: {:?}", names(&p.a)));
    // Name.sync-conflict-YYYYMMDD-HHMMSS-DEVICEID.md: the extension stays last, so it is a note
    let stem = name.strip_suffix(".md").expect("the extension is kept");
    let (_, tail) = stem.split_once(".sync-conflict-").unwrap();
    let parts: Vec<&str> = tail.split('-').collect();
    assert!(parts.len() == 3 && parts[0].len() == 8 && parts[1].len() == 6 && !parts[2].is_empty(), "the name pattern is Name.sync-conflict-DATE-TIME-DEVICE.md, not {name}");
    for dir in [p.a.path(), p.b.as_path()] {
        let v = Vault::open(dir).unwrap();
        let mut texts: Vec<String> = v.files.iter().map(|f| fsutil::read_to_string(dir.join(&f.rel)).unwrap()).collect();
        texts.sort();
        assert_eq!(texts, ["from A\n", "from B\n"], "both versions survive and are notes of the vault: {:?}", v.files.iter().map(|f| &f.rel).collect::<Vec<_>>());
        assert!(v.notes.contains_key(Path::new(&name)), "the conflict file is a note (the vault lists it)");
        // NET-015: and Shale knows it is Syncthing's copy of N.md, and leaves it out of the links
        let c = v.conflict_of(Path::new(&name)).expect("the real Syncthing name is recognised");
        assert_eq!((c.client, c.original.as_deref()), (crate::conflict::Client::Syncthing, Some(Path::new("N.md"))));
        assert!(v.is_shadow_copy(Path::new(&name)) && v.conflict_of(Path::new("N.md")).is_none());
        assert_eq!(v.resolve("N", None), Some(PathBuf::from("N.md")));
    }
}

// spec: NET-008, NET-010
#[test]
#[ignore = "needs the Syncthing pair: tests/syncthing-env/syncthing-env.sh up"]
fn syncthing_env_a_case_only_rename_and_unicode_names_arrive_as_they_are() {
    crate::env_lock::hold();
    let p = Pair::new("names");
    fsutil::create_new(&p.a.join("plan.md"), b"p").unwrap();
    let nfd = "Cafe\u{301}.md";
    fsutil::create_new(&p.a.join(nfd), b"nfd").unwrap();
    wait_until(60, "both notes to reach B", || names(&p.b).len() == 2);
    fsutil::rename_noreplace(&p.a.join("plan.md"), &p.a.join("Plan.md")).unwrap();
    wait_until(60, "the new spelling to reach B", || names(&p.b).contains(&"Plan.md".to_string()) && !names(&p.b).contains(&"plan.md".to_string()));
    // Syncthing sends names as NFC: the file made as NFD (what macOS makes) arrives under the NFC spelling, as the same single note
    let cafes: Vec<String> = names(&p.b).into_iter().filter(|n| n.starts_with("Caf")).collect();
    assert_eq!(cafes.len(), 1, "one note, not two: {cafes:?}");
    assert_eq!(fs::read_to_string(p.b.join(&cafes[0])).unwrap(), "nfd");
    observe("syncthing", &format!("a note made as NFD on A is on B as {}", if cafes[0] == nfd { "NFD (byte for byte)" } else { "NFC (the name was normalised)" }));
}

// spec: NET-009, NET-010
#[test]
#[ignore = "needs the Syncthing pair: tests/syncthing-env/syncthing-env.sh up"]
fn syncthing_env_vault_state_written_on_both_devices_at_once_leaves_a_conflict_file_in_shale_folder() {
    crate::env_lock::hold();
    let p = Pair::new("state");
    let mut da = VaultData::load(&p.a).0;
    da.state.recent_tags = vec!["a".into()];
    da.save_state_checked(&NothingPrivate).unwrap();
    wait_until(60, "state.json to reach B", || p.b.join(".shale").join("state.json").is_file());
    st("pause");
    std::thread::sleep(Duration::from_secs(2));
    da.state.recent_tags = vec!["from-a".into()];
    da.save_state_checked(&NothingPrivate).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let mut db = VaultData::load(&p.b).0;
    db.state.recent_tags = vec!["from-b".into()];
    db.save_state_checked(&NothingPrivate).unwrap();
    std::thread::sleep(Duration::from_secs(2));
    st("resume");
    let shale = |d: &Path| names(&d.join(".shale"));
    wait_until(90, "a conflict file in .shale/ on both devices", || [p.a.path(), p.b.as_path()].iter().all(|d| shale(d).iter().any(|n| n.contains("sync-conflict"))));
    observe("syncthing", &format!(".shale/ after both devices saved the state: {:?}", shale(&p.a)));
    // Shale loads what is left at state.json without a problem, and the conflict file is not in the vault
    for d in [p.a.path(), p.b.as_path()] {
        let (data, problems) = VaultData::load(d);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(data.state.recent_tags.len(), 1);
        assert!(Vault::open(d).unwrap().files.is_empty(), "the files in .shale/ are not notes");
    }
}

// spec: NET-016
#[test]
#[ignore = "needs the Syncthing pair: tests/syncthing-env/syncthing-env.sh up"]
fn syncthing_env_device_local_state_of_a_synced_vault_leaves_no_conflict_file() {
    crate::env_lock::hold();
    let p = Pair::new("local");
    let bases = (test_dir::TestDir::new("net016-a"), test_dir::TestDir::new("net016-b"));
    // the ID file of A reaches B, so both devices name the same vault; each keeps its own folder
    assert_eq!(crate::device_local::place(Some(crate::git::TreeGuard::shared_test()), &p.a, true, &bases.0), None);
    wait_until(60, "the vault ID to reach B", || p.b.join(crate::git::history::ID_FILE).is_file());
    assert_eq!(crate::device_local::place(Some(crate::git::TreeGuard::shared_test()), &p.b, true, &bases.1), None);
    st("pause");
    let mut da = VaultData::load(&p.a).0;
    da.state.recent_tags = vec!["from-a".into()];
    da.save_state_checked(&NothingPrivate).unwrap();
    let mut db = VaultData::load(&p.b).0;
    db.state.recent_tags = vec!["from-b".into()];
    db.save_state_checked(&NothingPrivate).unwrap();
    st("resume");
    std::thread::sleep(Duration::from_secs(15));
    for d in [p.a.path(), p.b.as_path()] {
        let shale = names(&d.join(".shale"));
        observe("syncthing", &format!(".shale/ after both devices saved the state: {shale:?}"));
        assert!(shale.iter().all(|n| !n.starts_with("state")), "no state file travels: {shale:?}");
    }
    assert_eq!(VaultData::load(&p.a).0.state.recent_tags, ["from-a"]);
    assert_eq!(VaultData::load(&p.b).0.state.recent_tags, ["from-b"]);
}

// spec: SYNC-060, NET-010
#[test]
#[ignore = "needs the Syncthing pair: tests/syncthing-env/syncthing-env.sh up"]
fn syncthing_env_detect_sees_a_synced_folder_by_its_marker_and_warns_that_a_repository_does_not_belong_there() {
    use crate::git::detect::{detect_real, repo_warning, Cloud, Kind};
    crate::env_lock::hold();
    let (a, b) = pair();
    for dir in [&a, &b] {
        let found = detect_real(dir);
        assert!(found.iter().any(|f| f.kind == Kind::Cloud(Cloud::Syncthing)), "{found:?}");
        assert!(repo_warning(&found, false).unwrap().contains("a Syncthing folder"));
    }
    // a vault folder inside it is found through its parent
    let p = Pair::new("detect");
    let found = detect_real(&p.a);
    assert!(found.iter().any(|f| f.kind == Kind::Cloud(Cloud::Syncthing)), "{found:?}");
}
