use super::judge::{Judge, Verdict, GRACE};
use super::scan::{scan, Seen, MAX_ENTRIES};
use super::*;
use shale_source_protocol::v1::StorageFile;
use std::path::Path;
use std::sync::Arc;

fn declared() -> Vec<StorageFile> {
    vec![StorageFile { glob: "*/matrix-sdk-*.sqlite3".into(), kind: Some("sqlite".into()) }, StorageFile { glob: "notes.json".into(), kind: None }]
}

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let path = rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn database() -> Vec<u8> {
    let mut bytes = b"SQLite format 3\0".to_vec();
    bytes.resize(1024, 0);
    bytes
}

fn look(root: &Path) -> Seen {
    scan(root, &declared())
}

// spec: EXT-493
#[test]
fn ext_493_declared_files_companions_and_temporary_files_are_fine_and_all_count_in_the_size() {
    let dir = test_dir::TestDir::new("watch-fine");
    put(&dir, "a/matrix-sdk-state.sqlite3", &database());
    for companion in ["-wal", "-shm", "-journal"] {
        put(&dir, &format!("a/matrix-sdk-state.sqlite3{companion}"), b"12345");
    }
    put(&dir, "a/matrix-sdk-new.sqlite3", b"");
    put(&dir, "notes.json", b"{}");
    for temporary in ["x.tmp", "x~", ".x.swp", ".#x", ".nfs0001", ".fuse_hidden0001", ".DS_Store", "Thumbs.db", "desktop.ini", ".directory"] {
        put(&dir, temporary, b"1");
    }
    let seen = look(&dir);
    assert_eq!((seen.harm, seen.unknown.len()), (None, 0));
    assert_eq!(seen.size, 1024 + 15 + 2 + 10);
}

// spec: EXT-493
#[test]
fn ext_493_a_file_nobody_declared_is_unknown_and_a_companion_of_a_plain_file_is_one() {
    let dir = test_dir::TestDir::new("watch-unknown");
    put(&dir, "a/b/matrix-sdk-state.sqlite3", &database());
    put(&dir, "matrix-sdk-state.sqlite3", &database());
    put(&dir, "notes.json-wal", b"x");
    put(&dir, "other", b"x");
    let seen = look(&dir);
    assert_eq!(seen.harm, None);
    assert_eq!(seen.unknown.iter().map(String::as_str).collect::<Vec<_>>(), ["a/b/matrix-sdk-state.sqlite3", "matrix-sdk-state.sqlite3", "notes.json-wal", "other"]);
}

// spec: EXT-493
#[test]
fn ext_493_a_declared_database_that_is_none_stops_at_once_and_is_left_as_it_is() {
    let dir = test_dir::TestDir::new("watch-nodb");
    put(&dir, "a/matrix-sdk-state.sqlite3", &[b'x'; 600]);
    assert_eq!(look(&dir).harm.as_deref(), Some("a/matrix-sdk-state.sqlite3 should be a database and is none"));
    assert_eq!(std::fs::read(dir.join("a").join("matrix-sdk-state.sqlite3")).unwrap(), [b'x'; 600]);
}

// spec: EXT-493
#[test]
fn ext_493_a_folder_with_too_many_files_is_harm_and_one_that_is_not_there_holds_nothing() {
    let dir = test_dir::TestDir::new("watch-many");
    for n in 0..=MAX_ENTRIES {
        std::fs::write(dir.join(format!("{n}.tmp")), b"").unwrap();
    }
    assert!(look(&dir).harm.unwrap().contains("more than 10000 files"));
    let gone = look(&dir.join("gone"));
    assert_eq!((gone.harm, gone.size), (None, 0));
}

// spec: EXT-493
#[cfg(unix)]
#[test]
fn ext_493_a_link_out_a_second_name_outside_a_pipe_and_a_program_stop_at_once() {
    use std::os::unix::fs::{symlink, PermissionsExt as _};
    let outside = test_dir::TestDir::new("watch-outside");
    std::fs::write(outside.join("secret"), b"s").unwrap();
    let harm = |make: &dyn Fn(&Path)| {
        let dir = test_dir::TestDir::new("watch-harm");
        put(&dir, "a/in", b"x");
        make(&dir);
        look(&dir).harm
    };
    let secret = outside.join("secret");
    assert_eq!(harm(&|d| symlink(&secret, d.join("l")).unwrap()).unwrap(), "l is a link that leads out of its folder");
    assert_eq!(harm(&|d| symlink("..", d.join("l")).unwrap()).unwrap(), "l is a link that leads out of its folder");
    // a lock of an editor that leads nowhere, and a link that stays inside
    assert_eq!(harm(&|d| symlink("user@host.123", d.join(".#x")).unwrap()), None);
    assert_eq!(harm(&|d| symlink(d.join("a"), d.join("l")).unwrap()), None);
    assert_eq!(harm(&|d| std::fs::hard_link(&secret, d.join("h")).unwrap()).unwrap(), "h has a second name outside its folder");
    assert_eq!(harm(&|d| std::fs::hard_link(d.join("a").join("in"), d.join("h")).unwrap()), None);
    assert_eq!(harm(&|d| assert!(std::process::Command::new("mkfifo").arg(d.join("p")).status().unwrap().success())).unwrap(), "p is a device or a pipe");
    let executable = |d: &Path| std::fs::set_permissions(d.join("a").join("in"), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(harm(&executable).unwrap(), "a/in is executable");
    // a socket holds nothing: an earlier version left one in the folder
    assert_eq!(harm(&|d| drop(std::os::unix::net::UnixListener::bind(d.join("f.sock")).unwrap())), None);
    // the folder itself is a link
    let dir = test_dir::TestDir::new("watch-root");
    symlink(&*outside, dir.join("root")).unwrap();
    assert!(look(&dir.join("root")).harm.unwrap().contains("replaced by a link"));
    assert_eq!(std::fs::read(&secret).unwrap(), b"s");
}

fn seen(size: u64, unknown: &[&str]) -> Seen {
    Seen { size, harm: None, unknown: unknown.iter().map(|s| s.to_string()).collect() }
}

fn stops(verdicts: &[Verdict]) -> bool {
    verdicts.iter().any(|v| matches!(v, Verdict::Stop(_)))
}

const AT: fn(u64) -> Duration = Duration::from_secs;

// spec: EXT-493
#[test]
fn ext_493_an_unknown_file_is_told_after_the_grace_time_and_only_once_and_one_that_goes_is_ignored() {
    let mut judge = Judge::new("Matrix", 1000);
    assert_eq!(judge.judge(&seen(1, &["gone", "stays"]), None, AT(0)), []);
    assert!(judge.waits());
    let told = judge.judge(&seen(1, &["stays"]), None, GRACE);
    assert_eq!(told, [Verdict::Tell("Matrix keeps a file it did not declare: stays. It goes on running.".into())]);
    assert!(!judge.waits());
    assert_eq!(judge.judge(&seen(1, &["stays"]), None, AT(100)), []);
}

// spec: EXT-493
#[test]
fn ext_493_an_add_on_that_goes_on_adding_unknown_files_is_stopped_and_files_from_before_do_not_count() {
    let mut judge = Judge::new("Matrix", 1000);
    let before = ["a", "b", "c", "d"];
    judge.judge(&seen(1, &before), None, AT(0));
    assert!(!stops(&judge.judge(&seen(1, &before), None, AT(20))), "they were there at the start");
    for (n, added) in [vec!["x"], vec!["x", "y"], vec!["x", "y", "z"]].iter().enumerate() {
        let now = AT(100 * (n as u64 + 1));
        judge.judge(&seen(1, added), None, now);
        assert_eq!(stops(&judge.judge(&seen(1, added), None, now + GRACE)), n == 2, "{added:?}");
    }
}

// spec: EXT-493
#[test]
fn ext_493_above_the_limit_is_told_once_and_the_add_on_goes_on() {
    let mut judge = Judge::new("Matrix", 1000);
    assert_eq!(judge.judge(&seen(1000, &[]), None, AT(0)), []);
    let over = judge.judge(&seen(1001, &[]), None, AT(1));
    assert!(matches!(&over[..], [Verdict::Tell(t)] if t.contains("goes on")), "{over:?}");
    assert_eq!(judge.judge(&seen(1900, &[]), None, AT(2)), []);
}

// spec: EXT-493
#[test]
fn ext_493_it_is_stopped_when_the_disk_is_nearly_full_or_the_folder_grows_far_beyond_the_limit_fast() {
    let mb = 1 << 20;
    assert!(stops(&Judge::new("M", 1000).judge(&seen(1, &[]), Some(511 * mb), AT(0))));
    assert!(!stops(&Judge::new("M", 1000).judge(&seen(1, &[]), Some(512 * mb), AT(0))));
    // slowly, a little at a time: it goes on however large it is
    let mut slow = Judge::new("M", 1000);
    for n in 0..10 {
        assert!(!stops(&slow.judge(&seen(1000 + n * 900, &[]), None, AT(n * 700))), "{n}");
    }
    // large when first looked at: no growth is known
    assert!(!stops(&Judge::new("M", 1000).judge(&seen(1_000_000, &[]), None, AT(0))));
    let mut fast = Judge::new("M", 1000);
    fast.judge(&seen(900, &[]), None, AT(0));
    assert!(!stops(&fast.judge(&seen(1900, &[]), None, AT(60))), "not twice the limit");
    assert!(stops(&fast.judge(&seen(2100, &[]), None, AT(120))));
}

fn decl() -> StorageDecl {
    StorageDecl { why: "keys".into(), max_size: 1 << 30, files: declared() }
}

/// The next verdicts of the guard, waited for with a deadline that only guards against a hang.
fn next(guard: &Guard, woken: &std::sync::mpsc::Receiver<()>) -> Vec<Verdict> {
    woken.recv_timeout(Duration::from_secs(60)).expect("the watcher says something");
    guard.take()
}

fn guarded(dir: &Path) -> (Result<Guard, String>, std::sync::mpsc::Receiver<()>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let waker: Waker = Arc::new(move || {
        let _ = tx.send(());
    });
    (Guard::with_grace(dir.to_path_buf(), "Matrix", decl(), waker, Duration::from_millis(100)), rx)
}

// spec: EXT-493
#[test]
fn ext_493_the_watcher_refuses_a_start_and_sees_a_change_while_it_runs() {
    let dir = test_dir::TestDir::new("watch-guard");
    put(&dir, "a/matrix-sdk-state.sqlite3", &[b'x'; 600]);
    let why = guarded(&dir).0.err().expect("harm at the start");
    assert!(why.starts_with("Matrix was stopped because a/matrix-sdk-state.sqlite3 should be a database"), "{why}");
    put(&dir, "a/matrix-sdk-state.sqlite3", &database());
    let (guard, woken) = guarded(&dir);
    let guard = guard.expect("nothing wrong now");
    assert_eq!(guard.take(), []);
    put(&dir, "stray", b"x");
    assert!(matches!(&next(&guard, &woken)[..], [Verdict::Tell(t)] if t.contains("stray")));
    put(&dir, "a/matrix-sdk-state.sqlite3", &[b'x'; 600]);
    assert!(stops(&next(&guard, &woken)));
    assert!(dir.join("stray").exists(), "nothing is removed");
}

// spec: EXT-493
#[test]
fn ext_493_the_room_left_on_a_disk_is_known() {
    let dir = test_dir::TestDir::new("watch-space");
    assert!(space::free(&dir).is_some_and(|free| free > 0));
}
