//! Files whose names are not valid UTF-8 (possible on Linux) in the file history (#1484, SYNC-144): the snapshot, the versions, the text at a version, the deleted notes and the
//! name a restored note gets all work with the bytes of the name. Real git; Linux only (APFS and Windows refuse such names).
//! Every test names in `// the break:` the line that brings the old behaviour back.

use super::history_tests::committed;
use super::*;
use crate::git::tests::Env;
use std::fs;

const CAFE: &[u8] = b"caf\xe9.md";
/// The name that `CAFE` shows as: a file that is really called so is another file.
const ALIKE: &str = "caf\u{FFFD}.md";
const WAIT: Duration = Duration::from_secs(5);

/// The path of the bytes `name`.
fn bad(name: &[u8]) -> PathBuf {
    names::path_of(name).unwrap()
}

fn put(vault: &Path, name: &[u8], text: &str) {
    let p = vault.join(bad(name));
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

struct H {
    env: Env,
    vault: PathBuf,
    root: PathBuf,
}

fn setup(tag: &str) -> H {
    let env = Env::new(tag);
    let vault = env.folder("vault");
    let root = env.folder("data/history");
    H { env, vault, root }
}

impl H {
    /// The repository, made and empty: the first snapshot is not the start of a history.
    fn repo(&self) -> Repo {
        let repo = locate(&self.env.git, &self.vault, &self.root).unwrap();
        ensure(&repo).unwrap();
        repo
    }

    fn snap(&self, repo: &Repo, reason: Reason, paths: &[PathBuf]) -> Outcome {
        snapshot(repo, &self.env.opts("laptop"), &Request::new(reason, paths.to_vec()), &TreeLock::default(), WAIT).unwrap()
    }
}

/// The names in `HEAD`, as bytes, in git's order.
fn in_head(repo: &Repo) -> Vec<Vec<u8>> {
    let o = repo.run(&osv!["ls-tree", "-r", "--name-only", "-z", "HEAD"]).unwrap();
    o.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(<[u8]>::to_vec).collect()
}

// spec: SYNC-144
#[test]
fn sync_144_a_request_with_such_a_name_and_a_normal_one_snapshots_both_and_the_versions_and_text_are_found_under_the_bytes() {
    let h = setup("hist-nu-snap");
    let (odd, plain) = (bad(CAFE), PathBuf::from("Plain.md"));
    put(&h.vault, CAFE, "one\n");
    put(&h.vault, b"Plain.md", "plain\n");
    let repo = h.repo();
    // the break: in `plan` give `git add` the lossy text of the name again (`names::literal(p)` replaced by `:(literal)` and `rel_to_string(p)`, what `pathspec` was): the add of
    // `caf\u{FFFD}.md` fails as the add of a file that is not there, and Plain.md gets no snapshot either
    let first = committed(h.snap(&repo, Reason::Save, &[odd.clone(), plain]));
    assert_eq!(in_head(&repo), [b"Plain.md".to_vec(), CAFE.to_vec()], "both are in the commit");
    put(&h.vault, CAFE, "one\ntwo\n");
    let second = committed(h.snap(&repo, Reason::Save, std::slice::from_ref(&odd)));

    // the break: in `versions` read the numstat names as lossy text again (`names::path_of(at)` replaced by `PathBuf::from(String::from_utf8_lossy(at))`): the path of a version is a name that exists nowhere
    let list = versions(&repo, &odd, 10).unwrap();
    assert_eq!(list.iter().map(|v| v.commit.clone()).collect::<Vec<_>>(), [second.clone(), first.clone()]);
    assert!(list.iter().all(|v| v.path == odd && !v.binary), "{list:?}");
    assert_eq!(list.iter().map(|v| v.lines).collect::<Vec<_>>(), [Some((1, 0)), Some((1, 0))]);
    // the trailers are words for a person: the name shows U+FFFD there, and nothing finds a file by it
    assert_eq!(list[1].meta.paths, [ALIKE, "Plain.md"]);
    // the break: in `content_at` name the file by the lossy text again (`names::rev_path(commit, path)` replaced by `format!("{commit}:{}", rel_to_string(path))`)
    assert_eq!(content_at(&repo, &first, &odd).unwrap(), b"one\n");
    assert_eq!(content_at(&repo, &second, &odd).unwrap(), b"one\ntwo\n");
    assert!(content_at(&repo, &first, Path::new(ALIKE)).is_err(), "the garbled name is no file of the history");
}

// spec: SYNC-144
#[test]
fn sync_144_a_file_called_with_the_replacement_character_is_another_file_for_the_snapshot_the_versions_and_the_text() {
    let h = setup("hist-nu-alike");
    let (odd, alike) = (bad(CAFE), PathBuf::from(ALIKE));
    put(&h.vault, CAFE, "odd\n");
    put(&h.vault, ALIKE.as_bytes(), "alike\n");
    let repo = h.repo();
    // the break: in `plan` give `git add` the lossy text of the name again (see the first test): the snapshot of `odd` takes the text of `alike`, and `odd` is never in the history
    let first = committed(h.snap(&repo, Reason::Save, std::slice::from_ref(&odd)));
    let second = committed(h.snap(&repo, Reason::Save, std::slice::from_ref(&alike)));
    assert_eq!(in_head(&repo), [CAFE.to_vec(), ALIKE.as_bytes().to_vec()]);
    assert_eq!(content_at(&repo, &first, &odd).unwrap(), b"odd\n");
    assert_eq!(content_at(&repo, &second, &odd).unwrap(), b"odd\n");
    assert_eq!(content_at(&repo, &second, &alike).unwrap(), b"alike\n");
    assert_eq!(versions(&repo, &odd, 10).unwrap().len(), 1, "the versions of the one are not the versions of the other");
    assert_eq!(versions(&repo, &alike, 10).unwrap().len(), 1);
}

// spec: SYNC-144
#[test]
fn sync_144_a_vault_with_its_own_git_commits_only_such_a_file_and_leaves_the_other_staged_file_alone() {
    let h = setup("hist-nu-own");
    h.env.git(&h.vault, &["init", "--quiet"]);
    put(&h.vault, CAFE, "one\n");
    put(&h.vault, b"Other.md", "other\n");
    h.env.git(&h.vault, &["add", "Other.md"]);
    let repo = h.repo();
    assert!(repo.git_dir.is_none());
    // the break: in `commit` give `commit --only` the lossy text of the staged name again (`names::paths` replaced by `String::from_utf8_lossy`): git finds no such file to commit
    committed(h.snap(&repo, Reason::Save, &[bad(CAFE)]));
    assert_eq!(in_head(&repo), [CAFE.to_vec()]);
    assert!(h.env.git(&h.vault, &["status", "--short"]).contains("A  Other.md"), "the other file is still staged");
}

// spec: SYNC-144
#[test]
fn sync_144_a_folder_with_such_a_name_is_snapshotted_with_its_notes_and_a_glob_in_the_name_widens_nothing() {
    let h = setup("hist-nu-folder");
    put(&h.vault, b"d\xffr*/in.md", "in\n");
    put(&h.vault, b"d\xffr*/sub/deep.md", "deep\n");
    put(&h.vault, b"d\xffrX/other.md", "other\n");
    let repo = h.repo();
    // the break: in `kind_globs` make the folder from lossy text again (`names::bytes_of(dir)` replaced by `rel_to_string(dir).as_bytes()`): the glob names a folder that is not there,
    // git says "did not match any files", and nothing is taken
    committed(h.snap(&repo, Reason::Save, &[bad(b"d\xffr*")]));
    assert_eq!(in_head(&repo), [b"d\xffr*/in.md".to_vec(), b"d\xffr*/sub/deep.md".to_vec()], "the notes below the folder, and not the folder that the `*` would also match");
}

// spec: SYNC-144
#[test]
fn sync_144_a_rename_from_and_to_such_names_is_followed_by_the_versions() {
    let h = setup("hist-nu-rename");
    let (start, mid, end) = (PathBuf::from("Start.md"), bad(b"mid\xe9.md"), bad(b"end\xe8.md"));
    put(&h.vault, b"Start.md", "one\ntwo\nthree\n");
    let repo = h.repo();
    let v1 = committed(h.snap(&repo, Reason::Save, std::slice::from_ref(&start)));
    fs::rename(h.vault.join(&start), h.vault.join(&mid)).unwrap();
    let v2 = committed(h.snap(&repo, Reason::Rename, &[start.clone(), mid.clone()]));
    put(&h.vault, b"mid\xe9.md", "one\ntwo\nthree\nfour\n");
    let v3 = committed(h.snap(&repo, Reason::Save, std::slice::from_ref(&mid)));
    fs::rename(h.vault.join(&mid), h.vault.join(&end)).unwrap();
    let v4 = committed(h.snap(&repo, Reason::Rename, &[mid.clone(), end.clone()]));

    // the break: in `versions` read the two names of a rename as lossy text again: the versions before the rename are not found (their names exist nowhere)
    let list = versions(&repo, &end, 10).unwrap();
    assert_eq!(list.iter().map(|v| v.commit.clone()).collect::<Vec<_>>(), [v4, v3.clone(), v2, v1.clone()]);
    assert_eq!(list.iter().map(|v| v.path.clone()).collect::<Vec<_>>(), [end, mid.clone(), mid.clone(), start.clone()]);
    assert_eq!(list.iter().map(|v| v.lines).collect::<Vec<_>>(), [Some((0, 0)), Some((1, 0)), Some((0, 0)), Some((3, 0))]);
    assert_eq!(content_at(&repo, &v3, &list[1].path).unwrap(), b"one\ntwo\nthree\nfour\n");
    assert_eq!(content_at(&repo, &v1, &list[3].path).unwrap(), b"one\ntwo\nthree\n");
}

// spec: SYNC-144
#[test]
fn sync_144_deleted_such_files_are_listed_under_their_bytes_and_a_look_alike_on_disk_hides_none_of_them() {
    let h = setup("hist-nu-deleted");
    let (x, y) = (bad(b"x\xe9.md"), bad(b"x\xe8.md"));
    put(&h.vault, b"x\xe9.md", "x text\n");
    put(&h.vault, b"x\xe8.md", "y text\n");
    // a file that really is called `x\u{FFFD}.md` is there all the time
    put(&h.vault, "x\u{FFFD}.md".as_bytes(), "real\n");
    let repo = h.repo();
    committed(h.snap(&repo, Reason::Save, &[x.clone(), y.clone()]));
    fs::remove_file(h.vault.join(&x)).unwrap();
    // the break: in `plan` look the gone path up under the lossy text again (`names::arg(p)` replaced by `rel_to_string(p)` in the `ls-files` of a gone path, or `names::bytes_of(p)` by `rel_to_string(p).as_bytes()`):
    // git knows no such file, and the deletion is never snapshotted
    committed(h.snap(&repo, Reason::Delete, std::slice::from_ref(&x)));
    fs::remove_file(h.vault.join(&y)).unwrap();
    committed(h.snap(&repo, Reason::Delete, std::slice::from_ref(&y)));

    // the break: in `deleted` make the paths of lossy text again (`names::path_of(gone)` replaced by `PathBuf::from(String::from_utf8_lossy(gone))`): both names are `x\u{FFFD}.md`, which is there, so neither is listed
    let list = deleted(&repo, 10).unwrap();
    assert_eq!(list.iter().map(|d| d.path.clone()).collect::<Vec<_>>(), [y, x], "newest first, each under its bytes");
    assert_eq!(deleted_content(&repo, &list[0]).unwrap(), b"y text\n");
    assert_eq!(deleted_content(&repo, &list[1]).unwrap(), b"x text\n");
    assert_eq!(list[0].meta.paths, ["x\u{FFFD}.md"], "the trailer is words for a person");
}

// spec: SYNC-144
#[test]
fn sync_144_a_text_file_with_such_a_name_that_the_history_knows_is_taken_by_a_rename_snapshot() {
    let h = setup("hist-nu-text");
    let t = bad(b"t\xe9.txt");
    put(&h.vault, b"t\xe9.txt", "one\n");
    let repo = h.repo();
    committed(h.snap(&repo, Reason::Save, std::slice::from_ref(&t)));
    put(&h.vault, b"t\xe9.txt", "two\n");
    // the break: in `text_wanted` ask `ls-files` for the lossy text again (`names::arg(p)` replaced by `rel_to_string(p)`): the history does not know the file, and a snapshot that is no save leaves it out
    committed(h.snap(&repo, Reason::Rename, std::slice::from_ref(&t)));
    assert_eq!(content_at(&repo, "HEAD", &t).unwrap(), b"two\n");
}

// spec: SYNC-144, SYNC-140
#[test]
fn sync_144_a_restored_note_never_gets_a_name_its_original_did_not_have_and_a_conflict_copy_keeps_the_name_it_had() {
    let orig = bad(b"d\xff/caf\xe9.md");
    // the break: in `restored_name` call `super::numbered_name` again (the lossy one): the copy is called `caf\u{FFFD} (restored).md`, a name that the note never had
    let first = restored_name(&orig, |p| p == orig);
    assert_eq!(first, bad(b"d\xff/caf\xe9 (restored).md"));
    let second = restored_name(&orig, |p| p == orig || p == first);
    assert_eq!(second, bad(b"d\xff/caf\xe9 (restored 2).md"));
    assert_eq!(restored_name(&bad(b"p\xe9.excalidraw.md"), |_| false), bad(b"p\xe9 (restored).excalidraw.md"));
    assert_eq!(restored_name(Path::new(ALIKE), |_| false), PathBuf::from("caf\u{FFFD} (restored).md"), "a name that has U+FFFD keeps it");
    assert_eq!(restored_name(Path::new("a/Gone.md"), |_| false), Path::new("a/Gone (restored).md"));
    // a conflict copy (SYNC-140) is as it was: the folder keeps its bytes, the name of the file shows U+FFFD
    // the break: in `numbered` read the name of every copy as bytes (`exact` true for `numbered_name`): the conflict copies of SYNC-140 are named differently than before
    let copy = crate::git::conflict_name(&orig, crate::git::tests::STAMP, |_| false);
    assert_eq!(copy, bad(b"d\xff").join("caf\u{FFFD} (conflict 2026-11-14 1200).md"));
}
