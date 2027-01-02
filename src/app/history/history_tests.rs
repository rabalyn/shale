//! The history in the app: snapshots on save, idle and close, restore, deleted notes, rename and
//! the dialog (SYNC-032…SYNC-046), against real git in temporary folders.

use super::*;
use crate::app::Options as AppOptions;
use std::ffi::OsString;
use std::time::Instant;

pub(super) fn hermetic() -> Git {
    let env = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "init.defaultBranch"), ("GIT_CONFIG_VALUE_0", "main")];
    let mut git = Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() };
    crate::git::hide_lfs(&mut git);
    git
}

pub(super) fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    crate::fsutil::write_atomic(&p, text.as_bytes()).unwrap();
}

/// A window on a vault, with history on and a clock that tests set.
pub(super) struct T {
    pub(super) app: ShaleApp,
    pub(super) ctx: egui::Context,
    pub(super) root: test_dir::TestDir,
    pub(super) vault: PathBuf,
}

pub(super) fn setup(tag: &str, git_init: bool) -> T {
    // one folder per window: two tests that name the same tag (`restore` is in both test files) run
    // in parallel and must not remove each other's vault and its `.shale/history-id`
    let root = test_dir::TestDir::new(&format!("app-history-{tag}"));
    let vault = root.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    if git_init {
        assert!(std::process::Command::new("git").arg("-C").arg(&vault).args(["init", "--quiet"]).envs(hermetic().env.iter().cloned()).status().unwrap().success());
        crate::git::known::trust(&vault).unwrap();
    }
    write(&vault, "Note.md", "one\n");
    T { app: ShaleApp::build(AppOptions { screenshot: None, vault: Some(vault.clone()), view: None, keys: None }, false), ctx: egui::Context::default(), root, vault }
}

impl T {
    pub(super) fn start(&mut self) {
        self.app.sync.git = hermetic();
        self.app.refresh_lfs();
        self.app.history.on = true;
        self.app.history.fake_now = Some(1_000);
        self.settle();
    }

    /// Frames until no snapshot job and no read is left (not the saves that wait for their time).
    pub(super) fn settle(&mut self) {
        let end = Instant::now() + test_dir::HANG_GUARD;
        self.app.history_tick(&self.ctx);
        while !self.app.history_quiet() {
            assert!(Instant::now() < end, "the history did not settle");
            std::thread::sleep(Duration::from_millis(5));
            self.app.history_tick(&self.ctx);
        }
        self.app.history_tick(&self.ctx);
        while !self.app.history_quiet() {
            assert!(Instant::now() < end, "the history did not settle");
            std::thread::sleep(Duration::from_millis(5));
            self.app.history_tick(&self.ctx);
        }
    }

    /// The versions of a note as the panel reads them.
    pub(super) fn versions(&mut self, rel: &str) -> Vec<crate::git::history::Version> {
        self.app.history.panel.stale = true;
        self.app.history.panel.want = Some(PathBuf::from(rel));
        self.settle();
        self.app.history.panel.versions.clone()
    }

    pub(super) fn at(&mut self, secs: u64) {
        self.app.history.fake_now = Some(secs);
    }

    pub(super) fn repo(&self) -> Repo {
        history::locate(&hermetic(), &self.vault, &self.app.usage.places.history).unwrap()
    }

    pub(super) fn messages(&self) -> Vec<crate::git::history::Meta> {
        let o = self.repo().run_for_test(&["log", "-z", "--format=%B"]);
        o.split('\0').filter(|m| !m.trim().is_empty()).map(history::parse_message).collect()
    }

    pub(super) fn reasons(&self) -> Vec<Option<Reason>> {
        self.messages().iter().map(|m| m.reason).collect()
    }

    pub(super) fn type_into(&mut self, rel: &str, text: &str) {
        let doc = self.app.notes.get_mut(Path::new(rel)).unwrap();
        doc.text = text.into();
        doc.dirty = true;
        self.app.save_note(crate::git::TreeGuard::shared_test(), Path::new(rel));
    }

    pub(super) fn toasted(&self, part: &str) -> bool {
        self.app.toasts.iter().any(|(t, _)| t.contains(part))
    }
}

// spec: SYNC-033, SYNC-035, SYNC-044, SYNC-032
#[test]
fn saves_make_snapshots_that_coalesce_and_idle_and_close_make_one() {
    let mut t = setup("triggers", false);
    t.start();
    assert_eq!(t.reasons(), [Some(Reason::Initial)], "a new history starts with the vault as it is");
    t.app.open(Path::new("Note.md"), false);

    // the first save is snapshotted at once
    t.type_into("Note.md", "two\n");
    t.settle();
    assert_eq!(t.reasons(), [Some(Reason::Save), Some(Reason::Initial)]);
    let msg = &t.messages()[0];
    assert_eq!(msg.paths, ["Note.md"]);
    assert!(msg.device.is_some());

    // saves within the window make no snapshot while the buffer is being edited
    t.at(1_030);
    t.type_into("Note.md", "three\n");
    t.app.notes.get_mut(Path::new("Note.md")).unwrap().dirty = true; // typing goes on
    t.settle();
    assert_eq!(t.messages().len(), 2);
    // idle: no unsaved change and 60 s since the save
    t.app.notes.get_mut(Path::new("Note.md")).unwrap().dirty = false;
    t.at(1_080);
    t.settle();
    assert_eq!(t.messages().len(), 2, "not yet idle");
    t.at(1_091);
    t.settle();
    assert_eq!(t.reasons(), [Some(Reason::Idle), Some(Reason::Save), Some(Reason::Initial)]);

    // closing the tab
    t.at(1_100);
    t.type_into("Note.md", "four\n");
    t.app.close_tab(0);
    t.settle();
    assert_eq!(t.reasons()[0], Some(Reason::Close));
    assert_eq!(crate::note_props::unstamped(&t.repo().run_for_test(&["show", "HEAD:Note.md"])), "four\n");
    // nothing but the ID file was written into the vault
    let mut names: Vec<String> = std::fs::read_dir(&t.vault).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, [".shale", "Note.md"]);
}

// spec: SYNC-032, HIST-007
#[test]
fn history_off_makes_no_snapshot_and_says_why() {
    let mut t = setup("off", false);
    t.start();
    assert_eq!(t.messages().len(), 1);
    assert_eq!(t.app.history_off_reason(), None);
    t.app.cfg.history.enabled = false;
    assert!(t.app.history_off_reason().unwrap().contains("switched off"));
    t.app.open(Path::new("Note.md"), false);
    t.type_into("Note.md", "two\n");
    t.settle();
    assert_eq!(t.messages().len(), 1, "no snapshot while it is off");
    t.app.cfg.history.enabled = true;
    t.app.sync.git = Git { program: "/nonexistent/git".into(), env: vec![] };
    t.app.sync.forget_git_version();
    assert!(!t.app.history_active());
    assert!(t.app.history_off_reason().unwrap().contains("git is not installed"));
}

// spec: SYNC-035
#[test]
fn the_sync_does_not_start_while_a_snapshot_runs() {
    let mut t = setup("exclusive", true);
    t.start();
    t.app.open(Path::new("Note.md"), false);
    t.type_into("Note.md", "two\n");
    t.app.history_tick(&t.ctx); // starts the snapshot job
    assert!(t.app.history.busy());
    t.app.start_sync();
    assert!(!t.app.sync.running(), "no sync while a snapshot runs");
    t.settle();
    assert!(!t.app.history.busy());
    t.app.start_sync();
    assert!(t.app.sync.running(), "the sync starts when the snapshot is done");
    // and no snapshot while the sync runs
    t.type_into("Note.md", "three\n");
    t.at(2_000);
    t.app.history_tick(&t.ctx);
    assert!(!t.app.history.busy() || !t.app.sync.running());
    let end = Instant::now() + test_dir::HANG_GUARD;
    while t.app.sync.running() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
        t.app.sync_tick(&t.ctx);
    }
    t.settle();
    assert!(t.reasons().contains(&Some(Reason::Sync)) || t.reasons().contains(&Some(Reason::Save)));
}

// spec: SYNC-038, SYNC-043
#[test]
fn restoring_a_version_into_an_open_note_is_one_undoable_change_with_snapshots_around_it() {
    // every save stamps `modified:` with the second it happens in; the text typed before the
    // restore is compared with the text the restore's own save stamped, so the second is pinned (#626)
    let _clock = crate::time::pin_now(1_795_000_000);
    let mut t = setup("restore", false);
    t.start();
    t.app.open(Path::new("Note.md"), false);
    t.type_into("Note.md", "two\n");
    t.settle();
    t.at(2_000);
    t.type_into("Note.md", "three\n");
    t.settle();
    let before: Vec<String> = t.repo().run_for_test(&["rev-list", "HEAD"]).lines().map(str::to_string).collect();
    assert_eq!(before.len(), 3);

    // the versions of the note
    let versions = t.versions("Note.md");
    assert_eq!(versions.len(), 3, "{versions:?}");
    // type something unsaved, then restore the first version ("one")
    let doc = t.app.notes.get_mut(Path::new("Note.md")).unwrap();
    // typed after the line "three": the properties a save added stay in the buffer
    let typed = doc.text.replace("three\n", "three, and typed\n");
    doc.text = typed.clone().into();
    doc.dirty = true;
    let first = versions.last().unwrap().clone();
    t.app.history_restore_version(Path::new("Note.md"), &first);
    t.settle();

    // the note shows the old text, saved, and the editor's undo goes back to what was there
    assert_eq!(crate::note_props::unstamped(&t.app.notes[Path::new("Note.md")].text), "one\n");
    assert!(!t.app.notes[Path::new("Note.md")].dirty);
    assert_eq!(crate::note_props::unstamped(&crate::fsutil::read_to_string(t.vault.join("Note.md")).unwrap()), "one\n");
    let mut text = t.app.notes[Path::new("Note.md")].text.clone();
    assert!(t.app.undo.of(Path::new("Note.md")).undo(&mut text).is_some());
    assert_eq!(text, typed, "one undo step brings back the text before the restore");
    assert!(typed.contains(&format!("modified: {}", crate::note_props::format_timestamp(1_795_000_000))), "the saves are stamped with the pinned second: {typed}");
    // history: the pre-restore snapshot holds the saved text, the restore snapshot names the version
    let after: Vec<String> = t.repo().run_for_test(&["rev-list", "HEAD"]).lines().map(str::to_string).collect();
    assert_eq!(after.len(), 5, "{after:?}");
    assert_eq!(&after[2..], &before[..], "earlier commits are untouched");
    let msgs = t.messages();
    assert_eq!(msgs[0].reason, Some(Reason::Restore));
    assert_eq!(msgs[0].restored.as_deref(), Some(first.commit.as_str()));
    assert_eq!(msgs[1].reason, Some(Reason::Save));
    assert_eq!(crate::note_props::unstamped(&t.repo().run_for_test(&["show", &format!("{}:Note.md", after[1])])), "three, and typed\n");
    assert_eq!(crate::note_props::unstamped(&t.repo().run_for_test(&["show", "HEAD:Note.md"])), "one\n");
    assert!(t.toasted("Restored “Note.md”"), "{:?}", t.app.toasts);
}

// spec: SYNC-038
#[test]
fn restoring_a_version_of_a_note_that_is_not_open_writes_it_like_a_save() {
    let mut t = setup("restore-closed", false);
    t.start();
    // the window opened the note: close its tab, so that it is not open
    t.app.close_tab(0);
    t.app.notes.remove(Path::new("Note.md"));
    write(&t.vault, "Note.md", "two\n");
    t.app.history.note_saved(Path::new("Note.md"));
    t.settle();
    let old = t.versions("Note.md").last().unwrap().clone();
    assert_eq!(old.meta.reason, Some(Reason::Initial));
    // the text on disk now has no snapshot yet; the restore makes one first
    write(&t.vault, "Note.md", "three\n");
    t.app.history_restore_version(Path::new("Note.md"), &old);
    t.settle();
    assert_eq!(crate::note_props::unstamped(&crate::fsutil::read_to_string(t.vault.join("Note.md")).unwrap()), "one\n");
    assert!(!t.app.notes.contains_key(Path::new("Note.md")), "it was not opened by the restore");
    assert_eq!(t.reasons()[..2], [Some(Reason::Restore), Some(Reason::Save)]);
    assert_eq!(t.repo().run_for_test(&["show", "HEAD~1:Note.md"]), "three\n");
    assert_eq!(t.messages()[0].restored.as_deref(), Some(old.commit.as_str()));
}

// spec: SYNC-039
#[test]
fn a_version_is_shown_read_only_and_its_text_is_copied() {
    let mut t = setup("view", false);
    t.start();
    t.app.open(Path::new("Note.md"), false);
    t.type_into("Note.md", "two\n");
    t.settle();
    let v = t.versions("Note.md").last().unwrap().clone();
    t.app.history_view_version(&v);
    t.settle();
    let (title, text) = t.app.history.changes.alone.clone().unwrap();
    assert_eq!(text, "one\n");
    assert!(title.starts_with("Note.md as of "), "{title}");
    assert_eq!(crate::note_props::unstamped(&t.app.notes[Path::new("Note.md")].text), "two\n", "viewing changes nothing");
    // copy: the text goes to the clipboard of the window
    t.app.ctx = Some(t.ctx.clone());
    t.app.history_copy_version(&v);
    t.settle();
    assert!(t.toasted("Copied the text"), "{:?}", t.app.toasts);
    let copied = t.ctx.output(|o| o.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(s) if s == "one\n")));
    assert!(copied, "the text of the version is copied");
}

// spec: PPL-067, SYNC-046, VAULT-073
#[test]
fn ppl_067_a_trash_that_the_end_of_the_program_leaves_running_removes_the_named_values_and_records_the_deletion() {
    use crate::people::waiting::store;
    const ANNA: &str = "Adressbuch/Anna.md";
    let mut t = setup("trash-at-end", false);
    write(&t.vault, ANNA, "Anna\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    let kind = store::Kind::Field { value: "Bonn".into(), against: "x".into() };
    let record = store::Record { note: PathBuf::from(ANNA), identities: vec![], field: "city".into(), source: "laptop".into(), day: "2026-12-01".into(), kind };
    let file = t.vault.join(store::add(crate::git::TreeGuard::shared_test(), &t.vault, Path::new("Adressbuch"), &record).unwrap().0);
    t.app.waiting_read();
    let named = t.app.waiting_of(Path::new(ANNA));
    assert_eq!(named.len(), 1);
    let (open, gate) = std::sync::mpsc::channel::<()>();
    t.app.move_job.hook = Some(Box::new(move || {
        let _ = gate.recv_timeout(test_dir::HANG_GUARD);
    }));
    t.app.start_trash(Path::new(ANNA), named);
    t.app.move_job_poll(0.0);
    t.app.move_job_at_end();
    assert!(t.vault.join(ANNA).exists() && file.exists(), "the job has not gone on yet");
    open.send(()).unwrap();
    // the window is not asked again: the files are free once the job has ended
    let end = Instant::now() + test_dir::HANG_GUARD;
    while t.app.sync.tree.try_hold().is_none() {
        assert!(Instant::now() < end, "the job did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!t.vault.join(ANNA).exists() && !file.exists());
    assert_eq!(t.reasons()[0], Some(Reason::Delete));
}

// spec: SYNC-046, VAULT-073
#[test]
fn sync_046_a_trash_that_cannot_start_leaves_the_saved_text_waiting_for_its_snapshot() {
    let mut t = setup("trash-no-thread", false);
    t.start();
    t.app.open(Path::new("Note.md"), false);
    t.at(1_010);
    t.type_into("Note.md", "last text\n");
    t.app.move_job.no_thread = true;
    t.app.trash(Path::new("Note.md"));
    assert!(t.vault.join("Note.md").exists());
    t.at(1_200);
    t.settle();
    assert_eq!(t.messages().len(), 2, "{:?}", t.messages());
    assert_eq!(t.messages()[0].paths, ["Note.md"]);
}

/// A vault with a git of its own, `Note.md` open with a saved text that no snapshot has, and git's index locked: no snapshot can be made.
fn saved_and_locked(tag: &str) -> T {
    let mut t = setup(tag, true);
    t.start();
    t.app.open(Path::new("Note.md"), false);
    t.at(1_010);
    t.type_into("Note.md", "last text\n");
    std::fs::write(t.vault.join(".git/index.lock"), "").unwrap();
    t
}

/// The lock goes and the time for a snapshot comes: the history has the saved text, in one version.
fn takes_the_waiting_text(t: &mut T) {
    std::fs::remove_file(t.vault.join(".git/index.lock")).unwrap();
    let before = t.messages().len();
    t.at(1_200);
    t.settle();
    // (the file as the save wrote it, properties included)
    let saved = std::fs::read_to_string(t.vault.join("Note.md")).unwrap();
    assert!(saved.ends_with("last text\n"), "{saved:?}");
    assert_eq!(t.repo().run_for_test(&["show", "HEAD:Note.md"]), saved);
    assert_eq!(t.messages().len(), before + 1, "{:?}", t.messages());
}

// spec: DATA-043, SYNC-046
#[test]
fn data_043_a_trash_that_fails_after_a_failed_snapshot_leaves_the_text_waiting_for_one() {
    let mut t = saved_and_locked("trash-snapshot-failed");
    // (the trash fails: its folder's name is a file)
    write(&t.vault, ".trash", "x");
    t.app.start_trash(Path::new("Note.md"), Vec::new());
    t.app.finish_move_job();
    assert!(t.vault.join("Note.md").exists());
    assert!(t.toasted("Could not keep the history"), "{:?}", t.app.toasts);
    takes_the_waiting_text(&mut t);
}

// spec: DATA-043, ADDON-012
#[test]
fn data_043_a_failed_snapshot_before_an_overwrite_leaves_the_text_waiting_for_one() {
    let mut t = saved_and_locked("overwrite-snapshot-failed");
    t.app.history_before_overwrite(crate::git::TreeGuard::shared_test(), Path::new("Note.md"));
    assert!(t.toasted("Could not keep the history"), "{:?}", t.app.toasts);
    takes_the_waiting_text(&mut t);
}

// spec: DATA-043, SYNC-046
#[test]
fn data_043_a_note_that_went_to_the_trash_does_not_wait_for_a_snapshot() {
    let mut t = saved_and_locked("trash-snapshot-gone");
    t.app.start_trash(Path::new("Note.md"), Vec::new());
    t.app.finish_move_job();
    assert!(!t.vault.join("Note.md").exists(), "{:?}", t.app.toasts);
    assert!(!t.app.history.sched.has_pending());
}

// spec: VAULT-073, VAULT-072, PPL-067, SYNC-046
#[test]
fn vault_073_a_file_that_is_gone_but_not_in_the_trash_is_not_followed_as_trashed() {
    use crate::people::waiting::store;
    const ANNA: &str = "Adressbuch/Anna.md";
    let mut t = setup("trash-gone", false);
    write(&t.vault, ANNA, "Anna\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    t.app.open(Path::new(ANNA), false);
    let kind = store::Kind::Field { value: "Bonn".into(), against: "x".into() };
    let record = store::Record { note: PathBuf::from(ANNA), identities: vec![], field: "city".into(), source: "laptop".into(), day: "2026-12-01".into(), kind };
    let file = t.vault.join(store::add(crate::git::TreeGuard::shared_test(), &t.vault, Path::new("Adressbuch"), &record).unwrap().0);
    t.app.waiting_read();
    let named = t.app.waiting_of(Path::new(ANNA));
    assert_eq!(named.len(), 1);
    // the file is away when the job gets to it, as when a drive drops out
    let note = t.vault.join(ANNA);
    let away = note.clone();
    t.app.move_job.hook = Some(Box::new(move || std::fs::remove_file(away).unwrap()));
    t.app.start_trash(Path::new(ANNA), named);
    t.app.finish_move_job();
    t.settle();
    assert!(t.toasted("Could not move to trash"), "{:?}", t.app.toasts);
    assert!(!t.toasted("to the vault's .trash folder"), "{:?}", t.app.toasts);
    assert!(file.exists() && !t.app.can_restore_trashed());
    assert_ne!(t.reasons()[0], Some(Reason::Delete));
    assert_eq!(t.app.current_path(), Some(PathBuf::from(ANNA)));
    let doc = t.app.notes.get_mut(Path::new(ANNA)).unwrap();
    doc.text = "typed\n".into();
    doc.dirty = true;
    assert!(t.app.flush_all().is_err());
    assert!(!note.exists());
}

// spec: SYNC-245, SYNC-248, SYNC-046, VAULT-073
#[test]
fn sync_245_a_held_note_trashed_through_the_job_is_recorded_in_the_store_of_held_back_files_only() {
    const HELD: &str = "Adressbuch/Berta Beispiel.md";
    const PERSON: &str = "---\ntype: person\n---\nBerta Beispiel lives at the end of the road\n";
    let mut t = setup("trash-held", true);
    write(&t.vault, HELD, PERSON);
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    // the vault's own history has a commit, the store of held-back files has a version of the note
    t.app.open(Path::new("Note.md"), false);
    t.type_into("Note.md", "two\n");
    t.settle();
    t.app.open(Path::new(HELD), false);
    t.type_into(HELD, &format!("{PERSON}first line\n"));
    t.settle();
    // saved and not snapshotted yet: the job has to keep this text before it records the deletion
    t.at(1_010);
    t.type_into(HELD, &format!("{PERSON}moved to the station\n"));
    let before = std::fs::read(t.vault.join(HELD)).unwrap();
    assert!(String::from_utf8_lossy(&before).contains("moved to the station"));
    t.app.start_trash(Path::new(HELD), Vec::new());
    t.app.finish_move_job();

    // no frame of the history has run since: all of this is what the job did
    assert!(!t.vault.join(HELD).exists(), "{:?}", t.app.toasts);
    let went = t.app.trashed.last().expect("the item is offered");
    assert_eq!(std::fs::read(t.vault.join(went)).unwrap(), before);
    let repo = t.repo();
    let own = || repo.run_for_test(&["log", "--all", "--name-only", "-p", "--format=%B"]);
    let pushed = own();
    assert!(pushed.contains("Note.md"), "{pushed}");
    assert!(!pushed.contains("Berta") && !pushed.contains("end of the road") && !pushed.contains("station"), "{pushed}");
    let held = history::held::find(&repo).expect("the store of held-back files");
    let last = history::parse_message(&held.run_for_test(&["log", "-1", "--format=%B"]));
    assert_eq!(last.reason, Some(Reason::Delete));
    assert_eq!(last.paths, [HELD]);
    let gone = history::deleted(&repo, 20).unwrap();
    let entry = gone.iter().find(|d| d.path == Path::new(HELD)).expect("the deletion is listed");
    assert_eq!(history::deleted_content(&repo, entry).unwrap(), before);

    // and the window adds nothing to the vault's own history afterwards
    t.at(2_000);
    t.settle();
    assert_eq!(own(), pushed);
}

// spec: SYNC-040, SYNC-046
#[test]
fn a_trashed_note_is_listed_as_deleted_with_its_last_text_and_comes_back_at_its_path_or_a_free_name() {
    let mut t = setup("deleted", false);
    t.start();
    t.app.open(Path::new("Note.md"), false);
    // saved a moment ago, not snapshotted: the trash makes it safe first
    t.at(1_010);
    t.type_into("Note.md", "last text\n");
    t.app.notes.get_mut(Path::new("Note.md")).unwrap().dirty = false;
    t.app.trash(Path::new("Note.md"));
    t.settle();
    assert!(!t.vault.join("Note.md").exists());
    assert_eq!(t.reasons()[0], Some(Reason::Delete));

    t.app.open_history_deleted();
    t.settle();
    let list = t.app.history.deleted.list.clone();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].path, Path::new("Note.md"));
    t.app.history_restore_deleted(&list[0]);
    t.settle();
    assert_eq!(crate::note_props::unstamped(&crate::fsutil::read_to_string(t.vault.join("Note.md")).unwrap()), "last text\n");
    assert_eq!(t.reasons()[0], Some(Reason::Restore));
    assert_eq!(t.messages()[0].restored.as_deref(), Some(list[0].commit.as_str()));

    // the path is taken now: a free name
    std::fs::remove_file(t.vault.join("Note.md")).unwrap();
    t.app.vault.as_mut().unwrap().rescan();
    t.app.history_restore_deleted(&list[0]);
    t.settle();
    write(&t.vault, "Note.md", "new note\n");
    t.app.history_restore_deleted(&list[0]);
    t.settle();
    assert_eq!(crate::note_props::unstamped(&crate::fsutil::read_to_string(t.vault.join("Note (restored).md")).unwrap()), "last text\n");
    assert_eq!(crate::note_props::unstamped(&crate::fsutil::read_to_string(t.vault.join("Note.md")).unwrap()), "new note\n");
}

// spec: SYNC-041
#[test]
fn a_rename_makes_a_rename_snapshot_and_the_versions_follow_it() {
    let mut t = setup("rename", false);
    t.start();
    t.app.open(Path::new("Note.md"), false);
    t.type_into("Note.md", "two\n");
    t.settle();
    t.app.rename(Path::new("Note.md"), "Renamed").unwrap();
    t.settle();
    assert_eq!(t.reasons()[0], Some(Reason::Rename));
    assert_eq!(t.messages()[0].paths, ["Note.md", "Renamed.md"]);
    let v = &t.versions("Renamed.md");
    assert_eq!(v.iter().map(|v| v.path.to_string_lossy().into_owned()).collect::<Vec<_>>(), ["Renamed.md", "Note.md", "Note.md"]);
}

// spec: SYNC-033
#[test]
fn closing_the_window_snapshots_what_is_waiting() {
    let mut t = setup("exit", false);
    t.start();
    t.app.open(Path::new("Note.md"), false);
    t.type_into("Note.md", "two\n");
    t.settle();
    t.at(1_030);
    t.type_into("Note.md", "three\n");
    t.settle();
    assert_eq!(t.messages().len(), 2, "within the window: waiting");
    t.app.history_flush_now();
    assert_eq!(t.reasons()[0], Some(Reason::Close));
    assert_eq!(crate::note_props::unstamped(&t.repo().run_for_test(&["show", "HEAD:Note.md"])), "three\n");
}

// spec: SYNC-032, CFG-066, SYNC-045
#[test]
fn the_settings_switch_history_and_set_its_times_and_open_the_deleted_list() {
    let mut t = setup("settings", false);
    t.start();
    let mut time = 0.0;
    let mut asks = crate::settings::Asks::default();
    let mut frame = |t: &mut T, asks: &mut crate::settings::Asks, events: Vec<egui::Event>| -> bool {
        time += 0.05;
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0))), time: Some(time), events, ..Default::default() };
        let ctx = t.ctx.clone();
        let mut changed = false;
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| changed = t.app.history_settings_ui(ui, asks));
        });
        out.textures_delta.clear();
        changed
    };
    frame(&mut t, &mut asks, vec![]);
    let click = |t: &mut T, asks: &mut crate::settings::Asks, frame: &mut dyn FnMut(&mut T, &mut crate::settings::Asks, Vec<egui::Event>) -> bool, key: &str| -> bool {
        let p = t.app.sync.rects.iter().find(|r| r.0 == key).unwrap_or_else(|| panic!("no {key}")).1.center();
        let b = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let mut changed = frame(t, asks, vec![egui::Event::PointerMoved(p)]);
        changed |= frame(t, asks, vec![b(true)]);
        changed |= frame(t, asks, vec![b(false)]);
        changed | frame(t, asks, vec![])
    };
    assert!(t.app.cfg.history.enabled);
    assert!(click(&mut t, &mut asks, &mut frame, "history-enabled"));
    assert!(!t.app.cfg.history.enabled);
    assert!(click(&mut t, &mut asks, &mut frame, "history-enabled"));
    assert!(t.app.cfg.history.enabled);
    assert!(!asks.history_deleted);
    click(&mut t, &mut asks, &mut frame, "history-deleted");
    assert!(asks.history_deleted);
    for key in ["history-minutes", "history-idle"] {
        assert!(t.app.sync.rects.iter().any(|r| r.0 == key), "{key}");
    }
}

/// The texts a frame of the history settings painted.
fn settings_text(t: &mut T) -> Vec<String> {
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 900.0))), time: Some(1.0), ..Default::default() };
    let ctx = t.ctx.clone();
    let mut asks = crate::settings::Asks::default();
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| t.app.history_settings_ui(ui, &mut asks));
    });
    out.textures_delta.clear();
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::epaint::Shape::Text(ts) => Some(ts.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

// spec: SYNC-071
#[test]
fn the_settings_say_whether_old_versions_are_thinned() {
    let thinned = "Older versions are thinned: all of today, one per hour for a month, one per day for six months, one per week for two years, one per month after that";
    let kept = "Versions in this vault's repository are kept as they are";
    assert_eq!(crate::app::history_ui::thinning_note(true), thinned);
    assert_eq!(crate::app::history_ui::thinning_note(false), kept);

    let mut local = setup("thin-line-local", false);
    local.start();
    let text = settings_text(&mut local);
    assert!(text.iter().any(|s| s == thinned) && !text.iter().any(|s| s == kept), "{text:?}");

    let mut own = setup("thin-line-own", true);
    own.start();
    let text = settings_text(&mut own);
    assert!(text.iter().any(|s| s == kept) && !text.iter().any(|s| s == thinned), "{text:?}");
}

const DAY_SECS: i64 = 86_400;

/// The "now" of the thinning tests: noon (UTC) of 2100-01-01, a fixed time far after the history's
/// start commit (which is made at the real time). Fixed, so that the snapshots of a test (`old_commits`
/// spreads them over half an hour) lie well inside their UTC day of the thinning buckets (#479)
/// whatever the hour or the time zone the test runs in (#552).
const THIN_BASE: i64 = 4_102_444_800 + 12 * 3_600;

/// Commits of `Note.md` dated `40 + d` days before `base`, `per_day` a day, oldest first; they go
/// into the repository the window uses, through the engine.
fn old_commits(t: &T, base: i64, days: i64, per_day: i64) {
    let (git, root, hist, opts) = t.app.history_job_data().unwrap();
    let repo = history::locate(&git, &root, &hist).unwrap();
    for d in (0..days).rev() {
        for k in 0..per_day {
            let mut r = repo.clone();
            let date = format!("{} +0000", base - (40 + d) * DAY_SECS + k * 600);
            for key in ["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"] {
                r.git.env.push((key.into(), date.clone().into()));
            }
            write(&t.vault, "Note.md", &format!("day {d} edit {k}\n"));
            history::snapshot(&r, &opts, &Request::new(Reason::Save, vec![PathBuf::from("Note.md")]), &crate::git::TreeLock::default(), Duration::from_secs(5)).unwrap();
        }
    }
}

fn commit_count(t: &T) -> usize {
    t.repo().run_for_test(&["rev-list", "--count", "HEAD"]).trim().parse().unwrap()
}

fn stamp(t: &T) -> Option<String> {
    std::fs::read_to_string(t.repo().git_dir.unwrap().join("thinned")).ok().map(|s| s.trim().to_string())
}

// spec: SYNC-070, SYNC-069
#[test]
fn a_local_history_is_thinned_a_minute_after_start_and_then_once_a_day() {
    let mut t = setup("thin-daily", false);
    t.start();
    let base = THIN_BASE;
    old_commits(&t, base, 3, 4);
    let n = commit_count(&t);
    assert_eq!(n, 13, "the start of the history and 12 old snapshots");

    // within the first minute nothing runs
    t.at(1_000 + 59);
    t.settle();
    assert_eq!((commit_count(&t), stamp(&t)), (n, None));
    // a minute after the vault was opened
    t.at(base as u64);
    t.settle();
    assert_eq!(stamp(&t), Some(base.to_string()));
    assert_eq!(commit_count(&t), 1 + 3, "the start and the newest of each day");
    assert!(!t.toasted("thin"), "no message");

    // the same day: nothing more, also with new old snapshots
    old_commits(&t, base, 1, 4);
    let n = commit_count(&t);
    t.at(base as u64 + 3_600);
    t.settle();
    assert_eq!((commit_count(&t), stamp(&t)), (n, Some(base.to_string())));
    // a day later: once more
    t.at(base as u64 + 86_400 + 5);
    t.settle();
    assert_eq!(stamp(&t), Some((base + 86_400 + 5).to_string()));
    assert!(commit_count(&t) < n);
    // and the panel reads the list again afterwards
    assert!(t.app.history.panel.stale);
}

// spec: SYNC-070
#[test]
fn thinning_never_runs_beside_a_snapshot_or_a_read_and_a_snapshot_waits_for_it() {
    let mut t = setup("thin-serial", false);
    t.start();
    let base = THIN_BASE;
    t.app.open(Path::new("Note.md"), false);

    // a snapshot is due when thinning is: the snapshot goes first, the thinning after it
    t.at(base as u64);
    t.type_into("Note.md", "two\n");
    t.app.history_tick(&t.ctx);
    assert!(t.app.history.job.is_some() && t.app.history.thin.is_none(), "one at a time");
    t.settle();
    assert_eq!(stamp(&t), Some(base.to_string()), "then the thinning ran");

    // thinning runs (it waits for the tree here) and a save that is due waits for it
    t.at(base as u64 + 2 * 86_400);
    let tree = t.app.sync.tree.clone();
    let held = tree.try_hold().expect("the tree is free");
    t.app.history_tick(&t.ctx);
    assert!(t.app.history.thin.is_some());
    t.type_into("Note.md", "three\n");
    t.app.history_tick(&t.ctx);
    assert!(t.app.history.job.is_none(), "no snapshot beside the thinning");
    t.app.history.panel.want = Some(PathBuf::from("Note.md"));
    t.app.history.panel.stale = true;
    t.app.history_tick(&t.ctx);
    assert!(t.app.history.query.is_none(), "no read beside the thinning");
    drop(held);
    t.settle();
    assert_eq!(stamp(&t), Some((base + 2 * 86_400).to_string()));
    assert!(t.reasons().contains(&Some(Reason::Save)) && t.messages().len() >= 3, "the save was made after it: {:?}", t.reasons());
    assert_eq!(t.versions("Note.md").len(), 3, "the start, two and three");
}

// spec: SYNC-070, PERF-027
#[test]
fn sync_070_a_thinning_that_found_the_tree_in_use_is_not_tried_again_before_the_tree_is_free() {
    let mut t = setup("thin-busy", false);
    t.start();
    let base = THIN_BASE as u64;
    let held = t.app.sync.tree.try_hold().expect("the tree is free");
    t.at(base);
    t.app.history_tick(&t.ctx);
    assert!(t.app.history.thin.is_some(), "the first try waits for the tree for a moment");
    t.settle();
    assert_eq!(stamp(&t), None, "it found the tree in use");
    // the time of the next try is long past, and the tree is still held
    for later in [THIN_RETRY + 1, 600] {
        t.at(base + later);
        t.app.history_tick(&t.ctx);
        assert!(t.app.history.thin.is_none(), "no job that only waits, {later} s later");
    }
    drop(held);
    t.app.history_tick(&t.ctx);
    assert!(t.app.history.thin.is_some(), "tried with the first frame after the release");
    t.settle();
    assert_eq!(stamp(&t), Some((base + 600).to_string()));
}

// spec: SYNC-069, SYNC-070
#[test]
fn a_vault_with_its_own_git_is_never_thinned_by_the_window() {
    let mut t = setup("thin-own", true);
    t.start();
    let base = THIN_BASE;
    old_commits(&t, base, 3, 4);
    let (n, tip) = (commit_count(&t), t.repo().run_for_test(&["rev-parse", "HEAD"]));
    assert_eq!(n, 12, "12 snapshots, no start of the history in a repository that was there");
    t.at(base as u64);
    t.settle();
    t.at(base as u64 + 3 * 86_400);
    t.settle();
    assert_eq!((commit_count(&t), t.repo().run_for_test(&["rev-parse", "HEAD"])), (n, tip));
    assert!(t.repo().git_dir.is_none());
    assert!(!t.vault.join(".git/thinned").exists());
    assert!(!t.toasted("thin"));
}

// spec: SYNC-072
#[test]
fn nothing_of_the_history_starts_while_a_connection_moves_the_local_history_into_git() {
    let mut t = setup("join-serial", false);
    t.start();
    t.settle();
    t.app.open(Path::new("Note.md"), false);
    let guard = t.app.sync.setup.joining.begin();
    t.type_into("Note.md", "two\n");
    t.app.history.panel.want = Some(PathBuf::from("Note.md"));
    t.app.history.panel.stale = true;
    t.app.history_tick(&t.ctx);
    assert!(t.app.history.job.is_none() && t.app.history.thin.is_none() && t.app.history.query.is_none(), "no snapshot, thinning or read beside the move");
    drop(guard);
    t.settle();
    assert_eq!(t.versions("Note.md").len(), 2, "the snapshot is made after it");
}

// spec: SYNC-041, VAULT-043
#[test]
fn a_rename_and_the_notes_whose_links_it_rewrote_are_one_snapshot_also_for_a_move() {
    let mut t = setup("rename-links", false);
    write(&t.vault, "A.md", "see [[Note]]\n");
    write(&t.vault, "sub/B.md", "---\nrelated: \"[[Note]]\"\n---\n");
    write(&t.vault, "Dir/x.md", "x\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    let before = t.messages().len();
    t.app.rename(Path::new("Note.md"), "Renamed").unwrap();
    t.settle();
    let msgs = t.messages();
    assert_eq!(msgs.len(), before + 1, "one snapshot for the rename and both rewritten notes");
    assert_eq!(msgs[0].reason, Some(Reason::Rename));
    let mut paths = msgs[0].paths.clone();
    paths.sort();
    assert_eq!(paths, ["A.md", "Note.md", "Renamed.md", "sub/B.md"]);
    assert_eq!(t.repo().run_for_test(&["show", "HEAD:A.md"]), "see [[Renamed]]\n");
    // a move too
    t.app.move_into(Path::new("Renamed.md"), Path::new("Dir")).unwrap();
    t.settle();
    let msgs = t.messages();
    assert_eq!(msgs.len(), before + 2, "one more snapshot, for the move");
    assert_eq!(msgs[0].reason, Some(Reason::Rename));
    assert_eq!(t.repo().run_for_test(&["show", "HEAD:A.md"]), "see [[Renamed]]\n");
}

// spec: ADDON-012, IMP-005
#[test]
fn addon_012_a_re_import_keeps_the_text_it_replaces_in_the_history() {
    let mut t = setup("reimport", false);
    t.start();
    let item = || {
        let raw = crate::mail::tests::sample_eml();
        let mut it = crate::import::eml_item(raw, None);
        it.att_on.iter_mut().for_each(|a| *a = false);
        it
    };
    let run = |t: &mut T| {
        t.app.open_import(vec![item()], vec![], None);
        let Some(crate::app::Modal::Import(mut d)) = t.app.modal.take() else { panic!("no dialog") };
        d.items[0].include = true;
        assert!(t.app.import_action(&mut d, crate::import::dialog::ImportAction::Import), "{:?}", d.error);
        t.settle();
    };
    run(&mut t);
    let rel = t.app.vault.as_ref().unwrap().notes.keys().find(|p| p.starts_with("addons/Mail")).cloned().expect("the imported note");
    let name = rel.to_string_lossy().into_owned();
    // the person writes into it; the save has no snapshot yet
    t.at(1_010);
    t.app.open(&rel, false);
    let own = format!("{}\nmy own words\n", t.app.notes[&rel].text.trim_end());
    t.type_into(&name, &own);
    run(&mut t);
    // the note is the import's again, and the text it had is in the history
    let now = crate::fsutil::read_to_string(t.vault.join(&rel)).unwrap();
    // (the same mail again: the source says nothing new, so the person's words stay in place and in no block, OWN-009; they are in the history all the same)
    assert!(now.contains("my own words") && !now.contains(crate::own::blocks::OPEN), "{now}");
    let mut kept = false;
    for v in t.versions(&name) {
        t.app.history_view_version(&v);
        t.settle();
        kept |= t.app.history.changes.alone.clone().is_some_and(|(_, text)| text.contains("my own words"));
    }
    assert!(kept, "the replaced text is a version of the note");
    assert_eq!(t.app.vault.as_ref().unwrap().notes.keys().filter(|p| p.starts_with("addons/Mail")).count(), 1, "no second note");
}

// spec: IMP-072
#[test]
fn an_import_that_rewrites_neighbours_is_one_snapshot_with_the_import_reason() {
    use crate::thread_tests::{eml, D17};
    let mut t = setup("import-thread", false);
    for (name, id, date) in [("Mail/2026-11-16 A.md", "a", "2026-11-16 12:00"), ("Mail/2026-11-18 C.md", "c", "2026-11-18 12:00")] {
        write(&t.vault, name, &format!("---\ntype: email\ndate: {date}\nmessage-id: \"<{id}@h>\"\nthread-id: \"<a@h>\"\n---\n\n# {id}\n"));
    }
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    assert_eq!(t.reasons(), [Some(Reason::Initial)]);
    // a mail between the two: the new note and both neighbours change
    t.app.open_import(vec![crate::import::eml_item(eml("b@h", D17, "Middle", Some("a@h"), &["a@h"]), None)], vec![], None);
    let Some(crate::app::Modal::Import(mut d)) = t.app.modal.take() else { panic!("no dialog") };
    assert!(t.app.import_action(&mut d, crate::import::dialog::ImportAction::Import), "the import is done");
    t.settle();
    assert_eq!(t.reasons(), [Some(Reason::Import), Some(Reason::Initial)], "one snapshot for the new note and its neighbours");
    let mut paths = t.messages()[0].paths.clone();
    paths.sort();
    assert_eq!(paths.len(), 3, "{paths:?}");
    assert!(paths.iter().any(|p| p == "Mail/2026-11-16 A.md") && paths.iter().any(|p| p == "Mail/2026-11-18 C.md") && paths.iter().any(|p| p.contains("Middle")), "{paths:?}");
}

// spec: CLIP-012, IMP-072
#[test]
fn clip_012_the_clips_of_the_open_vault_are_known_to_it_at_once_and_are_one_import_snapshot() {
    let mut t = setup("clip-register", false);
    t.start();
    assert_eq!(t.reasons(), [Some(Reason::Initial)]);
    // the importer's task wrote two clips into the vault's folder; the window has not looked at the folder yet
    let mut written = vec![];
    for (i, title) in ["One", "Two"].iter().enumerate() {
        let clip = match crate::clip::parse_message(format!(r#"{{"version":1,"scope":"page","url":"https://e.org/{i}","title":"{title}","html":"<p>text {i}</p>"}}"#).as_bytes()).unwrap() {
            crate::clip::Message::Clip(c) => c,
            other => panic!("{other:?}"),
        };
        written.push(crate::clip::import::write_clip(crate::git::TreeGuard::shared_test(), &t.vault, "addons", "Clips", &clip, 1_790_000_000 + i as i64).unwrap());
    }
    assert!(written.iter().all(|w| !t.app.vault.as_ref().unwrap().notes.contains_key(&w.note)), "not indexed yet");
    // a clip that went to another vault is none of this window's business
    let other = test_dir::TestDir::new("clip-register-other");
    written.push(crate::clip::import::Written { root: other.to_path_buf(), note: PathBuf::from("Clips/x.md"), images: vec![] });
    t.app.clip_register(&written);
    assert!(written[..2].iter().all(|w| t.app.vault.as_ref().unwrap().notes.contains_key(&w.note)), "indexed at once");
    t.settle();
    assert_eq!(t.reasons(), [Some(Reason::Import), Some(Reason::Initial)], "one snapshot for the clips");
    let paths = t.messages()[0].paths.clone();
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert!(!paths.iter().any(|p| p.ends_with("x.md")));
}

// spec: JOB-025
#[cfg(unix)]
#[test]
fn job_025_a_snapshot_is_a_quiet_task_that_cannot_stop_and_is_gone_when_its_job_ends() {
    let mut t = setup("job031-snap", true);
    t.start();
    let gate = crate::git::hold_git(&mut t.app.sync.git, &t.root);
    t.app.history_trashed(Path::new("Note.md"));
    t.app.history_tick(&t.ctx);
    let task = t.app.busy.info(&HISTORY_SNAPSHOT).expect("the snapshot is a task");
    assert_eq!((task.label.as_str(), task.cancellable), ("Saving a version of the changed notes…", false));
    assert!(t.app.busy.list().is_empty(), "a quiet task is not in the indicator in its first two seconds");
    // a second one waits behind it
    t.app.history_trashed(Path::new("Note.md"));
    t.app.history_tick(&t.ctx);
    assert_eq!(t.app.busy.info(&HISTORY_SNAPSHOT).map(|i| i.id), Some(task.id));
    std::fs::write(&gate, "").unwrap();
    t.settle();
    assert!(!t.app.busy.is_running(&HISTORY_SNAPSHOT) && t.app.busy.list().is_empty());
}

// spec: JOB-025
#[cfg(unix)]
#[test]
fn job_025_the_thinning_and_a_read_are_tasks_of_their_own() {
    let mut t = setup("job031-thin", true);
    t.start();
    let gate = crate::git::hold_git(&mut t.app.sync.git, &t.root);
    t.at(5_000);
    t.app.history_tick(&t.ctx);
    let thin = t.app.busy.info(&HISTORY_THIN).expect("the thinning is a task");
    assert_eq!((thin.label.as_str(), thin.cancellable), ("Thinning out the old versions…", false));
    std::fs::write(&gate, "").unwrap();
    t.settle();
    assert!(!t.app.busy.is_running(&HISTORY_THIN));
    // a read, with the git held back again
    std::fs::remove_file(&gate).unwrap();
    t.app.history.queries.push_back(Query::Deleted);
    t.app.history_tick(&t.ctx);
    let read = t.app.busy.info(&HISTORY_QUERY).expect("a read is a task");
    assert_eq!((read.label.as_str(), read.cancellable), ("Reading the history…", false));
    std::fs::write(&gate, "").unwrap();
    t.settle();
    assert!(t.app.busy.list().is_empty() && !t.app.busy.is_running(&HISTORY_QUERY));
}

// spec: JOB-025
#[test]
fn job_025_work_that_finds_its_task_still_listed_waits_for_the_next_frame() {
    let mut t = setup("job031-again", true);
    t.start();
    let snapshot = t.app.busy.begin(HISTORY_SNAPSHOT, "held by the test").unwrap();
    let query = t.app.busy.begin(HISTORY_QUERY, "held by the test").unwrap();
    t.app.history_trashed(Path::new("Note.md"));
    t.app.history.queries.push_back(Query::Deleted);
    t.app.history_tick(&t.ctx);
    assert!(t.app.history.job.is_none() && t.app.history.query.is_none(), "nothing starts beside the task that is listed");
    assert!(t.app.history.queue.len() == 1 && t.app.history.queries.len() == 1, "and nothing is lost");
    drop((snapshot, query));
    t.settle();
    assert!(t.app.history.queue.is_empty() && t.app.history.queries.is_empty());
    assert!(t.app.busy.list().is_empty());
}

// spec: DEV-055
#[test]
fn dev_055_the_history_read_is_a_busy_job_until_its_answer_is_taken() {
    let mut t = setup("dev055-read", true);
    t.start();
    assert!(t.app.busy_jobs().iter().all(|j| !j.starts_with("the file history")), "nothing of the history runs yet");
    t.app.history.queries.push_back(Query::Deleted);
    t.app.history_tick(&t.ctx);
    // the read stays in `query` until a later frame takes its answer, so this holds however fast the thread is
    assert!(t.app.history.query.is_some());
    assert!(t.app.busy_jobs().contains(&"the file history read"), "{:?}", t.app.busy_jobs());
    let mut hl = crate::ui_test_support::Headless::new_held();
    hl.settle(&mut t.app);
    assert!(t.app.history.query.is_none());
    assert!(t.app.busy_jobs().is_empty(), "{:?}", t.app.busy_jobs());
}

// spec: SYNC-040, SYNC-038, SYNC-039, DATA-008, EDIT-315
#[test]
fn a_windows_1252_note_deleted_comes_back_byte_identical_and_an_old_version_of_it_is_shown_and_restored_in_windows_1252() {
    use crate::encoding::Charset::Windows1252;
    let _clock = crate::time::pin_now(1_795_000_000);
    let mut t = setup("history-1252", false);
    let original = Windows1252.encode_single("# Café\n\nIl était “là”, 5 € – déjà.\n").unwrap();
    std::fs::write(t.vault.join("Old.md"), &original).unwrap();
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    t.app.open(Path::new("Old.md"), false);
    assert_eq!(t.app.notes[Path::new("Old.md")].text, "# Café\n\nIl était “là”, 5 € – déjà.\n");
    // an edit: a second version, saved in Windows-1252
    t.at(2_000);
    t.type_into("Old.md", "# Café\n\nNeu, Äpfel – ok.\n");
    t.settle();
    let versions = t.versions("Old.md");
    let first = versions.last().unwrap().clone();
    // the oldest version is shown as text, in the panel's own view
    t.app.history_view_version(&first);
    t.settle();
    let (_, shown) = t.app.history.changes.alone.clone().unwrap();
    assert_eq!(shown, "# Café\n\nIl était “là”, 5 € – déjà.\n", "the old version is read as Windows-1252");
    // restoring it writes it in Windows-1252 again (the chokepoint), not as UTF-8
    t.app.history_restore_version(Path::new("Old.md"), &first);
    t.settle();
    let disk = std::fs::read(t.vault.join("Old.md")).unwrap();
    assert!(std::str::from_utf8(&disk).is_err(), "still Windows-1252");
    assert_eq!(crate::note_props::unstamped(&Windows1252.decode_single(&disk)), "# Café\n\nIl était “là”, 5 € – déjà.\n");
    // deleted and restored: the blob's own bytes
    std::fs::write(t.vault.join("Gone.md"), &original).unwrap();
    t.app.vault.as_mut().unwrap().rescan();
    t.at(3_000);
    t.app.history.note_saved(Path::new("Gone.md"));
    t.settle();
    t.app.trash(Path::new("Gone.md"));
    t.settle();
    assert!(!t.vault.join("Gone.md").exists());
    t.app.open_history_deleted();
    t.settle();
    let gone = t.app.history.deleted.list.iter().find(|d| d.path == Path::new("Gone.md")).cloned().expect("listed as deleted");
    t.app.history_restore_deleted(&gone);
    t.settle();
    assert_eq!(std::fs::read(t.vault.join("Gone.md")).unwrap(), original, "byte-identical");
}

// spec: SYNC-039, DATA-008, EDIT-315
#[test]
fn a_version_that_cannot_be_decoded_is_not_shown_or_restored() {
    let mut t = setup("history-damaged", false);
    let damaged = ["# Größe Über ".as_bytes(), &[0xff][..], " Äpfel\n".as_bytes()].concat();
    t.app.history_use_text_for_test(Use::View("v".into()), damaged.clone(), Path::new("Old.md"));
    assert!(t.app.history.changes.alone.is_none() && t.toasted("cannot be read"), "{:?}", t.app.toasts);
    t.app.toasts.clear();
    t.app.history_use_text_for_test(Use::View("v".into()), b"a\0\xe9b".to_vec(), Path::new("Old.md"));
    assert!(t.app.history.changes.alone.is_none() && t.toasted("cannot be read"));
}

/// Open the text file `rel` in a tab and give the tab its buffer, as the first frame of the tab does.
fn open_text(t: &mut T, rel: &str) {
    t.app.open(Path::new(rel), false);
    let abs = t.vault.join(rel);
    t.app.text_tabs.entry(PathBuf::from(rel)).or_default().take_disk(&abs);
}

/// Type `text` into the buffer of the text file `rel` and save it, as the autosave does.
fn type_text_file(t: &mut T, rel: &str, text: &str) {
    let doc = t.app.text_tabs.get_mut(Path::new(rel)).and_then(|tab| tab.doc.as_mut()).expect("the file is edited");
    doc.text = text.into();
    doc.dirty = true;
    t.app.save_text(crate::git::TreeGuard::shared_test(), Path::new(rel));
}

// spec: SYNC-033, SYNC-034, EDIT-315
#[test]
fn a_text_file_is_kept_in_the_history_from_its_first_save_and_looking_at_it_adds_nothing() {
    let mut t = setup("text-kept", false);
    write(&t.vault, "Plain.txt", "one\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    assert_eq!(t.reasons(), [Some(Reason::Initial)], "a text file is not part of the first snapshot of the vault");
    // opened and looked at: nothing is added to the history
    open_text(&mut t, "Plain.txt");
    t.settle();
    assert_eq!(t.reasons(), [Some(Reason::Initial)]);
    // typed and saved: the file as it was comes first, then the text as typed (no front matter and no stamp)
    t.at(1_030);
    type_text_file(&mut t, "Plain.txt", "two\n");
    t.settle();
    assert_eq!(t.reasons(), [Some(Reason::Save), Some(Reason::Save), Some(Reason::Initial)]);
    assert_eq!(t.repo().run_for_test(&["show", "HEAD~1:Plain.txt"]), "one\n", "the original, taken before the save wrote over it");
    assert_eq!(t.repo().run_for_test(&["show", "HEAD:Plain.txt"]), "two\n");
    // saves within the window while it is edited make none, and the last tab closing makes one
    t.at(1_040);
    type_text_file(&mut t, "Plain.txt", "three\n");
    t.app.text_tabs.get_mut(Path::new("Plain.txt")).unwrap().doc.as_mut().unwrap().dirty = true;
    t.settle();
    let before = t.messages().len();
    t.app.text_tabs.get_mut(Path::new("Plain.txt")).unwrap().doc.as_mut().unwrap().dirty = false;
    t.app.close_tab(0);
    t.settle();
    assert_eq!((t.messages().len(), t.reasons()[0]), (before + 1, Some(Reason::Close)));
    assert_eq!(t.repo().run_for_test(&["show", "HEAD:Plain.txt"]), "three\n");
}

// spec: SYNC-038, SYNC-039, EDIT-315
#[test]
fn an_old_version_of_a_text_file_is_shown_and_restored_byte_for_byte_with_its_line_ends_and_encoding() {
    let mut t = setup("text-restore", false);
    let original = b"caf\xe9\r\nna\xefve\r\n".to_vec();
    std::fs::write(t.vault.join("Plain.txt"), &original).unwrap();
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    open_text(&mut t, "Plain.txt");
    t.settle();
    t.at(1_030);
    type_text_file(&mut t, "Plain.txt", "caf\u{e9}\nna\u{ef}ve, and more\n");
    t.settle();
    assert_eq!(std::fs::read(t.vault.join("Plain.txt")).unwrap(), b"caf\xe9\r\nna\xefve, and more\r\n", "saved in its own encoding and line ends");
    let versions = t.versions("Plain.txt");
    assert_eq!(versions.len(), 2, "{versions:?}");
    let first = versions.last().unwrap().clone();
    // shown: decoded in the file's encoding, the line ends taken off as the tab shows it
    t.app.history_view_version(&first);
    t.settle();
    assert_eq!(t.app.history.changes.alone.clone().unwrap().1, "caf\u{e9}\nna\u{ef}ve\n");
    // restored: the very bytes
    t.app.history_restore_version(Path::new("Plain.txt"), &first);
    t.settle();
    assert_eq!(std::fs::read(t.vault.join("Plain.txt")).unwrap(), original);
    let doc = t.app.text_tabs[Path::new("Plain.txt")].doc.as_ref().unwrap();
    assert_eq!((doc.text.as_str(), doc.dirty), ("caf\u{e9}\nna\u{ef}ve\n", false), "the open tab shows it");
    assert_eq!(t.reasons()[0], Some(Reason::Restore));
}

// spec: SYNC-034, EDIT-204, EDIT-315
#[test]
fn a_text_file_over_the_size_limit_gets_no_version() {
    let mut t = setup("text-big", false);
    let big = "x".repeat(crate::limits::MAX_TEXT_FILE_BYTES + 10) + "\n";
    write(&t.vault, "Big.txt", &big);
    write(&t.vault, "Small.txt", "one\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    // read-only: opened, never edited, never in the history
    open_text(&mut t, "Big.txt");
    t.settle();
    assert!(t.app.text_tabs[Path::new("Big.txt")].doc.is_none());
    assert!(!t.repo().run_for_test(&["log", "--name-only", "--format="]).contains("Big.txt"));
    // a file that grows over the limit while it is edited: the save is written and no version is made of it
    open_text(&mut t, "Small.txt");
    t.settle();
    t.at(1_030);
    type_text_file(&mut t, "Small.txt", &big);
    t.settle();
    assert_eq!(t.repo().run_for_test(&["show", "HEAD:Small.txt"]), "one\n", "the big text was not kept");
    assert!(!t.app.history.sched.has_pending());
}

/// Type `text` into the buffer of the text file `rel` as the person does, with the edit rested long enough for the autosave; nothing is saved.
fn edit_text_file(t: &mut T, rel: &str, text: &str) {
    let doc = t.app.text_tabs.get_mut(Path::new(rel)).and_then(|tab| tab.doc.as_mut()).expect("the file is edited");
    doc.text = text.into();
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
}

// spec: SYNC-013, SYNC-034, EDIT-315
#[test]
fn the_first_version_of_a_text_file_is_kept_with_the_tree_lock_held_whichever_way_it_is_first_saved() {
    let mut t = setup("text-lock-held", false);
    for name in ["A.txt", "B.txt", "C.txt"] {
        write(&t.vault, name, "one\n");
    }
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    for name in ["A.txt", "B.txt", "C.txt"] {
        open_text(&mut t, name);
    }
    // the three ways to a first save, through their real entry points, one file for each (the others are not edited yet): the autosave,
    // save all and Save as UTF-8 of the status line
    edit_text_file(&mut t, "A.txt", "two\n");
    t.app.autosave();
    edit_text_file(&mut t, "B.txt", "two\n");
    let _ = t.app.flush_all();
    edit_text_file(&mut t, "C.txt", "two\n");
    let abs = t.vault.join("C.txt");
    t.app.text_act(Path::new("C.txt"), &abs, crate::text_view::ui::Act::SaveUtf8);
    let mut kept = t.app.history.kept_under_lock.clone();
    kept.sort();
    // one record for each file, and each was made with the lock held: without the lock in Save as UTF-8 the third would say false
    assert_eq!(kept, [(PathBuf::from("A.txt"), true), (PathBuf::from("B.txt"), true), (PathBuf::from("C.txt"), true)]);
    t.settle();
    for name in ["A.txt", "B.txt", "C.txt"] {
        assert_eq!(std::fs::read_to_string(t.vault.join(name)).unwrap(), "two\n", "{name} was saved");
    }
}

// spec: SYNC-013, SYNC-034, EDIT-315
#[test]
fn a_text_file_is_not_saved_while_a_sync_holds_the_tree_and_is_when_it_lets_go() {
    let mut t = setup("text-lock-busy", false);
    write(&t.vault, "D.txt", "one\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    open_text(&mut t, "D.txt");
    edit_text_file(&mut t, "D.txt", "two\n");
    let before = t.messages().len();
    // the sync has the files: the autosave skips, and Save as UTF-8 leaves the buffer dirty for the autosave (never flush_all here: it waits for 30 s)
    let guard = t.app.sync.tree.clone().try_hold().expect("the lock is free");
    t.app.autosave();
    let abs = t.vault.join("D.txt");
    t.app.text_act(Path::new("D.txt"), &abs, crate::text_view::ui::Act::SaveUtf8);
    t.settle();
    assert_eq!(std::fs::read(t.vault.join("D.txt")).unwrap(), b"one\n", "nothing was written inside the sync");
    assert_eq!(t.messages().len(), before, "and no version was made");
    assert!(t.app.history.kept_under_lock.is_empty(), "the original was not kept either");
    assert!(t.app.text_tabs[Path::new("D.txt")].doc.as_ref().unwrap().dirty, "the buffer is still dirty");
    // the sync is done: the autosave saves, and the history holds the original and then the text
    drop(guard);
    // (Save as UTF-8 made the edit fresh: the autosave takes it once it has rested, which the test clock shows by an older edit)
    t.app.text_tabs.get_mut(Path::new("D.txt")).unwrap().doc.as_mut().unwrap().last_edit = Instant::now() - Duration::from_secs(5);
    t.app.autosave();
    t.settle();
    assert_eq!(std::fs::read(t.vault.join("D.txt")).unwrap(), b"two\n");
    assert_eq!(t.repo().run_for_test(&["show", "HEAD~1:D.txt"]), "one\n");
    assert_eq!(t.repo().run_for_test(&["show", "HEAD:D.txt"]), "two\n");
    assert_eq!(t.app.history.kept_under_lock, [(PathBuf::from("D.txt"), true)]);
}

// spec: SYNC-038, DATA-009, EDIT-315
#[test]
fn a_text_file_is_not_restored_over_unsaved_typing_and_not_when_its_current_state_cannot_be_kept() {
    let mut t = setup("text-restore-dirty", false);
    write(&t.vault, "Plain.txt", "one\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    open_text(&mut t, "Plain.txt");
    type_text_file(&mut t, "Plain.txt", "two\n");
    t.settle();
    let first = t.versions("Plain.txt").last().unwrap().clone();
    // the restore is asked, then the person types before its job comes: the buffer is newer than the file and stays
    t.app.history_restore_version(Path::new("Plain.txt"), &first);
    edit_text_file(&mut t, "Plain.txt", "typed since\n");
    t.settle();
    assert_eq!(std::fs::read_to_string(t.vault.join("Plain.txt")).unwrap(), "two\n", "the file was not replaced");
    let doc = t.app.text_tabs[Path::new("Plain.txt")].doc.as_ref().unwrap();
    assert_eq!((doc.text.as_str(), doc.dirty), ("typed since\n", true), "and the buffer kept its text");
    assert!(t.toasted("has changes that are not saved, so it is not restored"), "{:?}", t.app.toasts);

    // a vault with a git of its own, whose index is locked: what is on disk cannot be kept in the history, so nothing is replaced
    let mut t = setup("text-restore-busy", true);
    write(&t.vault, "Plain.txt", "one\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    std::fs::write(t.vault.join(".git/index.lock"), "").unwrap();
    t.app.history_apply_restore_text(Path::new("Plain.txt"), "0000000", b"old\n");
    assert_eq!(std::fs::read_to_string(t.vault.join("Plain.txt")).unwrap(), "one\n");
    assert!(t.toasted("could not be kept in the history as it is now"), "{:?}", t.app.toasts);
}

// spec: SYNC-034, EDIT-315
#[test]
fn the_first_version_goes_to_the_trash_when_the_history_is_busy_and_that_happens_once() {
    let mut t = setup("text-busy", true);
    write(&t.vault, "Plain.txt", "one\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    open_text(&mut t, "Plain.txt");
    // the history cannot take a snapshot now (git's index is locked)
    std::fs::write(t.vault.join(".git/index.lock"), "").unwrap();
    edit_text_file(&mut t, "Plain.txt", "two\n");
    t.app.autosave();
    assert_eq!(std::fs::read_to_string(t.vault.join("Plain.txt")).unwrap(), "two\n", "the typed text is saved all the same");
    let in_trash = |t: &T| -> Vec<Vec<u8>> {
        let days: Vec<_> = std::fs::read_dir(t.vault.join(".trash")).map(|d| d.map(|e| e.unwrap().path()).collect()).unwrap_or_default();
        days.iter().flat_map(|day| std::fs::read_dir(day).unwrap().map(|e| std::fs::read(e.unwrap().path()).unwrap())).collect()
    };
    assert_eq!(in_trash(&t), [b"one\n".to_vec()], "the file as it was is in the trash");
    assert!(t.toasted("The history could not keep “Plain.txt” as it was"), "{:?}", t.app.toasts);
    // the next saves do not put the file there again
    edit_text_file(&mut t, "Plain.txt", "three\n");
    t.app.autosave();
    assert_eq!(in_trash(&t).len(), 1, "once, not at every autosave");
}

// spec: SYNC-013, SYNC-034, EDIT-315
#[test]
fn the_flushes_of_keeping_a_conflict_copy_and_of_restoring_a_template_hold_the_tree_lock() {
    let mut t = setup("text-lock-flush", false);
    write(&t.vault, "One.txt", "one\n");
    write(&t.vault, "Two.txt", "two\n");
    let copy = crate::vault::write_conflict_copy(crate::git::TreeGuard::shared_test(), &t.vault, Path::new("Note.md"), b"copy\n").unwrap();
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    assert!(t.app.vault.as_ref().unwrap().conflict_of(&copy).is_some_and(|c| c.original.is_some()), "the copy is a conflict copy of the note");
    open_text(&mut t, "One.txt");
    open_text(&mut t, "Two.txt");
    edit_text_file(&mut t, "One.txt", "typed\n");
    t.app.conflict_keep_this(&copy);
    // the copy goes to the trash in a job, which holds the files until it has ended
    t.app.finish_move_job();
    let id = crate::templates::shipped().iter().flat_map(|s| s.offered()).map(|o| o.key).next().expect("a shipped template");
    edit_text_file(&mut t, "Two.txt", "typed\n");
    t.app.restore_template(&id);
    let mut kept = t.app.history.kept_under_lock.clone();
    kept.sort();
    // each file's first save was made by the flush of one of them, and each flush held the lock (without it a record says false)
    assert_eq!(kept, [(PathBuf::from("One.txt"), true), (PathBuf::from("Two.txt"), true)]);
}

// spec: SYNC-033, SYNC-034, DATA-008, EDIT-315
#[test]
fn a_note_converted_to_utf8_is_kept_in_the_history_like_any_save() {
    use crate::encoding::Charset::Windows1252;
    let mut t = setup("note-convert-history", false);
    std::fs::write(t.vault.join("Old.md"), Windows1252.encode_single("# Café\n").unwrap()).unwrap();
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    t.app.open(Path::new("Old.md"), false);
    t.app.convert_note_to_utf8(Path::new("Old.md"));
    t.settle();
    assert_eq!(t.reasons()[0], Some(Reason::Save), "{:?}", t.reasons());
    assert_eq!(t.repo().run_for_test(&["show", "HEAD:Old.md"]), "# Café\n", "the converted note is the newest version");
}

// spec: SYNC-124, SYNC-128
#[test]
fn a_snapshot_that_waits_for_something_the_person_must_settle_says_why_once_and_a_passing_wait_says_nothing() {
    let merge = "git is in the middle of a merge; finish or abort it in the vault first (sync paused)";
    let lock = "git's lock file /v/.git/index.lock is left over from a git program that ended; if no git program runs, delete it (sync paused)";
    let notice = waiting_notice(merge, None).expect("a merge in the way is said");
    assert!(notice.contains("The file history waits") && notice.contains("middle of a merge"), "{notice}");
    assert_eq!(waiting_notice(merge, Some(merge)), None, "the same reason once");
    assert!(waiting_notice(lock, Some(merge)).is_some(), "another reason is said");
    assert_eq!(waiting_notice("the vault's files are in use", None), None, "a wait that passes is no message");
}

/// The files in the trash of the vault `t`, as bytes.
fn trash_contents(t: &T) -> Vec<Vec<u8>> {
    let days: Vec<_> = std::fs::read_dir(t.vault.join(".trash")).map(|d| d.map(|e| e.unwrap().path()).collect()).unwrap_or_default();
    days.iter().flat_map(|day| std::fs::read_dir(day).unwrap().map(|e| std::fs::read(e.unwrap().path()).unwrap())).collect()
}

/// The conflict copies in the folder `dir`, by name.
fn conflict_copies(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains("conflict")).collect();
    v.sort();
    v
}

// spec: IMP-071, IMP-072, DATA-009, DATA-003
#[test]
fn an_import_that_rewrites_a_neighbour_keeps_the_unsaved_buffer_of_it_and_the_next_save_is_a_conflict_copy() {
    use crate::encoding::Charset::Windows1252;
    use crate::thread_tests::{eml, D17};
    let mut t = setup("import-neighbour-open", false);
    let head = |id: &str, date: &str| format!("---\ntype: email\ndate: {date}\nmessage-id: \"<{id}@h>\"\nthread-id: \"<a@h>\"\n---\n\n");
    let a_text = format!("{}# café a\n", head("a", "2026-11-16 12:00"));
    let a_rel = Path::new("Mail/2026-11-16 A.md");
    std::fs::create_dir_all(t.vault.join("Mail")).unwrap();
    std::fs::write(t.vault.join(a_rel), Windows1252.encode_single(&a_text).unwrap()).unwrap();
    write(&t.vault, "Mail/2026-11-18 C.md", &format!("{}# c\n", head("c", "2026-11-18 12:00")));
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    // the neighbour is open with typing that cannot be saved (Ł is not in Windows-1252)
    t.app.open(a_rel, false);
    let typed = a_text.replace("café a", "café a Ł");
    let doc = t.app.notes.get_mut(a_rel).unwrap();
    doc.text = typed.clone().into();
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
    t.app.open_import(vec![crate::import::eml_item(eml("b@h", D17, "Middle", Some("a@h"), &["a@h"]), None)], vec![], None);
    let Some(crate::app::Modal::Import(mut d)) = t.app.modal.take() else { panic!("no dialog") };
    assert!(t.app.import_action(&mut d, crate::import::dialog::ImportAction::Import), "the import is done");
    t.settle();
    let on_disk = std::fs::read(t.vault.join(a_rel)).unwrap();
    assert_ne!(on_disk, Windows1252.encode_single(&a_text).unwrap(), "the import wrote the line of the neighbour into its file");
    let doc = &t.app.notes[a_rel];
    assert_eq!((doc.text.to_string(), doc.dirty), (typed, true), "the unsaved buffer was not replaced by the file");
    // the person takes the Ł out: the next save is a conflict copy with the edits, and the file stays
    let fixed = a_text.replace("café a", "café a, typed");
    let doc = t.app.notes.get_mut(a_rel).unwrap();
    doc.text = fixed.clone().into();
    doc.dirty = true;
    t.app.save_note(crate::git::TreeGuard::shared_test(), a_rel);
    let copies = conflict_copies(&t.vault.join("Mail"));
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(std::fs::read(t.vault.join("Mail").join(&copies[0])).unwrap(), Windows1252.encode_single(&fixed).unwrap(), "the edits are in the copy");
    assert_eq!(std::fs::read(t.vault.join(a_rel)).unwrap(), on_disk, "the file stays as the import wrote it");
}

// spec: DATA-044, SYNC-038
#[test]
fn data_044_a_version_is_not_restored_over_the_only_copy_of_a_text() {
    let mut t = setup("restore-only-copy", false);
    write(&t.vault, "Plain.txt", "mine\n");
    write(&t.vault, "Lost.md", "mine\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    open_text(&mut t, "Plain.txt");
    t.app.open(Path::new("Lost.md"), true);
    for name in ["Plain.txt", "Lost.md"] {
        std::fs::remove_file(t.vault.join(name)).unwrap();
        t.app.vault.as_mut().unwrap().unplaced.insert(PathBuf::from(name));
        write(&t.vault, name, "theirs\n");
    }
    // break: `hold_on_to_only_copy` in `history_apply_restore` and `history_apply_restore_text`
    t.app.history_apply_restore_text(Path::new("Plain.txt"), "0000000", b"old\n");
    t.app.history_apply_restore(Path::new("Lost.md"), "0000000", "old\n".to_string());
    for name in ["Plain.txt", "Lost.md"] {
        assert_eq!(std::fs::read_to_string(t.vault.join(name)).unwrap(), "theirs\n", "{name}");
    }
    assert_eq!(t.app.text_tabs[Path::new("Plain.txt")].doc.as_ref().unwrap().text, "mine\n");
    assert_eq!(t.app.notes[Path::new("Lost.md")].text.as_str(), "mine\n");
}

// spec: SYNC-038, DATA-009
#[test]
fn a_note_and_a_drawing_are_not_restored_over_unsaved_typing() {
    let mut t = setup("restore-dirty-note", false);
    let scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap().to_json();
    write(&t.vault, "D.excalidraw", &scene);
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    t.app.open(Path::new("Note.md"), false);
    t.type_into("Note.md", "two\n");
    t.settle();
    let first = t.versions("Note.md").last().unwrap().clone();
    // the restore is asked, then the person types before its job comes: the buffer is newer than the file and stays
    t.app.history_restore_version(Path::new("Note.md"), &first);
    let doc = t.app.notes.get_mut(Path::new("Note.md")).unwrap();
    let typed = format!("{}typed since\n", doc.text);
    doc.text = typed.clone().into();
    doc.dirty = true;
    t.settle();
    assert!(crate::fsutil::read_to_string(t.vault.join("Note.md")).unwrap().contains("two"), "the file was not replaced");
    assert_eq!((t.app.notes[Path::new("Note.md")].text.to_string(), t.app.notes[Path::new("Note.md")].dirty), (typed.clone(), true), "and the buffer kept its text");
    assert!(t.toasted("has changes that are not saved, so it is not restored"), "{:?}", t.app.toasts);
    // what comes next: the typing is saved as a note is saved
    t.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Note.md"));
    assert!(crate::fsutil::read_to_string(t.vault.join("Note.md")).unwrap().contains("typed since"));

    // a drawing whose buffer has unsaved edits
    t.app.open(Path::new("D.excalidraw"), false);
    let doc = t.app.drawings.get_mut(Path::new("D.excalidraw")).unwrap();
    doc.scene.elements.truncate(1);
    doc.dirty = true;
    t.app.toasts.clear();
    t.app.history_apply_restore(Path::new("D.excalidraw"), "0000000", crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap().to_json());
    assert_eq!(std::fs::read_to_string(t.vault.join("D.excalidraw")).unwrap(), scene, "the file was not replaced");
    let doc = &t.app.drawings[Path::new("D.excalidraw")];
    assert_eq!((doc.scene.elements.len(), doc.dirty), (1, true), "and the drawing kept its edit");
    assert!(t.toasted("has changes that are not saved, so it is not restored"), "{:?}", t.app.toasts);
}

// spec: SYNC-038, DATA-009
#[test]
fn restoring_a_note_that_is_not_open_keeps_what_another_program_wrote_after_the_last_snapshot() {
    let mut t = setup("restore-closed-other", false);
    t.start();
    t.app.close_tab(0);
    t.app.notes.remove(Path::new("Note.md"));
    // another program wrote the file after the snapshot of the history: the restore keeps it in the history before it writes over it
    write(&t.vault, "Note.md", "written by another program\n");
    t.app.history_apply_restore(Path::new("Note.md"), "0000000", "restored\n".into());
    t.settle();
    assert_eq!(crate::note_props::unstamped(&crate::fsutil::read_to_string(t.vault.join("Note.md")).unwrap()), "restored\n");
    let kept = t.repo().run_for_test(&["log", "--format=%H"]).lines().any(|c| t.repo().run_for_test(&["show", &format!("{c}:Note.md")]) == "written by another program\n");
    assert!(kept, "the file as the other program wrote it is a version of the history");
}

// spec: SYNC-034, EDIT-315
#[test]
fn the_first_version_of_a_text_file_that_the_history_leaves_out_goes_to_the_trash_and_that_happens_once() {
    let mut t = setup("text-skipped", false);
    // `desktop.ini` is a text file and a name that no snapshot takes (SYNC-034)
    write(&t.vault, "desktop.ini", "one\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    open_text(&mut t, "desktop.ini");
    edit_text_file(&mut t, "desktop.ini", "two\n");
    t.app.autosave();
    assert_eq!(std::fs::read_to_string(t.vault.join("desktop.ini")).unwrap(), "two\n", "the typed text is saved");
    assert_eq!(trash_contents(&t), [b"one\n".to_vec()], "the file as it was is in the trash: no history holds it");
    assert!(t.toasted("The history does not keep “desktop.ini” as it was"), "{:?}", t.app.toasts);
    edit_text_file(&mut t, "desktop.ini", "three\n");
    t.app.autosave();
    assert_eq!(trash_contents(&t).len(), 1, "once, not at every autosave");
}

// spec: SYNC-038, SYNC-034, EDIT-315
#[test]
fn a_text_file_the_history_leaves_out_goes_to_the_trash_before_a_restore_writes_over_it() {
    let mut t = setup("text-skipped-restore", false);
    write(&t.vault, "desktop.ini", "one\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    t.app.history_apply_restore_text(Path::new("desktop.ini"), "0000000", b"old\n");
    assert_eq!(std::fs::read_to_string(t.vault.join("desktop.ini")).unwrap(), "old\n", "the restore went on");
    assert_eq!(trash_contents(&t), [b"one\n".to_vec()], "what it replaced is in the trash");
}

/// A note that is not open, with an old version in the history, and its text on disk now ("three").
fn closed_note_with_a_version(t: &mut T) -> crate::git::history::Version {
    t.start();
    t.app.close_tab(0);
    t.app.notes.remove(Path::new("Note.md"));
    write(&t.vault, "Note.md", "two\n");
    t.app.history.note_saved(Path::new("Note.md"));
    t.settle();
    let old = t.versions("Note.md").last().unwrap().clone();
    write(&t.vault, "Note.md", "three\n");
    old
}

/// A move of the source folders that has put `from` at `to` and let go of the lock, and that the window has not followed.
fn move_ended(t: &mut T, from: &str, to: &str) -> crate::app::addons_move::MoveGates {
    let report = crate::addons::migrate::Report { moves: vec![(PathBuf::from(from), PathBuf::from(to))], ..Default::default() };
    let gates = t.app.addons_move_test_job(report);
    let vault = t.vault.clone();
    gates.run_to_the_end(|| {
        std::fs::create_dir_all(vault.join(to).parent().unwrap()).unwrap();
        std::fs::rename(vault.join(from), vault.join(to)).unwrap();
    });
    gates
}

fn restores(t: &T) -> usize {
    t.reasons().iter().filter(|r| **r == Some(Reason::Restore)).count()
}

// spec: SYNC-038, ADDON-023, DATA-003
#[test]
fn sync_038_a_restore_with_the_path_from_before_a_move_that_ended_makes_no_file_at_the_old_path() {
    let _cfg = crate::config::testing::TestConfig::new("history-restore-move-ended");
    let mut t = setup("restore-move-ended", false);
    let old = closed_note_with_a_version(&mut t);
    let _gates = move_ended(&mut t, "Note.md", "addons/Note.md");
    // the restore is applied now: the moved note is at its new path, and the window has not followed the move
    t.app.history_apply_restore(Path::new("Note.md"), &old.commit, "one\n".into());
    assert!(!t.app.addons_move.running(), "the move was followed");
    assert!(!t.vault.join("Note.md").exists(), "nothing was written at the old path");
    assert_eq!(std::fs::read_to_string(t.vault.join("addons/Note.md")).unwrap(), "three\n", "the moved file keeps its bytes");
    assert!(t.toasted("were just moved into the addons folder, so this was not done"), "{:?}", t.app.toasts);
    t.settle();
    assert_eq!(restores(&t), 0, "no version is recorded as restored");
}

// spec: SYNC-038, ADDON-023, DATA-003
#[test]
fn sync_038_a_note_and_a_text_file_are_not_restored_at_a_place_they_were_moved_from_when_the_move_was_followed_before_the_restore() {
    for (kind, rel) in [("note", "Note.md"), ("text file", "Plain.txt")] {
        let tag = format!("restore-moved-{}", kind.replace(' ', "-"));
        let _cfg = crate::config::testing::TestConfig::new(&tag);
        let mut t = setup(&tag, false);
        write(&t.vault, "Plain.txt", "three\n");
        t.app.vault.as_mut().unwrap().rescan();
        let old = closed_note_with_a_version(&mut t);
        let target = format!("addons/{rel}");
        let _gates = move_ended(&mut t, rel, &target);
        // a frame follows the move; then the restore, read in a job before it, is applied
        t.app.addons_move_follow();
        assert!(!t.app.addons_move.running(), "{kind}: followed");
        if rel == "Note.md" {
            t.app.history_apply_restore(Path::new(rel), &old.commit, "one\n".into());
        } else {
            t.app.history_apply_restore_text(Path::new(rel), &old.commit, b"one\n");
        }
        assert!(!t.vault.join(rel).exists(), "{kind}: nothing was written at the old path");
        assert_eq!(std::fs::read_to_string(t.vault.join(&target)).unwrap(), "three\n", "{kind}: the moved file keeps its bytes");
        assert!(t.toasted("is not at this place any more, so it is not restored to the version"), "{kind}: {:?}", t.app.toasts);
        t.settle();
        assert_eq!(restores(&t), 0, "{kind}: no version is recorded as restored");
    }
}
