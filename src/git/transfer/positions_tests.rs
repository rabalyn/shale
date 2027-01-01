use super::*;

const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";

fn refs(list: &[(&str, &str)]) -> Refs {
    list.iter().map(|(n, i)| (n.to_string(), i.to_string())).collect()
}

/// A transfer repository with this `packed-refs`.
fn left(tag: &str, packed: &str) -> test_dir::TestDir {
    let dir = test_dir::TestDir::new(tag);
    std::fs::create_dir_all(dir.join("refs").join("remotes").join("origin")).unwrap();
    std::fs::write(dir.join("packed-refs"), packed).unwrap();
    dir
}

// spec: SEC-121
#[test]
fn sec_121_a_name_that_git_does_not_allow_is_none() {
    for good in ["refs/remotes/origin/main", "refs/remotes/origin/a-b.c/d@e", "refs/tags/v1.0", "refs/remotes/origin/grün"] {
        assert!(is_name(good), "{good}");
    }
    let injected = format!("refs/remotes/o/q {A}\ndelete refs/heads/victim {A}\ncreate refs/remotes/o/z");
    let mut bad: Vec<String> = [" ", "~", "^", ":", "?", "*", "[", "\\", "\n", "\0", "\x7f", "\t", "..", "@{", "//", "/."].iter().map(|c| format!("refs/remotes/origin/a{c}b")).collect();
    bad.extend(["refs/remotes/origin/a.lock", "refs/remotes/a.lock/b", "refs/remotes/origin/a.", "refs/remotes/origin/", "heads/main", "refs/remotes/.a"].map(String::from));
    bad.push(injected);
    for bad in bad {
        assert!(!is_name(&bad), "{bad:?}");
    }
}

// spec: SEC-121
#[test]
fn sec_121_one_name_that_git_does_not_allow_refuses_all_positions() {
    let good = left("positions-good", &format!("# pack-refs with: peeled fully-peeled sorted\n{A} refs/remotes/origin/main\n{B} refs/tags/v1\n^{A}\n"));
    std::fs::write(good.join("refs/remotes/origin/new"), format!("{B}\n")).unwrap();
    std::fs::write(good.join("refs/remotes/origin/HEAD"), "ref: refs/remotes/origin/main\n").unwrap();
    assert_eq!(read(&good).unwrap(), refs(&[("refs/remotes/origin/main", A), ("refs/remotes/origin/new", B), ("refs/tags/v1", B)]));
    let bad = left("positions-bad", &format!("{A} refs/remotes/origin/main\n{A} refs/remotes/origin/a b\n"));
    assert!(read(&bad).unwrap_err().contains("does not allow"));
    let locked = left("positions-lock", &format!("{A} refs/remotes/origin/main\n"));
    std::fs::write(locked.join("refs/remotes/origin/new.lock"), format!("{B}\n")).unwrap();
    assert!(read(&locked).unwrap_err().contains("does not allow"));
}

// spec: SEC-121
#[test]
fn sec_121_the_commands_of_a_move_are_separated_by_what_no_name_can_hold() {
    let change = |name: &str, old: Option<&str>, new: Option<&str>| Change { name: name.into(), old: old.map(Into::into), new: new.map(Into::into) };
    // even a name with a line break stays one field
    let odd = format!("refs/remotes/o/q {A}\ndelete refs/heads/victim");
    let [gone, set] = commands(&[change("refs/remotes/o/a", Some(A), Some(B)), change("refs/remotes/o/b", Some(A), None), change(&odd, None, Some(B))]);
    assert_eq!(gone, format!("option no-deref\0delete refs/remotes/o/b\0{A}\0"));
    assert_eq!(set, format!("option no-deref\0update refs/remotes/o/a\0{B}\0{A}\0option no-deref\0create {odd}\0{B}\0"));
}

// spec: SEC-121
#[test]
fn sec_121_only_the_tracking_positions_of_the_remote_move() {
    let spec = |values: &[&str]| Tracking::of(&values.iter().map(|v| ("remote.origin.fetch".to_string(), v.to_string())).collect::<Vec<_>>());
    let usual = spec(&["+refs/heads/*:refs/remotes/origin/*"]);
    assert!(usual.takes("refs/remotes/origin/a/b"));
    for no in ["refs/remotes/other/a", "refs/tags/v1", "refs/heads/main", "refs/remotes/origin"] {
        assert!(!usual.takes(no) && !spec(&[]).takes(no), "{no}");
    }
    assert!(spec(&[]).takes("refs/remotes/origin/a"), "without a refspec the usual one");
    let more = spec(&["+refs/heads/main:refs/remotes/origin/main", "^refs/heads/x", "refs/tags/*:refs/tags/*", "+refs/heads/*:refs/heads/*"]);
    assert!(more.takes("refs/tags/v1") && more.takes("refs/remotes/origin/main"));
    assert!(!more.takes("refs/remotes/origin/b") && !more.takes("refs/heads/main"), "never a branch of the vault");
    // a push moves the one position that stands for its branch
    assert!(usual.records("refs/heads/main", "refs/remotes/origin/main"));
    assert!(!usual.records("refs/heads/main", "refs/remotes/origin/b") && !usual.records("", "refs/remotes/origin/main"));
    // the same list holds for what is gone
    let before = refs(&[("refs/heads/main", A), ("refs/remotes/origin/a", A), ("refs/remotes/origin/b", A), ("refs/remotes/other/a", A), ("refs/tags/t", A)]);
    let after = refs(&[("refs/heads/main", B), ("refs/remotes/origin/a", B), ("refs/tags/u", B)]);
    let names: Vec<_> = changes(&before, &after, |n| usual.takes(n)).into_iter().map(|c| (c.name, c.new.is_some())).collect();
    assert_eq!(names, [("refs/remotes/origin/a".to_string(), true), ("refs/remotes/origin/b".to_string(), false)]);
}

// spec: SEC-121
#[cfg(unix)]
#[test]
fn sec_121_a_link_or_a_pipe_in_the_place_of_a_position_is_refused() {
    let dir = left("positions-link", &format!("{A} refs/remotes/origin/main\n"));
    let place = dir.join("refs/remotes/origin/new");
    std::fs::write(dir.join("elsewhere"), format!("{B}\n")).unwrap();
    std::os::unix::fs::symlink(dir.join("elsewhere"), &place).unwrap();
    assert!(read(&dir).is_err());
    std::fs::remove_file(&place).unwrap();
    let path = std::ffi::CString::new(place.to_str().unwrap()).unwrap();
    // SAFETY: a NUL-terminated path that lives through the call
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    assert!(read(&dir).is_err(), "and it does not wait for a writer");
}

// spec: SYNC-251
#[test]
fn sync_251_a_fault_names_three_branches_and_counts_the_rest() {
    let change = |name: &str, new: Option<&str>| Change { name: name.into(), old: None, new: new.map(str::to_string) };
    let mut moved = vec![change("refs/remotes/origin/gone", None), change("refs/remotes/origin/a", Some("1a"))];
    assert_eq!(offered(&moved), "origin/a at 1a", "one that goes needs nothing from the server");
    moved.extend(["b", "c", "d", "e"].map(|n| change(&format!("refs/remotes/origin/{n}"), Some("2b"))));
    assert_eq!(offered(&moved), "origin/a at 1a, origin/b at 2b, origin/c at 2b and 2 more");
}
