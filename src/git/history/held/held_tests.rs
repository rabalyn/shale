//! The store of held-back files (SYNC-245 to SYNC-249), with real git. Work is counted, never timed.

use super::super::*;
use super::{find, holds, root};
use crate::git::seen::WORK;
use crate::git::tests::{write, Env};
use crate::git::{own_server, purge, Options, TreeLock};
use std::path::{Path, PathBuf};

const PERSON: &str = "---\ntype: person\n---\nBerta Beispiel lives at the end of the road\n";
const HELD: &str = "Adressbuch/Berta Beispiel.md";

struct V {
    env: Env,
    vault: PathBuf,
    repo: Repo,
}

/// A vault with its own `.git`, a remote and one commit.
fn setup(tag: &str) -> V {
    let env = Env::new(tag);
    let remote = env.bare();
    let vault = env.vault("v", &remote);
    write(&vault, "Note.md", "one\n");
    env.git(&vault, &["add", "-A"]);
    env.git(&vault, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", "start"]);
    let repo = locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    V { env, vault, repo }
}

impl V {
    fn opts(&self) -> Options {
        Options { private_folders: vec!["Adressbuch".into(), "z_media".into()], ..self.env.opts("laptop") }
    }

    fn try_snap(&self, reason: Reason, paths: &[&str]) -> Result<Outcome, String> {
        let request = Request::new(reason, paths.iter().map(PathBuf::from).collect());
        snapshot(&self.repo, &self.opts(), &request, &TreeLock::default(), Duration::from_secs(5))
    }

    fn snap(&self, reason: Reason, paths: &[&str]) -> Outcome {
        self.try_snap(reason, paths).unwrap()
    }

    /// Every name and every message of the branch that is pushed.
    fn pushed(&self) -> String {
        self.env.git(&self.vault, &["log", "--name-only", "--format=%B", "HEAD"])
    }

    fn texts(&self, path: &str) -> Vec<String> {
        let list = versions(&self.repo, Path::new(path), 20).unwrap();
        list.iter().map(|v| String::from_utf8(content_at(&self.repo, &v.commit, &v.path).unwrap()).unwrap()).collect()
    }
}

// spec: SYNC-245, SYNC-248
#[test]
fn sync_245_a_held_note_is_kept_on_this_computer_only_and_its_versions_are_listed() {
    let t = setup("held-store");
    write(&t.vault, HELD, PERSON);
    write(&t.vault, "Note.md", "two\n");
    t.snap(Reason::Save, &[HELD, "Note.md"]);
    let pushed = t.pushed();
    assert!(pushed.contains("Note.md") && !pushed.contains("Berta"), "neither the file nor its name: {pushed}");
    assert!(find(&t.repo).unwrap().git_dir.unwrap().starts_with(root()));
    assert_eq!(t.texts(HELD), [PERSON]);
    assert!(holds(&t.repo, Path::new(HELD), PERSON.as_bytes()));
    assert_eq!(t.snap(Reason::Save, &[HELD]), Outcome::Unchanged);
}

// spec: SYNC-245, SYNC-248
#[test]
fn sync_248_later_versions_of_a_note_that_is_no_longer_held_join_the_older_ones() {
    let t = setup("held-no-longer");
    write(&t.vault, "Card.md", PERSON);
    t.snap(Reason::Save, &["Card.md"]);
    assert!(!t.pushed().contains("Card.md"));
    write(&t.vault, "Card.md", "a plain note\n");
    t.snap(Reason::Save, &["Card.md"]);
    assert!(t.pushed().contains("Card.md"));
    assert!(!t.env.git(&t.vault, &["log", "-p", "HEAD"]).contains("end of the road"));
    assert_eq!(t.texts("Card.md"), ["a plain note\n", PERSON]);
}

// spec: SYNC-248
#[test]
fn sync_248_the_history_of_a_held_note_follows_a_rename_and_a_deletion() {
    let t = setup("held-rename");
    write(&t.vault, HELD, PERSON);
    t.snap(Reason::Save, &[HELD]);
    let new = "Adressbuch/Berta B.md";
    std::fs::rename(t.vault.join(HELD), t.vault.join(new)).unwrap();
    t.snap(Reason::Rename, &[HELD, new]);
    let list = versions(&t.repo, Path::new(new), 20).unwrap();
    assert!(list.iter().any(|v| v.path == Path::new(HELD)), "{list:?}");
    std::fs::remove_file(t.vault.join(new)).unwrap();
    t.snap(Reason::Delete, &[new]);
    let gone = deleted(&t.repo, 20).unwrap();
    let entry = gone.iter().find(|d| d.path == Path::new(new)).expect("the deletion is listed");
    assert_eq!(deleted_content(&t.repo, entry).unwrap(), PERSON.as_bytes());
    assert!(!t.pushed().contains("Berta"));
}

// spec: SYNC-245
#[test]
fn sync_245_with_the_check_switched_off_for_this_server_nothing_is_kept_apart() {
    let t = setup("held-own-server");
    own_server::turn_on(&t.env.git, &t.vault).unwrap();
    write(&t.vault, HELD, PERSON);
    t.snap(Reason::Save, &[HELD]);
    assert!(t.pushed().contains("Berta"));
    assert!(find(&t.repo).is_none());
}

// spec: SYNC-246
#[test]
fn sync_246_a_snapshot_reads_only_the_notes_that_changed() {
    let t = setup("held-reads");
    write(&t.vault, "Other.md", "other\n");
    write(&t.vault, "Note.md", "two\n");
    let before = WORK.get();
    t.snap(Reason::Save, &["Note.md"]);
    let first = WORK.get();
    assert_eq!(first.0 - before.0, 1, "the first snapshot opens the vault");
    write(&t.vault, "Note.md", "three, longer\n");
    t.snap(Reason::Save, &["Note.md"]);
    let second = WORK.get();
    assert_eq!((second.0 - first.0, second.1 - first.1), (0, 1));
}

// spec: SYNC-247
#[test]
fn sync_247_a_file_the_check_cannot_read_stays_on_this_computer() {
    let t = setup("held-unread");
    let big = "a".repeat(usize::try_from(crate::limits::MAX_PERSONAL_FILE_BYTES).unwrap() + 1);
    write(&t.vault, "Big.md", &big);
    t.snap(Reason::Save, &["Big.md"]);
    assert!(!t.pushed().contains("Big.md"));
    assert_eq!(t.texts("Big.md"), [big]);
}

// spec: SYNC-247
#[test]
fn sync_247_when_the_store_cannot_be_written_nothing_is_committed() {
    let t = setup("held-no-store");
    let id = ensure_vault_id(&t.vault).unwrap();
    write(&root(), &id, "a file where the folder of the store belongs");
    write(&t.vault, HELD, PERSON);
    write(&t.vault, "Note.md", "two\n");
    let head = t.env.git(&t.vault, &["rev-parse", "HEAD"]);
    assert!(t.try_snap(Reason::Save, &[HELD, "Note.md"]).is_err());
    assert_eq!(t.env.git(&t.vault, &["rev-parse", "HEAD"]), head);
}

// spec: SYNC-249
#[test]
fn sync_249_a_purge_takes_a_file_out_of_the_store_too() {
    let t = setup("held-purge");
    let file = "z_media/scan.png";
    write(&t.vault, file, "picture of a deleted message");
    t.snap(Reason::Save, &[file]);
    let held = find(&t.repo).unwrap();
    let objects = |r: &Repo| r.ok(&osv!["rev-list", "--objects", "--all"]).unwrap().text();
    assert!(objects(&held).contains("scan.png"));
    std::fs::remove_file(t.vault.join(file)).unwrap();
    let red = purge::Redaction { note: "Chats/room.md".into(), event_id: "$event".into(), files: vec![file.into()], ..Default::default() };
    purge::run(&t.repo, &t.opts(), &TreeLock::default(), &[red], &purge::Consent::No).unwrap();
    assert!(!objects(&held).contains("scan.png"));
}
