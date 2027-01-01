//! Which files of a start become copies, and how the arguments name them (the real run is in `tests/windows_confinement.rs`).

use super::*;

fn grant(path: &Path, write: bool, tree: bool) -> Grant {
    Grant { path: resolve(path).unwrap(), write, tree }
}

// spec: SEC-120
#[test]
fn sec_120_only_a_small_file_that_is_read_and_named_becomes_a_copy() {
    let dir = test_dir::TestDir::new("run-copies");
    let file = |name: &str| {
        let path = dir.join(name);
        std::fs::write(&path, name).unwrap();
        path
    };
    let (note, filter, ca, own, written, program, big) = (file("a note.docx"), file("f.lua"), file("ca.pem"), file("config"), file("out.txt"), file("tool.exe"), file("film.mp4"));
    std::fs::File::options().write(true).open(&big).unwrap().set_len(MAX_BYTES + 1).unwrap();
    let grants =
        [grant(&note, false, false), grant(&filter, false, false), grant(&ca, false, false), grant(&own, false, false), grant(&written, true, false), grant(&program, false, false), grant(&big, false, false), grant(&dir, false, true)];
    let mut option = OsString::from("--lua-filter=");
    option.push(&filter);
    let args: Vec<OsString> = [note.as_os_str(), option.as_os_str(), written.as_os_str(), program.as_os_str(), big.as_os_str(), OsStr::new("--to=gfm"), note.as_os_str()].map(OsStr::to_os_string).to_vec();
    let env = [("CA", ca.as_os_str()), ("OTHER", OsStr::new("a=b"))].map(|(n, v)| (OsString::from(n), v.to_os_string()));
    let to = dir.join("run");
    let got = plan(&grants, &args, env.into_iter(), &to);
    let copy = |n: &str, name: &str| to.join(n).join(name);
    let mut told = OsString::from("--lua-filter=");
    told.push(copy("1", "f.lua"));
    let want = [copy("0", "a note.docx").into_os_string(), told, args[2].clone(), args[3].clone(), args[4].clone(), args[5].clone(), copy("0", "a note.docx").into_os_string()];
    assert_eq!(got.args, want, "each named file once, also when it is named twice");
    assert_eq!(got.env, [(OsString::from("CA"), copy("2", "ca.pem").into_os_string())]);
    let left: Vec<&Grant> = got.grants.iter().collect();
    let kept = Grant { path: to.clone(), write: false, tree: true };
    assert_eq!(left, [&grants[3], &grants[4], &grants[5], &grants[6], &grants[7], &kept], "what is not copied keeps its permission");
    make(&got, &to).unwrap();
    assert_eq!(std::fs::read(copy("0", "a note.docx")).unwrap(), b"a note.docx");
    assert!(make(&got, &to).is_err(), "a folder that is there already is not adopted");
    // nothing named: the start is as it was and there is no folder
    let none = plan(&grants, &[OsString::from("--version")], std::iter::empty(), &dir.join("none"));
    assert_eq!((none.grants, none.copies.len()), (grants.to_vec(), 0));
}

// spec: SEC-120
#[test]
fn sec_120_a_file_that_the_run_may_write_in_any_way_is_never_a_copy() {
    let dir = test_dir::TestDir::new("run-copies-write");
    let (folder, file) = (dir.join("work"), dir.join("work").join("note.txt"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(&file, "text").unwrap();
    let (args, to) = ([file.clone().into_os_string()], dir.join("run"));
    let copies = |grants: &[Grant]| plan(grants, &args, std::iter::empty(), &to).copies.len();
    let read = grant(&file, false, false);
    assert_eq!(copies(std::slice::from_ref(&read)), 1, "the control: only read, it is a copy");
    assert_eq!(copies(&[read.clone(), grant(&folder, false, true)]), 1, "also when its folder is read");
    assert_eq!(copies(&[grant(&file, true, false)]), 0, "written");
    assert_eq!(copies(&[read.clone(), grant(&file, true, false)]), 0, "read and written, in two permissions");
    assert_eq!(copies(&[read, grant(&folder, true, true)]), 0, "in a folder that is written");
}

// spec: SEC-120
#[test]
fn sec_120_a_copy_that_does_not_fit_is_an_error_that_says_the_disk_is_full() {
    let full = copy_failed(&std::io::Error::from(std::io::ErrorKind::StorageFull));
    assert!(full.contains("the disk is full"), "{full}");
    let dir = test_dir::TestDir::new("run-copies-fail");
    let gone = Plan { copies: vec![(dir.join("gone.txt"), dir.join("run").join("0").join("gone.txt"))], ..Plan::default() };
    assert!(make(&gone, &dir.join("run")).is_err(), "a file that cannot be copied fails the start");
}
