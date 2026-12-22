//! The purge of the history for names that are not plain text (#1483, CHAT-563): a name with a line break, a `"`, a `\`, a space and the word `blob`, or bytes that are not UTF-8 is
//! found, rewritten and dropped like any other, and a path that cannot be used is never forgotten. Against real `git` in a vault with its own `.git` and no remote, and
//! two devices over a bare remote.

use super::purge_sync_tests::{gc, objects};
use crate::git::history;
use crate::git::names;
use crate::git::purge::*;
use crate::git::tests::{read, write, Env};
use crate::git::TreeLock;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const EVENT: &str = "$secret:x";
pub(super) const SECRET: &str = "The password is hunter2";
pub(super) const DIR: &str = "addons/Chat/ada-x/Dev/2026/11/";
pub(super) const MEDIA: &str = "z_media/2026/11/";

pub(super) fn head() -> &'static str {
    "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\nhello ^m-0000000000000001\n"
}

pub(super) fn anchor(event_id: &str) -> String {
    format!("m-{:016x}", crate::digest::fnv(event_id))
}

/// The note: hello, and the message of `EVENT` with the text `body`.
pub(super) fn note(body: &str) -> String {
    format!("{}\n*09:13*\n\n{body} ^{}\n", head(), anchor(EVENT))
}

pub(super) fn secret_note() -> String {
    note(SECRET)
}

/// A later version of the note: the secret and one message more.
pub(super) fn later_note() -> String {
    format!("{}\n*09:14*\n\nlater ^m-0000000000000009\n", secret_note().trim_end())
}

/// The name `n` (bytes, `/` between the parts) as a path of this system.
pub(super) fn path(n: &[u8]) -> PathBuf {
    names::path_of(n).unwrap()
}

/// Write `text` to the file named by the bytes `name` below `vault`.
pub(super) fn put_at(vault: &Path, name: &[u8], text: &str) {
    let p = vault.join(path(name));
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

/// The deletion of the message `EVENT` in the note named by the bytes `name`, queued as the archive queues it (`names::key`).
pub(super) fn red(name: &[u8]) -> Redaction {
    Redaction { note: names::key(&path(name)), event_id: EVENT.into(), ..Default::default() }
}

pub(super) fn commit_in(env: &Env, vault: &Path, msg: &str) {
    env.git(vault, &["add", "-A"]);
    env.git(vault, &["-c", "user.name=t", "-c", "user.email=t@x", "commit", "-q", "-m", msg]);
}

/// A vault with its own `.git`, no remote, and a hermetic git.
pub(super) struct Lab {
    pub(super) env: Env,
    pub(super) vault: PathBuf,
    pub(super) repo: history::Repo,
}

impl Lab {
    pub(super) fn new(tag: &str) -> Lab {
        let env = Env::new(tag);
        let vault = env.folder("vault");
        env.git(&vault, &["init", "--quiet"]);
        let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
        Lab { env, vault, repo }
    }

    pub(super) fn put(&self, name: &[u8], text: &str) {
        put_at(&self.vault, name, text);
    }

    pub(super) fn commit(&self, msg: &str) {
        commit_in(&self.env, &self.vault, msg);
    }

    pub(super) fn try_run(&self, reds: &[Redaction]) -> Result<Outcome, String> {
        run(&self.repo, &self.env.opts("laptop"), &TreeLock::default(), reds, &Consent::No)
    }

    pub(super) fn run(&self, reds: &[Redaction]) -> Outcome {
        self.try_run(reds).unwrap()
    }

    pub(super) fn all(&self) -> String {
        objects(&self.env, &self.vault)
    }

    pub(super) fn git_bytes(&self, args: &[OsString]) -> Option<Vec<u8>> {
        let a: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
        let o = self.env.git.run(&self.vault, &a).unwrap();
        o.ok.then_some(o.stdout)
    }

    /// The commits of `HEAD`, oldest first.
    pub(super) fn commits(&self) -> Vec<String> {
        let out = self.git_bytes(&["rev-list".into(), "--reverse".into(), "HEAD".into()]).unwrap();
        String::from_utf8(out).unwrap().lines().map(String::from).collect()
    }

    /// The blob id of the file named by the bytes `name` in `rev`, none when `rev` has no such file.
    pub(super) fn blob_at(&self, rev: &str, name: &[u8]) -> Option<String> {
        let out = self.git_bytes(&["rev-parse".into(), "--verify".into(), "--quiet".into(), names::rev_path(rev, &path(name))])?;
        Some(String::from_utf8(out).unwrap().trim().to_string())
    }

    /// The names of all files of `rev`, as bytes, in git's order.
    pub(super) fn names_at(&self, rev: &str) -> Vec<Vec<u8>> {
        let out = self.git_bytes(&["ls-tree".into(), "-r".into(), "-z".into(), "--name-only".into(), rev.into()]).unwrap();
        out.split(|b| *b == 0).filter(|s| !s.is_empty()).map(<[u8]>::to_vec).collect()
    }

    pub(super) fn content(&self, blob: &str) -> String {
        String::from_utf8_lossy(&self.git_bytes(&["cat-file".into(), "blob".into(), blob.into()]).unwrap()).into_owned()
    }

    pub(super) fn refs(&self) -> String {
        String::from_utf8(self.git_bytes(&["for-each-ref".into()]).unwrap()).unwrap()
    }
}

pub(super) fn purged(out: &Outcome) -> (usize, bool) {
    // (a file of the vault that still holds the text is said in the outcome and is no failure of the purge: the history is what the test looks at)
    let out = match out {
        Outcome::Left { remains, rest, .. } if remains.iter().all(|r| r.reason == crate::git::purge::Reason::InVault) => &**rest,
        other => other,
    };
    let Outcome::Purged { commits, pushed, .. } = out else { panic!("purged: {out:?}") };
    (*commits, *pushed)
}

/// A note named `name` in a history of three versions: no secret, the secret, the secret and a later message.
pub(super) fn three_versions(lab: &Lab, name: &[u8]) {
    lab.put(name, head());
    lab.commit("one");
    lab.put(name, &secret_note());
    lab.commit("two");
    lab.put(name, &later_note());
    lab.commit("three");
}

/// The bytes of `dir` and `name`.
pub(super) fn join(dir: &str, name: &[u8]) -> Vec<u8> {
    let mut v = dir.as_bytes().to_vec();
    v.extend_from_slice(name);
    v
}

fn newline_note() -> Vec<u8> {
    join(DIR, b"Dev\n2026-11-27.md")
}

// spec: CHAT-563
#[test]
fn chat_563_a_note_with_a_line_break_in_its_name_loses_the_text_from_every_object_and_the_outcome_says_so() {
    let lab = Lab::new("pn-newline");
    let name = newline_note();
    three_versions(&lab, &name);
    assert!(lab.all().contains("hunter2"));
    let out = lab.run(&[red(&name)]);
    // the break: in `plain_parts` (git/purge.rs) refuse a name with `\n` again (the old `plain`): nothing is searched, the outcome is not `Purged` and the text stays
    assert_eq!(purged(&out), (2, false), "{out:?}");
    assert!(!lab.all().contains("hunter2"), "no object holds the text");
    let after = lab.commits();
    assert_eq!(after.len(), 3, "every version stays");
    for c in &after[1..] {
        let blob = lab.blob_at(c, &name).unwrap();
        assert!(lab.content(&blob).contains("*Message deleted*"));
    }
    assert!(matches!(lab.run(&[red(&name)]), Outcome::Clean), "nothing more to do");
}

// spec: CHAT-563
#[cfg(target_os = "linux")]
#[test]
fn chat_563_a_note_with_a_name_that_is_not_text_is_queued_by_the_deletion_stored_loaded_again_and_purged() {
    use crate::chat::archive::save::tests::vault;
    use crate::chat::archive::NoteIo;
    let (mut v, _d) = vault("pn-nontext");
    let root = v.root.clone();
    let env = Env::new("pn-nontext-git");
    env.git(&root, &["init", "--quiet"]);
    let name: &[u8] = b"Chat/Dev\xe9.md";
    let rel = path(name);
    put_at(&root, name, head());
    commit_in(&env, &root, "one");
    put_at(&root, name, &secret_note());
    commit_in(&env, &root, "two");
    // the deletion queues itself (`after_deletion`), the queue is stored and read again
    crate::chat::archive::purge::after_deletion(&mut v, &rel, EVENT, SECRET).unwrap();
    let dir = NoteIo::purge_store(&v).unwrap();
    let reds = pending_checked(&dir).unwrap();
    // the break: in `after_deletion` (chat/archive/purge.rs) fill `note` with `rel_to_string(rel)` again (a name with U+FFFD that exists nowhere): the search finds nothing
    assert_eq!(reds.len(), 1);
    assert_eq!(names::key_bytes(&reds[0].note).as_deref(), Some(name), "{:?}", reds[0].note);
    assert!(reds[0].note.starts_with('\u{0}'));
    let repo = history::locate(&env.git, &root, &env.folder("data/history")).unwrap();
    let out = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap();
    assert_eq!(purged(&out), (1, false), "{out:?}");
    assert!(!objects(&env, &root).contains("hunter2"));
    done(&dir, &reds, 1).unwrap();
    assert!(pending_checked(&dir).unwrap().is_empty());
}

// spec: CHAT-563
#[test]
fn chat_563_an_attachment_with_each_of_these_names_is_dropped_from_every_commit() {
    let lab = Lab::new("pn-files");
    let odd: [&[u8]; 6] = [b"a\nb.png", b"back\\slash.png", b"q\"uote.png", b"\"leading.png", b"a blob b.png", b"lead\n.png"];
    let mut files: Vec<Vec<u8>> = odd.iter().map(|n| join(MEDIA, n)).collect();
    if cfg!(target_os = "linux") {
        files.push(join(MEDIA, b"p\xe9.png"));
    }
    let keep: Vec<u8> = join(MEDIA, b"keep.png");
    let day = join(DIR, b"Day.md");
    lab.put(&day, head());
    lab.put(&keep, "stays");
    lab.commit("one");
    for f in &files {
        lab.put(f, "picture of a password");
    }
    lab.commit("two");
    lab.put(&day, &secret_note());
    lab.commit("three");
    let before: Vec<Vec<Vec<u8>>> = lab.commits().iter().map(|c| lab.names_at(c)).collect();
    assert!(files.iter().all(|f| before[1].contains(f)), "the commit holds them");
    let reds = [Redaction { files: files.iter().map(|f| names::key(&path(f))).collect(), ..red(&day) }];
    let out = lab.run(&reds);
    // the break: in `plain_parts` refuse a name with `\n` or `\` again, or in `file_bytes` read the key as lossy text: the files stay in the commits
    assert_eq!(purged(&out), (2, false), "{out:?}");
    for (i, c) in lab.commits().iter().enumerate() {
        let now = lab.names_at(c);
        assert!(files.iter().all(|f| !now.contains(f)), "commit {i} still holds a file: {now:?}");
        assert_eq!(now.contains(&keep), before[i].contains(&keep), "the other file is as it was");
    }
    assert!(!lab.all().contains("hunter2") && !lab.all().contains("picture of a password"));
}

// spec: CHAT-578, CHAT-571
#[test]
fn chat_578_two_deletions_of_one_message_one_of_the_moved_note_and_one_of_the_old_path_with_the_moved_one_as_a_copy_are_both_harmless() {
    // (the retry of the open deletions queues both when the note was moved: the moved note, and the path of the entry with the moved note as a copy)
    let lab = Lab::new("pn-twice");
    let (old, moved): (&[u8], &[u8]) = (b"Chat/Day.md", b"Moved/Day.md");
    lab.put(old, head());
    lab.commit("one");
    lab.put(old, &secret_note());
    lab.commit("two");
    fs::remove_file(lab.vault.join(path(old))).unwrap();
    lab.put(moved, &later_note());
    lab.commit("moved");
    let first = red(moved);
    let second = Redaction { also: vec![names::key(&path(moved))], ..red(old) };
    // (the note in the vault is clean, as the deletion makes it: only the history holds the text)
    scrub_tree(crate::git::TreeGuard::shared_test(), &lab.vault, std::slice::from_ref(&first)).unwrap();
    lab.commit("clean");
    let out = lab.run(&[first.clone(), second.clone()]);
    let Outcome::Purged { .. } = out else { panic!("purged: {out:?}") };
    assert!(!lab.all().contains("hunter2"), "the text is gone from the history");
    let after = lab.commits();
    let blobs: Vec<Option<String>> = after.iter().map(|c| lab.blob_at(c, moved)).collect();
    // each queued once more, and both together once more: nothing fails, nothing is rewritten again
    for reds in [vec![first.clone()], vec![second.clone()], vec![first, second]] {
        let out = lab.run(&reds);
        assert!(matches!(out, Outcome::Clean), "{out:?}");
        assert_eq!(lab.commits(), after, "no commit is made new");
    }
    assert_eq!(blobs, after.iter().map(|c| lab.blob_at(c, moved)).collect::<Vec<_>>());
}

// spec: CHAT-563
#[cfg(target_os = "linux")]
#[test]
fn chat_563_two_notes_that_differ_only_in_the_invalid_byte_are_two_and_only_the_named_one_is_rewritten() {
    let lab = Lab::new("pn-twins");
    let x: &[u8] = b"Dev\xe9.md";
    let y: &[u8] = b"Dev\xe8.md";
    // (the other note is another room's: a note of the same room, account and day would be the same note and be cleaned too, CHAT-571 (2); the two names are what is looked at here)
    let other = |t: String| t.replace("room-id: \"!r:x\"", "room-id: \"!other:x\"");
    lab.put(x, head());
    lab.put(y, &other(head().to_string()));
    lab.commit("one");
    lab.put(x, &secret_note());
    lab.put(y, &other(secret_note()));
    lab.commit("two");
    lab.put(x, &later_note());
    lab.put(y, &other(later_note()));
    lab.commit("three");
    let before = lab.commits();
    let y_before: Vec<Option<String>> = before.iter().map(|c| lab.blob_at(c, y)).collect();
    let out = lab.run(&[red(x)]);
    // (the version of the other note that holds the id and is of another room is said, CHAT-571 (6): the outcome is `Left`)
    let Outcome::Left { rest, remains, .. } = &out else { panic!("left: {out:?}") };
    assert_eq!(purged(rest), (2, false), "{out:?}");
    assert!(remains.iter().all(|r| r.reason == crate::git::purge::Reason::OtherIdentity), "{remains:?}");
    let after = lab.commits();
    assert_eq!(after.len(), before.len());
    // the break: in `names::key` or `note_bytes` let two names that differ in the invalid byte be one name (the lossy text): either neither is found or both are rewritten
    let y_after: Vec<Option<String>> = after.iter().map(|c| lab.blob_at(c, y)).collect();
    assert_eq!(y_before, y_after, "the other note keeps its blob in every commit");
    for c in &after[1..] {
        assert!(lab.content(&lab.blob_at(c, x).unwrap()).contains("*Message deleted*"));
        assert!(lab.content(&lab.blob_at(c, y).unwrap()).contains("hunter2"), "the other note still has its text");
    }
}

// spec: CHAT-563
#[test]
fn chat_563_a_purge_with_a_line_break_name_leaves_an_ordinary_note_unchanged_in_every_commit() {
    let lab = Lab::new("pn-beside");
    let (odd, plain_note) = (newline_note(), join(DIR, b"Ordinary.md"));
    let ordinary = |more: &str| format!("{}\n*09:20*\n\nsomething else ^m-00000000000000aa\n{more}", head());
    lab.put(&plain_note, &ordinary(""));
    lab.put(&odd, head());
    lab.commit("one");
    lab.put(&odd, &secret_note());
    lab.put(&plain_note, &ordinary("\nand more ^m-00000000000000ab\n"));
    lab.commit("two");
    lab.put(&odd, &later_note());
    lab.commit("three");
    let before = lab.commits();
    let ordinary_before: Vec<Option<String>> = before.iter().map(|c| lab.blob_at(c, &plain_note)).collect();
    let names_before: Vec<Vec<Vec<u8>>> = before.iter().map(|c| lab.names_at(c)).collect();
    let out = lab.run(&[red(&odd)]);
    assert_eq!(purged(&out), (2, false), "{out:?}");
    // the break: in `rewrite` give `update-index` the names without `-z` (a name with a line break is cut in two and a stray file is made), or let `fixed` change the other note's blob
    let after = lab.commits();
    assert_eq!(ordinary_before, after.iter().map(|c| lab.blob_at(c, &plain_note)).collect::<Vec<_>>());
    assert_eq!(names_before, after.iter().map(|c| lab.names_at(c)).collect::<Vec<_>>(), "no file was added or lost");
    assert!(!lab.all().contains("hunter2"));
}

// spec: CHAT-563
#[test]
fn chat_563_an_attachment_named_like_a_git_answer_is_found_where_it_is_and_only_there() {
    // only some commits hold it
    let lab = Lab::new("pn-blobword");
    let (day, pic) = (join(DIR, b"Day.md"), join(MEDIA, b"a blob b.png"));
    lab.put(&day, head());
    lab.commit("one: no file");
    lab.put(&pic, "picture of a password");
    lab.commit("two: with the file");
    fs::remove_file(lab.vault.join(path(&pic))).unwrap();
    lab.commit("three: without it again");
    let red = Redaction { files: vec![names::key(&path(&pic))], ..red(&day) };
    let out = lab.run(std::slice::from_ref(&red));
    // the break: in `objects::look` match the entries of a tree loosely (by the first word of the name, or take any entry for a wanted one), or go back to `cat-file --batch-check` with `<commit>:<path>` lines
    // (git answers `<commit>:<path> missing` and the second word is "blob": the file counts as in every commit and the purge is `Incomplete` for ever)
    assert_eq!(purged(&out), (2, false), "{out:?}");
    assert!(!lab.all().contains("picture of a password"));
    for c in lab.commits() {
        assert!(lab.blob_at(&c, &pic).is_none());
    }
    // no commit holds it
    let lab = Lab::new("pn-blobword-none");
    lab.put(&day, head());
    lab.commit("one");
    lab.put(&join(MEDIA, b"other.png"), "picture");
    lab.commit("two");
    assert!(matches!(lab.run(std::slice::from_ref(&red)), Outcome::Clean));
}

// spec: CHAT-563
#[test]
fn chat_563_a_note_whose_name_starts_with_a_double_quote_is_rewritten() {
    let lab = Lab::new("pn-quote");
    let name: &[u8] = b"\"Quoted\" Dev.md";
    three_versions(&lab, name);
    let out = lab.run(&[red(name)]);
    // the break: in `rewrite` call `update-index --index-info` without `-z` (a name that starts with `"` is read as a quoted one and git fails)
    assert_eq!(purged(&out), (2, false), "{out:?}");
    assert!(!lab.all().contains("hunter2"));
    assert!(lab.content(&lab.blob_at("HEAD", name).unwrap()).contains("*Message deleted*"));
}

// spec: CHAT-563
#[test]
fn chat_563_a_missing_object_that_the_history_needs_is_an_error_and_every_ref_stays_where_it_was() {
    let lab = Lab::new("pn-missing");
    let name = newline_note();
    three_versions(&lab, &name);
    let refs = lab.refs();
    let oid = lab.blob_at(&lab.commits()[1], &name).unwrap();
    fs::remove_file(lab.vault.join(".git").join("objects").join(&oid[..2]).join(&oid[2..])).unwrap();
    let e = lab.try_run(&[red(&name)]).unwrap_err();
    // the break: in `objects::parse_batch` let `<oid> missing` pass as an empty answer (what `read_blobs` did): the version is skipped and the run goes on, or says "clean"
    assert!(e.contains("lacks an object"), "{e}");
    assert_eq!(lab.refs(), refs, "no ref moved");
}

// spec: CHAT-563, SEC-032
#[test]
fn chat_563_a_path_that_cannot_be_used_is_not_clean_the_rest_is_purged_and_the_run_says_which() {
    let lab = Lab::new("pn-refused");
    let name = newline_note();
    three_versions(&lab, &name);
    let bad = Redaction { files: vec!["Notes/outside.png".into(), "../escape.png".into()], ..red(&name) };
    let out = lab.run(std::slice::from_ref(&bad));
    // the break: in `run` return the outcome of `run_usable` as it is (a `Purged` or `Clean` that forgets the refused paths), or leave the refused paths out of `Targets::refused`
    let Outcome::Left { paths, remains, rest } = out else { panic!("left: {out:?}") };
    assert_eq!(paths, vec!["../escape.png".to_string(), "Notes/outside.png".to_string()]);
    assert!(remains.is_empty());
    assert_eq!(purged(&rest), (2, false), "everything that could be done was done");
    assert!(!lab.all().contains("hunter2"));
    // never clean while one is refused
    let Outcome::Left { rest, .. } = lab.run(std::slice::from_ref(&bad)) else { panic!("left again") };
    assert_eq!(*rest, Outcome::Clean);
    // a deletion without such a path is clean
    assert_eq!(lab.run(&[red(&name)]), Outcome::Clean);
}

// spec: CHAT-563
#[test]
fn chat_563_the_mode_of_a_note_survives_the_rewrite() {
    use std::os::unix::fs::PermissionsExt;
    let lab = Lab::new("pn-mode");
    let name = b"Dev.md";
    lab.put(name, head());
    lab.commit("one");
    lab.put(name, &secret_note());
    fs::set_permissions(lab.vault.join("Dev.md"), fs::Permissions::from_mode(0o755)).unwrap();
    lab.commit("two");
    let out = lab.run(&[red(name)]);
    // the break: in `rewrite` write `100644` in the lines of `update-index --index-info` instead of `n.mode`
    assert_eq!(purged(&out), (1, false), "{out:?}");
    let listing = lab.env.git(&lab.vault, &["ls-tree", "HEAD", "Dev.md"]);
    assert!(listing.starts_with("100755 blob "), "{listing}");
    assert!(!lab.all().contains("hunter2"));
}

/// Two devices over one bare remote; `a` archived the secret in the note named `name`, `b` has it.
pub(super) struct Pair {
    pub(super) env: Env,
    pub(super) remote: PathBuf,
    pub(super) a: PathBuf,
    pub(super) b: PathBuf,
}

pub(super) fn pair(tag: &str, name: &[u8]) -> Pair {
    let env = Env::new(tag);
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    put_at(&a, name, head());
    env.sync(&a);
    put_at(&a, name, &secret_note());
    env.sync(&a);
    env.sync(&b);
    assert!(objects(&env, &b).contains("hunter2"), "b has it, too");
    Pair { env, remote, a, b }
}

// spec: CHAT-563, CHAT-449
#[test]
fn chat_563_a_synced_purge_with_a_line_break_name_takes_the_text_from_the_other_device_too() {
    let name = newline_note();
    let d = pair("pn-synced", &name);
    let red = red(&name);
    scrub_tree(crate::git::TreeGuard::shared_test(), &d.a, std::slice::from_ref(&red)).unwrap();
    d.env.sync(&d.a);
    let repo = history::locate(&d.env.git, &d.a, &d.env.folder("data/history")).unwrap();
    let go = |consent: &Consent| run(&repo, &d.env.opts("a"), &TreeLock::default(), std::slice::from_ref(&red), consent).unwrap();
    let Outcome::NeedsConsent(asked) = go(&Consent::No) else { panic!("asks") };
    let out = go(&Consent::Given { tip: asked.tip.unwrap() });
    assert_eq!(purged(&out), (2, true), "{out:?}");
    // the marker carries the name whole (JSON writes the line break as an escape)
    let marker = d.env.git(&d.remote, &["show", "main:.shale/rewrites.json"]);
    assert!(marker.contains("Dev\\n2026-11-27.md"), "{marker}");
    // the break: in `adopt` or `scrub_tree` read the name of the marker as a path with `plain` again (refusing `\n`), or in `really_rewritten` skip the search
    d.env.sync(&d.b);
    assert!(!objects(&d.env, &d.b).contains("hunter2"), "b's old objects are gone");
    assert!(!fs::read_to_string(d.b.join(path(&name))).unwrap().contains("hunter2"));
    assert!(fs::read_to_string(d.b.join(path(&name))).unwrap().contains("*Message deleted*"));
    gc(&d.env, &d.remote);
    assert!(!objects(&d.env, &d.remote).contains("hunter2"));
}

// spec: CHAT-563, SEC-033
#[test]
fn chat_563_a_marker_none_of_whose_paths_can_be_used_is_not_believed() {
    let env = Env::new("pn-marker");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&a, "One.md", "one\n");
    env.sync(&a);
    env.sync(&b);
    let marker = serde_json::json!({"rewrites": [{"id": "feedface", "time": 1, "redactions": [{"note": "x.txt", "event_id": EVENT, "also": [], "files": ["Notes/mine.png"]}]}]});
    write(&a, MARKER, &marker.to_string());
    env.sync(&a);
    write(&b, "Notes/mine.png", "the device's own file");
    env.sync(&b);
    let theirs = env.git(&b, &["rev-parse", "refs/remotes/origin/main"]);
    // no earlier tip: the search is all that decides, and it has nothing to look for
    let repo = history::Repo { git: env.git.clone(), vault: b.clone(), git_dir: None };
    let believed = adopt(&repo, &env.opts("b"), &TreeLock::default(), None, &theirs, &mut Adopted::default()).unwrap();
    // the break: in `really_rewritten` drop the check `t.notes.is_empty() && t.files.is_empty() && !t.refused.is_empty()` (an empty search finds nothing and "believes" the marker)
    assert!(!believed);
    let applied = env.git.run(&b, &[OsStr::new("config"), OsStr::new("--get-all"), OsStr::new("shale.rewriteApplied")]).unwrap();
    assert!(!String::from_utf8_lossy(&applied.stdout).contains("feedface"));
    assert_eq!(read(&b, "Notes/mine.png"), "the device's own file");
}

// spec: CHAT-563
#[test]
fn chat_563_a_history_with_a_folder_of_mode_040000_is_searched_and_purged() {
    let lab = Lab::new("pn-zero-mode");
    let name = join(DIR, b"Day.md");
    lab.put(&name, &secret_note());
    lab.commit("one");
    // a tree as an old tool wrote it: the folder of the root tree has the mode `040000`, which git reads as a tree
    let dir_oid = lab.env.git(&lab.vault, &["rev-parse", "HEAD:addons"]);
    let raw_id: Vec<u8> = (0..dir_oid.len() / 2).map(|i| u8::from_str_radix(&dir_oid[2 * i..2 * i + 2], 16).unwrap()).collect();
    let mut tree = b"040000 addons\0".to_vec();
    tree.extend(raw_id);
    // (inside the vault: the confined git reads the vault and its own folders, wherever the test folder is)
    let file = lab.vault.join("scratch-tree.bin");
    fs::write(&file, tree).unwrap();
    let made = lab.env.git(&lab.vault, &["hash-object", "-t", "tree", "-w", "--literally", file.to_str().unwrap()]);
    let commit = lab.env.git(&lab.vault, &["-c", "user.name=t", "-c", "user.email=t@x", "commit-tree", &made, "-m", "old tool"]);
    lab.env.git(&lab.vault, &["update-ref", "refs/heads/main", &commit]);
    assert!(lab.env.git(&lab.vault, &["ls-tree", "-r", "--name-only", "HEAD"]).contains("Day.md"), "git reads it");
    let out = lab.run(&[red(&name)]);
    // the break: in `objects::kind_of` accept only the text "40000" for a tree (the folder is taken for the file, nothing is searched below it and the run is clean with the text still there)
    assert_eq!(purged(&out), (1, false), "{out:?}");
    assert!(!lab.all().contains("hunter2"));
}
