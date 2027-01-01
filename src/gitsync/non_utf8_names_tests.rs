//! Files whose names are not valid UTF-8 (possible on Linux) go through the sync under exactly their bytes (SYNC-140, #1475): the deletion of one is the person's, a conflict keeps
//! both texts, and a text typed into one is kept before anything is undone. Real git, a local bare remote, two devices; Linux only (APFS and Windows refuse such names).
//! Every test names in `// the break:` the line that brings the old behaviour back.

use super::conflict_file_tests::copies_of;
use super::interrupted;
use super::{connect, sync};
use crate::git::tests::{read, write, Env, STAMP};
use crate::git::{guard, names};
use crate::git::{Git, TreeLock};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

/// The path of the bytes `name`.
fn bad(name: &[u8]) -> PathBuf {
    names::path_of(name).unwrap()
}

fn put(vault: &Path, name: &[u8], text: &str) {
    let p = vault.join(bad(name));
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn get(vault: &Path, name: &[u8]) -> String {
    fs::read_to_string(vault.join(bad(name))).unwrap()
}

/// The names of the remote's branch, as bytes.
fn on_remote(env: &Env, remote: &Path) -> Vec<Vec<u8>> {
    let o = env.git.ok(remote, &[OsStr::new("ls-tree"), OsStr::new("-r"), OsStr::new("--name-only"), OsStr::new("-z"), OsStr::new("main")]).unwrap();
    o.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(<[u8]>::to_vec).collect()
}

/// Every file below `dir` (not `.git`) that holds exactly `text`.
fn holding(dir: &Path, text: &str) -> Vec<PathBuf> {
    let mut found = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            if e.file_name() == ".git" {
                continue;
            }
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                stack.push(p);
            } else if fs::read(&p).unwrap() == text.as_bytes() {
                found.push(p);
            }
        }
    }
    found
}

/// The files of `dir` whose names hold "(conflict".
fn copies_in(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().contains("(conflict")).collect()
}

fn add_and_commit(env: &Env, dir: &Path, why: &str) {
    env.git(dir, &["add", "-A"]);
    env.git(dir, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", why]);
}

/// a and b share the files `files` (each with "one\ntwo\nthree\n") and `Note.md`; returns the environment, the remote, a and b, all synced.
fn shared(tag: &str, files: &[&[u8]]) -> (Env, PathBuf, PathBuf, PathBuf) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    for f in files {
        put(&a, f, "one\ntwo\nthree\n");
    }
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    for f in files {
        assert_eq!(get(&b, f), "one\ntwo\nthree\n", "the file came to the other device under its bytes");
    }
    (env, remote, a, b)
}

const CAFE: &[u8] = b"caf\xe9.md";

// spec: SYNC-140, SYNC-120
#[test]
fn sync_140_a_person_deleting_such_a_file_while_the_remote_changed_another_does_not_stop_the_sync() {
    let (env, remote, a, b) = shared("nu-delete", &[CAFE]);
    write(&a, "Note.md", "one\nby a\n");
    env.sync(&a);
    fs::remove_file(b.join(bad(CAFE))).unwrap();
    // the break: in `foreign::foreign_deletions` read `gone` and `known` as `String::from_utf8_lossy` text again (a deletion of such a file is then one of a file never here, and every merge is refused)
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    assert!(!on_remote(&env, &remote).contains(&CAFE.to_vec()), "the deletion arrived on the remote");
    assert_eq!(read(&b, "Note.md"), "one\nby a\n");
    env.sync(&a);
    assert!(!a.join(bad(CAFE)).exists(), "and on the other device");
}

// spec: SYNC-140, SYNC-008
#[test]
fn sync_140_such_a_file_changed_on_both_sides_keeps_the_remotes_text_and_ours_in_a_copy() {
    let (env, remote, a, b) = shared("nu-conflict", &[CAFE]);
    put(&a, CAFE, "one\ntwo by a\nthree\n");
    env.sync(&a);
    put(&b, CAFE, "one\ntwo by b\nthree\n");
    // the break: in `cycle::settle_all` read the entries of `ls-files --unmerged` as lossy text again (`names::ls_entry` replaced by `String::from_utf8_lossy`): `git add` of a name that exists nowhere fails
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    assert_eq!(get(&b, CAFE), "one\ntwo by a\nthree\n", "the remote's text stands at the path");
    let copies = copies_in(&b);
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(fs::read_to_string(&copies[0]).unwrap(), "one\ntwo by b\nthree\n", "ours is in a copy next to it");
    assert_eq!(r.conflicts.len(), 1);
    assert!(on_remote(&env, &remote).contains(&CAFE.to_vec()));
    assert_eq!(on_remote(&env, &remote).len(), 3, "Note.md, the file and the copy");
}

/// a and b share `CAFE`; a changed it and pushed (so did `Note.md`: the merge is the sync's); b has a commit of its own (`Mine.md`) and has fetched. With `conflict`, b changed `CAFE` too.
fn diverge_bad(tag: &str, conflict: bool) -> (Env, PathBuf, PathBuf, String, String) {
    let (env, remote, a, b) = shared(tag, &[CAFE]);
    put(&a, CAFE, "one\ntwo by a\nthree\n");
    env.sync(&a);
    if conflict {
        put(&b, CAFE, "one\ntwo by b\nthree\n");
    } else {
        write(&b, "Mine.md", "mine\n");
    }
    add_and_commit(&env, &b, "b's change");
    env.git(&b, &["fetch", "-q", "origin"]);
    let (ours, theirs) = (env.git(&b, &["rev-parse", "HEAD"]), env.git(&b, &["rev-parse", "refs/remotes/origin/main"]));
    (env, remote, b, ours, theirs)
}

// spec: SYNC-140, SYNC-124, DATA-003
#[test]
fn sync_140_text_typed_into_such_a_file_during_a_cut_off_merge_is_kept_before_the_undo() {
    let (env, remote, b, ours, theirs) = diverge_bad("nu-cut-off", true);
    interrupted::begin(&env.git, &b, &ours, &theirs, &[], &[]).unwrap();
    let m = env.git.run(&b, &[OsStr::new("-c"), OsStr::new("user.name=t"), OsStr::new("-c"), OsStr::new("user.email=t@example.org"), OsStr::new("merge"), OsStr::new("--no-ff"), OsStr::new("--no-commit"), OsStr::new(&theirs)]).unwrap();
    assert!(!m.ok && b.join(".git").join("MERGE_HEAD").exists(), "the merge stops with a conflict: {}", m.stderr);
    assert!(get(&b, CAFE).contains("<<<<<<<"), "the file shows markers");
    // the person types into the file while the merge is going
    put(&b, CAFE, "typed by the person\n");
    // the break: in `incoming::save_edits` read the names of the three `diff` listings as lossy text again (`names::paths` replaced by `String::from_utf8_lossy`): the file is looked for at a name that exists nowhere,
    // nothing is kept, and the `reset --hard` of `interrupted::recover` replaces the typed text
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    let kept = holding(&b, "typed by the person\n");
    assert_eq!(kept.len(), 1, "the typed bytes are found in a copy: {kept:?}");
    assert_ne!(kept[0], b.join(bad(CAFE)), "and not at the path, which holds the merged text");
    assert!(!b.join(".git").join("MERGE_HEAD").exists() && !b.join(".git").join("shale-merge.json").exists());
    assert_eq!(on_remote(&env, &remote).len(), 4, "Note.md, the file, the copy of the typed text and the copy of b's side of the conflict");
}

/// A git that says that every merge deleted a file of the others that this history never had, and that, right before `git merge --abort`, types into the file `caf\xe9.md`.
const GHOST_AND_TYPE: &str = r#"#!/bin/sh
case " $* " in
  *" --diff-filter=D "*) printf 'Ghost.md\0'; exit 0;;
  *" merge --abort "*)
    dir=''
    prev=''
    for a in "$@"; do
      [ "$prev" = '-C' ] && dir="$a"
      prev="$a"
    done
    printf 'typed after the merge\n' >> "$dir/caf$(printf '\351').md"
    exec git "$@";;
esac
exec git "$@"
"#;

// spec: SYNC-140, SYNC-120, SYNC-124, DATA-003
#[test]
fn sync_140_a_refused_merge_keeps_the_text_typed_into_such_a_file() {
    let (env, remote, b, ours, _theirs) = diverge_bad("nu-refused", false);
    let remote_before = env.git(&remote, &["rev-parse", "main"]);
    let script = env.folder("scripts").join("ghost-and-type");
    crate::test_exec::write_script(&script, GHOST_AND_TYPE);
    let ghost = Git { program: script, env: env.git.env.clone() };
    let e = sync(&ghost, &b, &env.opts("test"), &TreeLock::default()).unwrap_err();
    assert!(e.contains("Ghost.md") && e.contains("could NOT be undone"), "{e}");
    assert!(b.join(".git").join("MERGE_HEAD").exists(), "the merge stays, for the next sync");
    assert!(get(&b, CAFE).ends_with("typed after the merge\n"), "the edit is in its file");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), remote_before, "nothing was pushed");
    // the break: in `incoming::save_edits` look the file up under its lossy name (`names::paths` replaced by `String::from_utf8_lossy`): nothing is kept and the `reset --hard` of the next sync replaces the text
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    assert_eq!(env.git(&b, &["merge-base", "--is-ancestor", &ours, "HEAD"]), "");
    let kept: Vec<String> = fs::read_dir(&b).unwrap().flatten().filter(|e| e.path().is_file()).filter_map(|e| fs::read_to_string(e.path()).ok()).filter(|t| t.contains("typed after the merge")).collect();
    assert_eq!(kept.len(), 1, "the typed text is in a copy: {kept:?}");
    assert_eq!(get(&b, CAFE), "one\ntwo by a\nthree\n", "the path has the merged text");
}

// spec: SYNC-140
#[test]
fn sync_140_a_new_such_file_goes_to_the_other_device_under_exactly_its_bytes() {
    let env = Env::new("nu-new");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    put(&a, b"dir\xff/caf\xe9.md", "deep\n");
    put(&a, CAFE, "flat\n");
    env.sync(&a);
    assert!(on_remote(&env, &remote).contains(&b"dir\xff/caf\xe9.md".to_vec()), "{:?}", on_remote(&env, &remote));
    let b = env.vault("b", &remote);
    // the break: in `cycle::integrate` read the changed names as lossy text again (`names::paths` replaced by `String::from_utf8_lossy`): the report names files that exist nowhere
    let r = env.sync(&b);
    assert_eq!(get(&b, b"dir\xff/caf\xe9.md"), "deep\n");
    assert_eq!(get(&b, CAFE), "flat\n");
    assert!(r.changed.contains(&bad(CAFE)) && r.changed.contains(&bad(b"dir\xff/caf\xe9.md")), "{:?}", r.changed);
}

// spec: SYNC-140
#[test]
fn sync_140_a_name_with_a_line_break_also_at_the_start_makes_the_same_round_trip() {
    let names: [&[u8]; 3] = [b"\nlead.md", b"mid\nline.md", b"caf\xe9\n.md"];
    let (env, remote, a, b) = shared("nu-newline", &names);
    let listed = on_remote(&env, &remote);
    for n in names {
        assert!(listed.contains(&n.to_vec()), "{n:?} is on the remote as it is");
    }
    // the person deletes all of them while the remote changed another file: the deletions are theirs and arrive
    for n in names {
        fs::remove_file(b.join(bad(n))).unwrap();
    }
    write(&a, "Note.md", "one\nby a\n");
    env.sync(&a);
    // the break: in `names::paths` strip a leading line break of a name (`s.strip_prefix(b"\n")`, what `trim_start_matches('\n')` did): "\nlead.md" is looked for as "lead.md" and its deletion counts as one of a file never here
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    assert_eq!(on_remote(&env, &remote), vec![b"Note.md".to_vec()]);
    env.sync(&a);
    for n in names {
        assert!(!a.join(bad(n)).exists());
    }
}

// spec: SYNC-140, SYNC-008
#[test]
fn sync_140_two_names_that_differ_only_in_the_invalid_byte_make_two_copies_and_none_is_overwritten() {
    let (x, y): (&[u8], &[u8]) = (b"x\xe9.md", b"x\xe8.md");
    let (env, remote, a, b) = shared("nu-two", &[x, y]);
    put(&a, x, "a's x\n");
    put(&a, y, "a's y\n");
    env.sync(&a);
    put(&b, x, "b's x\n");
    put(&b, y, "b's y\n");
    // the break: in `conflict_file::keep_copy` write the copy with an overwriting write instead of `create_new` and leave the `made.taken` test out of the closure of `conflict_name`: both copies get the lossy name `x\u{FFFD} (conflict …).md` and the second replaces the first
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    assert_eq!(get(&b, x), "a's x\n");
    assert_eq!(get(&b, y), "a's y\n");
    let copies = copies_in(&b);
    assert_eq!(copies.len(), 2, "{copies:?}");
    let mut texts: Vec<String> = copies.iter().map(|c| fs::read_to_string(c).unwrap()).collect();
    texts.sort();
    assert_eq!(texts, vec!["b's x\n".to_string(), "b's y\n".to_string()]);
    assert_eq!(on_remote(&env, &remote).len(), 5, "Note.md, both files, both copies");
}

// spec: SYNC-140, SYNC-124
#[test]
fn sync_140_the_note_of_a_merge_keeps_names_that_are_text_as_before_and_the_others_as_bytes() {
    let (env, _remote, b, ours, theirs) = diverge_bad("nu-note", false);
    let kept = vec![(PathBuf::from("Adressbuch/Max.md"), PathBuf::from("Adressbuch/Max (conflict 1).md")), (bad(CAFE), bad(b"caf\xe9 (conflict 1).md"))];
    // the break: in `interrupted::begin` put every pair into `kept` (a name that is not UTF-8 makes `serde_json` fail, so no merge can start while such a file is ignored here)
    interrupted::begin(&env.git, &b, &ours, &theirs, &kept, &[]).unwrap();
    let note: serde_json::Value = serde_json::from_slice(&fs::read(b.join(".git").join("shale-merge.json")).unwrap()).unwrap();
    assert_eq!(note["kept"], serde_json::json!([["Adressbuch/Max.md", "Adressbuch/Max (conflict 1).md"]]), "names that are text keep their form of before");
    assert_eq!(note["kept_raw"].as_array().map(Vec::len), Some(1));
    let none = vec![(PathBuf::from("a.md"), PathBuf::from("b.md"))];
    interrupted::begin(&env.git, &b, &ours, &theirs, &none, &[]).unwrap();
    let note: serde_json::Value = serde_json::from_slice(&fs::read(b.join(".git").join("shale-merge.json")).unwrap()).unwrap();
    assert!(note.get("kept_raw").is_none(), "a note without such names is the note of before: {note}");
}

// spec: SYNC-140
#[test]
fn sync_140_the_name_checks_compare_the_bytes() {
    use super::foreign::safe_name;
    // the break: in `foreign::safe_name` read the path as `to_string_lossy()` text (the `.git` check then sees the same for every invalid byte, and a name that is not UTF-8 is written under a name that is not its own)
    assert!(safe_name(&bad(CAFE)));
    assert!(safe_name(&bad(b"dir\xff/Note.md")));
    assert!(!safe_name(&bad(b"caf\xe9/.GIT/x")));
    assert!(!safe_name(&bad(b"caf\xe9/../x")));
    assert!(!safe_name(&bad(b"caf\xe9//x")));
}

/// The names in the top folder of `dir`, sorted.
fn top_level(dir: &Path) -> Vec<std::ffi::OsString> {
    let mut v: Vec<_> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name()).collect();
    v.sort();
    v
}

/// b has no commit and has fetched the remote's branch; returns the environment, a, b and the remote's tip.
fn fetched(tag: &str, name: &[u8]) -> (Env, PathBuf, PathBuf, String) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    put(&a, name, "other device\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.git(&b, &["fetch", "-q", "origin"]);
    let theirs = env.git(&b, &["rev-parse", "refs/remotes/origin/main"]);
    (env, a, b, theirs)
}

// spec: SYNC-140
#[test]
fn sync_140_a_system_that_cannot_hold_the_name_stops_before_anything_changes_and_goes_on_after_the_rename() {
    let (env, a, b, theirs) = fetched("nu-refuse", CAFE);
    let before = top_level(&b);
    // (the value says whether this system holds such a name: false is Windows or macOS)
    // the break: in `names::refuse_unholdable` return `Ok(())` at once (the name reaches `git merge`, which fails on the system) or list the whole history instead of the tip in `incoming::untracked_incoming`
    let e = crate::git::incoming::keep_clashing_as(&env.git, &b, STAMP, &theirs, false).unwrap_err();
    assert!(e.contains("caf\u{FFFD}.md") && e.contains("cannot hold") && e.contains("Nothing here was changed") && e.contains("Rename the file"), "{e}");
    assert_eq!(top_level(&b), before, "nothing was made in the vault");
    assert!(crate::git::incoming::keep_clashing_as(&env.git, &b, STAMP, &theirs, true).unwrap().is_empty(), "a system that holds it goes on");
    // the other device renames the file; the name stays in the older commits, only the tip counts
    fs::rename(a.join(bad(CAFE)), a.join("cafe.md")).unwrap();
    env.sync(&a);
    env.git(&b, &["fetch", "-q", "origin"]);
    let tip = env.git(&b, &["rev-parse", "refs/remotes/origin/main"]);
    assert_ne!(tip, theirs);
    assert!(crate::git::incoming::keep_clashing_as(&env.git, &b, STAMP, &tip, false).unwrap().is_empty(), "the sync goes through after the rename");
    let r = env.sync(&b);
    assert_eq!(read(&b, "cafe.md"), "other device\n");
    assert!(r.changed.contains(&PathBuf::from("cafe.md")), "{r:?}");
}

// spec: SYNC-140
#[test]
fn sync_140_a_conflict_copy_of_a_file_in_a_folder_with_such_a_name_stays_in_that_folder() {
    let inside: &[u8] = b"dir\xe9/Note.md";
    let (env, _remote, a, b) = shared("nu-folder", &[inside]);
    put(&a, inside, "one\ntwo by a\nthree\n");
    env.sync(&a);
    put(&b, inside, "one\ntwo by b\nthree\n");
    // the break: in `git::numbered_name` build the copy's folder from the lossy text of the whole path (`dir.to_string_lossy()`): the copy lands in a folder `dir\u{FFFD}` that exists nowhere
    let r = env.sync(&b);
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    let folder = b.join(bad(b"dir\xe9"));
    assert_eq!(copies_in(&folder).len(), 1, "the copy is next to the original, in the folder with the exact bytes");
    assert!(copies_of(&b, "Note").is_empty(), "and none in the vault's top folder");
}

/// A note that looks like personal data (SYNC-092): the type of a person.
const PERSON: &str = "---\ntype: person\n---\nMax, version ";

fn no_branch_on(env: &Env, remote: &Path) -> bool {
    env.git(remote, &["for-each-ref", "refs/heads"]).is_empty()
}

// spec: SYNC-140, SYNC-092, SYNC-095
#[test]
fn sync_140_such_a_file_that_looks_like_personal_data_is_held_approved_under_its_bytes_and_asked_again_after_a_change() {
    let env = Env::new("nu-guard");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    let name: &[u8] = b"Pers\xe9.md";
    put(&a, name, &format!("{PERSON}one\n"));
    let r = env.sync(&a);
    assert_eq!(r.blocked.len(), 1, "{:?}", r.blocked);
    assert_eq!(r.blocked[0].at, bad(name));
    assert!(!r.pushed && no_branch_on(&env, &remote), "nothing is pushed while the file waits for the check");
    // "Push anyway (I checked)"
    // the break: in `names::key` make the key of a name that is not text `names::show(path)` (the approval is stored under a name no file has, and the file is asked about for ever) or let `approve` skip such names
    guard::approve(crate::git::TreeGuard::shared_test(), &a, &r.blocked).unwrap();
    let r = env.sync(&a);
    assert!(r.blocked.is_empty() && r.pushed, "{r:?}");
    assert!(on_remote(&env, &remote).contains(&name.to_vec()), "it is on the remote under its bytes");
    // a new version of the file is held again
    put(&a, name, &format!("{PERSON}two\n"));
    let r = env.sync(&a);
    assert_eq!(r.blocked.len(), 1, "{r:?}");
    assert!(r.pushed, "the new version stays here");
}

// spec: SYNC-140, SYNC-092, SYNC-095
#[test]
fn sync_140_such_a_file_that_is_in_a_commit_already_is_held_and_goes_after_the_approval() {
    let env = Env::new("nu-guard-committed");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    let name: &[u8] = b"Pers\xe9.md";
    put(&v, name, &format!("{PERSON}one\n"));
    assert_eq!(env.sync(&v).committed, 1, "a vault without a remote commits it");
    let remote = env.bare();
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
    let r = env.sync(&v);
    assert!(r.blocked.len() == 1 && r.blocked[0].committed && !r.pushed, "{r:?}");
    // the break: in `names::key` return the same key for every name that is not text (or `names::show` of it)
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &r.blocked).unwrap();
    let r = env.sync(&v);
    assert!(r.pushed && r.blocked.is_empty(), "{r:?}");
    assert!(on_remote(&env, &remote).contains(&name.to_vec()));
}

// spec: SYNC-140, SYNC-095
#[test]
fn sync_140_the_key_of_the_checked_files_is_the_name_for_text_and_the_bytes_for_the_others() {
    let (x, y) = (bad(b"x\xe9.md"), bad(b"x\xe8.md"));
    // the break: in `names::key` use `names::show` for every name (the two names get one key, and one approval lets both through)
    assert_ne!(names::key(&x), names::key(&y));
    assert_eq!(names::key(Path::new("A/b.md")), "A/b.md", "the file format of before");
    assert!(names::key(&x).starts_with('\u{0}'), "no file name can start with NUL");
    let env = Env::new("nu-key");
    let v = env.folder("vault");
    let finding = |at: &Path| guard::Finding { path: names::show(at), at: at.to_path_buf(), blob: "abc".into(), why: guard::Why::Linked, committed: false };
    guard::approve(crate::git::TreeGuard::shared_test(), &v, &[finding(&x)]).unwrap();
    let c = guard::Checked::load(&v);
    assert!(c.has(&x, "abc") && !c.has(&y, "abc") && !c.has(&x, "abd"), "approved for its own bytes only, at the version checked");
}

// spec: SYNC-140, SYNC-008
#[test]
fn sync_140_a_conflict_in_a_file_named_like_pathspec_magic_goes_through() {
    let name: &[u8] = b":(x)b.md";
    let (env, remote, a, b) = shared("nu-magic", &[name]);
    put(&a, name, "one\ntwo by a\nthree\n");
    env.sync(&a);
    put(&b, name, "one\ntwo by b\nthree\n");
    // the break: in `ignore::ignored_among` send the names without the `./` in front (`check-ignore --stdin` reads `:(x)` as magic and ends with "Invalid pathspec magic", the merge fails at every try)
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    assert_eq!(get(&b, name), "one\ntwo by a\nthree\n");
    assert_eq!(copies_in(&b).len(), 1);
    assert_eq!(on_remote(&env, &remote).len(), 3, "Note.md, the file and the copy");
}

// spec: SYNC-140, ADDON-023
#[test]
fn sync_140_the_move_commit_takes_a_file_with_such_a_name_under_its_bytes() {
    let env = Env::new("nu-move");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    put(&v, CAFE, "moved\n");
    write(&v, "Other.md", "not part of the move\n");
    // the break: in `git::commit_move` build the pathspecs with `rel_to_string` text again (`:(literal)caf\u{FFFD}.md` matches nothing: the move commits nothing, or `git add` fails)
    let id = crate::git::commit_move(&crate::git::TreeLock::default().hold(), &env.git, &v, &env.opts("test"), &[bad(CAFE)]).unwrap();
    assert!(id.is_some(), "a commit was made");
    let o = env.git.ok(&v, &[OsStr::new("ls-tree"), OsStr::new("-r"), OsStr::new("--name-only"), OsStr::new("-z"), OsStr::new("HEAD")]).unwrap();
    assert_eq!(o.stdout, [CAFE, b"\0"].concat(), "only the file of the move, under its bytes");
}
