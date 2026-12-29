//! The folders of the diagram helper and the reading of what it leaves (EXT-345, EXT-359, EXT-360): what a session's folders hold, that they are removed, and that a file is read only by a plain
//! name, never through a link, never more than its declared size and the limit. No test looks at a clock.

use super::files::{is_plain_name, read_output, sweep, Workspace};
use std::path::Path;
use test_dir::TestDir;

fn listing(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, at: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(at).unwrap().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(base).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
            out.push(rel);
            if path.is_dir() {
                walk(base, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

// spec: EXT-359
#[test]
fn ext_359_a_session_has_a_copy_in_its_input_folder_and_an_output_folder_and_both_go_with_it_and_the_run_goes_with_the_workspace() {
    let dir = TestDir::new("diagram-files-workspace");
    let space = Workspace::create(&dir.join("data")).unwrap();
    let base = space.dirs().base.clone();
    assert!(base.starts_with(dir.join("data").join("shale").join("diagrams")));
    let (input, output) = space.put_session("s1", "diagram.boxes", b"first").unwrap();
    let (other_in, _) = space.put_session("s2", "diagram.boxes", b"second").unwrap();
    assert_eq!((input.clone(), output.clone()), (space.session_in("s1"), space.session_out("s1")));
    assert_eq!(std::fs::read(input.join("diagram.boxes")).unwrap(), b"first");
    assert_eq!(listing(&base), ["in", "in/s1", "in/s1/diagram.boxes", "in/s2", "in/s2/diagram.boxes", "lock", "out", "out/s1", "out/s2"]);
    // a session that is put again starts clean: what the helper left in its output is gone, and the copy is the new bytes
    std::fs::write(output.join("left.json"), b"{}").unwrap();
    space.put_session("s1", "diagram.boxes", b"again").unwrap();
    assert_eq!(std::fs::read(input.join("diagram.boxes")).unwrap(), b"again");
    assert!(!output.join("left.json").exists());
    // dropping one session touches no other
    space.drop_session("s1");
    assert!(!input.exists() && !output.exists());
    assert_eq!(std::fs::read(other_in.join("diagram.boxes")).unwrap(), b"second");
    drop(space);
    assert!(!base.exists(), "the run folder goes with the workspace");
}

// spec: EXT-345
#[test]
fn ext_345_only_a_plain_file_name_is_a_name() {
    for good in ["page.json", "p-1.json", "a b.json", "x"] {
        assert!(is_plain_name(good), "{good:?}");
    }
    let long = "x".repeat(129);
    for bad in ["", ".", "..", "a/b", "../x", "a\\b", "c:x", "x\0", "x\n", "x.", "x ", long.as_str()] {
        assert!(!is_plain_name(bad), "{bad:?}");
    }
}

// spec: EXT-345, EXT-360
#[test]
fn ext_345_a_file_is_read_whole_when_its_size_is_the_declared_one_and_within_the_limit() {
    let dir = TestDir::new("diagram-files-read");
    std::fs::write(dir.join("page.json"), b"0123456789").unwrap();
    assert_eq!(read_output(&dir, "page.json", 10, 10).unwrap(), b"0123456789");
    assert_eq!(read_output(&dir, "page.json", 10, 100).unwrap(), b"0123456789");
    std::fs::write(dir.join("empty.json"), b"").unwrap();
    assert_eq!(read_output(&dir, "empty.json", 0, 10).unwrap(), b"");
    // a size that is not the file's, either way
    let why = read_output(&dir, "page.json", 4, 100).unwrap_err();
    assert!(why.contains("is 10 bytes and the add-on said 4"), "{why}");
    assert!(read_output(&dir, "page.json", 11, 100).unwrap_err().contains("said 11"));
    // a size over the limit is refused before the file is looked at
    let why = read_output(&dir, "page.json", 10, 9).unwrap_err();
    assert!(why.contains("limit is 9"), "{why}");
    assert!(read_output(&dir, "page.json", u64::MAX, u64::MAX - 1).unwrap_err().contains("limit"));
    // no file
    assert!(read_output(&dir, "none.json", 0, 10).unwrap_err().contains("left no file"));
}

// spec: EXT-345
#[test]
fn ext_345_a_name_with_a_separator_or_a_dot_dot_reaches_nothing_and_another_sessions_folder_is_not_reachable() {
    let dir = TestDir::new("diagram-files-names");
    let (mine, other) = (dir.join("s1"), dir.join("s2"));
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("page.json"), b"secret").unwrap();
    std::fs::write(dir.join("up.json"), b"secret").unwrap();
    for name in ["../s2/page.json", "..", "../up.json", "/etc/hostname", "s2/page.json", "..\\s2\\page.json", "c:page.json"] {
        let why = read_output(&mine, name, 6, 100).unwrap_err();
        assert!(why.contains("not a plain name"), "{name}: {why}");
    }
    // a folder in the place of the file is no file
    std::fs::create_dir_all(mine.join("folder.json")).unwrap();
    assert!(read_output(&mine, "folder.json", 0, 10).unwrap_err().contains("not a file"));
}

// spec: EXT-345, EXT-359
#[test]
fn ext_345_a_link_is_not_followed_not_for_the_file_and_not_for_the_folder() {
    let dir = TestDir::new("diagram-files-links");
    let (out, outside) = (dir.join("out"), dir.join("outside"));
    std::fs::create_dir_all(&out).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.json"), b"secret").unwrap();
    crate::fsutil::must_link(&outside.join("secret.json"), &out.join("page.json"));
    let why = read_output(&out, "page.json", 6, 100).unwrap_err();
    assert!(why.contains("link"), "{why}");
    // the folder of the session is a link to a folder that holds a real file
    let linked = dir.join("linked");
    crate::fsutil::must_link(&outside, &linked);
    let why = read_output(&linked, "secret.json", 6, 100).unwrap_err();
    assert!(why.contains("link or not a folder"), "{why}");
    assert!(read_output(&dir.join("gone"), "x", 0, 1).unwrap_err().contains("gone"));
}

// spec: EXT-359
#[test]
fn ext_359_a_link_in_the_place_of_an_output_folder_is_removed_as_a_link_and_what_it_points_to_stays() {
    let dir = TestDir::new("diagram-files-swap");
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("precious.txt"), b"a person's file").unwrap();
    let space = Workspace::create(&dir.join("data")).unwrap();
    // the helper swaps the output folder of a session for a link to a folder of the person's: closing the session removes the link and nothing it points to
    space.put_session("s1", "diagram.boxes", b"x").unwrap();
    let out = space.session_out("s1");
    std::fs::remove_dir_all(&out).unwrap();
    crate::fsutil::must_link(&outside, &out);
    space.drop_session("s1");
    assert!(std::fs::symlink_metadata(&out).is_err(), "the link is gone");
    assert_eq!(std::fs::read(outside.join("precious.txt")).unwrap(), b"a person's file");
    // so does the end of the whole run
    space.put_session("s2", "diagram.boxes", b"x").unwrap();
    let out = space.session_out("s2");
    std::fs::remove_dir_all(&out).unwrap();
    crate::fsutil::must_link(&outside, &out);
    let base = space.dirs().base.clone();
    drop(space);
    assert!(!base.exists());
    assert_eq!(std::fs::read(outside.join("precious.txt")).unwrap(), b"a person's file");
}

// spec: EXT-345
#[cfg(unix)]
#[test]
fn ext_345_a_fifo_in_the_place_of_a_file_is_refused_at_once_and_does_not_block() {
    use std::os::unix::ffi::OsStrExt;
    let dir = TestDir::new("diagram-files-fifo");
    let path = std::ffi::CString::new(dir.join("page.json").as_os_str().as_bytes()).unwrap();
    // SAFETY: `path` is a NUL-terminated string that lives through the call.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    let why = read_output(&dir, "page.json", 0, 10).unwrap_err();
    assert!(why.contains("not a file"), "{why}");
}

// spec: EXT-345
#[cfg(unix)]
#[test]
fn ext_345_a_folder_that_is_a_link_is_not_followed_even_when_the_file_in_it_is_real() {
    let dir = TestDir::new("diagram-files-folder-link");
    let (real, linked) = (dir.join("real"), dir.join("linked"));
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("page.json"), b"secret").unwrap();
    crate::fsutil::must_link(&real, &linked);
    assert!(read_output(&linked, "page.json", 6, 100).is_err());
    assert_eq!(read_output(&real, "page.json", 6, 100).unwrap(), b"secret");
}

// spec: EXT-359
#[test]
fn ext_359_a_run_folder_is_named_with_the_process_id_is_never_adopted_and_is_private() {
    let dir = TestDir::new("diagram-files-run");
    let data = dir.join("data");
    let (a, b) = (Workspace::create(&data).unwrap(), Workspace::create(&data).unwrap());
    assert_ne!(a.dirs().base, b.dirs().base);
    let name = a.dirs().base.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with(&format!("d{}-", std::process::id())), "{name}");
    // a folder that is there is an error, whoever made it
    let taken = Workspace::create_named(&data, &name).err().expect("a run folder that exists is not adopted");
    assert_eq!(taken.kind(), std::io::ErrorKind::AlreadyExists, "{taken}");
    // private: the folders owner-only, the copy owner-only
    let (input, _) = a.put_session("s1", "diagram.boxes", b"x").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&a.dirs().base), mode(&a.dirs().input()), mode(&a.dirs().output()), mode(&input.join("diagram.boxes"))), (0o700, 0o700, 0o700, 0o600));
    }
    assert!(input.join("diagram.boxes").exists());
}

// spec: EXT-359
#[test]
fn ext_359_a_sweep_removes_the_run_folders_of_processes_that_ended_and_only_those() {
    let dir = TestDir::new("diagram-files-sweep");
    let data = dir.join("data");
    let runs = data.join("shale").join("diagrams");
    let live = Workspace::create(&data).unwrap();
    live.put_session("s1", "diagram.boxes", b"live copy").unwrap();
    // a run of a process that ended: copies and a lock nobody holds
    let stale = runs.join("d1-1-1");
    std::fs::create_dir_all(stale.join("in").join("s1")).unwrap();
    std::fs::write(stale.join("in").join("s1").join("diagram.boxes"), b"stale copy").unwrap();
    std::fs::write(stale.join("lock"), b"").unwrap();
    // a folder with no lock file holds no copy and is left, a plain file is left, and a link is never followed or removed
    let no_lock = runs.join("d2-2-2");
    std::fs::create_dir_all(&no_lock).unwrap();
    std::fs::write(runs.join("a-file"), b"x").unwrap();
    let outside = dir.join("outside");
    std::fs::create_dir_all(outside.join("in")).unwrap();
    std::fs::write(outside.join("lock"), b"").unwrap();
    std::fs::write(outside.join("in").join("keep.txt"), b"keep").unwrap();
    crate::fsutil::must_link(&outside, &runs.join("link"));
    sweep(&data);
    assert!(!stale.exists(), "the run of the ended process is removed");
    assert_eq!(std::fs::read(live.session_in("s1").join("diagram.boxes")).unwrap(), b"live copy", "the run of a living Shale stays");
    assert!(no_lock.exists() && runs.join("a-file").exists());
    assert_eq!(std::fs::read(outside.join("in").join("keep.txt")).unwrap(), b"keep");
    assert!(std::fs::symlink_metadata(runs.join("link")).is_ok());
}
