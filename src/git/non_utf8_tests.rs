//! Files whose names are not valid UTF-8 (possible on Linux) in "Stop tracking" and in the Git LFS download (#1484, SYNC-144): a name goes into git as the bytes it has, never as the
//! text with U+FFFD, which is the name of another file (or of none). Real git, real git-lfs where it is needed; Linux only (APFS and Windows refuse such names).
//! Every test names in `// the break:` the line that brings the old behaviour back.

use super::tests::{media, Env};
use super::*;
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::ffi::OsStrExt;

/// The path of the bytes `name`.
fn bad(name: &[u8]) -> PathBuf {
    names::path_of(name).unwrap()
}

fn put(vault: &Path, name: &[u8], bytes: &[u8]) {
    let p = vault.join(bad(name));
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

fn is_pointer(vault: &Path, name: &[u8]) -> bool {
    lfs::parse_pointer(&fs::read(vault.join(bad(name))).unwrap()).is_some()
}

/// The names git tracks, as bytes, in git's order.
fn tracked_names(env: &Env, vault: &Path) -> Vec<Vec<u8>> {
    let o = env.git.ok(vault, args!["ls-files", "-z"]).unwrap();
    o.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(<[u8]>::to_vec).collect()
}

const ODD: &[u8] = b"A/caf\xe9.md";
/// The name that `ODD` shows as: a file that is really called so is another file.
const ALIKE: &str = "A/caf\u{FFFD}.md";

/// A repository that tracks `A/caf\xe9.md`, its look-alike `A/caf\u{FFFD}.md` and `A/keep.md`; a rule of the `.gitignore` ignores exactly the first, so it is the only file that is tracked and ignored.
fn tracked_odd(tag: &str) -> (Env, PathBuf, PathBuf) {
    let env = Env::new(tag);
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    put(&v, ODD, b"odd\n");
    put(&v, ALIKE.as_bytes(), b"alike\n");
    put(&v, b"A/keep.md", b"keep\n");
    env.git(&v, &["add", "-A"]);
    fs::write(v.join(".gitignore"), b"/A/caf\xe9.md\n").unwrap();
    (env, v, bad(ODD))
}

// spec: SYNC-144, SYNC-093
#[test]
fn sync_144_stop_tracking_takes_exactly_the_listed_file_also_one_with_such_a_name_and_never_its_look_alike() {
    let (env, v, odd) = tracked_odd("nu-untrack");
    // the break: in `tracked_but_ignored` read the listing as lossy text again (`names::paths` replaced by `String::from_utf8_lossy`): the list holds `A/caf\u{FFFD}.md`
    let listed = ignore::tracked_but_ignored(&env.git, &v).unwrap();
    assert_eq!(listed, std::slice::from_ref(&odd), "git lists the file under its bytes");
    // the break: in `stop_tracking` build the specs from the lossy text again (`names::literal(f)` replaced by `:(literal)` and `names::show(f)`): `A/caf\u{FFFD}.md`, a file that is not in the list, loses
    // its tracking, and the listed one keeps it
    assert_eq!(ignore::stop_tracking(&env.git, &v, &listed).unwrap(), 1);
    assert_eq!(tracked_names(&env, &v), [ALIKE.as_bytes().to_vec(), b"A/keep.md".to_vec()], "only the listed file is not tracked any more");
    assert_eq!(fs::read(v.join(&odd)).unwrap(), b"odd\n", "the file stays in the vault");
    assert!(ignore::tracked_but_ignored(&env.git, &v).unwrap().is_empty());
}

// spec: SYNC-144, SYNC-093
#[test]
fn sync_144_stop_tracking_that_git_did_not_do_is_an_error_that_says_how_many_stayed_and_the_first_name() {
    let (env, v, odd) = tracked_odd("nu-untrack-honest");
    // a git that does nothing for `rm --cached` and says nothing
    let script = env.folder("scripts").join("no-rm");
    crate::test_exec::write_script(&script, "#!/bin/sh\ncase \" $* \" in\n  *\" rm --cached \"*) exit 0;;\nesac\nexec git \"$@\"\n");
    let ghost = Git { program: script, env: env.git.env.clone() };
    // the break: in `stop_tracking` take the look-up with `ls-files` out and answer `Ok(files.len())`: the button says that it stopped tracking files that git still tracks
    let e = ignore::stop_tracking(&ghost, &v, &[odd.clone(), bad(b"A/keep.md")]).unwrap_err();
    assert!(e.contains("still tracks 2 of the 2 file(s)") && e.contains("“A/caf\u{FFFD}.md”") && e.contains("0 of them are not tracked any more"), "{e}");
    assert!(e.contains("stay in this vault"), "{e}");
    assert_eq!(tracked_names(&env, &v).len(), 3, "git tracks all of them still");
    assert!(v.join(&odd).exists() && v.join("A/keep.md").exists());
    // the files that did stop are counted: the first goes, the other stays
    assert_eq!(ignore::stop_tracking(&env.git, &v, &[odd]).unwrap(), 1);
}

// spec: SYNC-144, SYNC-020
#[test]
fn sync_144_the_include_pattern_of_a_file_is_made_of_its_bytes_and_a_glob_character_becomes_a_question_mark() {
    // the break: in `lfs::include_pattern` build the pattern from `to_string_lossy` text again: the byte that is not UTF-8 becomes the three bytes of U+FFFD, which meets a file that is really called so
    let p = lfs::include_pattern(&bad(b"d\xff/caf\xe9 [1].bin")).unwrap();
    assert_eq!(p.as_bytes(), b"d\xff/caf\xe9 ?1?.bin");
    let alike = lfs::include_pattern(Path::new("caf\u{FFFD}.bin")).unwrap();
    assert_eq!(alike.as_bytes(), "caf\u{FFFD}.bin".as_bytes());
    assert_ne!(lfs::include_pattern(&bad(b"caf\xe9.bin")).unwrap(), alike, "two files, two patterns");
    assert!(lfs::include_pattern(&bad(b"../caf\xe9.bin")).is_err(), "the path still has to stay in the vault");
}

// spec: SYNC-144, DATA-019
#[test]
fn sync_144_the_pull_of_everything_names_the_files_by_their_bytes_and_counts_the_bytes_of_the_names() {
    let dir = test_dir::TestDir::new("nu-lfs-pull-all");
    crate::fsutil::write_atomic(&dir.join(bad(b"caf\xe9.mp3")), lfs::test_pointer(10).as_bytes()).unwrap();
    // the file that is really called `caf\u{FFFD}.mp3` was typed into: it is no pointer any more
    crate::fsutil::write_atomic(&dir.join("caf\u{FFFD}.mp3"), b"typed by the person").unwrap();
    // the break: in `pointer_patterns` read the listing as lossy text again (`String::from_utf8_lossy(listed).lines()`): both lines are `caf\u{FFFD}.mp3`, which is the typed file: the pointer is never
    // brought, or the typed file is asked for
    let listed = b"caf\xe9.mp3\ncaf\xef\xbf\xbd.mp3\n\n";
    assert_eq!(lfs::pointer_patterns(&dir, listed), [names::os_string(b"caf\xe9.mp3".to_vec())]);
    // the runs are cut by the bytes of the names (the line of a name with U+FFFD is longer than the name that it shows)
    // the break: in `chunked` measure `item.to_string_lossy().len()`: the first two items are 6 bytes each
    let items = [names::os_string(b"aaa\xe9".to_vec()), names::os_string(b"bbb\xe9".to_vec()), names::os_string(b"c".to_vec())];
    assert_eq!(lfs::chunked(&items, 8), [&items[0..2], &items[2..3]]);
}

// spec: SYNC-144, SYNC-020
#[test]
fn sync_144_a_download_of_such_a_file_fetches_exactly_it_and_leaves_the_look_alike_a_pointer() {
    let Some(env) = Env::lfs("nu-lfs-download") else { return };
    let remote = env.bare();
    let a = env.vault("a", &remote);
    put(&a, b"caf\xe9.mp3", &media(11));
    put(&a, "caf\u{FFFD}.mp3".as_bytes(), &media(12));
    assert!(env.sync(&a).pushed);
    let b = env.vault("b", &remote);
    env.sync(&b);
    assert!(is_pointer(&b, b"caf\xe9.mp3") && is_pointer(&b, "caf\u{FFFD}.mp3".as_bytes()), "the other computer has pointers");
    // the break: in `lfs::include_pattern` build the pattern from `to_string_lossy` text again: the fetch and the checkout meet the look-alike, the call succeeds, and the file asked for stays a pointer
    lfs::download(&env.git, &b, &bad(b"caf\xe9.mp3"), &TreeLock::default()).unwrap();
    assert_eq!(fs::read(b.join(bad(b"caf\xe9.mp3"))).unwrap(), media(11), "the file asked for is the real one");
    assert!(is_pointer(&b, "caf\u{FFFD}.mp3".as_bytes()), "only that file");
    // the whole repository brings the other one too
    lfs::pull_all(&env.git, &b, &TreeLock::default()).unwrap();
    assert_eq!(fs::read(b.join("caf\u{FFFD}.mp3")).unwrap(), media(12));
}

// spec: SYNC-144, SYNC-100
#[test]
fn sync_144_a_plain_picture_is_not_taken_for_stored_because_another_file_is_shown_with_the_same_name() {
    let Some(env) = Env::lfs("nu-lfs-plain") else { return };
    let v = env.folder("v");
    env.git(&v, &["init", "--quiet"]);
    put(&v, b"p\xe9.png", &media(1));
    put(&v, "p\u{FFFD}.png".as_bytes(), &media(2));
    env.git(&v, &["add", "-A"]);
    let commit = |why: &str| env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@x", "commit", "-q", "-m", why]);
    commit("plain pictures");
    lfs::setup(&env.git, &v, &env.opts("t"), &TreeLock::default()).unwrap();
    // one of the two goes into LFS, the other stays plain
    let spec = names::literal(&bad(b"p\xe9.png"));
    env.git.ok(&v, &[OsStr::new("add"), OsStr::new("--renormalize"), OsStr::new("--"), spec.as_os_str()]).unwrap();
    commit("one of them to LFS");
    // the break: in `plain_documents_in` compare `names::show(f)` with the lines of `lfs ls-files` as lossy text again: the plain `p\u{FFFD}.png` has the shown name of the stored one and is taken for stored
    let found = lfs::plain_documents(&env.git, &v).unwrap();
    assert_eq!(found.paths, [PathBuf::from("p\u{FFFD}.png")]);
    assert_eq!(found.files, ["p\u{FFFD}.png"]);
    assert_eq!(found.bytes, media(2).len() as u64);
}

// spec: SYNC-148, SYNC-091
#[test]
fn sync_148_the_preview_tells_names_that_differ_in_an_invalid_byte_apart_and_counts_the_tracked_one() {
    let env = Env::new("nu-preview");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    // `caf\xe9.md` and `caf\xe8.md` have one text (`caf\u{FFFD}.md`) as lossy text; the third is really called so; the fourth has a literal backslash and `xE9` in its name
    let names: [&[u8]; 5] = [b"A/caf\xe9.md", b"A/caf\xe8.md", "A/caf\u{FFFD}.md".as_bytes(), b"A/caf\\xE9.md", b"A/keep.txt"];
    for (i, name) in names.iter().enumerate() {
        put(&v, name, i.to_string().as_bytes());
    }
    // the work is on the files themselves
    // the break: in `list_files` push `rel_to_string(&rel)` text again (a `String`): the two names become one, `caf\u{FFFD}.md`
    let (files, cut) = ignore::list_files(&v, 100);
    assert!(!cut);
    let mut want: Vec<PathBuf> = names.iter().map(|n| bad(n)).collect();
    want.sort();
    let mut got = files.clone();
    got.sort();
    assert_eq!(got, want);
    // git tracks one of them only
    env.git.ok(&v, args!["add", "--", names::literal(&bad(b"A/caf\xe9.md"))]).unwrap();
    // the break: in `ignored_by` / `check_ignore` return `String::from_utf8_lossy` text again (a `BTreeSet<String>`): total is 3 and the two names are one line
    let p = ignore::preview(&env.git, &v, "*.md").unwrap();
    assert_eq!(p.total, 4, "four files are ignored by the rule, none was taken for another");
    assert_eq!(p.tracked, 1, "of the four, one is tracked");
    // the lines, in the order of the bytes (`\\` 0x5c, then 0xe8, 0xe9, and U+FFFD, which starts with 0xef): an invalid byte is `\xE9`, a literal backslash is `\\`, and no two lines are alike
    assert_eq!(p.matched, vec!["A/caf\\\\xE9.md".to_string(), "A/caf\\xE8.md".to_string(), "A/caf\\xE9.md".to_string(), "A/caf\u{FFFD}.md".to_string()]);
    let different: BTreeSet<&String> = p.matched.iter().collect();
    assert_eq!(different.len(), 4);
}

// spec: SYNC-148, SYNC-091
#[test]
fn sync_148_a_file_name_that_looks_like_pathspec_magic_is_looked_at_and_the_preview_does_not_stop() {
    let env = Env::new("nu-preview-magic");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    put(&v, b":(top)n.md", b"1");
    put(&v, b":(x)b.md", b"2");
    put(&v, b"plain.md", b"3");
    // the break: in `ignored_by` / `check_ignore` send the names without `./` in front: git ends the call with "Invalid pathspec magic" and the preview is an error
    let p = ignore::preview(&env.git, &v, "*.md").unwrap();
    assert_eq!(p.total, 3);
    assert_eq!(p.matched, vec![":(top)n.md".to_string(), ":(x)b.md".to_string(), "plain.md".to_string()]);
    let p = ignore::preview(&env.git, &v, "/:(x)b.md").unwrap();
    assert_eq!(p.matched, vec![":(x)b.md".to_string()]);
}
